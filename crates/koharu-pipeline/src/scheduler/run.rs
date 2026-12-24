//! A run: what it works on, and its graph of jobs, a page's stage each, with
//! an edge for what each needs: detection before the page's other stages,
//! recognition before translation, and each page's translation before that of
//! the next page that has one. Pages translated in one turn wait for what all
//! of them need, so their translations are ready together. A job is ready when
//! nothing points at it, and a finished job leaves the graph.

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
    Error, Onto, PipelineConfig, Request, Result, RunId, Stage, Target,
    stages::{detect, inpaint::AreaWork, translate},
};

pub(crate) struct Run {
    pub(super) id: RunId,
    pub(super) mode: Mode,
    pub(super) session: Arc<Mutex<Session>>,
    pub(super) project: ProjectId,
    pub(super) config: Arc<PipelineConfig>,
    pub(super) areas: Option<Arc<AreaWork>>,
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
    /// Whether its translation is asked for alone, as the turn it shared got
    /// no answer.
    pub(super) alone: bool,
}

/// A page's stages to run, each with the blocks it's limited to.
type Stages = BTreeMap<Stage, Option<Arc<[LayerId]>>>;

/// What a run works on: its pages in order, each with a stage to run.
pub(crate) struct Plan {
    mode: Mode,
    pages: Vec<(PageId, Stages)>,
    areas: Option<Arc<AreaWork>>,
}

impl Plan {
    /// How many page stages it runs.
    pub(crate) fn steps(&self) -> usize {
        self.pages.iter().map(|(_, stages)| stages.len()).sum()
    }

    /// What a run of `request` with `config` works on, or why it can't run.
    pub(crate) fn new(
        project: &Project,
        request: &Request,
        config: &PipelineConfig,
    ) -> Result<Self> {
        let stages = &request.stages;
        if stages.is_empty() {
            return Err(Error::invalid("a run needs a stage"));
        }
        if request.skip_done && !matches!(request.target, Target::Project | Target::Pages(_)) {
            return Err(Error::invalid(
                "only a run on the project or pages skips what's done",
            ));
        }
        let every = |blocks: Option<Arc<[LayerId]>>| -> Stages {
            (stages.iter().map(|&stage| (stage, blocks.clone()))).collect()
        };
        let pages = |chosen: &dyn Fn(PageId) -> bool| -> Result<Self> {
            let mut pages = Vec::new();
            for page in project.pages().filter(|page| chosen(page.id)) {
                let stages = match request.skip_done {
                    true => left(project, page, stages, config)?,
                    false => every(None),
                };
                if !stages.is_empty() {
                    pages.push((page.id, stages));
                }
            }
            Ok(Self {
                mode: Mode::Batch,
                pages,
                areas: None,
            })
        };
        Ok(match &request.target {
            Target::Project => pages(&|_| true)?,
            Target::Pages(chosen) => {
                for page in chosen {
                    project.page(*page)?;
                }
                pages(&|page| chosen.contains(&page))?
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
                        .filter_map(|page| {
                            Some((page.id, every(Some(held.remove(&page.id)?.into()))))
                        })
                        .collect(),
                    areas: None,
                }
            }
            Target::Areas {
                areas,
                prompt,
                onto,
            } => {
                if stages.iter().ne([Stage::Inpaint].iter()) {
                    return Err(Error::invalid("an area takes inpainting only"));
                }
                for area in areas {
                    project.page(area.page)?;
                    if area.pixels.len() != area.rect.width as usize * area.rect.height as usize {
                        return Err(Error::invalid(format!(
                            "the area has {} pixels for a {}×{} rectangle",
                            area.pixels.len(),
                            area.rect.width,
                            area.rect.height
                        )));
                    }
                }
                let on: BTreeSet<PageId> = areas.iter().map(|area| area.page).collect();
                if matches!(onto, Onto::Layer(_)) && on.len() > 1 {
                    return Err(Error::invalid("a layer takes the areas of its page only"));
                }
                let prompt = prompt
                    .as_deref()
                    .map(str::trim)
                    .filter(|prompt| !prompt.is_empty());
                Self {
                    // A stroke's or a fill's result is waited for; many
                    // pages' are a batch, as a run on those pages is.
                    mode: match on.len() {
                        0 | 1 => Mode::Interactive,
                        _ => Mode::Batch,
                    },
                    pages: project
                        .pages()
                        .filter(|page| on.contains(&page.id))
                        .map(|page| (page.id, every(None)))
                        .collect(),
                    areas: Some(Arc::new(AreaWork {
                        areas: areas.clone(),
                        prompt: prompt.map(str::to_owned),
                        onto: *onto,
                    })),
                }
            }
        })
    }
}

/// Each page's stages a run of every stage would run with `config` if it skips
/// what's done; none for a finished page.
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
    ) -> Self {
        let mut graph = StableDiGraph::new();
        // Each page's translation, and what it needs.
        let mut translations = BTreeMap::<PageId, (NodeIndex, Vec<NodeIndex>)>::new();
        for (index, (page, stages)) in plan.pages.into_iter().enumerate() {
            let jobs: BTreeMap<Stage, NodeIndex> = stages
                .into_iter()
                .map(|(stage, blocks)| {
                    let job = Job {
                        page,
                        index,
                        stage,
                        blocks,
                        running: false,
                        alone: false,
                    };
                    (stage, graph.add_node(job))
                })
                .collect();
            if let Some(&detect) = jobs.get(&Stage::Detect) {
                for (_, &job) in jobs.range(Stage::Recognize..Stage::Translate) {
                    graph.add_edge(detect, job, ());
                }
            }
            if let Some(&translate) = jobs.get(&Stage::Translate) {
                let needs = [Stage::Detect, Stage::Recognize]
                    .iter()
                    .filter_map(|stage| jobs.get(stage).copied())
                    .collect();
                translations.insert(page, (translate, needs));
            }
        }
        let most = config.translator.pages.into();
        let mut before = Vec::new();
        for turn in turns(&session.lock().project(), &translations, most) {
            let (turn, needs): (Vec<_>, Vec<_>) = turn.into_iter().unzip();
            before.extend(needs.into_iter().flatten());
            for &need in &before {
                for &translate in &turn {
                    graph.add_edge(need, translate, ());
                }
            }
            before = turn;
        }
        Self {
            id,
            mode: plan.mode,
            session,
            project,
            config: Arc::new(config),
            areas: plan.areas,
            graph,
            cancel: CancellationToken::new(),
            _awake: keep_awake(),
        }
    }
}

/// `translations` by the turn that asks for them, in page order, `most` pages
/// to a turn. A page with blocks that the run doesn't translate parts the pages
/// around it, as the later one's history holds it.
fn turns<T: Clone>(
    project: &Project,
    translations: &BTreeMap<PageId, T>,
    most: usize,
) -> Vec<Vec<T>> {
    let mut turns = Vec::<Vec<T>>::new();
    let mut parted = true;
    for page in project.pages() {
        let Some(translation) = translations.get(&page.id) else {
            parted |= project
                .blocks(page.id)
                .is_ok_and(|blocks| !blocks.is_empty());
            continue;
        };
        match turns.last_mut() {
            Some(turn) if !parted && turn.len() < most => turn.push(translation.clone()),
            _ => turns.push(vec![translation.clone()]),
        }
        parted = false;
    }
    turns
}

#[cfg(test)]
mod tests {
    use icu_locale_core::langid;
    use koharu_scene::{Edit, Hash, Op};
    use petgraph::Direction::Incoming;
    use serde_json::{Value, json};

    use super::*;
    use crate::Area;

    /// A project `ops` make, in a folder removed with it.
    fn project(ops: Vec<Op>) -> anyhow::Result<(tempfile::TempDir, Session)> {
        let dir = tempfile::tempdir()?;
        let mut session =
            Session::create(dir.path().join("test.khr"), koharu_scene::Meta::default())?;
        session.apply(Edit {
            label: "test".to_owned(),
            ops,
        })?;
        Ok((dir, session))
    }

    /// Two pages without a scan, the second holding one block.
    fn pages() -> anyhow::Result<(tempfile::TempDir, Session)> {
        project(serde_json::from_value(json!([
            {"op": "add_page", "index": 0, "size": {"width": 100, "height": 100}},
            {"op": "add_page", "id": "$p", "index": 1, "size": {"width": 100, "height": 100}},
            {"op": "add_layer", "page": "$p", "index": 0, "layer": {"kind": "block", "source": {}}},
        ]))?)
    }

    fn request(target: Target, stages: &[Stage]) -> Request {
        Request {
            target,
            stages: stages.iter().copied().collect(),
            skip_done: false,
            config: None,
        }
    }

    fn plan(session: &Session, request: &Request) -> Result<Plan> {
        Plan::new(&session.project(), request, &PipelineConfig::default())
    }

    fn run(session: Session, plan: Plan) -> Run {
        let project = session.id();
        let session = Arc::new(Mutex::new(session));
        Run::new(RunId(0), session, project, PipelineConfig::default(), plan)
    }

    #[test]
    fn a_target_refuses_stages_that_dont_run_on_it() -> anyhow::Result<()> {
        let (_dir, session) = pages()?;
        let project = session.project();
        let page = project.pages().nth(1).expect("a page").id;
        let blocks = Target::Blocks(vec![project.blocks(page)?[0].0]);
        assert!(plan(&session, &request(blocks.clone(), &[Stage::Detect])).is_err());
        let found = plan(&session, &request(blocks.clone(), &[Stage::Recognize]))?;
        assert_eq!(found.pages.len(), 1);
        assert_eq!(found.pages[0].0, page);

        let area = areas(&[page], Onto::New);
        assert!(plan(&session, &request(area.clone(), &[Stage::Translate])).is_err());
        assert!(plan(&session, &request(area.clone(), &[Stage::Inpaint])).is_ok());
        for target in [blocks, area] {
            let skipping = Request {
                skip_done: true,
                ..request(target, &[Stage::Inpaint])
            };
            assert!(plan(&session, &skipping).is_err());
        }
        Ok(())
    }

    /// A painted pixel on each of `pages`.
    fn areas(pages: &[PageId], onto: Onto) -> Target {
        let rect = Rect {
            x: 0,
            y: 0,
            width: 2,
            height: 1,
        };
        let areas = pages.iter().map(|&page| Area {
            page,
            rect,
            pixels: vec![255, 0],
        });
        Target::Areas {
            areas: areas.collect(),
            prompt: None,
            onto,
        }
    }

    /// A page's areas are one job, whatever order they come in; one page's go
    /// first, as a stroke's result is waited for, and several pages' in line.
    #[test]
    fn areas_run_a_page_at_a_time() -> anyhow::Result<()> {
        let (_dir, session) = pages()?;
        let project = session.project();
        let on: Vec<PageId> = project.pages().map(|page| page.id).collect();
        let several = [on[1], on[0], on[1]];
        let on_pages = |pages: &[PageId], onto| {
            plan(&session, &request(areas(pages, onto), &[Stage::Inpaint]))
        };
        let many = on_pages(&several, Onto::Shown)?;
        assert_eq!(planned(&session, &many), ["0 inpaint *", "1 inpaint *"]);
        assert_eq!((many.steps(), many.mode), (2, Mode::Batch));
        let one = on_pages(&several[2..], Onto::Shown)?;
        assert_eq!((one.steps(), one.mode), (1, Mode::Interactive));
        let layer = Onto::Layer(project.blocks(on[1])?[0].0);
        assert!(on_pages(&several[2..], layer).is_ok());
        assert!(on_pages(&several, layer).is_err());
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
        let (_dir, session) = pages()?;
        let stages = [Stage::Detect, Stage::Recognize, Stage::Translate];
        let plan = plan(&session, &request(Target::Project, &stages))?;
        let mut run = run(session, plan);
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

    /// The pages one turn asks for wait for each other's text and are ready
    /// together, and the next turn waits for all of them. A page with blocks
    /// the run leaves out parts a turn; one without doesn't.
    #[test]
    fn a_turns_pages_are_translated_together() -> anyhow::Result<()> {
        let (_dir, session) = scanned(
            7,
            json!([
                block("$p0", "a", "猫", json!({})),
                block("$p1", "b", "猫", json!({})),
                block("$p2", "c", "猫", json!({})),
                block("$p4", "e", "猫", json!({})),
                block("$p5", "done", "猫", json!({})),
                block("$p6", "g", "猫", json!({})),
            ]),
        )?;
        let on: Vec<PageId> = session.project().pages().map(|page| page.id).collect();
        let chosen = Target::Pages(vec![on[0], on[1], on[2], on[4], on[6]]);
        let request = request(chosen, &[Stage::Recognize, Stage::Translate]);
        let mut config = PipelineConfig::default();
        config.translator.pages = 2;
        let plan = Plan::new(&session.project(), &request, &config)?;
        let project = session.id();
        let session = Arc::new(Mutex::new(session));
        let mut run = Run::new(RunId(0), session, project, config, plan);
        for index in [4, 3, 2, 1] {
            finish(&mut run, index, Stage::Recognize);
        }
        assert_eq!(ready(&run), [(0, Stage::Recognize)]);
        finish(&mut run, 0, Stage::Recognize);
        for turn in [&[0, 1][..], &[2, 3], &[4]] {
            let pages: Vec<_> = turn.iter().map(|&page| (page, Stage::Translate)).collect();
            assert_eq!(ready(&run), pages);
            for &page in turn {
                assert_eq!(ready(&run)[0].0, page);
                finish(&mut run, page, Stage::Translate);
            }
        }
        assert_eq!(run.graph.node_count(), 0);
        Ok(())
    }

    const ALL: [Stage; 4] = [
        Stage::Detect,
        Stage::Recognize,
        Stage::Inpaint,
        Stage::Translate,
    ];

    /// A project of scanned pages, `$p0` on, each with the layers `ops` add.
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
        project(all)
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

    fn skipping(stages: &[Stage]) -> Request {
        Request {
            skip_done: true,
            ..request(Target::Project, stages)
        }
    }

    /// What `plan` runs: each page by its place in the project, and its
    /// stages with their blocks' names, or `*` for whatever the page has.
    fn planned(session: &Session, plan: &Plan) -> Vec<String> {
        let project = session.project();
        let name = |id: &LayerId| project.layer(*id).expect("a block").name.clone();
        plan.pages
            .iter()
            .flat_map(|(page, stages)| {
                let at = project.pages().position(|found| found.id == *page);
                let at = at.expect("the page");
                stages.iter().map(move |(stage, blocks)| {
                    let mut names: Vec<String> = match blocks {
                        Some(blocks) => blocks.iter().map(name).collect(),
                        None => vec!["*".to_owned()],
                    };
                    names.sort();
                    format!("{at} {stage} {}", names.join(" "))
                })
            })
            .collect()
    }

    /// On a page partly done each stage takes only the blocks missing its
    /// result, a block to be read is translated after, and a finished page
    /// has no job. A lock, a block without a mask, and lettering read as
    /// nothing leave nothing to do.
    #[test]
    fn a_stage_takes_only_the_blocks_missing_its_result() -> anyhow::Result<()> {
        let nothing = json!({"attributes": {"c2pa": {"ocr": {}}}});
        let (_dir, session) = scanned(
            3,
            json!([
                block("$p0", "finished", "猫", translation("Cat", "en")),
                paint("$finished.mask"),
                paint("$finished.cleanup"),
                block("$p1", "done", "猫", translation("Cat", "en")),
                paint("$done.mask"),
                paint("$done.cleanup"),
                block("$p1", "drawn", "", json!({})),
                paint("$drawn.mask"),
                block("$p1", "maskless", "犬", json!({})),
                block("$p1", "nothing", "", nothing),
                block("$p1", "locked", "", json!({})),
                paint("$locked.mask"),
                {"op": "update_layer", "layer": "$locked", "patch": {"locked": true}},
                block("$p2", "last", "犬", json!({})),
            ]),
        )?;
        let plan = plan(&session, &skipping(&ALL))?;
        assert_eq!(
            planned(&session, &plan),
            [
                "1 recognize drawn",
                "1 inpaint drawn",
                "1 translate drawn maskless",
                "2 translate last",
            ]
        );
        assert_eq!(plan.steps(), 4);

        // The last page's translation waits for the one before it that runs.
        let mut run = run(session, plan);
        assert_eq!(ready(&run), [(0, Stage::Recognize), (0, Stage::Inpaint)]);
        finish(&mut run, 0, Stage::Recognize);
        finish(&mut run, 0, Stage::Inpaint);
        assert_eq!(ready(&run), [(0, Stage::Translate)]);
        finish(&mut run, 0, Stage::Translate);
        assert_eq!(ready(&run), [(1, Stage::Translate)]);
        Ok(())
    }

    /// The stages told as left are those a skipping run of every stage plans,
    /// into whichever language the settings name, a finished page having none.
    #[test]
    fn the_stages_left_are_a_skipping_runs() -> anyhow::Result<()> {
        let (_dir, session) = scanned(
            4,
            json!([
                block("$p0", "finished", "猫", translation("Cat", "en")),
                paint("$finished.mask"),
                paint("$finished.cleanup"),
                block("$p1", "drawn", "", json!({})),
                paint("$drawn.mask"),
                block("$p2", "read", "犬", json!({})),
            ]),
        )?;
        let project = session.project();
        for (target, finished) in [(langid!("en"), true), (langid!("fr"), false)] {
            let mut config = PipelineConfig::default();
            config.translator.target = target;
            let left = stages_left(&project, &config)?;
            assert_eq!(left.len(), 4);
            let first = project.pages().next().expect("a page").id;
            assert_eq!(left[&first].is_empty(), finished);
            let plan = Plan::new(&project, &skipping(&ALL), &config)?;
            let planned: BTreeMap<PageId, BTreeSet<Stage>> = plan
                .pages
                .into_iter()
                .map(|(page, stages)| (page, stages.into_keys().collect()))
                .collect();
            let unfinished: BTreeMap<PageId, BTreeSet<Stage>> = left
                .into_iter()
                .filter(|(_, stages)| !stages.is_empty())
                .collect();
            assert_eq!(unfinished, planned);
        }
        Ok(())
    }

    /// A page with no part is to be detected, though a raster lies on it, and
    /// every later stage runs on whatever is found. Without detection it has
    /// nothing to do.
    #[test]
    fn a_page_to_detect_takes_every_later_stage() -> anyhow::Result<()> {
        let raster = json!([{"op": "add_layer", "page": "$p0", "index": 0,
            "layer": {"kind": "raster"}}]);
        let (_dir, session) = scanned(1, raster)?;
        assert_eq!(
            planned(&session, &plan(&session, &skipping(&ALL))?),
            [
                "0 detect *",
                "0 recognize *",
                "0 inpaint *",
                "0 translate *"
            ]
        );
        assert_eq!(plan(&session, &skipping(&ALL[1..]))?.steps(), 0);
        Ok(())
    }

    /// A translation into another language than the run's is missing, and so
    /// is a cleared one; one the user typed, whose language is undetermined,
    /// isn't.
    #[test]
    fn a_translation_is_done_in_the_runs_language_only() -> anyhow::Result<()> {
        let (_dir, session) = scanned(
            1,
            json!([
                block("$p0", "english", "猫", translation("Cat", "en")),
                block("$p0", "typed", "猫", translation("Cat", "und")),
                block("$p0", "cleared", "猫", translation("", "en")),
            ]),
        )?;
        for (target, left) in [
            (langid!("en"), "0 translate cleared"),
            (langid!("fr"), "0 translate cleared english"),
        ] {
            let mut config = PipelineConfig::default();
            config.translator.target = target;
            let request = skipping(&[Stage::Translate]);
            let plan = Plan::new(&session.project(), &request, &config)?;
            assert_eq!(planned(&session, &plan), [left]);
        }
        Ok(())
    }
}
