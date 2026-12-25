//! The glossary a folder's projects are translated with.

use std::sync::Arc;

use koharu_pipeline::{FoundName, Glossary};
use tauri::State;

use super::Result;
use crate::app::App;

/// The glossary kept in `folder` itself, empty when it has none.
#[tauri::command]
#[specta::specta]
pub async fn get_glossary(app: State<'_, Arc<App>>, folder: String) -> Result<Glossary> {
    let app = Arc::clone(&app);
    Ok(tokio::task::spawn_blocking(move || app.library.glossary(&folder)).await??)
}

/// Keeps `glossary` in `folder` in place of the one it has. The open project
/// is translated with it from its next run.
#[tauri::command]
#[specta::specta]
pub async fn set_glossary(
    app: State<'_, Arc<App>>,
    folder: String,
    glossary: Glossary,
) -> Result<()> {
    let app = Arc::clone(&app);
    Ok(tokio::task::spawn_blocking(move || app.set_glossary(&folder, &glossary)).await??)
}

/// The names the translated pages of `folder`'s projects hold, and how each is
/// written there, the most used first.
#[tauri::command]
#[specta::specta]
pub async fn find_names(app: State<'_, Arc<App>>, folder: String) -> Result<Vec<FoundName>> {
    let app = Arc::clone(&app);
    Ok(tokio::task::spawn_blocking(move || app.find_names(&folder)).await??)
}

/// The folder whose glossary to open for the open project: the nearest around
/// it that has one, or else the one it's in; `None` when it's in no folder.
#[tauri::command]
#[specta::specta]
pub async fn get_glossary_folder(app: State<'_, Arc<App>>) -> Result<Option<String>> {
    let app = Arc::clone(&app);
    Ok(tokio::task::spawn_blocking(move || app.glossary_folder()).await??)
}
