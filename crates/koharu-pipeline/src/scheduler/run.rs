//! A run: what it works on, and its graph of jobs, a page's stage each, with
//! an edge for what each needs: detection before the page's other stages,
//! recognition before translation, and each page's translation before the
//! next page's. A job is ready when nothing points at it, and a finished job
//! leaves the graph.

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use koharu_runtime::{Awake, keep_awake};
use koharu_scene::{Content, LayerId, Page, PageId, Project, ProjectId, Rect, Session};
use parking_lot::Mutex;
use petgraph::stable_graph::{NodeIndex, StableDiGraph};
use strum::VariantArray as _;
use tokio_util::sync::CancellationToken;

use super::Mode;
use crate::{
    Error, PipelineConfig, Result, RunId, Stage, Target,
    stages::{detect, inpaint::AreaWork, translate},
};

pub(crate) struct Run {
    pub(super) id: RunId,
    pub(super) mode: Mode,
    pub(super) session: Arc<Mutex<Session>>,
    pub(super) project: ProjectId,
    pub(super) config: Arc<PipelineConfig>,
    pub(super) area: Option<Arc<AreaWork>>,
    pub(super) graph: StableDiGraph<Job, ()>,
    pub(super) cancel: CancellationToken,
    _awake: Awake,
}

pub(super) struct Job {
    pub(super) page: PageId,
    /// The page's place in the run.
    pub(super) index: usize,
    pub(super) stage: Stage,
    pub(super) blocks: Option<Arc<[LayerId]>>,
    pub(super) running: bool,
}

/// What a run works on: its pages in order, each with the blocks it's
/// limited to.
pub(crate) struct Plan {
    mode: Mode,
    pages: Vec<(PageId, Option<Arc<[LayerId]>>)>,
    area: Option<Arc<AreaWork>>,
}

impl Plan {
    /// How many pages it works on.
    pub(crate) fn pages(&self) -> usize {
        self.pages.len()
    }

    /// What a run of `stages` on `target` works on, or why it can't run.
    pub(crate) fn new(
        project: &Project,
        target: &Target,
        stages: &BTreeSet<Stage>,
    ) -> Result<Self> {
        if stages.is_empty() {
            return Err(Error::invalid("a run needs a stage"));
        }
        let pages = |pages: Vec<PageId>| Self {
            mode: Mode::Batch,
            pages: pages.into_iter().map(|page| (page, None)).collect(),
            area: None,
        };
        Ok(match target {
            Target::Project => pages(project.pages().map(|page| page.id).collect()),
            Target::Pages(chosen) => {
                for page in chosen {
                    project.page(*page)?;
                }
                pages(
                    project
                        .pages()
                        .map(|page| page.id)
                        .filter(|page| chosen.contains(page))
                        .collect(),
                )
            }
            Target::Blocks(blocks) => {
                if stages.contains(&Stage::Detect) {
                    return Err(Error::invalid("detection doesn't run on blocks"));
                }
                let mut held = BTreeMap::<PageId, Vec<LayerId>>::new();
                for &block in blocks {
                    let page = match project.layer(block).map(|layer| &layer.content) {
                        Ok(Content::Block(_)) => project.parent(block)?.0.id,
                        _ => return Err(Error::invalid(format!("layer {block} isn't a block"))),
                    };
                    held.entry(page).or_default().push(block);
                }
                Self {
                    mode: Mode::Interactive,
                    pages: project
                        .pages()
                        .filter_map(|page| Some((page.id, Some(held.remove(&page.id)?.into()))))
                        .collect(),
                    area: None,
                }
            }
            Target::Area {
                page,
                area,
                prompt,
                onto,
            } => {
                if stages.iter().ne([Stage::Inpaint].iter()) {
                    return Err(Error::invalid("an area takes inpainting only"));
                }
                project.page(*page)?;
                if area.pixels.len() != area.rect.width as usize * area.rect.height as usize {
                    return Err(Error::invalid(format!(
                        "the area has {} pixels for a {}×{} rectangle",
                        area.pixels.len(),
                        area.rect.width,
                        area.rect.height
                    )));
                }
                let prompt = prompt
                    .as_deref()
                    .map(str::trim)
                    .filter(|prompt| !prompt.is_empty());
                Self {
                    mode: Mode::Interactive,
                    pages: vec![(*page, None)],
                    area: Some(Arc::new(AreaWork {
                        area: area.clone(),
                        prompt: prompt.map(str::to_owned),
                        onto: *onto,
                    })),
                }
            }
        })
    }
}

/// A page's stages to run, each with the blocks it's limited to.
type Stages = BTreeMap<Stage, Option<Arc<[LayerId]>>>;

/// Each page's stages with something left to do with `config`; none for a
/// finished page.
pub fn stages_left(
    project: &Project,
    config: &PipelineConfig,
) -> Result<BTreeMap<PageId, BTreeSet<Stage>>> {
    let every = Stage::VARIANTS.iter().copied().collect();
    project
        .pages()
        .map(|page| {
            let left = left(project, page, &every, config)?;
            Ok((page.id, left.into_keys().collect()))
        })
        .collect()
}

/// Those of `stages` that `page` still needs, each with the blocks missing its
/// result. A block a stage can do nothing for misses nothing, or it would be
/// left for good. A page detection is still to run on needs every later stage
/// too, on whatever blocks it finds, and a block still to be read is still to
/// be translated.
fn left(
    project: &Project,
    page: &Page,
    stages: &BTreeSet<Stage>,
    config: &PipelineConfig,
) -> Result<Stages> {
    let layers = project.layers_of(page.id)?;
    // Every stage but translation reads the scan.
    let scanned = page.background.is_some();
    let detected = layers.iter().any(|layer| detect::is_part(layer));
    if stages.contains(&Stage::Detect) && scanned && !detected {
        return Ok(stages.iter().map(|&stage| (stage, None)).collect());
    }
    let blocks: Vec<_> = layers
        .into_iter()
        .filter_map(|layer| match &layer.content {
            Content::Block(block) => Some((layer, block)),
            _ => None,
        })
        .filter(|(layer, _)| project.locked_at(layer.id).is_none())
        .collect();
    let mut left = Stages::new();
    let mut unread = BTreeSet::<LayerId>::new();
    for &stage in stages {
        let missing: Vec<LayerId> = blocks
            .iter()
            .filter(|(layer, block)| {
                let blank = block.source.content.text().trim().is_empty();
                match stage {
                    Stage::Detect => false,
                    Stage::Recognize => {
                        // Lettering read as nothing has only the record of it.
                        let read = (layer.attributes.get("c2pa"))
                            .is_some_and(|actions| actions.contains_key("ocr"));
                        let framed = block.source.bounds().is_some_and(|bounds| {
                            Rect::covering(bounds, page.size.width, page.size.height).is_some()
                        });
                        scanned && blank && !read && framed
                    }
                    Stage::Inpaint => {
                        scanned
                            && !block.cleanup.locked
                            && project.painted(block.mask.id)
                            && !project.painted(block.cleanup.id)
                    }
                    Stage::Translate => {
                        (!blank || unread.contains(&layer.id))
                            && !translate::done(layer, block, &config.translator.target)
                    }
                }
            })
            .map(|(layer, _)| layer.id)
            .collect();
        if stage == Stage::Recognize {
            unread.extend(&missing);
        }
        if !missing.is_empty() {
            left.insert(stage, Some(missing.into()));
        }
    }
    Ok(left)
}

impl Run {
    pub(crate) fn new(
        id: RunId,
        session: Arc<Mutex<Session>>,
        project: ProjectId,
        config: PipelineConfig,
        plan: Plan,
        stages: &BTreeSet<Stage>,
    ) -> Self {
        let mut graph = StableDiGraph::new();
        let mut translated = None;
        for (index, (page, blocks)) in plan.pages.into_iter().enumerate() {
            let jobs: BTreeMap<Stage, NodeIndex> = stages
                .iter()
                .map(|&stage| {
                    let job = Job {
                        page,
                        index,
                        stage,
                        blocks: blocks.clone(),
                        running: false,
                    };
                    (stage, graph.add_node(job))
                })
                .collect();
            if let Some(&detect) = jobs.get(&Stage::Detect) {
                for (_, &job) in jobs.range(Stage::Recognize..) {
                    graph.add_edge(detect, job, ());
                }
            }
            if let Some(&translate) = jobs.get(&Stage::Translate) {
                if let Some(&recognize) = jobs.get(&Stage::Recognize) {
                    graph.add_edge(recognize, translate, ());
                }
                if let Some(before) = translated.replace(translate) {
                    graph.add_edge(before, translate, ());
                }
            }
        }
        Self {
            id,
            mode: plan.mode,
            session,
            project,
            config: Arc::new(config),
            area: plan.area,
            graph,
            cancel: CancellationToken::new(),
            _awake: keep_awake(),
        }
    }
}

#[cfg(test)]
mod tests {
    use icu_locale_core::{LanguageIdentifier, langid};
    use koharu_scene::{Created, Edit, Hash, Op};
    use petgraph::Direction::Incoming;
    use serde_json::{Value, json};

    use super::*;
    use crate::{Area, Onto};

    /// A project of two pages, the second holding one block, in a folder
    /// removed with it.
    fn project() -> anyhow::Result<(tempfile::TempDir, Session, PageId, LayerId)> {
        let dir = tempfile::tempdir()?;
        let mut session =
            Session::create(dir.path().join("test.khr"), koharu_scene::Meta::default())?;
        let ops = [
            json!({"op": "add_page", "index": 0, "size": {"width": 100, "height": 100}}),
            json!({"op": "add_page", "id": "$p", "index": 1, "size": {"width": 100, "height": 100}}),
            json!({"op": "add_layer", "page": "$p", "index": 0, "layer": {"kind": "block", "source": {}}}),
        ];
        let change = session.apply(Edit {
            label: "test".to_owned(),
            ops: ops
                .into_iter()
                .map(serde_json::from_value)
                .collect::<Result<_, _>>()?,
        })?;
        let Some(Created::Layer { id: block, .. }) = change.created.get(2).cloned() else {
            anyhow::bail!("no block");
        };
        let page = session
            .project()
            .pages()
            .nth(1)
            .map(|page| page.id)
            .expect("a page");
        Ok((dir, session, page, block))
    }

    fn stages(stages: &[Stage]) -> BTreeSet<Stage> {
        stages.iter().copied().collect()
    }

    #[test]
    fn a_target_refuses_stages_that_dont_run_on_it() -> anyhow::Result<()> {
        let (_dir, session, page, block) = project()?;
        let project = session.project();
        let blocks = Target::Blocks(vec![block]);
        assert!(Plan::new(&project, &blocks, &stages(&[Stage::Detect])).is_err());
        let found = Plan::new(&project, &blocks, &stages(&[Stage::Recognize]))?;
        assert_eq!(found.pages.len(), 1);
        assert_eq!(found.pages[0].0, page);

        let area = Target::Area {
            page,
            area: Area {
                rect: Rect {
                    x: 0,
                    y: 0,
                    width: 2,
                    height: 1,
                },
                pixels: vec![255, 0],
            },
            prompt: None,
            onto: Onto::New,
        };
        assert!(Plan::new(&project, &area, &stages(&[Stage::Translate])).is_err());
        assert!(Plan::new(&project, &area, &stages(&[Stage::Inpaint])).is_ok());
        Ok(())
    }

    /// The ready jobs' pages and stages, as the scheduler sees them.
    fn ready(run: &Run) -> Vec<(usize, Stage)> {
        let mut ready: Vec<(usize, Stage)> = run
            .graph
            .externals(Incoming)
            .map(|job| (run.graph[job].index, run.graph[job].stage))
            .collect();
        ready.sort();
        ready
    }

    fn finish(run: &mut Run, index: usize, stage: Stage) {
        let job = run
            .graph
            .node_indices()
            .find(|&job| run.graph[job].index == index && run.graph[job].stage == stage)
            .expect("the job");
        run.graph.remove_node(job);
    }

    #[test]
    fn a_page_waits_for_detection_and_translation_for_the_page_before() -> anyhow::Result<()> {
        let (_dir, session, ..) = project()?;
        let project = session.project();
        let stages = stages(&[Stage::Detect, Stage::Recognize, Stage::Translate]);
        let plan = Plan::new(&project, &Target::Project, &stages)?;
        let mut run = Run::new(
            RunId(0),
            Arc::new(Mutex::new(session)),
            project.id(),
            PipelineConfig::default(),
            plan,
            &stages,
        );
        assert_eq!(ready(&run), [(0, Stage::Detect), (1, Stage::Detect)]);
        finish(&mut run, 1, Stage::Detect);
        finish(&mut run, 1, Stage::Recognize);
        assert_eq!(ready(&run), [(0, Stage::Detect)]);
        finish(&mut run, 0, Stage::Detect);
        finish(&mut run, 0, Stage::Recognize);
        assert_eq!(ready(&run), [(0, Stage::Translate)]);
        finish(&mut run, 0, Stage::Translate);
        assert_eq!(ready(&run), [(1, Stage::Translate)]);
        Ok(())
    }

    /// Scanned pages, `$p0` on, each with the layers `ops` add.
    fn scanned(pages: usize, ops: Value) -> anyhow::Result<(tempfile::TempDir, Session)> {
        let mut scan = std::io::Cursor::new(Vec::new());
        image::GrayImage::new(100, 100).write_to(&mut scan, image::ImageFormat::Png)?;
        let scan = scan.into_inner();
        let background = Hash::of(&scan);
        let mut all = vec![Op::AddFile { bytes: scan }];
        for index in 0..pages {
            all.push(serde_json::from_value(json!({
                "op": "add_page", "id": format!("$p{index}"), "index": index, "background": background,
            }))?);
        }
        all.extend(serde_json::from_value::<Vec<Op>>(ops)?);
        let dir = tempfile::tempdir()?;
        let mut session =
            Session::create(dir.path().join("test.khr"), koharu_scene::Meta::default())?;
        session.apply(Edit {
            label: "test".to_owned(),
            ops: all,
        })?;
        Ok((dir, session))
    }

    /// The op adding a block named `name`, labelled so too, with `source` as
    /// its text.
    fn block(page: &str, name: &str, source: &str, more: Value) -> Value {
        let mut layer = json!({"kind": "block", "name": name, "source": {
            "content": source,
            "frame": {"box": {"bounds": {"x": 10.0, "y": 10.0, "width": 20.0, "height": 40.0}}},
        }});
        for (key, value) in more.as_object().expect("the layer's other values") {
            layer[key] = value.clone();
        }
        json!({"op": "add_layer", "id": format!("${name}"), "page": page, "index": 0, "layer": layer})
    }

    /// The op painting a pixel of `picture`.
    fn paint(picture: &str) -> Value {
        let bytes = if picture.ends_with("mask") { 1 } else { 4 };
        json!({"op": "write_pixels", "layer": picture, "pixels": vec![255u8; bytes],
            "rect": {"x": 10, "y": 10, "width": 1, "height": 1}})
    }

    fn translation(text: &str, language: &str) -> Value {
        json!({"translation": {"content": text, "language": language}})
    }

    /// Each page's stages left, translating into `target`.
    fn left_into(session: &Session, target: LanguageIdentifier) -> Result<Vec<Vec<Stage>>> {
        let project = session.project();
        let mut config = PipelineConfig::default();
        config.translator.target = target;
        let mut left = stages_left(&project, &config)?;
        let page = |page: &Page| left.remove(&page.id).into_iter().flatten().collect();
        Ok(project.pages().map(page).collect())
    }

    /// A stage is left while a block misses its result, and a finished page has
    /// none. A lock, a block without a mask, and lettering read as nothing leave
    /// nothing to do.
    #[test]
    fn a_stage_is_left_while_a_block_misses_its_result() -> anyhow::Result<()> {
        let nothing = json!({"attributes": {"c2pa": {"ocr": {}}}});
        let (_dir, session) = scanned(
            4,
            json!([
                block("$p0", "finished", "猫", translation("Cat", "en")),
                paint("$finished.mask"),
                paint("$finished.cleanup"),
                block("$p1", "drawn", "", json!({})),
                paint("$drawn.mask"),
                block("$p2", "maskless", "犬", json!({})),
                block("$p3", "nothing", "", nothing),
                block("$p3", "locked", "", json!({})),
                paint("$locked.mask"),
                {"op": "update_layer", "layer": "$locked", "patch": {"locked": true}},
            ]),
        )?;
        assert_eq!(
            left_into(&session, langid!("en"))?,
            [
                vec![],
                vec![Stage::Recognize, Stage::Inpaint, Stage::Translate],
                vec![Stage::Translate],
                vec![],
            ]
        );
        Ok(())
    }

    /// A page with no part is to be detected, though a raster lies on it, and
    /// every later stage is left with it.
    #[test]
    fn a_page_to_detect_has_every_stage_left() -> anyhow::Result<()> {
        let raster = json!([{"op": "add_layer", "page": "$p0", "index": 0,
            "layer": {"kind": "raster"}}]);
        let (_dir, session) = scanned(1, raster)?;
        assert_eq!(left_into(&session, langid!("en"))?, [Stage::VARIANTS]);
        Ok(())
    }

    /// A translation into another language than the settings' is missing, and so
    /// is a cleared one; one the user typed, whose language is undetermined,
    /// isn't.
    #[test]
    fn a_translation_is_done_in_the_settings_language_only() -> anyhow::Result<()> {
        let (_dir, session) = scanned(
            3,
            json!([
                block("$p0", "english", "猫", translation("Cat", "en")),
                block("$p1", "typed", "猫", translation("Cat", "und")),
                block("$p2", "cleared", "猫", translation("", "en")),
            ]),
        )?;
        let (done, missing) = (vec![], vec![Stage::Translate]);
        assert_eq!(
            left_into(&session, langid!("en"))?,
            [done.clone(), done.clone(), missing.clone()]
        );
        assert_eq!(
            left_into(&session, langid!("fr"))?,
            [missing.clone(), done, missing]
        );
        Ok(())
    }
}
