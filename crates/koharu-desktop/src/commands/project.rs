//! The projects folders and the open project.

use std::sync::Arc;

use tauri::{State, Window};
use tauri_runtime_cef::CefRuntime;

use super::Result;
use crate::{
    app::App,
    library::{EntryKind, LibraryConfig, LibraryEntry, LibraryLocation, Moved},
};

/// The projects folders, Koharu's own first, whether or not they're there now.
#[tauri::command]
#[specta::specta]
pub fn list_locations(app: State<'_, Arc<App>>) -> Vec<LibraryLocation> {
    app.library.locations()
}

/// Asks for a folder and adds it to the library, and answers its name, or none
/// when the user canceled.
#[tauri::command]
#[specta::specta]
pub async fn add_location(
    app: State<'_, Arc<App>>,
    window: Window<CefRuntime>,
) -> Result<Option<String>> {
    let dialog = rfd::AsyncFileDialog::new().set_parent(&window);
    let Some(picked) = dialog.pick_folder().await else {
        return Ok(None);
    };
    let folder = picked.path().to_owned();
    let app = Arc::clone(&app);
    let name = tokio::task::spawn_blocking(move || {
        app.library.check(&folder)?;
        configure(&app, |config| config.folders.push(folder.clone()))?;
        let mut locations = app.library.locations().into_iter();
        let added = locations.find(|location| location.path == folder);
        anyhow::Ok(added.map(|location| location.name))
    });
    Ok(name.await??)
}

/// Forgets an added projects folder, whose files stay.
#[tauri::command]
#[specta::specta]
pub async fn remove_location(app: State<'_, Arc<App>>, name: String) -> Result<()> {
    let path = app.library.added(&name)?;
    configure(&app, |config| {
        config.folders.retain(|folder| *folder != path);
        config.default.take_if(|default| *default == path);
    })?;
    Ok(())
}

/// Sends the projects made with no folder chosen to this projects folder.
#[tauri::command]
#[specta::specta]
pub async fn set_default_location(app: State<'_, Arc<App>>, name: String) -> Result<()> {
    let path = match name.as_str() {
        "" => None,
        name => Some(app.library.added(name)?),
    };
    configure(&app, |config| config.default = path)?;
    Ok(())
}

fn configure(app: &App, edit: impl FnOnce(&mut LibraryConfig)) -> anyhow::Result<()> {
    koharu_config::update(edit)?;
    app.library.configure(koharu_config::get()?);
    Ok(())
}

/// Every project in a projects folder, and every folder they're filed in.
#[tauri::command]
#[specta::specta]
pub async fn list_projects(
    app: State<'_, Arc<App>>,
    location: String,
) -> Result<Vec<LibraryEntry>> {
    let app = Arc::clone(&app);
    Ok(tokio::task::spawn_blocking(move || app.library.list(&location)).await??)
}

/// Creates a project in `folder`, which can be a location, and opens it.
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

/// Moves a project or folder into `folder`, which can be a location, as
/// `title`. The open project closes first if it's the one, or in the folder.
#[tauri::command]
#[specta::specta]
pub async fn move_entry(
    app: State<'_, Arc<App>>,
    kind: EntryKind,
    name: String,
    folder: String,
    title: String,
) -> Result<Moved> {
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

/// Shows a folder, which can be a location, or the folder a project's file is
/// in, in the system's file manager.
#[tauri::command]
#[specta::specta]
pub async fn show_in_files(app: State<'_, Arc<App>>, kind: EntryKind, name: String) -> Result<()> {
    let app = Arc::clone(&app);
    Ok(tokio::task::spawn_blocking(move || {
        match kind {
            EntryKind::Folder => {
                tauri_plugin_opener::open_path(app.library.folder(&name)?, None::<&str>)?;
            }
            EntryKind::Project => {
                tauri_plugin_opener::reveal_item_in_dir(app.library.path(kind, &name)?)?;
            }
        }
        anyhow::Ok(())
    })
    .await??)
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
