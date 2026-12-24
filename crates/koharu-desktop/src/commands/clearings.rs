//! The open project's clearings of repeated content, and restoring them.

use std::sync::Arc;

use anyhow::Context as _;
use koharu_pipeline::{Clearing, ClearingId, RunId};
use koharu_scene::PageId;
use serde::Serialize;
use tauri::State;

use super::{Bytes, Result, pages::webp};
use crate::app::App;

/// The most a clearing's picture spans, in pixels.
const PICTURE: (u32, u32) = (480, 160);

#[derive(Serialize, specta::Type)]
pub struct ListedClearing {
    #[serde(flatten)]
    clearing: Clearing,
    /// The run that made it, when that was since the project opened.
    run: Option<RunId>,
}

/// The clearings that can be restored, the latest first.
#[tauri::command]
#[specta::specta]
pub async fn list_clearings(app: State<'_, Arc<App>>) -> Result<Vec<ListedClearing>> {
    let (project, runs) = {
        let project = app.project.lock();
        let project = project.as_ref().context("no project is open")?;
        (project.session.lock().project(), project.cleared.clone())
    };
    let clearings =
        tokio::task::spawn_blocking(move || koharu_pipeline::clearings(&project)).await??;
    let listed = clearings.into_iter().map(|clearing| ListedClearing {
        run: (runs.iter())
            .find(|(_, made)| *made == clearing.id)
            .map(|(run, _)| *run),
        clearing,
    });
    Ok(listed.collect())
}

/// What `clearing` cleared from its first page, small, as WebP.
#[tauri::command]
#[specta::specta]
pub async fn get_clearing_picture(app: State<'_, Arc<App>>, clearing: ClearingId) -> Result<Bytes> {
    let session = app.session()?;
    Ok(tokio::task::spawn_blocking(move || {
        let picture = koharu_pipeline::cleared_picture(&session, clearing)?
            .context("nothing of the clearing is left")?;
        let (width, height) = picture.dimensions();
        let shrink = (f64::from(PICTURE.0) / f64::from(width))
            .min(f64::from(PICTURE.1) / f64::from(height))
            .min(1.0);
        let small = |length: u32| ((f64::from(length) * shrink) as u32).max(1);
        webp(&image::imageops::thumbnail(
            &picture,
            small(width),
            small(height),
        ))
    })
    .await??)
}

/// Puts back what was there before `clearing`, on `pages` or on all it's on, a
/// page an undo step, and keeps every other change. The answer is the pages
/// left as they were, a layer the clearing is on being locked there.
#[tauri::command]
#[specta::specta]
pub async fn restore_clearing(
    app: State<'_, Arc<App>>,
    clearing: ClearingId,
    pages: Option<Vec<PageId>>,
) -> Result<Vec<PageId>> {
    let session = app.session()?;
    let left = tokio::task::spawn_blocking(move || {
        koharu_pipeline::restore(&session, clearing, pages.as_deref())
    })
    .await??;
    tracing::info!(left = left.len(), "restore a clearing");
    Ok(left)
}
