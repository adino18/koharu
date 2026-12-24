//! The stages, each an async function over a task's pages that reads top to
//! bottom: CPU work on blocking threads, the model on the GPU thread through
//! `Task::inference`, and each page's result written as one undo step, so the
//! GPU goes on while a page is read or written. Only each stage knows its
//! models; the scheduler sees a stage through `key`.

pub(crate) mod detect;
pub(crate) mod inpaint;
pub(crate) mod recognize;
pub(crate) mod translate;

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};

use anyhow::anyhow;
use image::{DynamicImage, GrayImage, Luma, RgbaImage, imageops};
use koharu_renderer::Renderer;
use koharu_scene::{
    Block, Content, Edit, LayerId, Op, PageId, Project, Rect, Session, Tile, Tiles,
};
use kurbo::{BezPath, ParamCurve as _};
use parking_lot::Mutex;
use petgraph::stable_graph::NodeIndex;
use serde_json::{Value, json};
use strum::VariantArray;
use tokio::sync::{OwnedMutexGuard, oneshot};
use tokio_util::sync::CancellationToken;
use tracing::info_span;

use crate::{
    Event, PipelineConfig, RunId, Stage,
    event::Events,
    gpu::{Gpu, Key, Models, Turn},
    scheduler::Priority,
};

/// A page of a run that a task works on.
#[derive(Clone)]
pub(crate) struct Member {
    pub(crate) run: RunId,
    pub(crate) job: NodeIndex,
    pub(crate) page: PageId,
    /// The page's place in its run, from 0, which traces name it by.
    pub(crate) index: usize,
    /// The blocks a run on blocks works on; every block of the page when
    /// `None`.
    pub(crate) blocks: Option<Arc<[LayerId]>>,
    pub(crate) session: Arc<Mutex<Session>>,
    pub(crate) cancel: CancellationToken,
    /// Whether the app was told the stage started on the page, which it's
    /// told once, however many turns the stage takes.
    pub(crate) started: Arc<AtomicBool>,
}

impl Member {
    /// The page's scan, decoded, or the region of it the page shows, with the
    /// repairs its bottom raster holds, or a mark cleared from it would be
    /// detected, read, and brought back by a clean-up again; and the project
    /// it was read from. `None` when the page is gone or has no scan. Each
    /// stage reads the page's scan, so it decodes once for all of them, and
    /// only a page with repairs has a copy of its own made.
    pub(crate) fn scan(&self) -> anyhow::Result<Option<(Project, Arc<DynamicImage>)>> {
        let (project, background, repairs) = {
            let session = self.session.lock();
            let project = session.project();
            let Ok(page) = project.page(self.page) else {
                return Ok(None);
            };
            let Some(background) = page.background else {
                return Ok(None);
            };
            let repairs = page
                .bottom_raster()
                .filter(|&raster| project.painted(raster))
                .map(|raster| session.tiles(raster, None))
                .transpose()?;
            (project, background, repairs)
        };
        let read = || Ok(self.session.lock().file(&background.file)?);
        let _span = info_span!("decode").entered();
        let decoded = Renderer::get().decoded(background.file, read)?;
        let scan = match background.region {
            // A long strip's pages share its decoding, as they're drawn.
            Some(_) => Arc::new(background.crop(&decoded)),
            None => decoded,
        };
        let scan = match repairs {
            Some(repairs) => Arc::new(repaired(&scan, repairs)),
            None => scan,
        };
        Ok(Some((project, scan)))
    }

    /// The blocks of `project`'s page the task works on, in reading order,
    /// but those locked or in a locked layer, which a run leaves as they are.
    pub(crate) fn blocks<'p>(&self, project: &'p Project) -> Vec<(LayerId, &'p Block)> {
        let mut blocks = project.blocks(self.page).unwrap_or_default();
        blocks.retain(|(id, _)| project.locked_at(*id).is_none());
        if let Some(only) = &self.blocks {
            blocks.retain(|(id, _)| only.contains(id));
        }
        blocks
    }

    /// Applies the ops `write` makes of the session as it is then, whose
    /// project a layer removed meanwhile isn't in, as one undo step named for
    /// `stage`; nothing once the run stopped.
    pub(crate) async fn apply(
        &self,
        stage: Stage,
        write: impl FnOnce(&Session) -> anyhow::Result<Vec<Op>> + Send + 'static,
    ) -> anyhow::Result<()> {
        let member = self.clone();
        tokio::task::spawn_blocking(move || {
            let _span = info_span!("write", %stage, page = member.index + 1).entered();
            let mut session = member.session.lock();
            if member.cancel.is_cancelled() {
                return Ok(());
            }
            let ops = write(&session)?;
            if !ops.is_empty() {
                session.apply(Edit {
                    label: stage.to_string(),
                    ops,
                })?;
            }
            Ok(())
        })
        .await?
    }
}

/// `scan` with `repairs`, its page's bottom raster, over it.
fn repaired(scan: &DynamicImage, repairs: Tiles) -> DynamicImage {
    let mut image = scan.to_rgba8();
    let (size, offset) = (i64::from(Tile::SIZE), repairs.offset);
    for tile in repairs.tiles {
        let left = i64::from(tile.x) * size + i64::from(offset.x);
        let top = i64::from(tile.y) * size + i64::from(offset.y);
        let pixels = RgbaImage::from_raw(Tile::SIZE, Tile::SIZE, tile.pixels)
            .expect("a raster's tile is a tile of RGBA");
        imageops::overlay(&mut image, &pixels, left, top);
    }
    DynamicImage::ImageRgba8(image)
}

/// Block `id` as `project` holds it when a stage writes, if it's still there
/// and neither it nor a layer it's in is locked: a lock can come on while the
/// stage runs, and the scene refuses a page's whole edit for one locked write.
pub(crate) fn writable(project: &Project, id: LayerId) -> Option<&Block> {
    if project.locked_at(id).is_some() {
        return None;
    }
    match &project.layer(id).ok()?.content {
        Content::Block(block) => Some(block),
        _ => None,
    }
}

/// A stage on one or more pages at once, recognition's on several, and what
/// it reaches: the GPU at its place in line, and the events.
pub(crate) struct Task {
    pub(crate) stage: Stage,
    pub(crate) members: Vec<Member>,
    pub(crate) priority: Priority,
    pub(crate) gpu: Gpu,
    pub(crate) events: Events,
}

/// A stage's failure on one page alone, which its run goes past.
#[derive(Debug, thiserror::Error)]
#[error(transparent)]
pub(crate) struct Failed(pub(crate) anyhow::Error);

/// A stage's end once its run stopped, which isn't a failure.
#[derive(Debug, thiserror::Error)]
#[error("the run stopped")]
pub(crate) struct Stopped;

impl Task {
    /// `work` on the GPU thread at the task's place in line, with `members`
    /// started then, on their first turn. A stopped run's work is dropped
    /// unrun, and a panicking model fails its run rather than the thread every
    /// model is on.
    pub(crate) async fn inference<T: Send + 'static>(
        &self,
        members: &[&Member],
        work: impl FnOnce(&mut Models) -> anyhow::Result<T> + Send + 'static,
    ) -> anyhow::Result<T> {
        let stage = self.stage;
        let cancels: Vec<CancellationToken> = members.iter().map(|m| m.cancel.clone()).collect();
        let started = self.started_events(members);
        let pages: Vec<usize> = members.iter().map(|member| member.index + 1).collect();
        let events = self.events.clone();
        let queued = Instant::now();
        let (sender, receiver) = oneshot::channel();
        self.gpu.run(Turn::Stage(self.priority), move |models| {
            if cancels.iter().all(CancellationToken::is_cancelled) {
                return;
            }
            let _span =
                info_span!("inference", %stage, ?pages, waited = ?queued.elapsed()).entered();
            for event in started {
                events.send(event);
            }
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(models)))
                .unwrap_or_else(|panic| {
                    let message = panic
                        .downcast_ref::<&str>()
                        .map(|message| (*message).to_owned())
                        .or_else(|| panic.downcast_ref::<String>().cloned())
                        .unwrap_or_default();
                    Err(anyhow!("the model panicked: {message}"))
                });
            let _ = sender.send(result);
        });
        receiver.await.map_err(|_| Stopped)?
    }

    /// Tells the app `members` started, for a stage that doesn't wait for the
    /// GPU.
    pub(crate) fn started(&self, members: &[&Member]) {
        for event in self.started_events(members) {
            self.events.send(event);
        }
    }

    /// The Started events of `members` not yet started, which are then.
    fn started_events(&self, members: &[&Member]) -> Vec<Event> {
        members
            .iter()
            .filter(|member| !member.started.swap(true, Ordering::Relaxed))
            .map(|member| Event::Started {
                run: member.run,
                page: member.page,
                stage: self.stage,
            })
            .collect()
    }
}

/// What a stage needs besides its pages: the run's settings, its painted
/// areas, and for a translation, its project's conversation.
pub(crate) struct Inputs {
    pub(crate) config: Arc<PipelineConfig>,
    pub(crate) areas: Option<Arc<inpaint::AreaWork>>,
    pub(crate) conversation: Option<OwnedMutexGuard<translate::Conversation>>,
}

/// Runs `task`'s stage; a stopped run's end isn't a failure.
pub(crate) async fn run(task: Task, inputs: Inputs) -> anyhow::Result<()> {
    let config = &inputs.config;
    let result = match task.stage {
        Stage::Detect => detect::detect(&task, config).await,
        Stage::Recognize => recognize::recognize(&task, config).await,
        Stage::Inpaint => inpaint::inpaint(&task, config, inputs.areas).await,
        Stage::Translate => {
            let conversation = inputs
                .conversation
                .expect("a translation holds its conversation");
            translate::translate(&task, config, conversation).await
        }
    };
    match result {
        Err(error) if error.is::<Stopped>() => Ok(()),
        result => result,
    }
}

/// The model of Koharu's that `config` has `stage` load; `None` for a hosted
/// translation, which loads none and doesn't wait for the GPU.
pub(crate) fn key(stage: Stage, config: &PipelineConfig) -> Option<Key> {
    let name = match stage {
        Stage::Detect => {
            let detector = &config.detector;
            // With the font model, it's another load.
            match detector.style {
                true => format!("{} reading styles", detector.model),
                false => detector.model.to_string(),
            }
        }
        Stage::Recognize => config.recognizer.model.to_string(),
        Stage::Inpaint => config.inpainter.model.to_string(),
        Stage::Translate => {
            let translator = &config.translator;
            // A `vendor/model` reference: koharu-llm runs only its own
            // vendor's models in this process.
            let (vendor, _) = translator.model.split_once('/')?;
            if vendor != koharu_llm::KOHARU {
                return None;
            }
            // With its projector, it's another load.
            match translator.vision {
                true => format!("{} reading images", translator.model),
                false => translator.model.clone(),
            }
        }
    };
    Some(Key { stage, name })
}

/// Every model of Koharu's that `config` chooses, which a switch of settings
/// keeps.
pub(crate) fn chosen(config: &PipelineConfig) -> impl Iterator<Item = Key> + '_ {
    Stage::VARIANTS
        .iter()
        .filter_map(|&stage| key(stage, config))
}

/// A model's record of what it did, in C2PA's vocabulary.
pub(crate) fn action(action: &str, model: &str, parameters: Option<Value>) -> Value {
    let mut value = json!({
        "action": action,
        "softwareAgent": {"name": model, "version": env!("CARGO_PKG_VERSION")},
        "digitalSourceType": "http://cv.iptc.org/newscodes/digitalsourcetype/trainedAlgorithmicMedia",
    });
    if let Some(parameters) = parameters {
        value["parameters"] = parameters;
    }
    value
}

/// The pixels of `rect` whose centres `outline` holds, as `Shape::contains`
/// tells them, a row at a time.
pub(crate) fn held(outline: &BezPath, rect: Rect) -> GrayImage {
    let mut lines = BezPath::new();
    kurbo::flatten(outline, 0.1, |element| lines.push(element));
    // Where the outline crosses each row's middle, and which way.
    let mut crossings = vec![Vec::new(); rect.height as usize];
    let row = |y: f64| (y - f64::from(rect.y) - 0.5).ceil().max(0.0) as usize;
    for line in lines.segments() {
        let (start, end) = (line.start(), line.end());
        let (top, bottom, way) = match start.y < end.y {
            true => (start, end, 1),
            false => (end, start, -1),
        };
        for at in row(top.y)..row(bottom.y).min(crossings.len()) {
            let y = f64::from(rect.y) + at as f64 + 0.5;
            let x = top.x + (bottom.x - top.x) * (y - top.y) / (bottom.y - top.y);
            crossings[at].push((x - f64::from(rect.x), way));
        }
    }
    let mut pixels = GrayImage::new(rect.width, rect.height);
    for (y, crossings) in crossings.iter_mut().enumerate() {
        crossings.sort_by(|(left, _), (right, _)| left.total_cmp(right));
        let mut winding = 0;
        for pair in crossings.windows(2) {
            winding += pair[0].1;
            if winding != 0 {
                let column = |x: f64| ((x - 0.5).ceil().max(0.0) as u32).min(rect.width);
                for x in column(pair[0].0)..column(pair[1].0) {
                    pixels.put_pixel(x, y as u32, Luma([255]));
                }
            }
        }
    }
    pixels
}

#[cfg(test)]
mod tests {
    use koharu_scene::Hash;

    use super::*;

    /// A repair painted on the bottom raster is in what every stage reads,
    /// blended where it's thin and cut at the page's edge, and a page without
    /// one shares the scan's decoding.
    #[test]
    fn the_scan_holds_its_repairs() -> anyhow::Result<()> {
        let mut file = std::io::Cursor::new(Vec::new());
        GrayImage::from_pixel(100, 80, Luma([100])).write_to(&mut file, image::ImageFormat::Png)?;
        let file = file.into_inner();
        let dir = tempfile::tempdir()?;
        let mut session =
            Session::create(dir.path().join("test.khr"), koharu_scene::Meta::default())?;
        let background = Hash::of(&file);
        let mut ops = vec![Op::AddFile { bytes: file }];
        ops.extend(serde_json::from_value::<Vec<Op>>(json!([
            {"op": "add_page", "id": "$p", "index": 0, "background": background},
        ]))?);
        let label = || "test".to_owned();
        let page = session
            .apply(Edit {
                label: label(),
                ops,
            })?
            .pages
            .added[0];
        let member = Member {
            run: RunId(0),
            job: NodeIndex::new(0),
            page,
            index: 0,
            blocks: None,
            session: Arc::new(Mutex::new(session)),
            cancel: CancellationToken::new(),
            started: Default::default(),
        };
        let scan = || Ok::<_, anyhow::Error>(member.scan()?.expect("a scan").1);
        assert!(Arc::ptr_eq(&scan()?, &scan()?));

        // Two pixels at the raster's own corner, and one past the page.
        let pixels = [
            [200, 0, 0, 255],
            [200, 200, 200, 128],
            [0; 4],
            [9, 9, 9, 255],
        ]
        .concat();
        let ops = serde_json::from_value(json!([
            {"op": "add_layer", "id": "$r", "page": page, "index": 0,
                "layer": {"kind": "raster", "offset": {"x": 98, "y": 10}}},
            {"op": "write_pixels", "layer": "$r", "rect": {"x": -1, "y": 0, "width": 4, "height": 1},
                "pixels": pixels},
        ]))?;
        member.session.lock().apply(Edit {
            label: label(),
            ops,
        })?;
        let repaired = scan()?.to_rgb8();
        assert_eq!(repaired.dimensions(), (100, 80));
        assert_eq!(repaired.get_pixel(97, 10).0, [200, 0, 0]);
        assert!(repaired.get_pixel(98, 10).0[0].abs_diff(150) <= 1);
        assert_eq!(repaired.get_pixel(99, 10).0, [100; 3]);
        assert_eq!(repaired.get_pixel(97, 11).0, [100; 3]);
        Ok(())
    }
}
