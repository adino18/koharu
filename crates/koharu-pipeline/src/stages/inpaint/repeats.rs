//! Content repeated across a project's pages, such as a site's mark, a logo,
//! or a running head: where what's marked on one page shows on others, to be
//! cleared there as an area is. It's told by its look, never by its place
//! alone, which on a page without it holds art: either anywhere on a page, or
//! only near the place it was marked at, where most marks are laid and one too
//! faint to find among a whole page's art can still be told.
//!
//! A page is matched as the app draws it without its lettering, which is what
//! an area is filled over: whichever layer took an earlier clearing, a
//! clean-up or a raster, shows there, so a second search finds nothing left,
//! where the scan, or the scan under its bottom raster, could still hold the
//! mark.
//!
//! What's compared is detail, each pixel against those close around it, so
//! neither the tone behind a see-through mark nor a dark box against a dark
//! figure counts. Of the mark's detail only what tells its place does: a
//! straight edge and screentone look the same a little further on, so one
//! matching another says nothing, and pages are full of both.

use std::{
    collections::{BTreeMap, HashMap},
    sync::Arc,
};

use anyhow::Result;
use image::{GrayImage, Luma, imageops};
use imageproc::{definitions::Image, distance_transform::Norm, morphology::dilate};
use koharu_renderer::Renderer;
use koharu_scene::{PageId, Rect, Session};
use parking_lot::Mutex;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use super::read;
use crate::Area;

/// How far around the marked pixels a match reads, in pixels: the magic wand
/// marks one colour, which has a shape only against what's around it.
const RING: u8 = 3;
/// How far around a pixel its detail is measured against, and the deviation
/// there, in levels, under which detail fades out rather than being raised to
/// full strength, as noise on paper would be. On the gray itself a boxed name
/// scored 0.69 or more and dark figures and panels up to 0.77; on detail that
/// tells its place, 0.78 or more and 0.39 at most.
const CLOSE: u32 = 5;
const FAINT: f32 = 25.0;
/// Detail tells a place when what's within `PATCH` of it is no more than
/// `ALIKE` like what's any `SHIFTS` away, up to 1, and is stronger than
/// `NOISE`. Screentone repeats every 5 to 12 pixels.
const PATCH: u32 = 6;
const SHIFTS: std::ops::RangeInclusive<i32> = 4..=12;
const ALIKE: f32 = 0.8;
const NOISE: f32 = 0.05;
/// The room around a mark all of that reads.
const MARGIN: u32 = 24;
/// The fewest telling pixels a mark is looked for by.
const FEW: usize = 200;
/// The least a match scores on the reduced page, where a mark lies between
/// pixels, for the full size to look at it: thin lettering, reduced to a third,
/// scored 0.24.
const LIKELY: f32 = 0.2;
/// The most pixels compared on the reduced page.
const WORK: u64 = 650_000_000;
/// The least contrast of a match against the mark's. Detail is raised to an
/// even strength, so what a clearing leaves too faint to see could match.
const TRACE: f64 = 0.5;

/// How far off its page's scale a mark drawn anew for a page of another width
/// is looked for.
const OFF: f64 = 0.03;

/// How far off its place a mark is looked for at the same place, of the page's
/// width: 25 pixels on one of 1,500. As much as 40 recognised none more.
const REACH: f64 = 1.0 / 60.0;
/// The side of the cells a mark is told by at its place, and the least part of
/// one that tells its place.
const CELL: u32 = 14;
const PART: usize = (CELL * CELL) as usize / 3;

/// Where to look for a mark on a page.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum Within {
    /// Near where it was marked.
    Place,
    Page,
}

/// Where a page shows what was marked, and how alike they are, up to 1, or
/// where it would lie if the page isn't recognised to show it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, specta::Type)]
pub struct Repeat {
    pub page: PageId,
    pub rect: Rect,
    pub score: f32,
    pub recognised: bool,
}

/// A search for what an area marks, page by page, so whoever asks can show
/// what's found so far and stop.
pub struct Search {
    area: Area,
    /// The area's page.
    marked: GrayImage,
    /// The mark as a page of each width has it, made once; `None` when there
    /// it's too small or too plain to tell from anything else, as paper,
    /// screentone, and a straight line are.
    marks: Mutex<HashMap<u32, Option<Arc<Mark>>>>,
}

impl Search {
    /// A search for what `area` marks; `None` when its page has no scan.
    pub fn new(session: &Mutex<Session>, area: Area) -> Result<Option<Self>> {
        Ok(shown(session, area.page)?.map(|marked| Self {
            area,
            marked,
            marks: Mutex::default(),
        }))
    }

    pub fn area(&self) -> &Area {
        &self.area
    }

    /// Whether what's marked can be told by its look.
    pub fn telling(&self) -> bool {
        self.mark(self.marked.width()).is_some()
    }

    /// Where `page` shows it: anywhere, best first, the marked place itself
    /// among them on its page; or the one place it lies at, recognised or not.
    /// It blocks while it draws and searches the page.
    pub fn on(
        &self,
        session: &Mutex<Session>,
        page: PageId,
        within: Within,
    ) -> Result<Vec<Repeat>> {
        let _span = tracing::info_span!("search", %page).entered();
        let own = page == self.area.page;
        if own && within == Within::Place {
            return Ok(vec![self.own()]);
        }
        let Some(image) = shown(session, page)? else {
            return Ok(Vec::new());
        };
        Ok(match within {
            Within::Place => vec![self.same(page, &image)],
            Within::Page => self.anywhere(page, &image),
        })
    }

    /// The marked place itself.
    fn own(&self) -> Repeat {
        Repeat {
            page: self.area.page,
            rect: self.area.rect,
            score: 1.0,
            recognised: true,
        }
    }

    /// The mark as a page `width` wide has it.
    fn mark(&self, width: u32) -> Option<Arc<Mark>> {
        let mut marks = self.marks.lock();
        (marks.entry(width))
            .or_insert_with(|| Mark::new(&self.marked, &self.area, width).map(Arc::new))
            .clone()
    }

    fn anywhere(&self, page: PageId, image: &GrayImage) -> Vec<Repeat> {
        let mut hits = Vec::new();
        for width in widths(image.width(), self.marked.width()) {
            let exact = width == image.width() || width == self.marked.width();
            let mark = self.mark(width);
            let hits_here = mark.iter().flat_map(|mark| mark.on(image));
            hits.extend(hits_here.map(|(rect, score)| match exact {
                true => (rect, score),
                false => (grown(rect), score),
            }));
        }
        let mut found: Vec<Repeat> = distinct(hits)
            .into_iter()
            .map(|(rect, score)| Repeat {
                page,
                rect,
                score,
                recognised: true,
            })
            .collect();
        if page == self.area.page {
            let Rect {
                x,
                y,
                width,
                height,
            } = self.area.rect;
            found.retain(|it| !near((it.rect.x, it.rect.y), (x, y), (width, height)));
            found.push(self.own());
        }
        found
    }

    /// The place on `page` the mark was marked at on its own, moved to where
    /// near it the mark is recognised.
    fn same(&self, page: PageId, image: &GrayImage) -> Repeat {
        let reach = (f64::from(image.width()) * REACH).round() as u32;
        let own = self.marked.width();
        let best = widths(image.width(), own)
            .into_iter()
            .filter_map(|width| {
                let mark = self.mark(width)?;
                let place = self.placed(image, width);
                let (rect, score) = mark.near(image, place, reach)?;
                let exact = width == image.width() || width == own;
                let rect = if exact { rect } else { grown(rect) };
                Some((rect, score, score - mark.least_near()))
            })
            .max_by(|a, b| a.2.total_cmp(&b.2));
        match best {
            Some((rect, score, over)) if over >= 0.0 => Repeat {
                page,
                rect,
                score,
                recognised: true,
            },
            best => Repeat {
                page,
                rect: self.placed(image, image.width()),
                score: best.map_or(0.0, |(_, score, _)| score),
                recognised: false,
            },
        }
    }

    /// Where the marked area lies on `image`, a page of its own, at the size a
    /// page `width` wide has it: as far from the page's edge it's nearest, or
    /// from its middle when that's nearer, as a running head is laid.
    fn placed(&self, image: &GrayImage, width: u32) -> Rect {
        let scale = f64::from(width) / f64::from(self.marked.width());
        let rect = self.area.rect;
        let along = |at: i32, length: u32, own: u32, page: u32| {
            let (at, length, page) = (f64::from(at), f64::from(length), f64::from(page));
            let laid = f64::from(scaled(length as u32, scale));
            let last = f64::from(own) - at - length;
            let middle = at + length / 2.0 - f64::from(own) / 2.0;
            let nearest = at.min(last).min(middle.abs());
            let at = if nearest == at {
                at * scale
            } else if nearest == last {
                page - last * scale - laid
            } else {
                page / 2.0 + middle * scale - laid / 2.0
            };
            at.round() as i32
        };
        Rect {
            x: along(rect.x, rect.width, self.marked.width(), image.width()),
            y: along(rect.y, rect.height, self.marked.height(), image.height()),
            width: scaled(rect.width, scale),
            height: scaled(rect.height, scale),
        }
    }
}

/// `page` as the app draws it without its lettering, in gray, or `None`
/// without a scan. It passes through, so what it draws isn't kept.
fn shown(session: &Mutex<Session>, page: PageId) -> Result<Option<GrayImage>> {
    let drawn = read::drawn(session, page, &Renderer::get().passing())?;
    Ok(drawn.map(|image| imageops::grayscale(&image)))
}

/// The page widths to take a mark's size from on a page `width` wide, the mark
/// being on one `own` wide. A page resized with its mark has it at its own
/// scale, but a site lays one size on pages of any width, and one drawn anew
/// for each has letters a little off the scale.
fn widths(width: u32, own: u32) -> Vec<u32> {
    if width == own {
        return vec![own];
    }
    let near = |scale: f64| scaled(width, scale);
    vec![width, own, near(1.0 - OFF), near(1.0 + OFF)]
}

/// `rect` with what a mark a little off its scale may reach past it, or a
/// sliver of the mark's edge would stay.
fn grown(rect: Rect) -> Rect {
    let reach = |length: u32| (f64::from(length) * OFF).ceil() as u32;
    let (across, down) = (reach(rect.width), reach(rect.height));
    Rect {
        x: rect.x - across as i32,
        y: rect.y - down as i32,
        width: rect.width + 2 * across,
        height: rect.height + 2 * down,
    }
}

/// `hits` best first, but those on the place of a better one.
fn distinct(mut hits: Vec<(Rect, f32)>) -> Vec<(Rect, f32)> {
    hits.sort_unstable_by(|a, b| b.1.total_cmp(&a.1));
    let mut kept: Vec<(Rect, f32)> = Vec::new();
    for (rect, score) in hits {
        let taken = kept.iter().any(|(better, _)| {
            let size = (better.width, better.height);
            near((better.x, better.y), (rect.x, rect.y), size)
        });
        if !taken {
            kept.push((rect, score));
        }
    }
    kept
}

impl Area {
    /// The same area over `rect` of `page`, scaled to it.
    #[must_use]
    pub fn moved(&self, page: PageId, rect: Rect) -> Self {
        let marked = GrayImage::from_raw(self.rect.width, self.rect.height, self.pixels.clone());
        let pixels = match marked {
            Some(mask) if mask.dimensions() != (rect.width, rect.height) => {
                let nearest = imageops::FilterType::Nearest;
                imageops::resize(&mask, rect.width, rect.height, nearest).into_raw()
            }
            _ => self.pixels.clone(),
        };
        Self { page, rect, pixels }
    }
}

/// What's marked, as a page of one width has it.
struct Mark {
    /// Its page's pixels over the marked ones with the ring around them and
    /// the margin around that, the page's edge drawn on past it.
    gray: GrayImage,
    /// Which of them tell its place.
    telling: GrayImage,
    /// The size of the marked ones with their ring, and where the marked
    /// rectangle lies in them.
    size: (u32, u32),
    rect: Rect,
    pattern: Pattern,
    /// The telling pixels' deviation in `gray`.
    contrast: f64,
}

impl Mark {
    /// What `area` marks on `page`, on a page `width` wide.
    fn new(page: &GrayImage, area: &Area, width: u32) -> Option<Self> {
        let scale = f64::from(width) / f64::from(page.width());
        let resized = |image: &GrayImage, width, height| match (width, height) == image.dimensions()
        {
            true => image.clone(),
            false => imageops::resize(image, width, height, imageops::FilterType::Triangle),
        };
        let page = resized(page, width, scaled(page.height(), scale));
        let (across, down) = (
            scaled(area.rect.width, scale),
            scaled(area.rect.height, scale),
        );
        let offset = |length: i32| (f64::from(length) * scale).round() as i32;
        let mut mask = GrayImage::from_raw(
            area.rect.width,
            area.rect.height,
            area.pixels
                .iter()
                .map(|&set| u8::from(set != 0) * u8::MAX)
                .collect(),
        )?;
        mask = resized(&mask, across, down);

        // The marked rectangle and its ring, where the page has them.
        let ring = i32::from(RING);
        let (x, y) = (offset(area.rect.x), offset(area.rect.y));
        let (left, top) = ((x - ring).max(0), (y - ring).max(0));
        let right = (x + across as i32 + ring).min(page.width() as i32);
        let bottom = (y + down as i32 + ring).min(page.height() as i32);
        let size = (
            u32::try_from(right - left).ok()?,
            u32::try_from(bottom - top).ok()?,
        );
        let margin = MARGIN as i32;
        let (wide, high) = (size.0 + 2 * MARGIN, size.1 + 2 * MARGIN);
        let gray = cut(&page, (left - margin, top - margin), (wide, high));
        let mut marked = GrayImage::new(wide, high);
        imageops::replace(
            &mut marked,
            &mask,
            i64::from(x - left + margin),
            i64::from(y - top + margin),
        );
        let marked = dilate(&marked, Norm::LInf, RING);
        let telling = telling(&detail(&gray), &marked);
        let pattern = Pattern::new(&gray, &telling, 1)?;
        let contrast = pattern.contrast(&gray, (MARGIN, MARGIN));
        (pattern.points.len() >= FEW).then_some(Self {
            gray,
            telling,
            size,
            rect: Rect {
                x: x - left,
                y: y - top,
                width: across,
                height: down,
            },
            pattern,
            contrast,
        })
    }

    /// The least a match scores. By chance the fewer pixels there are to
    /// compare, the more alike they can be: with about 1,000, a mark of 60 by
    /// 26, what wasn't it scored 0.54 at most and the mark 0.58 or more; with
    /// 2,300 or more, 0.42 at most, and marks drawn alike 0.46 or more.
    fn least(&self) -> f32 {
        0.36 + 6.8 / (self.pattern.points.len() as f32).sqrt()
    }

    /// The least a match near its place scores, a boxed name 0.57 or more. Of
    /// 4,800 comparisons with pages that had art, panels' corners, and page
    /// numbers there, none passed, and at 0.28 two did.
    fn least_near(&self) -> f32 {
        0.33 + 10.0 / (self.pattern.points.len() as f32).sqrt()
    }

    /// Where within `reach` of `place` `page` is most like it, and how much; or
    /// `None` when it's drawn too faint there, as what a clearing leaves is.
    ///
    /// Each cell is compared by itself, and lighter or darker alike: a
    /// see-through mark is darker than white art and lighter than black, so
    /// over art of both its cells disagree, and cancel out in one sum. A whole
    /// page has places enough for cells to agree by chance; one place hasn't.
    fn near(&self, page: &GrayImage, place: Rect, reach: u32) -> Option<(Rect, f32)> {
        // Detail reads as far around a pixel.
        let around = (reach + CLOSE) as i32;
        let corner = (place.x - self.rect.x, place.y - self.rect.y);
        let size = (
            self.size.0 + 2 * around as u32,
            self.size.1 + 2 * around as u32,
        );
        let gray = cut(page, (corner.0 - around, corner.1 - around), size);
        let detail = detail(&gray);
        let cells = self.pattern.cells(detail.width());
        let last = CLOSE + 2 * reach;
        let best = (CLOSE..=last)
            .into_par_iter()
            .flat_map_iter(|y| (CLOSE..=last).map(move |x| (x, y)))
            .map(|(x, y)| Hit {
                x,
                y,
                score: alike(&cells, &detail, (x, y)),
            })
            .max_by(|a, b| a.score.total_cmp(&b.score))?;
        let contrast = self.pattern.contrast(&gray, (best.x, best.y));
        (contrast >= TRACE * self.contrast).then_some((
            Rect {
                x: place.x + best.x as i32 - around,
                y: place.y + best.y as i32 - around,
                ..self.rect
            },
            best.score,
        ))
    }

    /// Where `page` shows it, best first: each place once, however many
    /// matches lie around it.
    fn on(&self, page: &GrayImage) -> Vec<(Rect, f32)> {
        (self.search(page).into_iter())
            .map(|hit| {
                let rect = Rect {
                    x: hit.x as i32 + self.rect.x,
                    y: hit.y as i32 + self.rect.y,
                    ..self.rect
                };
                (rect, hit.score)
            })
            .collect()
    }

    /// Where `page` matches, best first: the whole of it compared reduced, to
    /// where that's quick, then the likely places at full size.
    fn search(&self, page: &GrayImage) -> Vec<Hit> {
        let (Some(right), Some(bottom)) = (
            page.width().checked_sub(self.size.0),
            page.height().checked_sub(self.size.1),
        ) else {
            return Vec::new();
        };
        let points = self.pattern.points.len() as u64;
        let work = |by: u32| {
            let places = u64::from(right / by + 1) * u64::from(bottom / by + 1);
            places * points / u64::from(by * by)
        };
        // Reduced more, detail would read past the margin.
        let by = (1..MARGIN / CLOSE)
            .find(|&by| work(by) <= WORK)
            .unwrap_or(MARGIN / CLOSE);
        let Some(pattern) = Pattern::new(&self.gray, &self.telling, by) else {
            return Vec::new();
        };
        let small = detail(&reduced(page, by));
        let size = (self.size.0 / by, self.size.1 / by);
        let offsets = pattern.offsets(small.width());
        let likely: Vec<Hit> = (0..=small.height() - size.1)
            .into_par_iter()
            .flat_map_iter(|y| (0..=small.width() - size.0).map(move |x| (x, y)))
            .map(|(x, y)| Hit {
                x,
                y,
                score: score(&offsets, &small, (x, y)),
            })
            .filter(|hit| hit.score >= LIKELY)
            .collect();
        let whole = detail(page);
        let offsets = self.pattern.offsets(whole.width());
        let around = |at: u32, last: u32| (at * by).saturating_sub(by)..=(at * by + by).min(last);
        let found: Vec<Hit> = apart(likely, size)
            .into_par_iter()
            .filter_map(|hit| {
                around(hit.y, bottom)
                    .flat_map(|y| around(hit.x, right).map(move |x| (x, y)))
                    .map(|(x, y)| Hit {
                        x,
                        y,
                        score: score(&offsets, &whole, (x, y)),
                    })
                    .max_by(|a, b| a.score.total_cmp(&b.score))
            })
            .filter(|hit| hit.score >= self.least())
            .filter(|hit| self.pattern.contrast(page, (hit.x, hit.y)) >= TRACE * self.contrast)
            .collect();
        apart(found, self.size)
    }
}

/// The pixels of `page` over the rectangle of `size` with its corner at `at`,
/// the page's edge drawn on past it.
fn cut(page: &GrayImage, at: (i32, i32), size: (u32, u32)) -> GrayImage {
    let held = |at: i32, length: u32| at.clamp(0, length as i32 - 1) as u32;
    GrayImage::from_fn(size.0, size.1, |x, y| {
        *page.get_pixel(
            held(at.0 + x as i32, page.width()),
            held(at.1 + y as i32, page.height()),
        )
    })
}

fn scaled(length: u32, scale: f64) -> u32 {
    ((f64::from(length) * scale).round() as u32).max(1)
}

/// Whether matches of a mark of `size` with their corners at `a` and `b` lie on
/// the same place, within half its size of each other.
fn near(a: (i32, i32), b: (i32, i32), size: (u32, u32)) -> bool {
    a.0.abs_diff(b.0) * 2 < size.0 && a.1.abs_diff(b.1) * 2 < size.1
}

/// Where a pattern's corner matches a page, and how well.
#[derive(Clone, Copy)]
struct Hit {
    x: u32,
    y: u32,
    score: f32,
}

/// `hits` of a pattern of `size`, best first, but those near a better one.
fn apart(mut hits: Vec<Hit>, size: (u32, u32)) -> Vec<Hit> {
    hits.sort_unstable_by(|a, b| b.score.total_cmp(&a.score));
    let corner = |hit: &Hit| (hit.x as i32, hit.y as i32);
    let mut kept: Vec<Hit> = Vec::new();
    for hit in hits {
        if !(kept.iter()).any(|better| near(corner(better), corner(&hit), size)) {
            kept.push(hit);
        }
    }
    kept
}

/// `image` at a `by`th of its size, each pixel the mean of `by` by `by`; what's
/// past the last whole one is left out, so both of a match shrink alike.
fn reduced(image: &GrayImage, by: u32) -> GrayImage {
    let (width, height) = (image.width() / by, image.height() / by);
    let whole = imageops::crop_imm(image, 0, 0, width * by, height * by);
    imageops::thumbnail(&*whole, width, height)
}

/// Each pixel's mean over the square within `radius` of it, the image's edge
/// drawn on past it. The sums slide, so the radius costs nothing.
fn means(image: &Image<Luma<f32>>, radius: u32) -> Image<Luma<f32>> {
    let (width, height) = (image.width() as usize, image.height() as usize);
    let radius = radius as usize;
    // The place `at` steps from `radius` before the first.
    let clamped = |at: usize, length: usize| at.saturating_sub(radius).min(length - 1);
    let mut rows = vec![0f64; width * height];
    for (row, sums) in image
        .as_raw()
        .chunks_exact(width)
        .zip(rows.chunks_exact_mut(width))
    {
        let mut sum: f64 = (0..=2 * radius)
            .map(|at| f64::from(row[clamped(at, width)]))
            .sum();
        for (x, out) in sums.iter_mut().enumerate() {
            *out = sum;
            sum += f64::from(row[clamped(x + 2 * radius + 1, width)]);
            sum -= f64::from(row[clamped(x, width)]);
        }
    }
    let row = |at: usize| &rows[clamped(at, height) * width..][..width];
    let mut sums = vec![0f64; width];
    for at in 0..=2 * radius {
        sums.iter_mut()
            .zip(row(at))
            .for_each(|(sum, new)| *sum += new);
    }
    let count = ((2 * radius + 1) * (2 * radius + 1)) as f64;
    let mut out = Vec::with_capacity(width * height);
    for y in 0..height {
        out.extend(sums.iter().map(|sum| (sum / count) as f32));
        for (sum, (new, old)) in sums
            .iter_mut()
            .zip(row(y + 2 * radius + 1).iter().zip(row(y)))
        {
            *sum += new - old;
        }
    }
    Image::from_raw(image.width(), image.height(), out).expect("a mean a pixel")
}

/// How far each pixel of `gray` is from the mean close around it, against the
/// deviation there.
fn detail(gray: &GrayImage) -> Image<Luma<f32>> {
    let mut detail = Image::from_fn(gray.width(), gray.height(), |x, y| {
        Luma([f32::from(gray.get_pixel(x, y).0[0])])
    });
    let mean = means(&detail, CLOSE);
    detail
        .iter_mut()
        .zip(mean.iter())
        .for_each(|(pixel, mean)| *pixel -= mean);
    let mut squares = detail.clone();
    squares.iter_mut().for_each(|pixel| *pixel *= *pixel);
    let spread = means(&squares, CLOSE);
    for (pixel, spread) in detail.iter_mut().zip(spread.iter()) {
        *pixel /= (spread.max(0.0) + FAINT * FAINT).sqrt();
    }
    detail
}

/// Which of the pixels `marked` sets have `detail` that tells their place.
/// Those within the margin of the edge aren't among them.
fn telling(detail: &Image<Luma<f32>>, marked: &GrayImage) -> GrayImage {
    let (width, height) = (detail.width() as i32, detail.height() as i32);
    // What's `dx`, `dy` further on, multiplied by what's here.
    let products = |dx: i32, dy: i32| {
        let product = Image::from_fn(detail.width(), detail.height(), |x, y| {
            let (x1, y1) = (x as i32 + dx, y as i32 + dy);
            let inside = (0..width).contains(&x1) && (0..height).contains(&y1);
            let there = if inside {
                detail.get_pixel(x1 as u32, y1 as u32).0[0]
            } else {
                0.0
            };
            Luma([detail.get_pixel(x, y).0[0] * there])
        });
        means(&product, PATCH)
    };
    let energy = products(0, 0);
    let last = *SHIFTS.end();
    let shifts: Vec<(i32, i32)> = (-last..=last)
        .flat_map(|dy| (-last..=last).map(move |dx| (dx, dy)))
        .filter(|(dx, dy)| SHIFTS.contains(&dx.abs().max(dy.abs())))
        .collect();
    let alike = shifts
        .into_par_iter()
        .fold(
            || vec![0f32; detail.as_raw().len()],
            |mut alike, (dx, dy)| {
                let products = products(dx, dy);
                for y in PATCH as i32 + last..height - PATCH as i32 - last {
                    for x in PATCH as i32 + last..width - PATCH as i32 - last {
                        let here = (y * width + x) as usize;
                        let there = ((y + dy) * width + x + dx) as usize;
                        let energy = energy.as_raw()[here] + energy.as_raw()[there];
                        let like = 2.0 * products.as_raw()[here] / energy.max(f32::EPSILON);
                        alike[here] = alike[here].max(like);
                    }
                }
                alike
            },
        )
        .reduce(
            || vec![0f32; detail.as_raw().len()],
            |mut a, b| {
                a.iter_mut().zip(b).for_each(|(a, b)| *a = a.max(b));
                a
            },
        );
    let mut telling = marked.clone();
    for ((set, alike), energy) in telling.iter_mut().zip(alike).zip(energy.iter()) {
        if alike >= ALIKE || *energy <= NOISE {
            *set = 0;
        }
    }
    telling
}

/// The telling detail to match: each pixel's place from the corner of the
/// marked ones with their ring, and its detail, their mean taken out and their
/// squares adding up to 1.
struct Pattern {
    points: Vec<(u32, u32, f32)>,
}

impl Pattern {
    /// `gray`'s at a `by`th of its size, where `telling` sets it, both with
    /// the margin around them.
    fn new(gray: &GrayImage, telling: &GrayImage, by: u32) -> Option<Self> {
        // The marked ones' corner stays on a whole reduced pixel.
        let cut = MARGIN % by;
        let cropped = |image: &GrayImage| {
            let (width, height) = (image.width() - cut, image.height() - cut);
            reduced(
                &imageops::crop_imm(image, cut, cut, width, height).to_image(),
                by,
            )
        };
        let (detail, telling) = (detail(&cropped(gray)), cropped(telling));
        let margin = MARGIN / by;
        let size = (
            (gray.width() - 2 * MARGIN) / by,
            (gray.height() - 2 * MARGIN) / by,
        );
        let mut points: Vec<(u32, u32, f32)> = telling
            .enumerate_pixels()
            .filter(|(.., set)| set.0[0] >= 128)
            .map(|(x, y, _)| (x - margin, y - margin, detail.get_pixel(x, y).0[0]))
            .filter(|&(x, y, _)| x < size.0 && y < size.1)
            .collect();
        let length = evened(points.iter_mut().map(|point| &mut point.2).collect());
        (length > 0.0).then_some(Self { points })
    }

    /// The offsets of each cell with enough points, as a pattern of its own.
    fn cells(&self, width: u32) -> Vec<Vec<(usize, f32)>> {
        let mut cells = BTreeMap::<(u32, u32), Vec<(usize, f32)>>::new();
        for ((x, y, _), offset) in self.points.iter().zip(self.offsets(width)) {
            cells.entry((x / CELL, y / CELL)).or_default().push(offset);
        }
        let mut cells: Vec<_> = cells.into_values().collect();
        cells.retain_mut(|cell| {
            cell.len() >= PART && evened(cell.iter_mut().map(|(_, detail)| detail).collect()) > 0.0
        });
        cells
    }

    /// Each point's place from the corner's in the pixels of an image `width`
    /// wide, and its detail.
    fn offsets(&self, width: u32) -> Vec<(usize, f32)> {
        let offset = |&(x, y, detail): &(u32, u32, f32)| ((y * width + x) as usize, detail);
        self.points.iter().map(offset).collect()
    }

    /// The points' deviation in `gray` with the corner at `at`, in levels.
    fn contrast(&self, gray: &GrayImage, at: (u32, u32)) -> f64 {
        let (mut sum, mut squares) = (0.0, 0.0);
        for (x, y, _) in &self.points {
            let pixel = f64::from(gray.get_pixel(at.0 + x, at.1 + y).0[0]);
            sum += pixel;
            squares += pixel * pixel;
        }
        let count = self.points.len() as f64;
        (squares / count - (sum / count).powi(2)).max(0.0).sqrt()
    }
}

/// Takes `values`' mean out and has their squares add up to 1, from the length
/// it gives.
fn evened(values: Vec<&mut f32>) -> f32 {
    let mean = values.iter().map(|value| **value).sum::<f32>() / values.len() as f32;
    let length = (values.iter())
        .map(|value| (**value - mean).powi(2))
        .sum::<f32>()
        .sqrt();
    for value in values {
        *value = (*value - mean) / length;
    }
    length
}

/// How alike `cells` and `detail` are with the corner at `at`, up to 1, each
/// cell lighter or darker alike: the mean of their squared scores, as many
/// times as they have points, rooted.
fn alike(cells: &[Vec<(usize, f32)>], detail: &Image<Luma<f32>>, at: (u32, u32)) -> f32 {
    let (mut sum, mut count) = (0.0, 0.0);
    for cell in cells {
        let points = cell.len() as f32;
        sum += points * score(cell, detail, at).powi(2);
        count += points;
    }
    if count > 0.0 {
        (sum / count).sqrt()
    } else {
        0.0
    }
}

/// The zero-mean normalized cross-correlation of a pattern's `offsets` and
/// `detail` with the corner at `at`, which imageproc's template matching
/// computes without taking the means out, and over every pixel.
fn score(offsets: &[(usize, f32)], detail: &Image<Luma<f32>>, at: (u32, u32)) -> f32 {
    let from = (at.1 * detail.width() + at.0) as usize;
    let detail = &detail.as_raw()[from..];
    let (mut sum, mut squares, mut products) = (0.0, 0.0, 0.0);
    for &(offset, own) in offsets {
        let pixel = detail[offset];
        sum += pixel;
        squares += pixel * pixel;
        products += pixel * own;
    }
    let spread = squares - sum * sum / offsets.len() as f32;
    // Paper has no detail to match.
    if spread <= NOISE * offsets.len() as f32 {
        return 0.0;
    }
    products / spread.sqrt()
}

#[cfg(test)]
mod tests {
    use imageproc::{drawing::draw_filled_rect_mut, rect::Rect as Shape};
    use koharu_scene::Uuid;

    use super::*;

    /// A page of `width` by `height` over art its `seed` draws: patches of
    /// tone with noise on them.
    fn page(width: u32, height: u32, seed: u32) -> GrayImage {
        let hash = |x: u32, y: u32| {
            let mut value = x.wrapping_mul(0x9e37_79b1) ^ y.wrapping_mul(0x85eb_ca77) ^ seed;
            value = (value ^ (value >> 15)).wrapping_mul(0x2c1b_3c6d);
            value ^ (value >> 13)
        };
        GrayImage::from_fn(width, height, |x, y| {
            let tone = 90 + hash(x / 23, y / 31) % 140;
            Luma([(tone + hash(x, y) % 24) as u8])
        })
    }

    /// Screentone: a dark dot every six pixels.
    fn tone(width: u32, height: u32) -> GrayImage {
        GrayImage::from_fn(width, height, |x, y| {
            Luma([if x % 6 < 2 && y % 6 < 2 { 40 } else { 250 }])
        })
    }

    fn fill(page: &mut GrayImage, (x, y): (i32, i32), (width, height): (u32, u32), level: u8) {
        draw_filled_rect_mut(page, Shape::at(x, y).of_size(width, height), Luma([level]));
    }

    /// Lays a mark of 120 by 36 at `scale` with its corner at `x`, `y`: bars
    /// of a few widths and heights as letters are, of `ink` on `paper`.
    fn stamp(page: &mut GrayImage, (x, y): (i32, i32), scale: f64, (ink, paper): (u8, u8)) {
        let at = |length: i32| (f64::from(length) * scale).round() as i32;
        fill(page, (x, y), (scaled(120, scale), scaled(36, scale)), paper);
        let bars = [
            (5, 6),
            (14, 3),
            (25, 6),
            (38, 14),
            (55, 6),
            (76, 9),
            (97, 3),
            (112, 5),
        ];
        for (index, (left, width)) in bars.into_iter().enumerate() {
            let top = 6 + (index as i32 * 5) % 9;
            let corner = (x + at(left), y + at(top));
            fill(page, corner, (scaled(width, scale), scaled(16, scale)), ink);
        }
    }

    /// Dark on paper, as most marks are.
    const INK: (u8, u8) = (20, 245);

    fn area(x: i32, y: i32, width: u32, height: u32) -> Area {
        Area {
            page: PageId(Uuid::nil()),
            rect: Rect {
                x,
                y,
                width,
                height,
            },
            pixels: vec![u8::MAX; (width * height) as usize],
        }
    }

    /// The mark as `width` wide pages have it.
    fn marked(width: u32) -> Mark {
        let mut first = page(600, 800, 1);
        stamp(&mut first, (40, 30), 1.0, INK);
        Mark::new(&first, &area(40, 30, 120, 36), width).expect("a mark with a shape")
    }

    fn places(mark: &Mark, page: &GrayImage) -> Vec<Rect> {
        let mut found: Vec<Rect> = mark.on(page).into_iter().map(|(rect, _)| rect).collect();
        found.sort_by_key(|rect| rect.y);
        found
    }

    /// A page without it has no match, nor has one with the faint trace of it
    /// a clearing leaves.
    #[test]
    fn a_mark_is_found_where_it_moved_and_nowhere_else() {
        let mark = marked(600);
        let mut moved = page(600, 800, 2);
        assert_eq!(places(&mark, &moved), [], "a page without it");
        stamp(&mut moved, (331, 50), 1.0, (200, 245));
        assert_eq!(places(&mark, &moved), [], "a trace of it");
        stamp(&mut moved, (331, 702), 1.0, INK);
        stamp(&mut moved, (33, 407), 1.0, INK);
        assert_eq!(
            places(&mark, &moved),
            [area(33, 407, 120, 36).rect, area(331, 702, 120, 36).rect]
        );
    }

    /// Letters in a dark box aren't found in what else is a dark box, a
    /// panel's border, or screentone, though all of them have edges like its
    /// own, and marking it with a lot of tone around it changes nothing.
    #[test]
    fn a_boxed_mark_isnt_any_box() {
        let boxed = (245, 40);
        let mut other = tone(600, 800);
        for (at, border) in [(20, 5), (410, 2)] {
            fill(&mut other, (20, at), (560, 370), 0);
            let within = (560 - 2 * border as u32, 370 - 2 * border as u32);
            fill(&mut other, (20 + border, at + border), within, 250);
        }
        for corner in [(20, 354), (60, 500), (300, 120), (430, 744)] {
            fill(&mut other, corner, (120, 36), 40);
        }
        fill(&mut other, (200, 560), (190, 220), 60);
        let mut first = tone(600, 800);
        stamp(&mut first, (240, 330), 1.0, boxed);
        for around in [0, 40] {
            let area = area(
                240 - around,
                330 - around,
                120 + 2 * around as u32,
                36 + 2 * around as u32,
            );
            let mark = Mark::new(&first, &area, 600).expect("a mark with a shape");
            assert_eq!(places(&mark, &other), [], "{around} around");
            let mut held = other.clone();
            stamp(&mut held, (300, 640), 1.0, boxed);
            let found = Rect {
                x: 300 - around,
                y: 640 - around,
                ..area.rect
            };
            assert_eq!(places(&mark, &held), [found], "{around} around");
        }
    }

    /// On a page of another width it's looked for as much larger, and the
    /// area to clear is as large.
    #[test]
    fn a_mark_scales_with_its_page() {
        let mut wide = page(900, 1100, 3);
        stamp(&mut wide, (500, 60), 1.5, INK);
        let [rect] = places(&marked(900), &wide)[..] else {
            panic!("one match");
        };
        assert!(
            rect.x.abs_diff(500) <= 1 && rect.y.abs_diff(60) <= 1,
            "{rect:?}"
        );
        assert_eq!((rect.width, rect.height), (180, 54));
        let area = area(40, 30, 120, 36);
        assert_eq!(area.moved(area.page, rect).pixels, vec![u8::MAX; 180 * 54]);
    }

    /// A search for the mark `first` shows at `x`, `y`.
    fn search(first: GrayImage, (x, y): (i32, i32), size: (u32, u32)) -> Search {
        Search {
            area: area(x, y, size.0, size.1),
            marked: first,
            marks: Mutex::default(),
        }
    }

    /// At the same place a mark is recognised a little off it too, and on a
    /// page of another size as far from the nearest edges, whether it grew with
    /// the page or kept its size. One laid elsewhere on the page isn't taken
    /// for it: the page is given with the very place, not recognised.
    #[test]
    fn a_mark_is_recognised_at_its_place_only() {
        let mut first = page(600, 800, 1);
        stamp(&mut first, (450, 740), 1.0, INK);
        let search = search(first, (450, 740), (120, 36));
        let on = |size: (u32, u32), at: Option<((i32, i32), f64)>| {
            let mut other = page(size.0, size.1, 2);
            if let Some((corner, scale)) = at {
                stamp(&mut other, corner, scale, INK);
            }
            let found = search.same(PageId(Uuid::from_u128(1)), &other);
            (found.recognised, found.rect)
        };
        let place = area(450, 740, 120, 36).rect;
        assert_eq!(on((600, 800), Some(((450, 740), 1.0))), (true, place));
        let shifted = area(456, 736, 120, 36).rect;
        assert_eq!(on((600, 800), Some(((456, 736), 1.0))), (true, shifted));
        let grown = area(675, 1110, 180, 54).rect;
        assert_eq!(on((900, 1200), Some(((675, 1110), 1.5))), (true, grown));
        let kept = area(750, 1140, 120, 36).rect;
        assert_eq!(on((900, 1200), Some(((750, 1140), 1.0))), (true, kept));
        assert_eq!(on((600, 800), Some(((60, 300), 1.0))), (false, place));
        assert_eq!(on((600, 800), None), (false, place));
        assert_eq!(on((900, 1200), None), (false, grown));
    }

    /// A gray mark half through art is lighter than black and darker than
    /// white, so its cells disagree: it's recognised at its place, though the
    /// whole page's search can't tell it.
    #[test]
    fn a_see_through_mark_is_recognised_at_its_place() {
        let art = |seed: u32| {
            GrayImage::from_fn(600, 800, |x, y| {
                let level = (x / 37 + seed) * 7919 % 13 + (y / 29) * 104_729 % 11;
                Luma([if level % 2 == 0 { 235 } else { 15 }])
            })
        };
        let laid = |mut page: GrayImage| {
            let mut mark = GrayImage::new(600, 800);
            stamp(&mut mark, (200, 640), 3.0, (1, 0));
            for (pixel, set) in page.iter_mut().zip(mark.iter()) {
                *pixel = if *set == 1 { *pixel / 2 + 62 } else { *pixel };
            }
            page
        };
        let paper = GrayImage::from_pixel(600, 800, Luma([255]));
        let search = search(laid(paper), (200, 640), (360, 108));
        let other = PageId(Uuid::from_u128(1));
        for seed in 1..4 {
            let held = laid(art(seed));
            assert!(search.same(other, &held).recognised, "{seed}");
            assert!(search.anywhere(other, &held).is_empty(), "{seed}");
            assert!(!search.same(other, &art(seed)).recognised, "{seed}");
        }
    }

    /// Paper, though it isn't quite even, screentone, and a panel's border
    /// have nothing to be found by, but one colour the wand marked has its
    /// edges.
    #[test]
    fn a_plain_area_isnt_a_mark() {
        let paper = GrayImage::from_fn(600, 800, |x, y| Luma([240 + ((x * 7 + y * 3) % 8) as u8]));
        let mut border = paper.clone();
        fill(&mut border, (0, 44), (600, 5), 0);
        for plain in [&paper, &tone(600, 800), &border] {
            assert!(Mark::new(plain, &area(40, 30, 120, 36), 600).is_none());
        }
        let mut inked = paper;
        stamp(&mut inked, (40, 30), 1.0, INK);
        let mut ink = area(40, 30, 120, 36);
        for (at, pixel) in ink.pixels.iter_mut().enumerate() {
            let (x, y) = (40 + at as u32 % 120, 30 + at as u32 / 120);
            *pixel = u8::from(inked.get_pixel(x, y).0[0] == 20);
        }
        assert!(Mark::new(&inked, &ink, 600).is_some());
    }
}
