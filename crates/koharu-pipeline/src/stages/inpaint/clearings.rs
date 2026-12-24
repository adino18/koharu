//! Clearings of repeated content, each of which can be restored later. One
//! merges into the layers that show there, so what it wrote over is kept with
//! each, in the `koharu` namespace of the raster, or of the block whose
//! clean-up it is. A layer of its own couldn't hold it all: a block draws its
//! clean-up and its translation as one, and nothing goes between them. The
//! pixels are in the attribute itself, as a project drops the files none of
//! its layers show.

use std::{collections::BTreeMap, io::Cursor};

use anyhow::{Context as _, Result, ensure};
use base64::{Engine as _, prelude::BASE64_STANDARD};
use image::{GrayImage, ImageFormat, Rgba, RgbaImage, imageops};
use koharu_renderer::Renderer;
use koharu_scene::{Content, Edit, Layer, LayerId, Op, PageId, Project, Rect, Ref, Session, Uuid};
use parking_lot::Mutex;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize, de::DeserializeOwned};

const NAMESPACE: &str = "koharu";
const KEY: &str = "cleared";

/// A clearing of repeated content: one run, over however many pages.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(transparent)]
#[derive(JsonSchema, specta::Type)]
pub struct ClearingId(Uuid);

impl ClearingId {
    /// One made now, which it holds the time of, and sorts by.
    #[must_use]
    pub fn now() -> Self {
        Self(Uuid::now_v7())
    }
}

/// A clearing as the project holds it.
#[derive(Clone, Debug, PartialEq, Serialize, specta::Type)]
pub struct Clearing {
    pub id: ClearingId,
    /// When it was asked for, in milliseconds since 1970.
    pub at: u64,
    /// The pages it can be restored on, in the project's order.
    pub pages: Vec<PageId>,
}

/// What a clearing wrote over on one layer, which lists them in the order they
/// were made.
#[derive(Serialize, Deserialize)]
pub(super) struct Cleared {
    clearing: ClearingId,
    /// Whether the raster was added for it, and goes once nothing is on it.
    added: bool,
    /// Where, in the layer's own coordinates.
    rect: Rect,
    /// The layer's pixels from before, and the ones written over them, as PNG
    /// in base64; both are clear where the clearing didn't write.
    before: String,
    after: String,
}

impl Cleared {
    /// A clearing that wrote `after` over `before`, both RGBA over `rect`, or
    /// on a raster added for it when there's none.
    pub(super) fn new(
        clearing: ClearingId,
        rect: Rect,
        before: Option<Vec<u8>>,
        after: Vec<u8>,
    ) -> Result<Self> {
        let added = before.is_none();
        let mut before = before.unwrap_or_else(|| vec![0; after.len()]);
        for (before, after) in before.chunks_exact_mut(4).zip(after.chunks_exact(4)) {
            if after[3] == 0 {
                before.fill(0);
            }
        }
        Ok(Self {
            clearing,
            added,
            rect,
            before: packed(&picture(rect, before)?)?,
            after: packed(&picture(rect, after)?)?,
        })
    }
}

/// What the clearings on `layer` wrote over, on its clean-up when it's a block:
/// each as a `Cleared`, or as the part of one `T` reads.
pub(super) fn cleared<T: DeserializeOwned>(layer: &Layer) -> Result<Vec<T>> {
    match (layer.attributes.get(NAMESPACE)).and_then(|own| own.get(KEY)) {
        Some(value) => Vec::deserialize(value)
            .with_context(|| format!("can't read what was cleared on layer {}", layer.id)),
        None => Ok(Vec::new()),
    }
}

/// The op by which `layer` keeps `cleared` and no more.
pub(super) fn kept(layer: Ref, cleared: &[Cleared]) -> Result<Op> {
    let value = match cleared {
        [] => None,
        cleared => Some(serde_json::to_value(cleared)?),
    };
    Ok(Op::SetAttribute {
        layer,
        namespace: NAMESPACE.to_owned(),
        key: KEY.to_owned(),
        value,
    })
}

/// The op by which `layer` keeps nothing of its clearings where `mask` is set
/// over `rect`, in its picture's coordinates, as what's written there now is to
/// stay, though it may look as they left it; `None` when it keeps none at all.
pub(super) fn given_up(layer: &Layer, rect: Rect, mask: &GrayImage) -> Result<Option<Op>> {
    let mut records: Vec<Cleared> = cleared(layer)?;
    if records.is_empty() {
        return Ok(None);
    }
    for record in &mut records {
        for pixels in [&mut record.before, &mut record.after] {
            let mut kept = unpacked(pixels, record.rect)?;
            for (x, y, _) in mask.enumerate_pixels().filter(|(.., set)| set.0[0] != 0) {
                let at = (
                    u32::try_from(rect.x + x as i32 - record.rect.x),
                    u32::try_from(rect.y + y as i32 - record.rect.y),
                );
                if let (Ok(x), Ok(y)) = at
                    && let Some(pixel) = kept.get_pixel_mut_checked(x, y)
                {
                    *pixel = Rgba([0; 4]);
                }
            }
            *pixels = packed(&kept)?;
        }
    }
    kept(layer.id.into(), &records).map(Some)
}

fn picture(rect: Rect, pixels: Vec<u8>) -> Result<RgbaImage> {
    RgbaImage::from_raw(rect.width, rect.height, pixels).context("the pixels don't fill their area")
}

fn packed(image: &RgbaImage) -> Result<String> {
    let mut bytes = Cursor::new(Vec::new());
    image.write_to(&mut bytes, ImageFormat::Png)?;
    Ok(BASE64_STANDARD.encode(bytes.into_inner()))
}

fn unpacked(packed: &str, rect: Rect) -> Result<RgbaImage> {
    let bytes = BASE64_STANDARD.decode(packed)?;
    let image = image::load_from_memory_with_format(&bytes, ImageFormat::Png)?.into_rgba8();
    ensure!(
        image.dimensions() == (rect.width, rect.height),
        "the cleared pixels don't fill their area"
    );
    Ok(image)
}

/// The project's clearings, the latest first.
pub fn clearings(project: &Project) -> Result<Vec<Clearing>> {
    #[derive(Deserialize)]
    struct Which {
        clearing: ClearingId,
    }
    let mut found: BTreeMap<ClearingId, Vec<PageId>> = BTreeMap::new();
    for page in project.pages() {
        for layer in project.layers_of(page.id)? {
            for Which { clearing } in cleared(layer)? {
                let pages = found.entry(clearing).or_default();
                if pages.last() != Some(&page.id) {
                    pages.push(page.id);
                }
            }
        }
    }
    let clearings = found.into_iter().rev().map(|(id, pages)| {
        let at = id.0.get_timestamp().map_or(0, |time| {
            let (seconds, nanos) = time.to_unix();
            seconds * 1000 + u64::from(nanos / 1_000_000)
        });
        Clearing { id, at, pages }
    });
    Ok(clearings.collect())
}

/// The pages `clearing` can be restored on.
fn pages_of(session: &Mutex<Session>, clearing: ClearingId) -> Result<Vec<PageId>> {
    let project = session.lock().project();
    let found = clearings(&project)?.into_iter();
    Ok(found
        .filter(|found| found.id == clearing)
        .flat_map(|found| found.pages)
        .collect())
}

/// Puts back what `clearing` wrote over, on those of `pages` it's on, or on all
/// of them, a page an undo step; and gives the pages left as they were, since a
/// layer it's on is locked. It blocks while it does.
pub fn restore(
    session: &Mutex<Session>,
    clearing: ClearingId,
    pages: Option<&[PageId]>,
) -> Result<Vec<PageId>> {
    let mut left = Vec::new();
    for page in pages_of(session, clearing)? {
        if pages.is_none_or(|pages| pages.contains(&page))
            && !restored(&mut session.lock(), page, clearing)?
        {
            left.push(page);
        }
    }
    Ok(left)
}

/// Whether `clearing` was restored on `page`: none of it is when any layer it's
/// on is locked.
fn restored(session: &mut Session, page: PageId, clearing: ClearingId) -> Result<bool> {
    let project = session.project();
    let mut ops = Vec::new();
    let mut added = Vec::new();
    // A page removed meanwhile has nothing to restore.
    for layer in project.layers_of(page).unwrap_or_default() {
        let mut records: Vec<Cleared> = cleared(layer)?;
        let Some(at) = records
            .iter()
            .position(|record| record.clearing == clearing)
        else {
            continue;
        };
        let Some((pixels, locked)) = painted(layer) else {
            continue;
        };
        if locked || project.locked_at(layer.id).is_some() {
            return Ok(false);
        }
        let record = records.remove(at);
        ops.push(Op::WritePixels {
            layer: pixels.into(),
            rect: record.rect,
            pixels: put_back(
                &record,
                session.pixels(pixels, record.rect)?,
                &mut records[at..],
            )?,
        });
        if record.added {
            match records.first_mut() {
                Some(other) => other.added = true,
                None => added.push(layer),
            }
        }
        ops.push(kept(layer.id.into(), &records)?);
    }
    let mut edit = Edit {
        label: "restore".to_owned(),
        ops,
    };
    if !added.is_empty() {
        let after = session.preview(&edit)?;
        let empty = (added.into_iter())
            .filter(|layer| layer.children.is_empty() && !after.painted(layer.id));
        edit.ops.extend(empty.map(|layer| Op::RemoveLayer {
            layer: layer.id.into(),
        }));
    }
    session.apply(edit)?;
    Ok(true)
}

/// `now`, a layer's pixels over `record`'s area, with the ones from before it
/// wherever its own still show, so what was painted or inpainted over them
/// since stays. Where one of the `later` clearings wrote over them, that one
/// has the pixels from before to put back instead.
fn put_back(record: &Cleared, now: Vec<u8>, later: &mut [Cleared]) -> Result<Vec<u8>> {
    let rect = record.rect;
    let mut now = picture(rect, now)?;
    let before = unpacked(&record.before, rect)?;
    let after = unpacked(&record.after, rect)?;
    let mut covers = later
        .iter()
        .map(|later| {
            let before = unpacked(&later.before, later.rect)?;
            Ok((later.rect, before, unpacked(&later.after, later.rect)?))
        })
        .collect::<Result<Vec<_>>>()?;
    for (x, y, written) in after
        .enumerate_pixels()
        .filter(|(.., pixel)| pixel.0[3] != 0)
    {
        let cover = covers.iter_mut().find_map(|(at, before, after)| {
            let x = u32::try_from(rect.x + x as i32 - at.x).ok()?;
            let y = u32::try_from(rect.y + y as i32 - at.y).ok()?;
            let wrote = after.get_pixel_checked(x, y)?.0[3] != 0;
            wrote.then(|| before.get_pixel_mut(x, y))
        });
        let pixel = match cover {
            Some(pixel) => pixel,
            None => now.get_pixel_mut(x, y),
        };
        if *pixel == *written {
            *pixel = *before.get_pixel(x, y);
        }
    }
    for (later, (_, before, _)) in later.iter_mut().zip(&covers) {
        later.before = packed(before)?;
    }
    Ok(now.into_raw())
}

/// The picture whose clearings `layer` keeps, and whether it's locked by
/// itself.
fn painted(layer: &Layer) -> Option<(LayerId, bool)> {
    match &layer.content {
        Content::Raster(_) => Some((layer.id, false)),
        Content::Block(block) => Some((block.cleanup.id, block.cleanup.locked)),
        _ => None,
    }
}

/// What `clearing` cleared from the first page it's on: the scan there, under
/// what it wrote over. `None` when it's on no page with a scan.
pub fn cleared_picture(
    session: &Mutex<Session>,
    clearing: ClearingId,
) -> Result<Option<RgbaImage>> {
    let Some(&page) = pages_of(session, clearing)?.first() else {
        return Ok(None);
    };
    let project = session.lock().project();
    let Some(background) = project.page(page)?.background else {
        return Ok(None);
    };
    let read = || Ok(session.lock().file(&background.file)?);
    let decoded = Renderer::get().passing().decoded(background.file, read)?;
    let mut scan = background.crop(&decoded).into_rgba8();
    let mut all: Option<kurbo::Rect> = None;
    for layer in project.layers_of(page)? {
        let Some((pixels, _)) = painted(layer) else {
            continue;
        };
        for record in cleared::<Cleared>(layer)? {
            if record.clearing != clearing {
                continue;
            }
            let offset = session.lock().tiles(pixels, Some(record.rect))?.offset;
            let rect = Rect {
                x: record.rect.x + offset.x,
                y: record.rect.y + offset.y,
                ..record.rect
            };
            let before = unpacked(&record.before, rect)?;
            imageops::overlay(&mut scan, &before, rect.x.into(), rect.y.into());
            all = Some(all.map_or(rect.into(), |all| all.union(rect.into())));
        }
    }
    let shown = all.and_then(|all| Rect::covering(all, scan.width(), scan.height()));
    Ok(shown.map(|rect| {
        let (x, y) = (rect.x as u32, rect.y as u32);
        imageops::crop_imm(&scan, x, y, rect.width, rect.height).to_image()
    }))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use image::{Luma, Rgb, RgbImage};
    use koharu_scene::{Hash, Meta};
    use petgraph::stable_graph::NodeIndex;
    use serde_json::{Value, json};
    use tokio_util::sync::CancellationToken;

    use super::{
        super::{Cleanup, Target, Work, inside, read, write},
        *,
    };
    use crate::{Onto, RunId, stages::Member};

    const SIDE: u32 = 128;
    const MARK: Rect = Rect {
        x: 10,
        y: 10,
        width: 40,
        height: 20,
    };
    const BLUE: [u8; 3] = [0, 0, 255];
    const RED: [u8; 3] = [255, 0, 0];

    /// A project of two pages alike: a scan with a black mark on it, and a
    /// block whose clean-up holds the right half of the mark, on white.
    struct Fixture {
        session: Arc<Mutex<Session>>,
        pages: Vec<PageId>,
        dir: tempfile::TempDir,
    }

    impl Fixture {
        /// `None` without a GPU, which a page draws on.
        fn new() -> Result<Option<Self>> {
            if koharu_renderer::Gpu::get().is_err() {
                eprintln!("skipped without a GPU");
                return Ok(None);
            }
            let mut file = Cursor::new(Vec::new());
            RgbImage::from_fn(SIDE, SIDE, |x, y| {
                Rgb([if inside(MARK, x, y) { 0 } else { 200 }; 3])
            })
            .write_to(&mut file, ImageFormat::Png)?;
            let file = file.into_inner();
            let right = Rect {
                x: 30,
                width: 30,
                ..MARK
            };
            let held: Vec<u8> = (0..right.width * right.height)
                .map(|at| if at % right.width < 20 { 0 } else { 255 })
                .flat_map(|gray| [gray, gray, gray, 255])
                .collect();
            let mut ops = Vec::new();
            for (index, page) in ["$a", "$b"].into_iter().enumerate() {
                let block = format!("{page}-block");
                ops.extend([
                    json!({"op": "add_page", "id": page, "index": index,
                        "background": Hash::of(&file)}),
                    json!({"op": "add_layer", "id": block, "page": page, "index": 0,
                        "layer": {"kind": "block", "source": {}}}),
                    json!({"op": "write_pixels", "layer": format!("{block}.mask"), "rect": right,
                        "pixels": vec![255u8; (right.width * right.height) as usize]}),
                    json!({"op": "write_pixels", "layer": format!("{block}.cleanup"),
                        "rect": right, "pixels": held}),
                ]);
            }
            let dir = tempfile::tempdir()?;
            let mut session = Session::create(dir.path().join("test.khr"), Meta::default())?;
            let mut edit = edit(ops)?;
            edit.ops.insert(0, Op::AddFile { bytes: file });
            let pages = session.apply(edit)?.pages.added;
            Ok(Some(Self {
                session: Arc::new(Mutex::new(session)),
                pages,
                dir,
            }))
        }

        /// The project closed and opened again.
        fn reopened(self) -> Result<Self> {
            drop(self.session);
            let session = Session::open(self.dir.path().join("test.khr"), Meta::default())?;
            Ok(Self {
                session: Arc::new(Mutex::new(session)),
                pages: self.pages,
                dir: self.dir,
            })
        }

        fn edit(&self, ops: Vec<Value>) -> Result<()> {
            self.session.lock().apply(edit(ops)?)?;
            Ok(())
        }

        /// Writes what a run that drew `page` as `image` would.
        fn run(&self, page: PageId, target: Target, image: RgbImage, onto: Onto) -> Result<()> {
            let work = Work {
                image,
                mask: GrayImage::new(SIDE, SIDE),
                regions: Vec::new(),
                target,
                windows: Vec::new(),
            };
            let mut session = self.session.lock();
            let ops = write::ops(&session, page, work, onto, &json!({}), "")?;
            session.apply(Edit {
                label: "inpaint".to_owned(),
                ops,
            })?;
            Ok(())
        }

        fn fill(&self, page: PageId, rect: Rect, color: [u8; 3], onto: Onto) -> Result<()> {
            let mask = GrayImage::from_pixel(rect.width, rect.height, Luma([255]));
            let image = RgbImage::from_pixel(SIDE, SIDE, Rgb(color));
            self.run(page, Target::Areas { rect, mask }, image, onto)
        }

        fn drawn(&self, page: PageId) -> Result<RgbImage> {
            read::drawn(&self.session, page, Renderer::get())?.context("a scan")
        }

        /// What detection and every other stage read of `page`.
        fn scan(&self, page: PageId) -> Result<RgbImage> {
            let member = Member {
                run: RunId(0),
                job: NodeIndex::new(0),
                page,
                index: 0,
                blocks: None,
                session: Arc::clone(&self.session),
                cancel: CancellationToken::new(),
                started: Default::default(),
            };
            Ok(member.scan()?.context("a scan")?.1.to_rgb8())
        }

        fn layers(&self, page: PageId) -> Result<Vec<Layer>> {
            Ok(self.session.lock().project().page(page)?.layers.clone())
        }

        fn clearings(&self) -> Result<Vec<Clearing>> {
            clearings(&self.session.lock().project())
        }
    }

    fn edit(ops: Vec<Value>) -> Result<Edit> {
        Ok(Edit {
            label: "test".to_owned(),
            ops: serde_json::from_value(Value::Array(ops))?,
        })
    }

    /// `image` with `rect` in `color`.
    fn with(mut image: RgbImage, rect: Rect, color: [u8; 3]) -> RgbImage {
        for (x, y, pixel) in image.enumerate_pixels_mut() {
            if inside(rect, x, y) {
                *pixel = Rgb(color);
            }
        }
        image
    }

    /// Restored after the project was closed, on one page and then on the
    /// rest, the pages are as they were, for the stages too, but for what was
    /// done since: a stroke over part of it, and a layer added.
    #[test]
    fn a_clearing_is_restored_after_the_project_was_closed() -> Result<()> {
        let Some(project) = Fixture::new()? else {
            return Ok(());
        };
        let (first, second) = (project.pages[0], project.pages[1]);
        let (drawn, scan) = (project.drawn(first)?, project.scan(first)?);
        let clearing = ClearingId::now();
        for page in [first, second] {
            project.fill(page, MARK, BLUE, Onto::Clearing(clearing))?;
        }
        assert_eq!(project.drawn(first)?, with(drawn.clone(), MARK, BLUE));
        assert_eq!(project.scan(first)?.get_pixel(12, 12).0, BLUE);
        // Over both the scan's part and the clean-up's.
        let stroke = Rect {
            x: 26,
            y: 10,
            width: 8,
            height: 4,
        };
        project.fill(first, stroke, RED, Onto::Shown)?;
        project.edit(vec![json!({"op": "add_layer", "page": first, "index": 2,
            "layer": {"kind": "raster", "name": "mine"}})])?;

        let project = project.reopened()?;
        let listed = project.clearings()?;
        assert_eq!(listed.len(), 1);
        assert_eq!((listed[0].id, &listed[0].pages), (clearing, &project.pages));
        assert!(listed[0].at > 1_700_000_000_000);
        let picture = cleared_picture(&project.session, clearing)?.context("a picture")?;
        assert_eq!(picture.dimensions(), (MARK.width, MARK.height));

        assert!(restore(&project.session, clearing, Some(&[second]))?.is_empty());
        assert_eq!(project.drawn(second)?, drawn);
        assert_eq!(project.scan(second)?, scan);
        assert_eq!(project.layers(second)?.len(), 1, "the raster added went");
        assert_eq!(project.clearings()?[0].pages, [first]);

        assert!(restore(&project.session, clearing, None)?.is_empty());
        assert_eq!(project.drawn(first)?, with(drawn.clone(), stroke, RED));
        let layers = project.layers(first)?;
        assert!(layers.iter().any(|layer| layer.name == "mine"));
        assert!(project.clearings()?.is_empty());

        project.session.lock().undo()?;
        assert_eq!(project.clearings()?[0].pages, [first], "a step a page");
        let cleared = with(with(drawn, MARK, BLUE), stroke, RED);
        assert_eq!(project.drawn(first)?, cleared);
        Ok(())
    }

    /// What the Remove brush drew over a cleared place since stays whole, where
    /// it came out as the clearing did too.
    #[test]
    fn a_stroke_like_what_was_cleared_stays_whole() -> Result<()> {
        let Some(project) = Fixture::new()? else {
            return Ok(());
        };
        let page = project.pages[0];
        let clearing = ClearingId::now();
        let paper = RgbImage::from_fn(SIDE, SIDE, |x, y| Rgb([254 + ((x + y) % 2) as u8; 3]));
        let mask = GrayImage::from_pixel(MARK.width, MARK.height, Luma([255]));
        let target = Target::Areas { rect: MARK, mask };
        project.run(page, target, paper, Onto::Clearing(clearing))?;
        let cleanup = project.session.lock().project().blocks(page)?[0]
            .1
            .cleanup
            .id;
        // Across the scan's part and the clean-up's, then on the clean-up.
        let stroke = |x| Rect {
            x,
            y: 12,
            width: 8,
            height: 4,
        };
        project.fill(page, stroke(26), [255; 3], Onto::Shown)?;
        project.fill(page, stroke(38), [255; 3], Onto::Layer(cleanup))?;
        let drawn = project.drawn(project.pages[1])?;
        restore(&project.session, clearing, None)?;
        let kept = with(with(drawn, stroke(26), [255; 3]), stroke(38), [255; 3]);
        assert_eq!(project.drawn(page)?, kept);
        Ok(())
    }

    /// Two clearings partly over each other, in one colour, are restored in
    /// either order, and the one left stays whole.
    #[test]
    fn clearings_over_each_other_are_restored_in_either_order() -> Result<()> {
        for earlier_first in [true, false] {
            let Some(project) = Fixture::new()? else {
                return Ok(());
            };
            let page = project.pages[0];
            let drawn = project.drawn(page)?;
            let over = Rect { x: 25, ..MARK };
            let (earlier, later) = (ClearingId::now(), ClearingId::now());
            project.fill(page, MARK, BLUE, Onto::Clearing(earlier))?;
            project.fill(page, over, BLUE, Onto::Clearing(later))?;
            let ids: Vec<ClearingId> = project.clearings()?.iter().map(|made| made.id).collect();
            assert_eq!(ids, [later, earlier]);
            let (one, other, left) = match earlier_first {
                true => (earlier, later, over),
                false => (later, earlier, MARK),
            };
            restore(&project.session, one, None)?;
            assert_eq!(project.drawn(page)?, with(drawn.clone(), left, BLUE));
            restore(&project.session, other, None)?;
            assert_eq!(project.drawn(page)?, drawn);
            assert_eq!(project.layers(page)?.len(), 1, "the raster added went");
        }
        Ok(())
    }

    /// A page where a layer of the clearing is locked is left whole and
    /// answered, and the others are restored.
    #[test]
    fn a_locked_layer_leaves_its_page_as_it_was() -> Result<()> {
        let Some(project) = Fixture::new()? else {
            return Ok(());
        };
        let page = project.pages[0];
        let clearing = ClearingId::now();
        for &page in &project.pages {
            project.fill(page, MARK, BLUE, Onto::Clearing(clearing))?;
        }
        let block = project.session.lock().project().blocks(page)?[0].0;
        for patch in [
            json!({"locked": true}),
            json!({"cleanup": {"locked": true}}),
        ] {
            project.edit(vec![
                json!({"op": "update_layer", "layer": block, "patch": patch}),
            ])?;
            let layers = project.layers(page)?;
            assert_eq!(restore(&project.session, clearing, None)?, [page]);
            assert_eq!(project.layers(page)?, layers);
            assert_eq!(project.clearings()?[0].pages, [page]);
            project.edit(vec![json!({"op": "update_layer", "layer": block,
                "patch": {"locked": false}})])?;
        }
        Ok(())
    }

    /// A clean-up made again since isn't the one the clearing wrote over, so a
    /// restore leaves it, though both are of one colour.
    #[test]
    fn a_cleanup_made_since_stays() -> Result<()> {
        let Some(project) = Fixture::new()? else {
            return Ok(());
        };
        let page = project.pages[0];
        let clearing = ClearingId::now();
        project.fill(page, MARK, BLUE, Onto::Clearing(clearing))?;
        let cleanup = {
            let session = project.session.lock();
            let scene = session.project();
            let (id, block) = scene.blocks(page)?[0];
            let tiles = session.tiles(block.mask.id, None)?;
            let (rect, mask) = tiles.coverage(SIDE, SIDE).context("the mask")?;
            Cleanup {
                block: id,
                cleanup: block.cleanup.id,
                old: session.tiles(block.cleanup.id, None)?,
                rect,
                mask,
                fill: None,
                region: None,
            }
        };
        let blue = RgbImage::from_pixel(SIDE, SIDE, Rgb(BLUE));
        project.run(page, Target::Blocks(vec![cleanup]), blue, Onto::New)?;
        restore(&project.session, clearing, None)?;
        let drawn = project.drawn(page)?;
        assert_eq!(drawn.get_pixel(12, 12).0, [0; 3], "the scan's part is back");
        assert_eq!(drawn.get_pixel(40, 12).0, BLUE, "the clean-up is the new");
        Ok(())
    }
}
