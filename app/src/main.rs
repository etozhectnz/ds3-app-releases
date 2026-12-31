//! The ds3-app window, tray icon and commands for the interface.

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod commands;
mod demo;
mod engine;
#[cfg(windows)]
mod hardware;
mod lang;
mod live;
mod store;
mod switcher;
mod system;
mod tray;
mod updates;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use tauri::{AppHandle, Emitter, Manager, RunEvent, WebviewWindow, WindowEvent};
use tauri_plugin_autostart::MacosLauncher;
use tauri_plugin_dialog::{DialogExt, MessageDialogKind};

#[cfg(windows)]
use ds3_driver::is_plugged_in;
use engine::Engine;
use lang::Language;
use live::{LiveView, SharedLive};
use store::{Store, StoreError};
use switcher::Switcher;

/// Passed by Windows when it starts the app at sign-in.
const MINIMIZED_FLAG: &str = "--minimized";
const DEMO_FLAG: &str = "--demo";
const FRAME: Duration = Duration::from_millis(16);
/// How often to look for a controller whose driver is still starting.
const PRESENCE_INTERVAL: Duration = Duration::from_millis(500);
/// How often to look for games. Runs apart from the input thread.
const GAMES_INTERVAL: Duration = Duration::from_secs(2);
/// Leaves the network alone while Windows is still starting.
const FIRST_UPDATE_CHECK: Duration = Duration::from_secs(20);
const UPDATE_INTERVAL: Duration = Duration::from_secs(6 * 60 * 60);
const HIDDEN_PAUSE: Duration = Duration::from_millis(250);

struct App {
    store: Mutex<Store>,
    engine: Mutex<Engine>,
    live: Arc<SharedLive>,
    updates: Mutex<updates::Status>,
    demo: bool,
    /// Without a tray icon a hidden window could not be opened again.
    has_tray: bool,
    /// The interface asked for a full picture, even if nothing changed.
    refresh: AtomicBool,
}

impl App {
    fn store(&self) -> MutexGuard<'_, Store> {
        self.store.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn engine(&self) -> MutexGuard<'_, Engine> {
        self.engine.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn updates(&self) -> updates::Status {
        self.updates
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn set_updates(&self, status: updates::Status) {
        *self.updates.lock().unwrap_or_else(PoisonError::into_inner) = status;
    }

    /// Applies a profile chosen by the user.
    fn choose(&self, id: u32) -> Result<(), StoreError> {
        let mut store = self.store();
        store.set_active(id)?;
        self.engine().apply(store.active_profile().clone());
        Ok(())
    }
}

fn main() {
    let mut builder = tauri::Builder::default();
    // A demonstration reaches no game and must not stand in for the real app.
    if !has_flag(DEMO_FLAG) {
        // Must be first. Two copies would press every button twice.
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, _, _| {
            show_window(app);
        }));
    }
    builder
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_autostart::init(
            MacosLauncher::LaunchAgent,
            Some(vec![MINIMIZED_FLAG]),
        ))
        .invoke_handler(tauri::generate_handler![
            commands::get_state,
            commands::save_profile,
            commands::create_profile,
            commands::duplicate_profile,
            commands::delete_profile,
            commands::apply_profile,
            commands::set_order,
            commands::import_profile,
            commands::export_profile,
            commands::standard_profile,
            commands::save_settings,
            commands::get_texts,
            commands::set_language,
            commands::running_programs,
            commands::pick_program,
            commands::set_game,
            commands::remove_game,
            commands::check_updates,
            commands::open_updates,
            commands::set_autostart,
            commands::test_rumble,
        ])
        .setup(|app| {
            if let Err(error) = start(app.handle()) {
                // Without this the app would vanish without a word.
                app.dialog()
                    .message(error.to_string())
                    .title(Language::system().text("dialog.not_started"))
                    .kind(MessageDialogKind::Error)
                    .blocking_show();
                std::process::exit(1);
            }
            Ok(())
        })
        .on_window_event(on_window_event)
        .build(tauri::generate_context!())
        .expect("the window system works")
        .run(|app, event| {
            if let RunEvent::Exit = event
                && let Some(state) = app.try_state::<App>()
            {
                state.engine().stop();
            }
        });
}

fn has_flag(flag: &str) -> bool {
    std::env::args().skip(1).any(|arg| arg == flag)
}

fn start(app: &AppHandle) -> Result<(), Box<dyn std::error::Error>> {
    let demo = has_flag(DEMO_FLAG) || cfg!(not(windows));

    let store = Store::open(app.path().app_config_dir()?)
        .map_err(|error| error.text(Language::system()))?;
    let live = Arc::new(SharedLive::default());
    let profile = store.active_profile().clone();
    let (sender, connected) = mpsc::channel();
    let engine = start_engine(demo, profile, &live, sender);
    let hidden = store.settings().start_minimized || has_flag(MINIMIZED_FLAG);
    let has_tray = tray::create(app, &store).is_ok();

    app.manage(App {
        store: Mutex::new(store),
        engine: Mutex::new(engine),
        live,
        updates: Mutex::default(),
        demo,
        has_tray,
        refresh: AtomicBool::new(false),
    });
    if !(hidden && has_tray) {
        show_window(app);
    }
    let window = main_window(app).ok_or("no window")?;
    thread::spawn(move || stream_live(&window));
    let handle = app.clone();
    thread::spawn(move || switch_profiles(&handle, &connected));
    if !demo {
        let handle = app.clone();
        thread::spawn(move || look_for_updates(&handle));
    }
    Ok(())
}

#[cfg(windows)]
fn start_engine(
    demo: bool,
    profile: ds3_core::profile::Profile,
    live: &Arc<SharedLive>,
    connected: Sender<()>,
) -> Engine {
    if demo {
        Engine::start(demo::Demo, profile, Arc::clone(live), connected)
    } else {
        Engine::start(hardware::Hardware, profile, Arc::clone(live), connected)
    }
}

#[cfg(not(windows))]
fn start_engine(
    _: bool,
    profile: ds3_core::profile::Profile,
    live: &Arc<SharedLive>,
    connected: Sender<()>,
) -> Engine {
    Engine::start(demo::Demo, profile, Arc::clone(live), connected)
}

/// Picks the profile for the running game and for a newly connected controller.
/// Ends together with the engine.
fn switch_profiles(handle: &AppHandle, connected: &Receiver<()>) {
    let app = handle.state::<App>();
    let mut switcher = Switcher::default();
    loop {
        let connected = match connected.recv_timeout(GAMES_INTERVAL) {
            Ok(()) => true,
            Err(RecvTimeoutError::Timeout) => false,
            Err(RecvTimeoutError::Disconnected) => return,
        };
        // Asked without holding the store.
        let programs = if app.store().settings().games.is_empty() {
            Some(Default::default())
        } else {
            system::running_programs()
        };

        let mut store = app.store();
        let mut next = programs.and_then(|programs| {
            switcher.update(&programs, &store.settings().games, store.active())
        });
        // A cable that lost contact must not take the profile from a game.
        if connected && !switcher.in_game() {
            next = store.automatic().or(next);
        }
        let Some(id) = next.filter(|id| *id != store.active()) else {
            continue;
        };
        store.activate(id);
        app.engine().apply(store.active_profile().clone());
        drop(store);
        announce(handle);
    }
}

fn look_for_updates(handle: &AppHandle) {
    let app = handle.state::<App>();
    thread::sleep(FIRST_UPDATE_CHECK);
    loop {
        if app.store().settings().check_updates {
            app.set_updates(updates::check());
            announce(handle);
        }
        thread::sleep(UPDATE_INTERVAL);
    }
}

/// Tells the window and the tray about a change they did not ask for.
fn announce(handle: &AppHandle) {
    let app = handle.state::<App>();
    let state = commands::snapshot(&app, handle, &app.store());
    let _ = handle.emit("state", state);
}

/// The choice in the tray menu.
fn choose_profile(handle: &AppHandle, id: u32) {
    let app = handle.state::<App>();
    let result = app.choose(id);
    // After a failure too: the click has already moved the mark.
    announce(handle);
    if let Err(error) = result {
        let language = app.store().language();
        handle
            .dialog()
            .message(error.text(language))
            .title(language.text("dialog.not_applied"))
            .kind(MessageDialogKind::Error)
            .show(|_| {});
    }
}

/// Sends the live picture to the window, but only while someone can see it.
fn stream_live(window: &WebviewWindow) {
    let app = window.state::<App>();
    let mut sent = None;
    let mut starting = false;
    let mut checked: Option<Instant> = None;
    loop {
        let visible =
            window.is_visible().unwrap_or(false) && !window.is_minimized().unwrap_or(true);
        if !visible {
            thread::sleep(HIDDEN_PAUSE);
            continue;
        }
        let mut view = LiveView::from(app.live.get());
        if view.is_connected() {
            checked = None;
        } else {
            if checked.is_none_or(|at| at.elapsed() >= PRESENCE_INTERVAL) {
                starting = !app.demo && is_plugged_in();
                checked = Some(Instant::now());
            }
            view = view.with_starting(starting);
        }
        if app.refresh.swap(false, Ordering::Relaxed) || sent.as_ref() != Some(&view) {
            if window.emit("live", &view).is_err() {
                return;
            }
            sent = Some(view);
        }
        thread::sleep(FRAME);
    }
}

#[cfg(not(windows))]
fn is_plugged_in() -> bool {
    false
}

fn main_window(app: &AppHandle) -> Option<WebviewWindow> {
    app.get_webview_window("main")
}

fn show_window(app: &AppHandle) {
    if let Some(window) = main_window(app) {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

fn on_window_event(window: &tauri::Window, event: &WindowEvent) {
    let Some(app) = window.try_state::<App>() else {
        return;
    };
    if !app.has_tray {
        return;
    }
    match event {
        WindowEvent::CloseRequested { api, .. } if app.store().settings().close_to_tray => {
            api.prevent_close();
            let _ = window.hide();
        }
        WindowEvent::Resized(_)
            if app.store().settings().minimize_to_tray
                && window.is_minimized().unwrap_or(false) =>
        {
            let _ = window.hide();
        }
        _ => {}
    }
}
