//! The tray icon and its menu with all profiles.

use std::sync::{Mutex, PoisonError};

use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, Wry};

use crate::lang::Language;
use crate::store::Store;

const TRAY: &str = "main";
const PROFILE: &str = "profile:";

/// The menu as it is now. Used only on the main thread.
#[derive(Default)]
struct Shown(Mutex<Current>);

#[derive(Default)]
struct Current {
    profiles: Vec<(u32, String, CheckMenuItem<Wry>)>,
    language: Option<Language>,
}

/// What the menu shows.
struct Picture {
    profiles: Vec<(u32, String)>,
    active: u32,
    language: Language,
}

impl Picture {
    fn new(store: &Store) -> Self {
        let name = |id| store.profiles()[&id].name.clone();
        let profiles = store.order().into_iter().map(|id| (id, name(id))).collect();
        Self {
            profiles,
            active: store.active(),
            language: store.language(),
        }
    }

    fn tooltip(&self) -> String {
        let active = self.profiles.iter().find(|(id, _)| *id == self.active);
        match active {
            Some((_, name)) => format!("ds3-app: {name}"),
            None => "ds3-app".into(),
        }
    }
}

pub fn create(app: &AppHandle, store: &Store) -> tauri::Result<()> {
    let picture = Picture::new(store);
    let mut tray = TrayIconBuilder::with_id(TRAY)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "open" => crate::show_window(app),
            "quit" => app.exit(0),
            id => {
                if let Some(id) = id.strip_prefix(PROFILE).and_then(|id| id.parse().ok()) {
                    crate::choose_profile(app, id);
                }
            }
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                crate::show_window(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.build(app)?;
    app.manage(Shown::default());
    show(app, &picture)
}

/// Brings the menu up to date. Changes are shown in the order of the calls, so
/// call it while the store is locked. Does not wait for the main thread, which
/// may be waiting for the store.
pub fn refresh(app: &AppHandle, store: &Store) {
    let picture = Picture::new(store);
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        let _ = show(&handle, &picture);
    });
}

fn show(app: &AppHandle, picture: &Picture) -> tauri::Result<()> {
    let Some(tray) = app.tray_by_id(TRAY) else {
        return Ok(());
    };
    let shown = app.state::<Shown>();
    let mut shown = shown.0.lock().unwrap_or_else(PoisonError::into_inner);
    let same = shown
        .profiles
        .iter()
        .map(|(id, name, _)| (id, name))
        .eq(picture.profiles.iter().map(|(id, name)| (id, name)));
    // A menu that is open now stays open if only the choice has changed.
    if !same || shown.language != Some(picture.language) {
        let items = picture
            .profiles
            .iter()
            .map(|(id, name)| {
                let key = format!("{PROFILE}{id}");
                // A single «&» would underline the next letter.
                let text = name.replace('&', "&&");
                let item = CheckMenuItem::with_id(app, key, text, true, false, None::<&str>)?;
                Ok((*id, name.clone(), item))
            })
            .collect::<tauri::Result<Vec<_>>>()?;
        let menu = Menu::new(app)?;
        menu.append(&MenuItem::with_id(
            app,
            "open",
            picture.language.text("tray.open"),
            true,
            None::<&str>,
        )?)?;
        menu.append(&PredefinedMenuItem::separator(app)?)?;
        for (_, _, item) in &items {
            menu.append(item)?;
        }
        menu.append(&PredefinedMenuItem::separator(app)?)?;
        menu.append(&MenuItem::with_id(
            app,
            "quit",
            picture.language.text("tray.quit"),
            true,
            None::<&str>,
        )?)?;
        tray.set_menu(Some(menu))?;
        shown.profiles = items;
        shown.language = Some(picture.language);
    }
    // Always, because a click flips the mark by itself.
    for (id, _, item) in &shown.profiles {
        item.set_checked(*id == picture.active)?;
    }
    tray.set_tooltip(Some(picture.tooltip()))
}
