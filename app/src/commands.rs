//! Everything the interface can ask for.

use std::collections::BTreeMap;
use std::sync::atomic::Ordering;

use ds3_core::profile::{MAX_RUMBLE, Profile, Rumble};
use serde::Serialize;
use tauri::{AppHandle, State, WebviewWindow};
use tauri_plugin_autostart::ManagerExt;
use tauri_plugin_dialog::DialogExt;

use crate::App;
use crate::lang::{Language, Texts};
use crate::store::{Settings, Store, StoreError};
use crate::{system, tray, updates};

type Result<T> = std::result::Result<T, String>;

#[derive(Clone, Serialize)]
pub struct AppState {
    profiles: BTreeMap<u32, Profile>,
    /// Numbers of all profiles as the lists show them.
    order: Vec<u32>,
    broken: Vec<String>,
    active: u32,
    settings: Settings,
    autostart: bool,
    has_tray: bool,
    demo: bool,
    version: &'static str,
    updates: updates::Status,
}

/// The new state together with the profile to open.
#[derive(Serialize)]
pub struct Opened {
    state: AppState,
    id: u32,
}

/// The picture for the window. Every change ends here, so the tray is brought up
/// to date as well.
pub fn snapshot(app: &App, handle: &AppHandle, store: &Store) -> AppState {
    tray::refresh(handle, store);
    AppState {
        profiles: store.profiles().clone(),
        order: store.order(),
        broken: store.broken().to_vec(),
        active: store.active(),
        settings: store.settings().clone(),
        autostart: handle.autolaunch().is_enabled().unwrap_or(false),
        has_tray: app.has_tray,
        demo: app.demo,
        version: env!("CARGO_PKG_VERSION"),
        updates: app.updates(),
    }
}

/// An error in the language of the window.
fn say(store: &Store, error: StoreError) -> String {
    error.text(store.language())
}

#[tauri::command]
pub fn get_state(app: State<App>, handle: AppHandle) -> AppState {
    app.refresh.store(true, Ordering::Relaxed);
    snapshot(&app, &handle, &app.store())
}

/// Takes JSON text, so that the profile goes through the same checks as a file.
#[tauri::command]
pub fn save_profile(app: State<App>, handle: AppHandle, id: u32, json: String) -> Result<AppState> {
    let mut store = app.store();
    Profile::from_json(&json)
        .map_err(StoreError::from)
        .and_then(|profile| store.save(id, profile))
        .map_err(|error| say(&store, error))?;
    if store.active() == id {
        app.engine().apply(store.active_profile().clone());
    }
    Ok(snapshot(&app, &handle, &store))
}

#[tauri::command]
pub fn create_profile(app: State<App>, handle: AppHandle) -> Result<Opened> {
    open_new(&app, &handle, Store::create)
}

#[tauri::command]
pub fn duplicate_profile(app: State<App>, handle: AppHandle, id: u32) -> Result<Opened> {
    open_new(&app, &handle, |store| store.duplicate(id))
}

fn open_new(
    app: &App,
    handle: &AppHandle,
    add: impl FnOnce(&mut Store) -> std::result::Result<u32, StoreError>,
) -> Result<Opened> {
    let mut store = app.store();
    let id = add(&mut store).map_err(|error| say(&store, error))?;
    Ok(Opened {
        state: snapshot(app, handle, &store),
        id,
    })
}

#[tauri::command]
pub fn delete_profile(app: State<App>, handle: AppHandle, id: u32) -> Result<AppState> {
    let mut store = app.store();
    if store.delete(id).map_err(|error| say(&store, error))? {
        app.engine().apply(store.active_profile().clone());
    }
    Ok(snapshot(&app, &handle, &store))
}

#[tauri::command]
pub fn apply_profile(app: State<App>, handle: AppHandle, id: u32) -> Result<AppState> {
    app.choose(id).map_err(|error| say(&app.store(), error))?;
    Ok(snapshot(&app, &handle, &app.store()))
}

#[tauri::command]
pub fn set_order(app: State<App>, handle: AppHandle, order: Vec<u32>) -> Result<AppState> {
    let mut store = app.store();
    store.set_order(order).map_err(|error| say(&store, error))?;
    Ok(snapshot(&app, &handle, &store))
}

/// `None` if the user closed the file dialog. Async, because a blocking dialog
/// must not run on the main thread.
#[tauri::command]
pub async fn import_profile(
    app: State<'_, App>,
    handle: AppHandle,
    window: WebviewWindow,
) -> Result<Option<Opened>> {
    let kind = app.store().language().text("dialog.profile_files");
    let file = handle
        .dialog()
        .file()
        .set_parent(&window)
        .add_filter(kind, &["json"])
        .blocking_pick_file();
    let Some(file) = file else { return Ok(None) };
    let path = file.into_path().map_err(|error| error.to_string())?;
    open_new(&app, &handle, |store| store.import(&path)).map(Some)
}

/// Returns `false` if the user closed the file dialog.
#[tauri::command]
pub async fn export_profile(
    app: State<'_, App>,
    handle: AppHandle,
    window: WebviewWindow,
    id: u32,
) -> Result<bool> {
    let (name, kind) = {
        let store = app.store();
        let profile = store.get(id).map_err(|error| say(&store, error))?;
        let kind = store.language().text("dialog.profile_files");
        (profile.name.clone(), kind)
    };
    let file = handle
        .dialog()
        .file()
        .set_parent(&window)
        .add_filter(kind, &["json"])
        .set_file_name(format!("{}.json", file_name(&name)))
        .blocking_save_file();
    let Some(file) = file else { return Ok(false) };
    let path = file.into_path().map_err(|error| error.to_string())?;
    let store = app.store();
    store
        .export(id, &path)
        .map_err(|error| say(&store, error))?;
    Ok(true)
}

fn file_name(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_control() || r#"\/:*?"<>|"#.contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect()
}

#[tauri::command]
pub fn standard_profile(name: String) -> Profile {
    Profile::xbox360(name)
}

#[tauri::command]
pub fn save_settings(
    app: State<App>,
    handle: AppHandle,
    start_minimized: bool,
    minimize_to_tray: bool,
    close_to_tray: bool,
    check_updates: bool,
) -> Result<AppState> {
    let mut store = app.store();
    let settings = Settings {
        start_minimized,
        minimize_to_tray,
        close_to_tray,
        check_updates,
        ..store.settings().clone()
    };
    store
        .save_settings(settings)
        .map_err(|error| say(&store, error))?;
    Ok(snapshot(&app, &handle, &store))
}

#[tauri::command]
pub fn get_texts(app: State<App>) -> Texts {
    app.store().language().for_window()
}

/// `None` follows Windows. The window asks for the new texts afterwards.
#[tauri::command]
pub fn set_language(
    app: State<App>,
    handle: AppHandle,
    language: Option<String>,
) -> Result<AppState> {
    let mut store = app.store();
    let settings = Settings {
        language: language.filter(|code| Language::from_code(code).is_some()),
        ..store.settings().clone()
    };
    store
        .save_settings(settings)
        .map_err(|error| say(&store, error))?;
    Ok(snapshot(&app, &handle, &store))
}

/// Programs to choose a game from.
#[tauri::command]
pub fn running_programs() -> Vec<String> {
    system::programs_with_windows()
}

/// `None` if the user closed the file dialog.
#[tauri::command]
pub async fn pick_program(
    app: State<'_, App>,
    handle: AppHandle,
    window: WebviewWindow,
) -> Result<Option<String>> {
    let kind = app.store().language().text("dialog.program_files");
    let file = handle
        .dialog()
        .file()
        .set_parent(&window)
        .add_filter(kind, &["exe"])
        .blocking_pick_file();
    let Some(file) = file else { return Ok(None) };
    let path = file.into_path().map_err(|error| error.to_string())?;
    Ok(path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned()))
}

#[tauri::command]
pub fn set_game(app: State<App>, handle: AppHandle, program: String, id: u32) -> Result<AppState> {
    let mut store = app.store();
    store
        .set_game(&program, id)
        .map_err(|error| say(&store, error))?;
    Ok(snapshot(&app, &handle, &store))
}

#[tauri::command]
pub fn remove_game(app: State<App>, handle: AppHandle, program: String) -> Result<AppState> {
    let mut store = app.store();
    store
        .remove_game(&program)
        .map_err(|error| say(&store, error))?;
    Ok(snapshot(&app, &handle, &store))
}

/// Not on the main thread: the answer may take a while.
#[tauri::command(async)]
pub fn check_updates(app: State<App>, handle: AppHandle) -> AppState {
    app.set_updates(updates::check());
    snapshot(&app, &handle, &app.store())
}

#[tauri::command]
pub fn open_updates(app: State<App>) -> Result<()> {
    if system::open_page(updates::PAGE) {
        Ok(())
    } else {
        Err(app
            .store()
            .language()
            .fill("error.browser", "detail", updates::PAGE))
    }
}

#[tauri::command]
pub fn set_autostart(app: State<App>, handle: AppHandle, enabled: bool) -> Result<AppState> {
    let autostart = handle.autolaunch();
    let result = if enabled {
        autostart.enable()
    } else {
        autostart.disable()
    };
    result.map_err(|error| {
        app.store()
            .language()
            .fill("error.autostart", "detail", error)
    })?;
    Ok(snapshot(&app, &handle, &app.store()))
}

#[tauri::command]
pub fn test_rumble(app: State<App>, left: u8, right: u8) {
    app.engine().test_rumble(Rumble {
        enabled: true,
        left: left.min(MAX_RUMBLE),
        right: right.min(MAX_RUMBLE),
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_names_are_safe_on_windows() {
        assert_eq!(file_name(r"GTA: San/Andreas\?"), "GTA_ San_Andreas__");
    }
}
