//! Where a page's translations go and how large they're lettered, written when
//! they're translated. A frame is its room, simplified, so a later edit of the
//! balloon leaves it as is.

mod free;
mod kernel;
mod refit;
mod room;
mod simplify;
mod size;

pub use refit::Trouble;

use std::collections::HashMap;

use anyhow::{Result, anyhow};
use icu_locale_core::{LanguageIdentifier, subtags::language};
use koharu_scene::{
    Align, Anchor, Block, Bounds, Color, Content, Direction, Fit, Frame, Kernel, Layer, LayerId,
    PageId, Path, PathFit, Project, Projection, Rgba, Role, Text,
};
use kurbo::{Affine, BezPath, Rect, Shape as _, Vec2};
use rayon::prelude::*;
use serde_json::{Value, json};

/// A text of the page, its translation in the room it has.
struct Lettering<'p> {
    /// The project it's in, whose faces it's laid out in.
    project: &'p Project,
    id: LayerId,
    block: &'p Block,
    /// The balloon it's in.
    balloon: Option<LayerId>,
    text: Text,
    /// The widest box it may take outside a balloon.
    widest: Option<Rect>,
    /// The box around the panel it's in.
    panel: Option<Rect>,
    /// The size its share holds it at, one above another in its balloon, when
    /// that's under the page's: running past the share would leave the balloon.
    held: Option<f64>,
}

/// The patch of each of `translated`, blocks of `page` and their new wordings,
/// that places its translation into `target`: in its room in its balloon, the
/// share of the outline its source's box gets beside the other texts standing
/// in the balloon, or in its source's frame when it's free or a sound effect.
/// It fills its frame at every render, centred on the frame's block axis, its
/// lines centred, as a Western balloon's are lettered, or in Japanese and
/// Chinese started together at the top or the left, as JLREQ aligns a line to
/// its head. A text that would draw smaller than the page's size, which every
/// text of the page has a say in, is brought up to it, and a sound effect to
/// its source's size when that's smaller; a balloon's text its room can't hold
/// near that size keeps it, running past the room. One that would stand as a
/// column of single words, which a tall room of vertical text holds largest,
/// takes a wider room or a smaller size, down to the page's, that sets some
/// abreast. Then whatever may move, a
/// free text, a sound effect, or a text running past its balloon, shrinks as
/// far as keeps it off the others' letters.
pub(super) fn place(
    project: &Project,
    page: PageId,
    translated: &[(LayerId, String)],
    target: &LanguageIdentifier,
) -> Result<Vec<(LayerId, Value)>> {
    Ok(patches(texts(project, page, translated, target, false)?))
}

/// The patch of each of `page`'s translations in trouble of `kinds` that places
/// it again, as [`refit::refit`] finds them.
pub(super) fn refit(
    project: &Project,
    page: PageId,
    kinds: &[Trouble],
) -> Result<Vec<(LayerId, Value)>> {
    Ok(patches(refit::refit(project, page, kinds)?))
}

fn patches(texts: Vec<(LayerId, Text)>) -> Vec<(LayerId, Value)> {
    (texts.iter())
        .map(|(id, text)| (*id, patch(text)))
        .collect()
}

/// [`place`]'s texts as they're placed; `styled` ones keep the style they have
/// rather than take their source's.
fn texts(
    project: &Project,
    page: PageId,
    translated: &[(LayerId, String)],
    target: &LanguageIdentifier,
    styled: bool,
) -> Result<Vec<(LayerId, Text)>> {
    let blocks = project.blocks(page)?;
    let words: HashMap<LayerId, &str> = translated
        .iter()
        .map(|(id, words)| (*id, words.as_str()))
        .collect();
    let source = size::median(
        blocks
            .iter()
            .filter(|(_, block)| block.role == Role::Text)
            .filter_map(|(_, block)| block.source.style.chars.size)
            .collect(),
    );
    let kernels = kernel::Kernels::new(project)?;
    let on = project.page(page)?;
    let requested: Vec<_> = blocks
        .into_par_iter()
        .filter_map(|(id, block)| {
            let text = match words.get(&id) {
                Some(words) if !styled => translation(block, words, target, kernels.of(id)),
                _ => block.translation.clone()?,
            };
            Some((id, block, text))
        })
        .collect();
    // Each balloon floods once: the second pass cuts its rooms from the first's.
    let mut floods = room::Floods::default();
    let rooms = room::for_blocks(
        project,
        on,
        requested
            .iter()
            .map(|(id, block, _)| Some((*id, block.role))),
        0.0,
        &mut floods,
    )?;
    let mut letterings = requested
        .into_par_iter()
        .zip(rooms)
        .map(|((id, block, text), room)| lettering(project, id, block, text, source, room))
        .collect::<Result<Vec<_>>>()?;
    let size = size::page(&letterings, source)?;
    // The split's reach is a share of the page's size, which the balloons'
    // texts measure in their shares.
    if let Some(size) = size {
        let rooms = room::for_blocks(
            project,
            on,
            letterings.iter().map(|lettering| {
                lettering
                    .balloon
                    .map(|_| (lettering.id, lettering.block.role))
            }),
            SPLIT * size,
            &mut floods,
        )?;
        letterings = letterings
            .into_par_iter()
            .zip(rooms)
            .map(|(lettering, room)| match lettering.balloon {
                Some(_) => self::lettering(
                    project,
                    lettering.id,
                    lettering.block,
                    lettering.text,
                    source,
                    room,
                ),
                None => Ok(lettering),
            })
            .collect::<Result<Vec<_>>>()?;
    }
    if let Some(size) = size {
        stack(&mut letterings, &words, on, size, source)?;
    }
    // The page, its balloons, the lines of its texts kept as they are, and
    // where every text's source lies, which its clean-up covers, drawn over
    // the lettering of an earlier layer that isn't in a row with it: what
    // those that move keep within and off.
    let sheet = Rect::new(
        0.0,
        0.0,
        f64::from(on.size.width),
        f64::from(on.size.height),
    );
    let mut outlines = Vec::new();
    balloons(&on.layers, &mut outlines);
    let fixed = (letterings.iter())
        .filter(|lettering| !words.contains_key(&lettering.id))
        .filter_map(|lettering| {
            let text = lettering.block.translation.as_ref()?;
            Some(size::lines(project, lettering.id, text))
        })
        .collect::<Result<Vec<_>>>()?
        .concat();
    let mut sources = Vec::new();
    rows(&on.layers, &mut 0, &mut sources);
    letterings.retain(|lettering| words.contains_key(&lettering.id));
    // Each text's size, and what it may shrink back to: what its room holds
    // when it runs past it, or the page's size when it's lifted above that.
    let (mut sizes, floors): (Vec<_>, Vec<_>) = letterings
        .par_iter_mut()
        .map(|lettering| {
            let own = lettering.block.source.style.chars.size;
            let (size, source) = match lettering.block.role {
                Role::Text => match lettering.held {
                    Some(held) => (size.map(|size| size.min(held)), None),
                    None => (size, own),
                },
                Role::Sfx => ([own, size].into_iter().flatten().reduce(f64::min), None),
            };
            Ok(match size {
                Some(page) => {
                    let (size, held) = size::lift(lettering, page, source)?;
                    let most = size.max(own.unwrap_or(size));
                    if held.is_none() && size <= page {
                        if lettering.balloon.is_some() {
                            size::roomier(lettering, size)?;
                        }
                        if lettering.block.role == Role::Text
                            && let Some(size) = size::abreast(lettering, size, most, &outlines)?
                        {
                            return Ok((Some(size), None));
                        }
                    }
                    if lettering.block.role == Role::Text {
                        size::tame(lettering, most)?;
                    }
                    (Some(size), held.or((size > page).then_some(page)))
                }
                None => (None, None),
            })
        })
        .collect::<Result<Vec<_>>>()?
        .into_iter()
        .unzip();
    size::clear(
        &mut letterings,
        &mut sizes,
        &floors,
        &fixed,
        &sources,
        &outlines,
        sheet,
    )?;
    size::together(&mut letterings, &mut sizes)?;
    for (lettering, size) in letterings.iter_mut().zip(sizes) {
        lettering.letter(size);
    }
    Ok(letterings
        .into_iter()
        .map(|lettering| (lettering.id, lettering.text))
        .collect())
}

/// The outlines of the balloons among `layers`, each with its layer.
fn balloons(layers: &[Layer], found: &mut Vec<(LayerId, BezPath)>) {
    for layer in layers {
        if let Content::Balloon(balloon) = &layer.content {
            found.push((layer.id, BezPath::from(&balloon.outline)));
        }
        balloons(&layer.children, found);
    }
}

/// Where the source of each block among `layers` lies, and its row: blocks that
/// follow each other among a layer's children draw every clean-up before any
/// lettering, so none hides another's.
fn rows(layers: &[Layer], row: &mut usize, found: &mut Vec<(LayerId, Rect, usize)>) {
    for layer in layers {
        match &layer.content {
            Content::Block(block) => {
                found.extend(block.source.bounds().map(|bounds| (layer.id, bounds, *row)));
            }
            _ => {
                *row += 1;
                rows(&layer.children, row, found);
                *row += 1;
            }
        }
    }
}

/// Of the page's size, how small a balloon's share may hold a text beside
/// another before they go one above the other.
const NARROW: f64 = 0.8;

/// The band of `outline`, whose box is `bounds`, from `top` to `bottom`, as the
/// boxes of its widest runs inside the outline: a seed reaching out of it takes
/// its own box for its room.
fn within(outline: &BezPath, bounds: Rect, top: f64, bottom: f64) -> Vec<Rect> {
    const RUNS: u32 = 6;
    const STEPS: u32 = 64;
    let (step, height) = (
        bounds.width() / f64::from(STEPS),
        (bottom - top) / f64::from(RUNS),
    );
    (0..RUNS)
        .filter_map(|run| {
            let y = top + (f64::from(run) + 0.5) * height;
            let inside: Vec<bool> = (0..STEPS)
                .map(|at| outline.contains((bounds.x0 + (f64::from(at) + 0.5) * step, y).into()))
                .collect();
            let mut from = 0;
            let widest = inside
                .chunk_by(|a, b| a == b)
                .map(|same| {
                    let run = (from, same.len(), same[0]);
                    from += same.len();
                    run
                })
                .filter(|(.., inside)| *inside)
                .max_by_key(|(_, len, _)| *len)?;
            let x0 = bounds.x0 + (widest.0 as f64 + 0.5) * step;
            let x1 = x0 + (widest.1 as f64 - 1.0) * step;
            Some(Rect::new(
                x0,
                y - height / 4.0,
                x1.max(x0 + 1.0),
                y + height / 4.0,
            ))
        })
        .collect()
}

/// Sets the texts of a balloon one above the other, in reading order, where a
/// share of it holds one under `NARROW` of `size`, the page's, and that holds
/// them larger: a balloon is split as its columns of vertical text lay, too
/// narrow for words written across. Each takes the height its words need.
fn stack<'p>(
    letterings: &mut [Lettering<'p>],
    words: &HashMap<LayerId, &str>,
    page: &'p koharu_scene::Page,
    size: f64,
    source: Option<f64>,
) -> Result<()> {
    let mut balloons = HashMap::<LayerId, Vec<usize>>::new();
    for (at, lettering) in letterings.iter().enumerate() {
        if let (Some(balloon), Role::Text) = (lettering.balloon, lettering.block.role) {
            balloons.entry(balloon).or_default().push(at);
        }
    }
    for (balloon, texts) in balloons {
        let project = letterings[texts[0]].project;
        let holder = project.layer(balloon)?;
        let Content::Balloon(shape) = &holder.content else {
            continue;
        };
        // One it doesn't set would lie under another.
        let blocks = (holder.children.iter())
            .filter(|child| matches!(child.content, Content::Block(_)))
            .count();
        let across = |at: &usize| {
            words.contains_key(&letterings[*at].id)
                && letterings[*at].text.direction == Direction::Horizontal
        };
        if texts.len() < 2 || texts.len() != blocks || !texts.iter().all(across) {
            continue;
        }
        let held = |set: &[Lettering]| -> Result<Vec<f64>> {
            set.iter().map(|it| size::held(it, size)).collect()
        };
        let least = |held: &[f64]| held.iter().copied().fold(f64::MAX, f64::min);
        let beside = (texts.iter())
            .map(|&at| size::held(&letterings[at], size))
            .collect::<Result<Vec<_>>>()?;
        if least(&beside) >= NARROW * size {
            continue;
        }
        let outline = BezPath::from(&shape.outline);
        let bounds = outline.bounding_box();
        // A line for as many letters as its width holds, at half an em each,
        // and a line of air.
        let mut needs: Vec<f64> = (texts.iter())
            .map(|&at| {
                let letters = letterings[at].text.content.text().chars().count() as f64;
                (letters * 0.5 * size / (0.75 * bounds.width())).ceil() + 1.0
            })
            .collect();
        let mut best = (NARROW.min(1.15 * least(&beside) / size) * size, None);
        for _ in 0..4 {
            let whole: f64 = needs.iter().sum();
            let mut top = bounds.y0;
            let shares: Vec<Vec<Rect>> = (needs.iter())
                .map(|need| {
                    let from = top;
                    top += bounds.height() * need / whole;
                    within(&outline, bounds, from, top)
                })
                .collect();
            if shares.iter().any(Vec::is_empty) {
                break;
            }
            let set = room::shares(&outline, &shares, SPLIT * size)
                .into_iter()
                .zip(&texts)
                .map(|(room, &at)| {
                    let old = &letterings[at];
                    let placement = room::Placement {
                        page,
                        holder: Some(holder),
                        room: Some((balloon, Some(room))),
                    };
                    let text = old.text.clone();
                    lettering(old.project, old.id, old.block, text, source, placement)
                })
                .collect::<Result<Vec<_>>>()?;
            if set.len() != texts.len() {
                break;
            }
            let held = held(&set)?;
            if least(&held) > best.0 {
                let mut set = set;
                for (lettering, held) in set.iter_mut().zip(&held) {
                    lettering.held = Some(0.99 * held);
                }
                best = (least(&held), Some(set));
            }
            for (need, held) in needs.iter_mut().zip(held) {
                *need *= (size / held.max(1.0)).clamp(0.8, 1.6);
            }
        }
        for (at, new) in texts.into_iter().zip(best.1.into_iter().flatten()) {
            letterings[at] = new;
        }
    }
    Ok(())
}

/// `block`'s translation worded `words` in `target`, lettered in `kernel`'s
/// style, and at `weight` when its source is heavy.
fn translation(
    block: &Block,
    words: &str,
    target: &LanguageIdentifier,
    (kernel, weight): (Kernel, Option<u16>),
) -> Text {
    let mut text = (block.translation.clone()).unwrap_or_else(|| block.source.blank());
    text.content = text.content.replaced(words);
    text.language = target.clone();
    text.style.kernel = Some(kernel);
    text.style.chars.weight = weight.or(text.style.chars.weight);
    text
}

/// Of the page's size, how far a balloon text's share reaches past the lines
/// splitting the balloon among its texts, which aren't drawn: within a
/// three-quarter margin, its letters keep a quarter of an em off one, and
/// half an em off the other text's. A short text beside another, its share
/// narrowing away from the balloon's side, fitted only at the wide end.
const SPLIT: f64 = 0.5;

/// `text`, block `id`'s translation, in its room, which reaches `reach` past
/// the lines splitting its balloon. It is vertical only when its source is
/// and it's Japanese or Chinese, which are written so; any other language
/// runs horizontally, turned by the source's tilt as the source is.
fn lettering<'p>(
    project: &'p Project,
    id: LayerId,
    block: &'p Block,
    text: Text,
    line: Option<f64>,
    placement: room::Placement<'p>,
) -> Result<Lettering<'p>> {
    let source = &block.source;
    let (balloon, room) = placement
        .room
        .map_or((None, None), |(holder, room)| (Some(holder), room));
    let (frame, transform) = match room {
        Some(room) => turned(room, source.transform)?,
        None => (filled(&source.frame), source.transform),
    };
    let cjk = [language!("ja"), language!("zh")].contains(&text.language.language);
    let vertical = source.direction == Direction::Vertical && cjk;
    let mut text = Text {
        frame,
        transform,
        direction: match vertical {
            true => Direction::Vertical,
            false => Direction::Horizontal,
        },
        ..text
    };
    text.style.align.get_or_insert(match cjk {
        true => Align::Start,
        false => Align::Center,
    });
    let widest = match balloon.is_some() || vertical {
        true => None,
        false => free::widest(placement.page, placement.holder, id, source, line),
    };
    Ok(Lettering {
        project,
        id,
        block,
        balloon,
        text,
        widest,
        panel: free::panel(placement.holder),
        held: None,
    })
}

impl Lettering<'_> {
    /// Sets it at `size`, in its source's ink as its fill unless its style
    /// sets one, and an outline in proportion, at most `OUTLINE` of its size:
    /// its own, or its source's, or one unlike its fill, which keeps it legible
    /// over art, tone, or a balloon's border, a sixteenth of a sound effect's
    /// size and an eighth of a text's. On paper the outline's colour it can't
    /// be seen, so a balloon's text has one too: telling plain paper from tone
    /// takes the page's pixels, which placement doesn't read. A grey fill is
    /// black or white instead, and a grey outline white or black.
    fn letter(&mut self, size: Option<f64>) {
        let source = &self.block.source.style.chars;
        let chars = &mut self.text.style.chars;
        // A fill of no hue is black or white, the nearer: read off a scan,
        // black ink comes out grey, which looks faded.
        chars.fill = (chars.fill.or(source.fill)).map(|fill| match grey(fill) {
            true if luminance(fill) > 0.5 => WHITE,
            true => BLACK,
            false => fill,
        });
        let outlined = [&*chars, source].into_iter().find_map(|chars| {
            let (stroke, width) = chars.stroke.zip(chars.stroke_width)?;
            let scale = size.zip(chars.size).map_or(1.0, |(to, from)| to / from);
            Some((stroke, width * scale))
        });
        let share = match self.block.role {
            Role::Sfx => 1.0 / 16.0,
            Role::Text => 1.0 / 8.0,
        };
        let outlined = outlined.or_else(|| {
            let size = size.filter(|_| chars.stroke.is_none())?;
            Some((unlike(chars.fill), size * share))
        });
        if let Some((stroke, width)) = outlined {
            let most = size.or(chars.size).map_or(width, |size| OUTLINE * size);
            // An outline of no hue is white or black, unlike its fill: read
            // off a scan, a white or black one comes out grey, which looks
            // dirty around the letters.
            chars.stroke = Some(match grey(stroke) {
                true => unlike(chars.fill),
                false => stroke,
            });
            chars.stroke_width = Some(width.min(most));
        }
        chars.size = size.or(chars.size);
    }
}

/// Of a text's size, the widest outline it's given. A sound effect's measured
/// outline, scaled to a size read small from its source, had come to a third.
const OUTLINE: f64 = 1.0 / 8.0;

/// The most a colour's channels may differ for it to have no hue, and be set
/// in black or white.
const GREY: f32 = 0.1;

const BLACK: Rgba = Rgba([0.0, 0.0, 0.0, 1.0]);
const WHITE: Rgba = Rgba([1.0; 4]);

/// Whether `colour` has no hue.
fn grey(Rgba([red, green, blue, _]): Rgba) -> bool {
    red.max(green).max(blue) - red.min(green).min(blue) < GREY
}

fn luminance(colour: Rgba) -> f32 {
    Color::from(colour).discard_alpha().relative_luminance()
}

/// The colour of an outline around `fill`: black around a light one, and white
/// around any other, the renderer's black included.
fn unlike(fill: Option<Rgba>) -> Rgba {
    match fill.is_some_and(|fill| luminance(fill) > 0.5) {
        true => BLACK,
        false => WHITE,
    }
}

/// What places `text`, as a merge patch of a block: its frame's other variant
/// cleared.
fn patch(text: &Text) -> Value {
    let mut frame = json!(text.frame);
    if let Some(variants) = frame.as_object_mut() {
        for variant in ["box", "path"] {
            variants.entry(variant).or_insert(Value::Null);
        }
    }
    let chars = &text.style.chars;
    json!({"translation": {
        "frame": frame,
        "transform": text.transform,
        "direction": text.direction,
        "style": {
            "chars": {
                "size": chars.size,
                "weight": chars.weight,
                "fill": chars.fill,
                "stroke": chars.stroke,
                "stroke_width": chars.stroke_width,
            },
            "align": text.style.align,
            "kernel": text.style.kernel,
        },
    }})
}

/// A frame of `room`, filled at every render, and where it lies: the tilt
/// `source`'s map gives its lines where the room's centre lies, about that
/// centre, the room turned back by it into the text's own coordinates,
/// which the turn takes onto the page again. A balloon is flat, so a source
/// in perspective gives only its tilt there.
fn turned(room: BezPath, source: Projection) -> Result<(Frame, Projection)> {
    let center = room.bounding_box().center();
    let along = source
        .inverse()
        .and_then(|inverse| inverse.map(center))
        .and_then(|at| Some(source.map(at + (1.0, 0.0))? - source.map(at)?))
        .unwrap_or(Vec2::new(1.0, 0.0));
    let turn = Affine::rotate_about(along.y.atan2(along.x), center);
    let path = Path::try_from((turn.inverse() * room).to_svg()).map_err(|error| anyhow!(error))?;
    let frame = Frame::Path {
        path,
        fit: PathFit::Best,
        anchor: Anchor::Center,
        inset: Frame::DEFAULT_INSET,
    };
    Ok((frame, turn.into()))
}

/// `frame` filled at every render, centred.
fn filled(frame: &Frame) -> Frame {
    match frame {
        Frame::Point => Frame::Point,
        Frame::Box { bounds, .. } => boxed(Rect::from(*bounds)),
        Frame::Path { path, inset, .. } => Frame::Path {
            path: path.clone(),
            fit: PathFit::Best,
            anchor: Anchor::Center,
            inset: *inset,
        },
    }
}

/// A box filled at every render, centred.
fn boxed(rect: Rect) -> Frame {
    Frame::Box {
        bounds: Bounds {
            x: rect.x0,
            y: rect.y0,
            width: rect.width(),
            height: rect.height(),
        },
        fit: Fit::Best,
        anchor: Anchor::Center,
    }
}

#[cfg(test)]
mod tests {
    use anyhow::{Context as _, Result, bail};
    use icu_locale_core::langid;
    use koharu_renderer::Renderer;
    use koharu_scene::{Created, Edit, Op, Session};

    use super::*;

    fn block(x: f64, role: &str) -> Value {
        json!({"kind": "block", "role": role, "source": {
            "frame": {"box": {"bounds": {"x": x, "y": 20.0, "width": 40.0, "height": 120.0}}},
            "direction": "vertical",
        }})
    }

    /// A project of one 400-pixel page holding `layers`, each `(label,
    /// parent label, layer)`, and the labelled layers' ids in order.
    fn page(
        dir: &tempfile::TempDir,
        layers: &[(&str, Option<&str>, Value)],
    ) -> Result<(Session, Vec<LayerId>)> {
        let mut session =
            Session::create(dir.path().join("test.khr"), koharu_scene::Meta::default())?;
        let mut ops = vec![
            json!({"op": "add_page", "id": "$p", "index": 0, "size": {"width": 400, "height": 400}}),
        ];
        for (at, (label, parent, layer)) in layers.iter().enumerate() {
            // Last among its siblings.
            let index = layers[..at]
                .iter()
                .filter(|(_, other, _)| other == parent)
                .count();
            let mut op = json!({"op": "add_layer", "id": format!("${label}"), "page": "$p", "index": index, "layer": layer});
            if let Some(parent) = parent {
                op["parent"] = json!(format!("${parent}"));
            }
            ops.push(op);
        }
        let change = session.apply(Edit {
            label: "test".to_owned(),
            ops: ops
                .into_iter()
                .map(serde_json::from_value)
                .collect::<Result<_, _>>()?,
        })?;
        let ids = layers
            .iter()
            .map(|(label, ..)| {
                change
                    .created
                    .iter()
                    .find_map(|created| match created {
                        Created::Layer {
                            id,
                            label: Some(found),
                        } if found == label => Some(*id),
                        _ => None,
                    })
                    .with_context(|| format!("no layer {label}"))
            })
            .collect::<Result<_>>()?;
        Ok((session, ids))
    }

    /// The translations `words`' blocks get once placed into `target`, in
    /// installed fonts, as a project with no styles sets them, so no test
    /// downloads one.
    fn lettered(
        session: &mut Session,
        words: &[(LayerId, &str)],
        target: &LanguageIdentifier,
    ) -> Result<Vec<Text>> {
        let project = session.project();
        let page = project.pages().next().context("a page")?.id;
        let translated: Vec<_> = words
            .iter()
            .map(|(id, words)| (*id, (*words).to_owned()))
            .collect();
        let patches = place(&project, page, &translated, target)?;
        // In `target`, as the stage writes them, which lays them out in it.
        let language = json!({"translation": {"language": target}});
        let ops = translated
            .into_iter()
            .flat_map(|(id, text)| {
                [
                    Op::SetText {
                        layer: id.into(),
                        text,
                    },
                    Op::UpdateLayer {
                        layer: id.into(),
                        patch: language.clone(),
                    },
                ]
            })
            .chain(patches.into_iter().map(|(id, patch)| Op::UpdateLayer {
                layer: id.into(),
                patch,
            }))
            .collect();
        session.apply(Edit {
            label: "test".to_owned(),
            ops,
        })?;
        let project = session.project();
        words
            .iter()
            .map(|(id, _)| match &project.layer(*id)?.content {
                Content::Block(block) => block.translation.clone().context("a translation"),
                _ => bail!("not a block"),
            })
            .collect()
    }

    /// The translation `block` gets once placed into `target`.
    fn placed(session: &mut Session, block: LayerId, target: &LanguageIdentifier) -> Result<Text> {
        let mut texts = lettered(session, &[(block, "HO")], target)?;
        texts.pop().context("a text")
    }

    const BALLOON: &str = "M0 0 L200 0 L200 160 L0 160 Z";

    #[test]
    fn a_balloon_text_fills_its_room_and_a_free_one_its_source_box() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let (mut session, ids) = page(
            &dir,
            &[
                ("b", None, json!({"kind": "balloon", "outline": BALLOON})),
                ("right", Some("b"), block(140.0, "text")),
                ("left", Some("b"), block(20.0, "text")),
                ("free", None, block(300.0, "text")),
            ],
        )?;
        let (right, free) = (ids[1], ids[3]);

        let text = placed(&mut session, right, &langid!("en"))?;
        let Frame::Path { path, fit, .. } = text.frame else {
            bail!("{:?}", text.frame);
        };
        // The right half of the balloon, as the right text's room, reaching
        // past the split by a share of the page's size, the text's own.
        let size = text.style.chars.size.context("a size")?;
        let room = BezPath::from_svg(path.as_str())?.bounding_box();
        assert!(
            room.x0 > 50.0 - SPLIT * size && room.x1 <= 200.5,
            "{room:?}"
        );
        assert_eq!(fit, koharu_scene::PathFit::Best);
        assert_eq!(text.direction, Direction::Horizontal);

        let text = placed(&mut session, free, &langid!("ja"))?;
        let Frame::Box { bounds, fit, .. } = text.frame else {
            bail!("{:?}", text.frame);
        };
        assert_eq!((bounds.x, fit), (300.0, koharu_scene::Fit::Best));
        assert_eq!(text.direction, Direction::Vertical);
        Ok(())
    }

    #[test]
    fn a_balloon_text_keeps_off_a_free_text_standing_in_its_balloon() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let (mut session, ids) = page(
            &dir,
            &[
                ("b", None, json!({"kind": "balloon", "outline": BALLOON})),
                ("own", Some("b"), block(140.0, "text")),
                ("remark", None, block(20.0, "text")),
            ],
        )?;

        let text = placed(&mut session, ids[1], &langid!("en"))?;
        let Frame::Path { path, .. } = text.frame else {
            bail!("{:?}", text.frame);
        };
        // The remark keeps the balloon's left half, which the text's room
        // reaches into by a share of the page's size, the text's own.
        let size = text.style.chars.size.context("a size")?;
        let room = BezPath::from_svg(path.as_str())?.bounding_box();
        assert!(room.x0 > 50.0 - SPLIT * size, "{room:?}");
        Ok(())
    }

    #[test]
    fn only_japanese_and_chinese_follow_a_vertical_source() -> Result<()> {
        // A column a word can't cross, and a tall sound effect.
        let column = |x: f64, role: &str| {
            json!({"kind": "block", "role": role, "source": {
                "frame": {"box": {"bounds": {"x": x, "y": 20.0, "width": 30.0, "height": 160.0}}},
                "direction": "vertical",
                "style": {"chars": {"size": 20.0}},
            }})
        };
        let dir = tempfile::tempdir()?;
        let (mut session, ids) = page(
            &dir,
            &[
                ("column", None, column(20.0, "text")),
                ("sound", None, column(300.0, "sfx")),
            ],
        )?;
        for block in ids {
            let english = placed(&mut session, block, &langid!("en"))?;
            assert_eq!(english.direction, Direction::Horizontal);
            let chinese = placed(&mut session, block, &langid!("zh-Hans"))?;
            assert_eq!(chinese.direction, Direction::Vertical);
        }
        Ok(())
    }

    #[test]
    fn japanese_and_chinese_start_their_lines_and_others_centre_them() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let (mut session, ids) = page(
            &dir,
            &[
                ("ja", None, block(20.0, "text")),
                ("zh", None, block(120.0, "text")),
                ("en", None, block(220.0, "text")),
            ],
        )?;
        let japanese = placed(&mut session, ids[0], &langid!("ja"))?;
        assert_eq!(japanese.style.align, Some(Align::Start));
        let chinese = placed(&mut session, ids[1], &langid!("zh-Hans"))?;
        assert_eq!(chinese.style.align, Some(Align::Start));
        let english = placed(&mut session, ids[2], &langid!("en"))?;
        assert_eq!(english.style.align, Some(Align::Center));
        Ok(())
    }

    #[test]
    fn a_tilted_source_tilts_its_balloon_translation() -> Result<()> {
        // A source turned 10 degrees clockwise about its centre.
        let [a, b, c, d, e, f] =
            Affine::rotate_about(10f64.to_radians(), kurbo::Point::new(60.0, 80.0)).as_coeffs();
        let text = json!({"kind": "block", "role": "text", "source": {
            "frame": {"box": {"bounds": {"x": 40.0, "y": 20.0, "width": 40.0, "height": 120.0}}},
            "direction": "vertical",
            "transform": [[a, c, e], [b, d, f]],
        }});
        let dir = tempfile::tempdir()?;
        let (mut session, ids) = page(
            &dir,
            &[
                ("b", None, json!({"kind": "balloon", "outline": BALLOON})),
                ("t", Some("b"), text),
            ],
        )?;
        let text = placed(&mut session, ids[1], &langid!("en"))?;
        let turn = text.transform.affine().context("a turn")?;
        let [a, d, ..] = turn.as_coeffs();
        assert!((d.atan2(a).to_degrees() - 10.0).abs() < 1e-6);
        // Turned onto the page, its frame is the balloon again.
        let Frame::Path { path, .. } = text.frame else {
            bail!("{:?}", text.frame);
        };
        let onto = turn * BezPath::from_svg(path.as_str())?;
        let room = onto.bounding_box();
        assert!(
            room.x0.abs() < 0.01 && (room.x1 - 200.0).abs() < 0.01,
            "{room:?}"
        );
        assert!(
            room.y0.abs() < 0.01 && (room.y1 - 160.0).abs() < 0.01,
            "{room:?}"
        );
        Ok(())
    }

    #[test]
    fn a_new_translation_is_centred_in_its_source_colours_with_the_outline_scaled_to_its_size()
    -> Result<()> {
        let source = |x: f64, size: f64, outline: bool| {
            let mut chars = json!({"size": size});
            if outline {
                chars["fill"] = json!([1.0, 0.0, 0.0, 1.0]);
                chars["stroke"] = json!([1.0, 1.0, 1.0, 1.0]);
                chars["stroke_width"] = json!(4.0);
            }
            json!({"kind": "block", "role": "text", "source": {
                "frame": {"box": {"bounds": {"x": x, "y": 20.0, "width": 120.0, "height": 120.0}}},
                "style": {"chars": chars},
            }})
        };
        let dir = tempfile::tempdir()?;
        let (mut session, ids) = page(
            &dir,
            &[
                ("outlined", None, source(0.0, 40.0, true)),
                ("plain", None, source(130.0, 20.0, false)),
                ("other", None, source(260.0, 20.0, false)),
            ],
        )?;

        // At the page's size, what its room holds and not its sources' 20,
        // its outline is as broad for it as for its source's 40, and stays so
        // when it's placed again.
        for _ in 0..2 {
            let text = placed(&mut session, ids[0], &langid!("en"))?;
            let chars = &text.style.chars;
            assert_eq!(text.style.align, Some(Align::Center));
            assert_eq!(chars.fill, Some(Rgba([1.0, 0.0, 0.0, 1.0])));
            assert_eq!(chars.stroke, Some(Rgba([1.0; 4])));
            let (size, width) = chars.size.zip(chars.stroke_width).context("sizes")?;
            assert!(
                size > 40.0 && (width - size / 10.0).abs() < 1e-6,
                "{chars:?}"
            );
        }
        let text = placed(&mut session, ids[1], &langid!("en"))?;
        assert_eq!(text.style.chars.fill, None);
        Ok(())
    }

    #[test]
    fn a_text_gets_an_outline_unlike_its_fill_no_wider_than_an_eighth_of_it() -> Result<()> {
        let source = |x: f64, role: &str, fill: [f32; 4]| {
            json!({"kind": "block", "role": role, "source": {
                "frame": {"box": {"bounds": {"x": x, "y": 20.0, "width": 90.0, "height": 120.0}}},
                "style": {"chars": {"size": 32.0, "fill": fill}},
            }})
        };
        // A sound effect whose outline measured a third of its size.
        let mut bold = source(0.0, "sfx", [0.0, 0.0, 0.0, 1.0]);
        bold["source"]["frame"]["box"]["bounds"]["y"] = json!(250.0);
        bold["source"]["style"]["chars"]["stroke"] = json!([1.0, 1.0, 1.0, 1.0]);
        bold["source"]["style"]["chars"]["stroke_width"] = json!(32.0 / 3.0);
        let dir = tempfile::tempdir()?;
        let (mut session, ids) = page(
            &dir,
            &[
                ("b", None, json!({"kind": "balloon", "outline": BALLOON})),
                (
                    "speech",
                    Some("b"),
                    source(60.0, "text", [0.2, 0.2, 0.2, 1.0]),
                ),
                ("sound", None, source(0.0, "sfx", [0.97, 0.94, 0.93, 1.0])),
                ("remark", None, source(210.0, "text", [0.2, 0.2, 0.2, 1.0])),
                ("bold", None, bold),
            ],
        )?;
        let (black, white) = (Rgba([0.0, 0.0, 0.0, 1.0]), Rgba([1.0; 4]));

        // A sixteenth of its size for a sound effect, and an eighth for a
        // text, in a balloon too, whose tone or border it keeps off.
        let mut outline = |block| -> Result<_> {
            let chars = placed(&mut session, block, &langid!("en"))?.style.chars;
            let size = chars.size.context("a size")?;
            let width = chars.stroke_width.map(|width| width / size);
            Ok(chars.stroke.zip(width))
        };
        assert_eq!(outline(ids[1])?, Some((white, 1.0 / 8.0)));
        assert_eq!(outline(ids[2])?, Some((black, 1.0 / 16.0)));
        assert_eq!(outline(ids[3])?, Some((white, 1.0 / 8.0)));
        assert_eq!(outline(ids[4])?, Some((white, 1.0 / 8.0)));
        Ok(())
    }

    #[test]
    fn a_text_smaller_than_its_page_s_narrows_its_margin_as_far_as_that_takes() -> Result<()> {
        // Two balloons of one width, and a narrower one whose word reaches
        // their texts' size with a margin under an em; sources smaller than
        // the page's size, which they'd be brought up to in empty balloons.
        let balloon = |x: f64, y: f64, width: f64| {
            let (right, bottom) = (x + width, y + 190.0);
            json!({"kind": "balloon", "outline":
                format!("M{x} {y} L{right} {y} L{right} {bottom} L{x} {bottom} Z")})
        };
        let text = |x: f64, y: f64| {
            json!({"kind": "block", "source": {
                "frame": {"box": {"bounds": {"x": x, "y": y, "width": 60.0, "height": 100.0}}},
                "style": {"chars": {"size": 20.0}},
            }})
        };
        let dir = tempfile::tempdir()?;
        let (mut session, ids) = page(
            &dir,
            &[
                ("a", None, balloon(0.0, 0.0, 200.0)),
                ("roomy", Some("a"), text(70.0, 40.0)),
                ("b", None, balloon(200.0, 0.0, 200.0)),
                ("other", Some("b"), text(270.0, 40.0)),
                ("c", None, balloon(0.0, 200.0, 184.0)),
                ("tight", Some("c"), text(55.0, 240.0)),
            ],
        )?;
        let (roomy, other, tight) = (ids[1], ids[3], ids[5]);
        let margin = |text: &Text| match text.frame {
            Frame::Path { inset, .. } => Ok(inset),
            _ => bail!("{:?}", text.frame),
        };

        let texts = lettered(
            &mut session,
            &[(roomy, "HMHM"), (other, "HMHM"), (tight, "HMHM")],
            &langid!("en"),
        )?;
        let size = texts[2].style.chars.size.context("a size")?;
        // Held only at the page's size, which they set, they narrow theirs to
        // three quarters without drawing 15% larger.
        assert_eq!((margin(&texts[0])?, margin(&texts[1])?), (0.75, 0.75));
        assert!((0.5..1.0).contains(&margin(&texts[2])?), "{:?}", texts[2]);
        assert!(size::drawn(&session.project(), tight, &texts[2])? >= 0.99 * size);
        // Placed alone, the texts it leaves set the size still.
        let alone = placed(&mut session, tight, &langid!("en"))?;
        let again = alone.style.chars.size.context("a size")?;
        assert!((again - size).abs() < 0.01 * size, "{again} against {size}");
        Ok(())
    }

    #[test]
    fn a_word_too_long_for_its_balloon_keeps_the_page_s_size_past_it_short_of_others() -> Result<()>
    {
        // Two roomy balloons, a narrow one in the open below them and another
        // 10 right of the second, each 60 wide for a word with no hyphenation
        // point.
        let balloon = |x: f64, y: f64, width: f64| {
            let (right, bottom) = (x + width, y + 190.0);
            json!({"kind": "balloon", "outline": format!("M{x} {y} L{right} {y} L{right} {bottom} L{x} {bottom} Z")})
        };
        let text = |x: f64, y: f64| {
            json!({"kind": "block", "source": {
                "frame": {"box": {"bounds": {"x": x, "y": y + 40.0, "width": 40.0, "height": 100.0}}},
                "style": {"chars": {"size": 20.0}},
            }})
        };
        let dir = tempfile::tempdir()?;
        let (mut session, ids) = page(
            &dir,
            &[
                ("a", None, balloon(0.0, 0.0, 160.0)),
                ("roomy", Some("a"), text(60.0, 0.0)),
                ("b", None, balloon(160.0, 0.0, 160.0)),
                ("other", Some("b"), text(220.0, 0.0)),
                ("c", None, balloon(170.0, 205.0, 60.0)),
                ("open", Some("c"), text(180.0, 205.0)),
                ("d", None, balloon(330.0, 0.0, 60.0)),
                ("beside", Some("d"), text(340.0, 0.0)),
            ],
        )?;
        let word = "HMHMHMHMHM";
        let texts = lettered(
            &mut session,
            &[
                (ids[1], "HMHM"),
                (ids[3], "HMHM"),
                (ids[5], word),
                (ids[7], word),
            ],
            &langid!("en"),
        )?;
        let fit = |text: &Text| match text.frame {
            Frame::Path { fit, .. } => Ok(fit),
            _ => bail!("{:?}", text.frame),
        };
        let size = texts[0].style.chars.size.context("a size")?;
        assert_eq!(fit(&texts[0])?, PathFit::Best);
        // In the open, at the page's size past its balloon, outlined.
        let open = &texts[2].style.chars;
        assert_eq!(fit(&texts[2])?, PathFit::None);
        assert_eq!(open.size, Some(size));
        assert_eq!(open.stroke, Some(Rgba([1.0; 4])));
        assert_eq!(open.stroke_width, Some(size / 8.0));
        // Beside a balloon, as large as stays off it, its outline included.
        let beside = texts[3].style.chars.size.context("a size")?;
        assert_eq!(fit(&texts[3])?, PathFit::None);
        assert!(beside < 0.9 * size, "{beside} against {size}");
        let laid = Renderer::get()
            .layout(&session.project(), ids[7], &texts[3])?
            .context("a layout")?;
        let left = laid
            .lines
            .iter()
            .map(|line| line.x0)
            .fold(f64::MAX, f64::min);
        assert!(left >= 320.0, "{left}");
        Ok(())
    }

    #[test]
    fn a_text_its_balloon_would_leave_empty_grows_past_it_until_it_fills_it() -> Result<()> {
        // Two narrow balloons, and two whose word draws a line across a
        // fraction of them at the page's size, its source at 40: a tall one
        // it can't fill below that, and a short one it fills at less.
        let balloon = |x: f64, y: f64, width: f64, height: f64| {
            let (right, bottom) = (x + width, y + height);
            json!({"kind": "balloon", "outline": format!("M{x} {y} L{right} {y} L{right} {bottom} L{x} {bottom} Z")})
        };
        let text = |x: f64, y: f64, size: f64| {
            json!({"kind": "block", "source": {
                "frame": {"box": {"bounds": {"x": x, "y": y, "width": 40.0, "height": 60.0}}},
                "style": {"chars": {"size": size}},
            }})
        };
        let dir = tempfile::tempdir()?;
        let (mut session, ids) = page(
            &dir,
            &[
                ("a", None, balloon(0.0, 0.0, 80.0, 120.0)),
                ("one", Some("a"), text(20.0, 30.0, 10.0)),
                ("b", None, balloon(0.0, 130.0, 80.0, 120.0)),
                ("two", Some("b"), text(20.0, 160.0, 10.0)),
                ("c", None, balloon(110.0, 0.0, 120.0, 400.0)),
                ("tall", Some("c"), text(150.0, 170.0, 40.0)),
                ("d", None, balloon(260.0, 150.0, 100.0, 80.0)),
                ("short", Some("d"), text(290.0, 160.0, 40.0)),
            ],
        )?;
        let texts = lettered(
            &mut session,
            &[
                (ids[1], "HMHM"),
                (ids[3], "HMHM"),
                (ids[5], "HMHM"),
                (ids[7], "HMHM"),
            ],
            &langid!("en"),
        )?;
        let page = size::drawn(&session.project(), ids[1], &texts[0])?;
        let past = |text: &Text| -> Result<f64> {
            let Frame::Path { fit, .. } = text.frame else {
                bail!("{:?}", text.frame);
            };
            assert_eq!(fit, PathFit::None);
            assert_eq!(text.style.chars.stroke, Some(Rgba([1.0; 4])));
            text.style.chars.size.context("a size")
        };
        let (tall, short) = (past(&texts[2])?, past(&texts[3])?);
        assert_eq!(tall, 40.0);
        assert!(short > 1.3 * page && short < 38.0, "{short} against {page}");
        Ok(())
    }

    #[test]
    fn a_sound_effect_over_a_balloon_shrinks_off_its_text() -> Result<()> {
        // A balloon's text, and a sound effect whose box reaches over it.
        let block = |role: &str, x: f64, y: f64, width: f64, height: f64| {
            json!({"kind": "block", "role": role, "source": {
                "frame": {"box": {"bounds": {"x": x, "y": y, "width": width, "height": height}}},
                "style": {"chars": {"size": 40.0}},
            }})
        };
        let dir = tempfile::tempdir()?;
        let (mut session, ids) = page(
            &dir,
            &[
                ("b", None, json!({"kind": "balloon", "outline": BALLOON})),
                ("speech", Some("b"), block("text", 60.0, 40.0, 40.0, 100.0)),
                ("sound", None, block("sfx", 140.0, 30.0, 250.0, 100.0)),
            ],
        )?;
        let texts = lettered(
            &mut session,
            &[(ids[1], "HELLO THERE"), (ids[2], "BOOM!")],
            &langid!("en"),
        )?;
        let Frame::Box { fit, .. } = texts[1].frame else {
            bail!("{:?}", texts[1].frame);
        };
        assert_eq!(fit, Fit::Shrink);
        // As drawn, outlines included.
        let drawn = |id: LayerId, text: &Text| -> Result<Vec<Rect>> {
            let laid = Renderer::get()
                .layout(&session.project(), id, text)?
                .context("a layout")?;
            Ok(laid.lines)
        };
        let (speech, sound) = (drawn(ids[1], &texts[0])?, drawn(ids[2], &texts[1])?);
        assert!(
            sound
                .iter()
                .all(|a| speech.iter().all(|b| a.intersect(*b).area() == 0.0)),
            "{sound:?} against {speech:?}"
        );
        Ok(())
    }

    /// Two columns of a balloon, one too narrow for its words, are lettered one
    /// above the other near the page's size, inside the balloon.
    #[test]
    fn texts_whose_columns_are_too_narrow_stack_in_their_balloon() -> Result<()> {
        let text = |x: f64, y: f64, width: f64, height: f64| {
            json!({"kind": "block", "source": {
                "frame": {"box": {"bounds": {"x": x, "y": y, "width": width, "height": height}}},
                "direction": "vertical",
                "style": {"chars": {"size": 20.0}},
            }})
        };
        let dir = tempfile::tempdir()?;
        let (mut session, ids) = page(
            &dir,
            &[
                (
                    "b",
                    None,
                    json!({"kind": "balloon", "outline": "M20 20 L160 20 L160 220 L20 220 Z"}),
                ),
                ("short", Some("b"), text(140.0, 60.0, 16.0, 90.0)),
                ("long", Some("b"), text(30.0, 40.0, 105.0, 160.0)),
                (
                    "c",
                    None,
                    json!({"kind": "balloon", "outline": "M200 20 L380 20 L380 220 L200 220 Z"}),
                ),
                ("page", Some("c"), text(240.0, 60.0, 100.0, 120.0)),
            ],
        )?;
        let texts = lettered(
            &mut session,
            &[
                (ids[1], "PONG!"),
                (ids[2], "RIGHT! IT WAS ON THE DESK SO I TOOK IT ALONG."),
                (ids[4], "WHAT ARE YOU DOING OVER THERE WITH MY LUNCH?"),
            ],
            &langid!("en"),
        )?;
        let project = session.project();
        let size = size::drawn(&project, ids[4], &texts[2])?;
        let (short, long) = (
            size::lines(&project, ids[1], &texts[0])?,
            size::lines(&project, ids[2], &texts[1])?,
        );
        assert!(size::drawn(&project, ids[1], &texts[0])? > 0.6 * size);
        assert!(short[0].y1 <= long[0].y1, "{short:?} over {long:?}");
        let balloon = Rect::new(20.0, 20.0, 160.0, 220.0).inflate(2.0, 2.0);
        assert!((short.iter().chain(&long)).all(|line| balloon.contains_rect(*line)));
        let page = project.pages().next().context("a page")?.id;
        let kinds = [Trouble::Covered, Trouble::Small, Trouble::Large];
        assert!(super::refit(&project, page, &kinds)?.is_empty());
        Ok(())
    }

    /// A tilted sound effect whose original stood to both sides of a balloon's
    /// text moves to one side of it, in its panel.
    #[test]
    fn a_sound_effect_across_a_text_moves_off_it() -> Result<()> {
        let source = |role: &str, x: f64, y: f64, width: f64, height: f64| {
            json!({"kind": "block", "role": role, "source": {
                "frame": {"box": {"bounds": {"x": x, "y": y, "width": width, "height": height}}},
                "style": {"chars": {"size": 24.0}},
            }})
        };
        let mut across = source("sfx", 10.0, 170.0, 380.0, 60.0);
        across["source"]["transform"] =
            json!(Projection::from(Affine::rotate_about(-0.3, (200.0, 200.0))));
        let dir = tempfile::tempdir()?;
        let (mut session, ids) = page(
            &dir,
            &[
                (
                    "panel",
                    None,
                    json!({"kind": "panel", "outline": "M0 60 L400 60 L400 340 L0 340 Z"}),
                ),
                (
                    "b",
                    Some("panel"),
                    json!({"kind": "balloon", "outline": "M150 80 L250 80 L250 320 L150 320 Z"}),
                ),
                (
                    "speech",
                    Some("b"),
                    source("text", 180.0, 100.0, 40.0, 200.0),
                ),
                ("sound", Some("panel"), across),
            ],
        )?;
        let texts = lettered(
            &mut session,
            &[(ids[2], "I AM VERY SORRY FOR THIS"), (ids[3], "BOW")],
            &langid!("en"),
        )?;
        // As drawn, outlines included.
        let drawn = |id: LayerId, text: &Text| -> Result<Vec<Rect>> {
            let laid = Renderer::get()
                .layout(&session.project(), id, text)?
                .context("a layout")?;
            Ok(size::onto(&laid.lines, text.transform, Vec2::ZERO))
        };
        let (speech, sound) = (drawn(ids[2], &texts[0])?, drawn(ids[3], &texts[1])?);
        assert!(
            (sound.iter()).all(|a| speech.iter().all(|b| !a.overlaps(*b))),
            "{sound:?} against {speech:?}"
        );
        let panel = Rect::new(0.0, 60.0, 400.0, 340.0);
        assert!(sound.iter().all(|line| panel.contains_rect(*line)));
        Ok(())
    }

    #[test]
    fn a_free_text_widens_in_its_panel_and_off_a_balloon() -> Result<()> {
        // Beside a roomy text, and another in the balloon, a column that holds
        // no word at its size of 20,
        // with its panel's edge 30 to its left and a balloon 20 to its right;
        // and one written over a balloon's edge, 20 off the balloon's text.
        let dir = tempfile::tempdir()?;
        let text = |x: f64, y: f64, width: f64| {
            json!({"kind": "block", "source": {
                "frame": {"box": {"bounds": {"x": x, "y": y, "width": width, "height": 120.0}}},
                "direction": "vertical",
                "style": {"chars": {"size": 20.0}},
            }})
        };
        let (mut session, ids) = page(
            &dir,
            &[
                ("roomy", None, text(0.0, 220.0, 120.0)),
                (
                    "panel",
                    None,
                    json!({"kind": "panel", "outline": "M150 200 L400 200 L400 400 L150 400 Z"}),
                ),
                ("column", Some("panel"), text(180.0, 220.0, 30.0)),
                (
                    "b",
                    Some("panel"),
                    json!({"kind": "balloon", "outline": "M230 200 L400 200 L400 400 L230 400 Z"}),
                ),
                ("other", Some("b"), text(255.0, 220.0, 120.0)),
                (
                    "c",
                    None,
                    json!({"kind": "balloon", "outline": "M110 0 L300 0 L300 100 L110 100 Z"}),
                ),
                ("inside", Some("c"), text(150.0, 20.0, 60.0)),
                ("across", None, text(100.0, 20.0, 30.0)),
            ],
        )?;
        let texts = lettered(
            &mut session,
            &[
                (ids[0], "HO"),
                (ids[4], "HO"),
                (ids[2], "INCREDIBLE"),
                (ids[7], "INCREDIBLE"),
            ],
            &langid!("en"),
        )?;
        let bounds = |text: &Text| match text.frame {
            Frame::Box { bounds, .. } => Ok(Rect::from(bounds)),
            _ => bail!("{:?}", text.frame),
        };
        assert_eq!(bounds(&texts[0])?, Rect::new(0.0, 220.0, 120.0, 340.0));
        // 5 off its panel's edge and the balloon.
        let widened = bounds(&texts[2])?;
        assert!((widened.x1 - 225.0).abs() < 0.01, "{widened:?}");
        assert!((widened.x0 - 155.0).abs() < 0.01, "{widened:?}");
        assert_eq!((widened.y0, widened.y1), (220.0, 340.0));
        // And 5 off the text in the balloon it lies across, two and a half
        // times as wide.
        let widened = bounds(&texts[3])?;
        assert!((widened.x1 - 145.0).abs() < 0.01, "{widened:?}");
        assert!((widened.x0 - 70.0).abs() < 0.01, "{widened:?}");
        Ok(())
    }

    #[test]
    fn a_frame_widens_before_its_word_hyphenates_and_a_sound_effect_s_to_its_source_s_size()
    -> Result<()> {
        let block = |role: &str, y: f64, width: f64, height: f64, size: f64| {
            json!({"kind": "block", "role": role, "source": {
                "frame": {"box": {"bounds": {"x": 150.0, "y": y, "width": width, "height": height}}},
                "direction": "vertical",
                "style": {"chars": {"size": size}},
            }})
        };
        let dir = tempfile::tempdir()?;
        let (mut session, ids) = page(
            &dir,
            &[
                ("long", None, block("text", 0.0, 110.0, 190.0, 20.0)),
                ("broad", None, block("text", 200.0, 190.0, 90.0, 20.0)),
                ("sound", None, block("sfx", 300.0, 20.0, 80.0, 16.0)),
            ],
        )?;
        let texts = lettered(
            &mut session,
            &[
                (ids[0], "COMMUNICATION"),
                (ids[1], "COMMUNICATION"),
                (ids[2], "SURI"),
            ],
            &langid!("en"),
        )?;
        let long = Renderer::get()
            .layout(&session.project(), ids[0], &texts[0])?
            .context("a layout")?;
        assert!(long.hyphens.is_empty() && long.scale >= 0.999, "{long:?}");
        assert_eq!(texts[2].style.chars.size, Some(16.0));
        assert!(size::drawn(&session.project(), ids[2], &texts[2])? >= 15.9);
        Ok(())
    }

    #[test]
    fn a_tall_room_sets_words_abreast_no_smaller_than_the_page() -> Result<()> {
        // Two low balloons hold the page at about its source's size.
        let dir = tempfile::tempdir()?;
        let text = |x: f64, y: f64, width: f64, height: f64| {
            json!({"kind": "block", "source": {
                "frame": {"box": {"bounds": {"x": x, "y": y, "width": width, "height": height}}},
                "direction": "vertical",
                "style": {"chars": {"size": 20.0}},
            }})
        };
        let (mut session, ids) = page(
            &dir,
            &[
                ("free", None, text(40.0, 80.0, 50.0, 300.0)),
                (
                    "b",
                    None,
                    json!({"kind": "balloon", "outline": "M150 60 L270 60 L270 390 L150 390 Z"}),
                ),
                ("inside", Some("b"), text(190.0, 80.0, 40.0, 300.0)),
                (
                    "c",
                    None,
                    json!({"kind": "balloon", "outline": "M280 60 L390 60 L390 110 L280 110 Z"}),
                ),
                ("low", Some("c"), text(320.0, 65.0, 30.0, 40.0)),
                (
                    "d",
                    None,
                    json!({"kind": "balloon", "outline": "M280 200 L390 200 L390 250 L280 250 Z"}),
                ),
                ("lower", Some("d"), text(320.0, 205.0, 30.0, 40.0)),
            ],
        )?;
        let words = "WE GO TO THE SEA IN THE SUN";
        let texts = lettered(
            &mut session,
            &[
                (ids[0], words),
                (ids[2], words),
                (ids[4], "SPLENDID"),
                (ids[6], "SPLENDID"),
            ],
            &langid!("en"),
        )?;
        let project = session.project();
        for (text, id, balloon) in [(&texts[0], ids[0], None), (&texts[1], ids[2], Some(ids[1]))] {
            assert!(!size::column(&project, id, text, balloon)?, "{text:?}");
            assert!(size::drawn(&project, id, text)? >= 15.0, "{text:?}");
        }
        // One left a column is placed again when columns are what's looked for.
        let bounds = json!({"x": 40.0, "y": 80.0, "width": 50.0, "height": 300.0});
        session.apply(Edit {
            label: "test".to_owned(),
            ops: vec![Op::UpdateLayer {
                layer: ids[0].into(),
                patch: json!({"translation": {"frame": {"box": {"bounds": bounds, "fit": "best"}}}}),
            }],
        })?;
        let project = session.project();
        let page = project.pages().next().context("a page")?.id;
        let others = [Trouble::Covered, Trouble::Small, Trouble::Large];
        assert!(super::refit(&project, page, &others)?.is_empty());
        let placed = super::refit(&project, page, &[Trouble::Column])?;
        assert!(placed.iter().any(|(id, _)| *id == ids[0]), "{placed:?}");
        Ok(())
    }
}
