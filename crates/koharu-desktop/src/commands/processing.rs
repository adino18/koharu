//! The pipeline's runs on the open project.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    sync::Arc,
};

use anyhow::{Context as _, bail};
use koharu_pipeline::{
    Area, ClearingId, Event, Inpainter, Onto, PipelineConfig, Repeat, RunId, Search, Stage, Target,
    Trouble, Within,
};
use koharu_scene::{Edit, PageId, Project};
use rayon::prelude::*;
use tauri::State;

use super::Result;
use crate::app::App;

/// Runs `stages` on `target`, or with `skip_done` on what isn't done yet;
/// each run's events go out as `pipeline`.
#[tauri::command]
#[specta::specta]
pub fn run_pipeline(
    app: State<'_, Arc<App>>,
    target: Target,
    stages: Vec<Stage>,
    skip_done: bool,
) -> Result<RunId> {
    Ok(app.process(target, stages.into_iter().collect(), skip_done, None)?)
}

/// Each page's stages that a run skipping what's done still has to run, with
/// the settings as they are.
#[tauri::command]
#[specta::specta]
pub async fn get_stages_left(
    app: State<'_, Arc<App>>,
) -> Result<BTreeMap<PageId, BTreeSet<Stage>>> {
    let session = app.session()?;
    Ok(tokio::task::spawn_blocking(move || -> anyhow::Result<_> {
        let config = koharu_config::get::<PipelineConfig>()?;
        let project = session.lock().project();
        Ok(koharu_pipeline::stages_left(&project, &config)?)
    })
    .await??)
}

/// Fills the area the marquee, the lasso, and the magic wand marked with
/// `model` after `prompt`, or the inpainter's own prompt when there's none, as
/// Photoshop's Generative Fill does with the model its bar shows; `None` while
/// no area is marked. The model is this run's only, in the settings' place.
#[tauri::command]
#[specta::specta]
pub async fn fill(
    app: State<'_, Arc<App>>,
    prompt: Option<String>,
    model: Inpainter,
) -> Result<Option<RunId>> {
    tracing::info!(prompted = prompt.is_some(), %model, "fill");
    let Some((page, rect, pixels)) = app.screen.area().await.ok().flatten() else {
        return Ok(None);
    };
    let mut config = koharu_config::get::<PipelineConfig>()?;
    config.inpainter.model = model;
    let target = Target::Areas {
        areas: vec![Area { page, rect, pixels }],
        prompt,
        onto: Onto::New,
    };
    Ok(Some(app.process(
        target,
        BTreeSet::from([Stage::Inpaint]),
        false,
        Some(config),
    )?))
}

/// Starts a search for what the marked area holds, such as a site's mark or a
/// running head; `false` when it's too small or too plain to be told by its
/// look, so only its place can be cleared.
#[tauri::command]
#[specta::specta]
pub async fn seek_repeats(app: State<'_, Arc<App>>) -> Result<bool> {
    let marked = app.screen.area().await.ok().flatten();
    let (page, rect, pixels) = marked.context("no area is marked")?;
    let area = Area { page, rect, pixels };
    let session = app.session()?;
    let (sought, held) = (area.clone(), Arc::clone(&session));
    let search = tokio::task::spawn_blocking(move || Search::new(&held, sought)).await??;
    let search = Arc::new(search.context("the marked page has no scan")?);
    {
        let mut project = app.project.lock();
        let open = (project.as_mut()).filter(|open| Arc::ptr_eq(&open.session, &session));
        let open = open.context("the project closed")?;
        open.sought = Some(area);
        open.search = Some(Arc::clone(&search));
    }
    Ok(tokio::task::spawn_blocking(move || search.telling()).await?)
}

/// Where `page` shows what the search last started is for: near the place it
/// was marked at, recognised there or not, or anywhere. A page at a time, so
/// the interface shows what's found so far, and stops by asking no more.
#[tauri::command]
#[specta::specta]
pub async fn find_repeats(
    app: State<'_, Arc<App>>,
    page: PageId,
    within: Within,
) -> Result<Vec<Repeat>> {
    let (session, search) = {
        let project = app.project.lock();
        let open = project.as_ref().context("no project is open")?;
        let search = open.search.clone().context("nothing was searched for")?;
        (Arc::clone(&open.session), search)
    };
    Ok(tokio::task::spawn_blocking(move || search.on(&session, page, within)).await??)
}

/// Clears what the area last searched for holds from `repeats`, the places it
/// was found at, with the settings' inpainter, as the Remove brush clears what
/// it paints, but for `restore_clearing` to put back. The interface has only the
/// places: each one's mask is that area's, moved and scaled there.
#[tauri::command]
#[specta::specta]
pub fn clear_repeats(app: State<'_, Arc<App>>, repeats: Vec<Repeat>) -> Result<RunId> {
    let sought = (app.project.lock().as_ref()).and_then(|project| project.sought.clone());
    let area = sought.context("nothing was searched for")?;
    let clearing = ClearingId::now();
    let target = Target::Areas {
        areas: repeats
            .iter()
            .map(|repeat| area.moved(repeat.page, repeat.rect))
            .collect(),
        prompt: None,
        onto: Onto::Clearing(clearing),
    };
    let run = app.process(target, BTreeSet::from([Stage::Inpaint]), false, None)?;
    if let Some(project) = app.project.lock().as_mut() {
        project.cleared.push((run, clearing));
    }
    Ok(run)
}

/// Places again the translations of `pages`, or of every page, in any trouble
/// of `kinds`, all as one undo step, and answers the pages it changed.
#[tauri::command]
#[specta::specta]
pub async fn refit_translations(
    app: State<'_, Arc<App>>,
    pages: Option<Vec<PageId>>,
    kinds: Vec<Trouble>,
) -> Result<Vec<PageId>> {
    let app = Arc::clone(&app);
    Ok(tokio::task::spawn_blocking(move || refit(&app, pages.as_deref(), &kinds)).await??)
}

fn refit(app: &App, pages: Option<&[PageId]>, kinds: &[Trouble]) -> anyhow::Result<Vec<PageId>> {
    // Not held while it computes, as a closed project's file must be let go of.
    let started = Arc::downgrade(&app.session()?);
    let open = || {
        (app.session().ok())
            .filter(|session| Arc::as_ptr(session) == started.as_ptr())
            .context("the project closed")
    };
    // Its own, as the canvas draws on the shared one and would wait for every page.
    let pool = rayon::ThreadPoolBuilder::new().build()?;
    let mut project = open()?.lock().project();
    let mut placed = HashMap::new();
    loop {
        let left = |project: &Project, placed: &HashMap<_, _>| -> Vec<PageId> {
            (project.pages().map(|page| page.id))
                .filter(|page| pages.is_none_or(|pages| pages.contains(page)))
                .filter(|page| !placed.contains_key(page))
                .collect()
        };
        let refitted = pool.install(|| {
            (left(&project, &placed).into_par_iter())
                .map(|page| {
                    open()?;
                    Ok((page, koharu_pipeline::refit(&project, page, kinds)))
                })
                .collect::<anyhow::Result<Vec<_>>>()
        })?;
        placed.extend(refitted);

        let session = open()?;
        let mut session = session.lock();
        let now = session.project();
        // A page edited meanwhile is placed again as it is now.
        placed.retain(|page, _| {
            matches!((project.page(*page), now.page(*page)), (Ok(was), Ok(is)) if was == is)
        });
        project = now;
        if !left(&project, &placed).is_empty() {
            continue;
        }

        let (mut ops, mut failed) = (Vec::new(), Vec::new());
        for (index, page) in project.pages().enumerate() {
            match placed.remove(&page.id) {
                Some(Ok(found)) => ops.extend(found),
                Some(Err(error)) => failed.push((index + 1, error)),
                None => {}
            }
        }
        let label = "fix_lettering".to_owned();
        let changed = session.apply(Edit { label, ops })?.pages.changed;
        tracing::info!(changed = changed.len(), failed = failed.len(), "refit");
        if let Some((page, error)) = failed.first() {
            bail!(
                "{} pages were fixed, but {} failed, the first being page {page}: {error:#}",
                changed.len(),
                failed.len(),
            );
        }
        return Ok((project.pages().map(|page| page.id))
            .filter(|page| changed.contains(page))
            .collect());
    }
}

/// Stops every run, running and queued; what they finished stays.
#[tauri::command]
#[specta::specta]
pub fn stop_pipeline(app: State<'_, Arc<App>>) {
    app.pipeline.stop();
}

/// Unloads every model the pipeline loaded once the GPU's current call ends,
/// freeing its memory as Photoshop's Edit → Purge frees memory; each loads
/// again when a stage next needs it.
#[tauri::command]
#[specta::specta]
pub fn unload(app: State<'_, Arc<App>>) {
    tracing::info!("unload");
    app.pipeline.unload();
}

/// What every run told so far, for an interface that loaded late.
#[tauri::command]
#[specta::specta]
pub fn get_pipeline_events(app: State<'_, Arc<App>>) -> Vec<Event> {
    app.pipeline.told()
}
