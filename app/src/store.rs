//! Profiles and settings on disk. Every profile is a file of its own.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::{fs, mem};

use ds3_core::profile::{Profile, ProfileError};
use serde::{Deserialize, Serialize};

use crate::lang::Language;

const DEFAULT_NAME: &str = "Xbox 360";
const MAX_NAME_CHARS: usize = 40;
/// Longest file name in Windows.
const MAX_PROGRAM_CHARS: usize = 255;
/// A real profile takes about 3 KB.
const MAX_FILE_LEN: u64 = 256 * 1024;

#[derive(Debug)]
pub enum StoreError {
    Write(io::Error),
    Read(io::Error),
    NotAProfile,
    /// Made by another version of the app, with this format.
    Version(u32),
    EmptyName,
    LongName,
    NameTaken,
    NotFound,
    NotAProgram,
    LastProfile,
}

impl StoreError {
    /// What the user is told.
    pub fn text(&self, language: Language) -> String {
        match self {
            Self::Write(error) => language.fill("error.write", "detail", error),
            Self::Read(error) => language.fill("error.read", "detail", error),
            Self::NotAProfile => language.text("error.not_a_profile").into(),
            Self::Version(version) => language.fill("error.version", "detail", version),
            Self::EmptyName => language.text("error.empty_name").into(),
            Self::LongName => language.fill("error.long_name", "detail", MAX_NAME_CHARS),
            Self::NameTaken => language.text("error.name_taken").into(),
            Self::NotFound => language.text("error.not_found").into(),
            Self::NotAProgram => language.text("error.not_a_program").into(),
            Self::LastProfile => language.text("error.last_profile").into(),
        }
    }
}

impl From<ProfileError> for StoreError {
    fn from(error: ProfileError) -> Self {
        match error {
            ProfileError::Version(version) => Self::Version(version),
            ProfileError::EmptyName => Self::EmptyName,
            ProfileError::Json(_) | ProfileError::OutOfRange(_) => Self::NotAProfile,
        }
    }
}

type Result<T = ()> = std::result::Result<T, StoreError>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Id of the profile used last.
    pub active: Option<u32>,
    pub start_minimized: bool,
    pub minimize_to_tray: bool,
    pub close_to_tray: bool,
    pub check_updates: bool,
    /// Programs, in lower case, and the profiles to use while they run.
    pub games: BTreeMap<String, u32>,
    /// Profiles in the order of the user. Empty until something was moved.
    pub order: Vec<u32>,
    /// Code of the language. `None` follows Windows.
    pub language: Option<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            active: None,
            start_minimized: false,
            minimize_to_tray: false,
            // Closing for real would switch the gamepad off in the game.
            close_to_tray: true,
            check_updates: true,
            games: BTreeMap::new(),
            order: Vec::new(),
            language: None,
        }
    }
}

pub struct Store {
    dir: PathBuf,
    profiles: BTreeMap<u32, Profile>,
    /// Profile files that could not be read. They are left untouched.
    broken: Vec<String>,
    active: u32,
    settings: Settings,
}

impl Store {
    pub fn open(dir: PathBuf) -> Result<Self> {
        fs::create_dir_all(dir.join("profiles")).map_err(StoreError::Write)?;
        // Damaged settings are not worth refusing to start.
        let settings: Settings = read_limited(&dir.join("settings.json"))
            .ok()
            .and_then(|json| serde_json::from_str(&json).ok())
            .unwrap_or_default();

        let mut store = Self {
            profiles: BTreeMap::new(),
            broken: Vec::new(),
            active: 0,
            settings,
            dir,
        };
        store.load_profiles()?;
        if store.profiles.is_empty() {
            store.add(Profile::xbox360(DEFAULT_NAME))?;
        }
        // A number whose file is gone may later belong to another profile.
        let mut games = mem::take(&mut store.settings.games);
        games.retain(|_, id| store.path(*id).exists());
        store.settings.games = games;
        let mut order = mem::take(&mut store.settings.order);
        order.retain(|id| store.path(*id).exists());
        store.settings.order = order;
        store.active = store.initial_profile();
        Ok(store)
    }

    fn load_profiles(&mut self) -> Result {
        let entries = fs::read_dir(self.dir.join("profiles")).map_err(StoreError::Read)?;
        for entry in entries {
            let path = entry.map_err(StoreError::Read)?.path();
            if path.extension().is_none_or(|extension| extension != "json") {
                continue;
            }
            let id = path
                .file_stem()
                .and_then(|stem| stem.to_str())
                .and_then(|stem| stem.parse().ok());
            match (id, read_profile(&path)) {
                (Some(id), Ok(profile)) => {
                    self.profiles.insert(id, profile);
                }
                _ => self.broken.push(
                    path.file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned(),
                ),
            }
        }
        self.broken.sort();
        Ok(())
    }

    /// The profile marked for automatic use, otherwise the one used last.
    fn initial_profile(&self) -> u32 {
        let last = self
            .settings
            .active
            .filter(|id| self.profiles.contains_key(id));
        self.automatic()
            .or(last)
            .or_else(|| self.profiles.keys().next().copied())
            .expect("there is always a profile")
    }

    /// The profile to use whenever the controller is connected.
    pub fn automatic(&self) -> Option<u32> {
        self.profiles
            .iter()
            .find(|(_, profile)| profile.auto_apply)
            .map(|(&id, _)| id)
    }

    pub fn profiles(&self) -> &BTreeMap<u32, Profile> {
        &self.profiles
    }

    /// All profiles as the lists show them: first those the user has put in
    /// order, then the rest by name.
    pub fn order(&self) -> Vec<u32> {
        let place = |id: &u32| {
            let at = self.settings.order.iter().position(|other| other == id);
            at.unwrap_or(usize::MAX)
        };
        let mut order: Vec<u32> = self.profiles.keys().copied().collect();
        order.sort_by_cached_key(|id| (place(id), self.profiles[id].name.to_lowercase()));
        order
    }

    pub fn set_order(&mut self, mut order: Vec<u32>) -> Result {
        let mut seen = BTreeSet::new();
        order.retain(|id| self.profiles.contains_key(id) && seen.insert(*id));
        self.save_settings(Settings {
            order,
            ..self.settings.clone()
        })
    }

    pub fn broken(&self) -> &[String] {
        &self.broken
    }

    pub fn active(&self) -> u32 {
        self.active
    }

    pub fn active_profile(&self) -> &Profile {
        &self.profiles[&self.active]
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    pub fn language(&self) -> Language {
        Language::new(self.settings.language.as_deref())
    }

    pub fn get(&self, id: u32) -> Result<&Profile> {
        self.profiles.get(&id).ok_or(StoreError::NotFound)
    }

    /// The choice of the user, remembered for the next start.
    pub fn set_active(&mut self, id: u32) -> Result {
        self.get(id)?;
        self.save_settings(Settings {
            active: Some(id),
            ..self.settings.clone()
        })?;
        self.active = id;
        Ok(())
    }

    /// The choice of the app. Falls back to the initial profile if this one
    /// was deleted meanwhile.
    pub fn activate(&mut self, id: u32) {
        self.active = if self.profiles.contains_key(&id) {
            id
        } else {
            self.initial_profile()
        };
    }

    /// Links a program, given by name or path, to a profile.
    pub fn set_game(&mut self, program: &str, id: u32) -> Result {
        self.get(id)?;
        let program = program.rsplit(['\\', '/']).next().unwrap_or_default();
        let program = program.trim().to_lowercase();
        if program.is_empty() || program.chars().count() > MAX_PROGRAM_CHARS {
            return Err(StoreError::NotAProgram);
        }
        let mut settings = self.settings.clone();
        settings.games.insert(program, id);
        self.save_settings(settings)
    }

    pub fn remove_game(&mut self, program: &str) -> Result {
        let mut settings = self.settings.clone();
        settings.games.remove(program);
        self.save_settings(settings)
    }

    pub fn save_settings(&mut self, settings: Settings) -> Result {
        let json = serde_json::to_string_pretty(&settings).expect("settings always serialize");
        write_atomic(&self.dir.join("settings.json"), &json)?;
        self.settings = settings;
        Ok(())
    }

    /// Replaces a profile. Only one profile can be the automatic one.
    pub fn save(&mut self, id: u32, mut profile: Profile) -> Result {
        self.get(id)?;
        profile.name = clean_name(&profile.name)?;
        if self.name_taken(&profile.name, Some(id)) {
            return Err(StoreError::NameTaken);
        }
        let automatic = profile.auto_apply;
        self.write(id, profile)?;
        if automatic {
            let others: Vec<_> = self
                .profiles
                .iter()
                .filter(|(other, profile)| **other != id && profile.auto_apply)
                .map(|(&other, profile)| (other, profile.clone()))
                .collect();
            for (other, mut profile) in others {
                profile.auto_apply = false;
                self.write(other, profile)?;
            }
        }
        Ok(())
    }

    /// Adds a standard Xbox 360 layout.
    pub fn create(&mut self) -> Result<u32> {
        self.add_copy(Profile::xbox360(self.language().text("profile.new")))
    }

    pub fn duplicate(&mut self, id: u32) -> Result<u32> {
        let mut profile = self.get(id)?.clone();
        // Leaves room for the word and a number.
        let name: String = profile.name.chars().take(MAX_NAME_CHARS - 12).collect();
        profile.name = self.language().fill("profile.copy", "name", name);
        self.add_copy(profile)
    }

    pub fn import(&mut self, path: &Path) -> Result<u32> {
        let mut profile = read_profile(path)?;
        profile.name = profile.name.trim().chars().take(MAX_NAME_CHARS).collect();
        self.add_copy(profile)
    }

    pub fn export(&self, id: u32, path: &Path) -> Result {
        write_atomic(path, &self.get(id)?.to_json())
    }

    /// Returns `true` if the active profile was deleted and replaced.
    pub fn delete(&mut self, id: u32) -> Result<bool> {
        self.get(id)?;
        if self.profiles.len() == 1 {
            return Err(StoreError::LastProfile);
        }
        fs::remove_file(self.path(id)).map_err(StoreError::Write)?;
        self.profiles.remove(&id);
        let mut settings = self.settings.clone();
        settings.games.retain(|_, game| *game != id);
        settings.order.retain(|other| *other != id);
        if settings != self.settings {
            self.save_settings(settings)?;
        }
        if self.active != id {
            return Ok(false);
        }
        self.active = self.initial_profile();
        self.set_active(self.active)?;
        Ok(true)
    }

    /// A new profile never takes over the automatic use.
    fn add_copy(&mut self, mut profile: Profile) -> Result<u32> {
        profile.auto_apply = false;
        profile.name = self.free_name(&profile.name);
        self.add(profile)
    }

    fn add(&mut self, profile: Profile) -> Result<u32> {
        // A broken file keeps its number, so it is not overwritten.
        let id = (1..)
            .find(|id| !self.profiles.contains_key(id) && !self.path(*id).exists())
            .expect("there are free numbers");
        self.write(id, profile)?;
        Ok(id)
    }

    fn write(&mut self, id: u32, profile: Profile) -> Result {
        write_atomic(&self.path(id), &profile.to_json())?;
        self.profiles.insert(id, profile);
        Ok(())
    }

    fn path(&self, id: u32) -> PathBuf {
        self.dir.join("profiles").join(format!("{id}.json"))
    }

    fn name_taken(&self, name: &str, except: Option<u32>) -> bool {
        let name = name.to_lowercase();
        self.profiles
            .iter()
            .any(|(id, profile)| Some(*id) != except && profile.name.to_lowercase() == name)
    }

    fn free_name(&self, name: &str) -> String {
        if !self.name_taken(name, None) {
            return name.to_owned();
        }
        let base: String = name.chars().take(MAX_NAME_CHARS - 4).collect();
        (2..)
            .map(|number| format!("{base} {number}"))
            .find(|name| !self.name_taken(name, None))
            .expect("there are free names")
    }
}

fn clean_name(name: &str) -> Result<String> {
    let name = name.trim();
    if name.is_empty() {
        return Err(StoreError::EmptyName);
    }
    if name.chars().count() > MAX_NAME_CHARS {
        return Err(StoreError::LongName);
    }
    Ok(name.to_owned())
}

fn read_profile(path: &Path) -> Result<Profile> {
    Ok(Profile::from_json(&read_limited(path)?)?)
}

fn read_limited(path: &Path) -> Result<String> {
    let len = fs::metadata(path).map_err(StoreError::Read)?.len();
    if len > MAX_FILE_LEN {
        return Err(StoreError::NotAProfile);
    }
    let bytes = fs::read(path).map_err(StoreError::Read)?;
    String::from_utf8(bytes).map_err(|_| StoreError::NotAProfile)
}

/// A crash or a full disk leaves the previous file intact.
fn write_atomic(path: &Path, content: &str) -> Result {
    let mut temporary = path.as_os_str().to_owned();
    temporary.push(".tmp");
    let temporary = PathBuf::from(temporary);
    let write = || {
        let mut file = fs::File::create(&temporary)?;
        file.write_all(content.as_bytes())?;
        file.sync_all()?;
        mem::drop(file);
        fs::rename(&temporary, path)
    };
    write().map_err(|error| {
        let _ = fs::remove_file(&temporary);
        StoreError::Write(error)
    })
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::*;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let number = NEXT.fetch_add(1, Ordering::Relaxed);
            let name = format!("ds3-app-test-{}-{number}", std::process::id());
            let dir = std::env::temp_dir().join(name);
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn open(&self) -> Store {
            Store::open(self.0.clone()).unwrap()
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn first_start_creates_the_standard_profile() {
        let dir = TempDir::new();
        assert_eq!(dir.open().active_profile().name, DEFAULT_NAME);
        assert_eq!(dir.open().profiles().len(), 1);
    }

    #[test]
    fn changes_survive_a_restart() {
        let dir = TempDir::new();
        let mut store = dir.open();
        let id = store.create().unwrap();
        let mut profile = store.get(id).unwrap().clone();
        profile.name = " GTA ".into();
        profile.rumble.left = 150;
        store.save(id, profile).unwrap();
        let saved = dir.open().get(id).unwrap().clone();
        assert_eq!((saved.name.as_str(), saved.rumble.left), ("GTA", 150));
    }

    #[test]
    fn automatic_profile_wins_over_the_last_one() {
        let dir = TempDir::new();
        let mut store = dir.open();
        let first = store.active();
        let second = store.create().unwrap();
        store.set_active(second).unwrap();
        assert_eq!(dir.open().active(), first);

        let mut profile = store.get(first).unwrap().clone();
        profile.auto_apply = false;
        store.save(first, profile).unwrap();
        assert_eq!(dir.open().active(), second);
    }

    #[test]
    fn only_one_profile_is_automatic() {
        let dir = TempDir::new();
        let mut store = dir.open();
        let first = store.active();
        let second = store.create().unwrap();
        let mut profile = store.get(second).unwrap().clone();
        profile.auto_apply = true;
        store.save(second, profile).unwrap();
        assert!(!dir.open().get(first).unwrap().auto_apply);
    }

    #[test]
    fn broken_files_are_reported_and_kept() {
        let dir = TempDir::new();
        dir.open();
        let broken = dir.0.join("profiles/2.json");
        fs::write(&broken, "{").unwrap();
        let mut store = dir.open();
        assert_eq!(store.broken(), ["2.json"]);
        assert_eq!(store.create().unwrap(), 3);
        assert_eq!(fs::read_to_string(broken).unwrap(), "{");
    }

    #[test]
    fn names_are_checked() {
        let dir = TempDir::new();
        let mut store = dir.open();
        let id = store.create().unwrap();
        let mut save = |name: &str| store.save(id, Profile::xbox360(name));
        assert!(matches!(save(" "), Err(StoreError::EmptyName)));
        assert!(matches!(save("xbox 360"), Err(StoreError::NameTaken)));
        assert!(matches!(save(&"я".repeat(41)), Err(StoreError::LongName)));
        save(&"я".repeat(40)).unwrap();
        let copy = store.duplicate(id).unwrap();
        let second = store.duplicate(id).unwrap();
        assert_ne!(
            store.get(copy).unwrap().name,
            store.get(second).unwrap().name
        );
        assert!(store.get(second).unwrap().name.chars().count() <= 40);
    }

    #[test]
    fn the_language_is_kept_and_names_new_profiles() {
        let dir = TempDir::new();
        let mut store = dir.open();
        for (code, name) in [("en", "New profile"), ("ru", "Новый профиль")] {
            let settings = Settings {
                language: Some(code.into()),
                ..store.settings().clone()
            };
            store.save_settings(settings).unwrap();
            let mut store = dir.open();
            assert_eq!(store.language().code(), code);
            let id = store.create().unwrap();
            assert_eq!(store.get(id).unwrap().name, name);
        }
    }

    #[test]
    fn deleting_the_active_profile_switches_to_another() {
        let dir = TempDir::new();
        let mut store = dir.open();
        let first = store.active();
        let second = store.create().unwrap();
        assert!(store.delete(first).unwrap());
        assert_eq!(store.active(), second);
        assert!(matches!(store.delete(second), Err(StoreError::LastProfile)));
    }

    #[test]
    fn export_and_import_keep_the_layout() {
        let dir = TempDir::new();
        let mut store = dir.open();
        let file = dir.0.join("exported.json");
        store.export(store.active(), &file).unwrap();
        let id = store.import(&file).unwrap();
        assert_eq!(store.get(id).unwrap().name, "Xbox 360 2");
        assert_eq!(
            store.get(id).unwrap().buttons,
            store.active_profile().buttons
        );
        fs::write(&file, r#"{"hello": 1}"#).unwrap();
        assert!(matches!(store.import(&file), Err(StoreError::NotAProfile)));
    }

    #[test]
    fn games_are_kept_by_file_name_and_go_with_their_profile() {
        let dir = TempDir::new();
        let mut store = dir.open();
        let first = store.active();
        let second = store.create().unwrap();
        store.set_game(r"F:\Games\AC\ACS.exe", second).unwrap();
        store.set_game("gta_sa.exe", first).unwrap();
        assert!(matches!(
            store.set_game(r"F:\", first),
            Err(StoreError::NotAProgram)
        ));
        assert_eq!(dir.open().settings().games["acs.exe"], second);

        store.delete(second).unwrap();
        let games = dir.open().settings().games.clone();
        assert_eq!(games, BTreeMap::from([("gta_sa.exe".into(), first)]));
        store.remove_game("gta_sa.exe").unwrap();
        assert!(dir.open().settings().games.is_empty());
    }

    #[test]
    fn profiles_keep_the_order_of_the_user() {
        let dir = TempDir::new();
        let mut store = dir.open();
        let mut add = |name: &str| {
            let id = store.create().unwrap();
            store.save(id, Profile::xbox360(name)).unwrap();
            id
        };
        let (gta, ac) = (add("gta"), add("AC"));
        let first = 1;
        assert_eq!(store.order(), [ac, gta, first]);

        store.set_order(vec![first, ac, 99, first, gta]).unwrap();
        assert_eq!(dir.open().order(), [first, ac, gta]);

        // New ones go to the end, and a number used again starts afresh.
        store.delete(ac).unwrap();
        assert_eq!(store.create().unwrap(), ac);
        assert_eq!(store.order(), [first, gta, ac]);
        assert_eq!(dir.open().order(), [first, gta, ac]);
    }

    #[test]
    fn games_of_a_missing_profile_are_forgotten_but_not_of_a_broken_one() {
        let dir = TempDir::new();
        dir.open();
        fs::write(dir.0.join("profiles/2.json"), "{").unwrap();
        let json = r#"{"games": {"a.exe": 2, "b.exe": 7}}"#;
        fs::write(dir.0.join("settings.json"), json).unwrap();
        assert_eq!(
            dir.open().settings().games,
            BTreeMap::from([("a.exe".into(), 2)])
        );
    }

    #[test]
    fn a_choice_of_the_app_is_not_remembered() {
        let dir = TempDir::new();
        let mut store = dir.open();
        let first = store.active();
        let mut profile = store.active_profile().clone();
        profile.auto_apply = false;
        store.save(first, profile).unwrap();
        let second = store.create().unwrap();
        store.set_active(first).unwrap();
        store.activate(second);
        assert_eq!((store.active(), dir.open().active()), (second, first));
        store.activate(99);
        assert_eq!(store.active(), first);
    }

    #[test]
    fn damaged_settings_fall_back_to_defaults() {
        let dir = TempDir::new();
        fs::write(dir.0.join("settings.json"), "oops").unwrap();
        assert_eq!(dir.open().settings(), &Settings::default());
    }
}
