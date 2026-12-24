//! The projects folder and the open project.

use std::sync::Arc;

use tauri::State;

use super::Result;
use crate::{
    app::App,
    library::{EntryKind, LibraryEntry},
};

/// Every project, and every folder they're filed in.
#[tauri::command]
#[specta::specta]
pub async fn list_projects(app: State<'_, Arc<App>>) -> Result<Vec<LibraryEntry>> {
    let app = Arc::clone(&app);
    Ok(tokio::task::spawn_blocking(move || app.library.list()).await??)
}

/// Creates a project in `folder`, or at the root when that's empty, and
/// opens it.
#[tauri::command]
#[specta::specta]
pub async fn create(app: State<'_, Arc<App>>, folder: String, title: String) -> Result<()> {
    let app = Arc::clone(&app);
    Ok(tokio::task::spawn_blocking(move || {
        let (name, session) = app.library.create(&folder, &title)?;
        app.open(name, session)
    })
    .await??)
}

#[tauri::command]
#[specta::specta]
pub async fn create_folder(app: State<'_, Arc<App>>, folder: String, title: String) -> Result<()> {
    let app = Arc::clone(&app);
    Ok(tokio::task::spawn_blocking(move || app.library.create_folder(&folder, &title)).await??)
}

#[tauri::command]
#[specta::specta]
pub async fn open(app: State<'_, Arc<App>>, name: String) -> Result<()> {
    let app = Arc::clone(&app);
    Ok(tokio::task::spawn_blocking(move || {
        let session = app.library.open(&name)?;
        app.open(name, session)
    })
    .await??)
}

/// Moves a project or folder into `folder`, or to the root when that's empty,
/// as `title`, and answers its new name. The open project closes first if it's
/// the one, or in the folder.
#[tauri::command]
#[specta::specta]
pub async fn move_entry(
    app: State<'_, Arc<App>>,
    kind: EntryKind,
    name: String,
    folder: String,
    title: String,
) -> Result<String> {
    let app = Arc::clone(&app);
    Ok(tokio::task::spawn_blocking(move || {
        if app.has_open(&app.library.path(kind, &name)?) {
            app.close();
        }
        app.library.rename(kind, &name, &folder, &title)
    })
    .await??)
}

/// Deletes a project, or a folder with the projects in it. The open project
/// closes first if it's among them.
#[tauri::command]
#[specta::specta]
pub async fn delete_entry(app: State<'_, Arc<App>>, kind: EntryKind, name: String) -> Result<()> {
    let app = Arc::clone(&app);
    Ok(tokio::task::spawn_blocking(move || {
        if app.has_open(&app.library.path(kind, &name)?) {
            app.close();
        }
        app.library.delete(kind, &name)
    })
    .await??)
}

/// Gives a project or folder `tags` in place of the ones it has.
#[tauri::command]
#[specta::specta]
pub async fn tag_entry(
    app: State<'_, Arc<App>>,
    kind: EntryKind,
    name: String,
    tags: Vec<String>,
) -> Result<()> {
    let app = Arc::clone(&app);
    Ok(tokio::task::spawn_blocking(move || app.library.set_tags(kind, &name, tags)).await??)
}

#[tauri::command]
#[specta::specta]
pub fn close(app: State<'_, Arc<App>>) {
    app.close();
}

/// The open project's name, for an interface that loaded after it opened.
#[tauri::command]
#[specta::specta]
pub fn get_open_project(app: State<'_, Arc<App>>) -> Option<String> {
    app.project
        .lock()
        .as_ref()
        .map(|project| project.name.clone())
}
