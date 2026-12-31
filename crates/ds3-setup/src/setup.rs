//! What to install, in which order, and how to undo it.

use std::io;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::bundle::{Bundle, DSHIDMINI, IGFILTER, VIGEMBUS};
use crate::config::{self, ConfigError, Previous, Restored};
use crate::inf::Version;

/// How long Windows may take to switch the controller to another driver.
const SWITCH_ATTEMPTS: u32 = 10;
const SWITCH_INTERVAL: Duration = Duration::from_secs(1);

const REPLUG: &str = "Геймпад занят другой программой, например Steam. Отключите его и \
    подключите снова в тот же порт USB. Первый запуск может занять около минуты.";

#[derive(Debug, Error)]
pub enum SetupError {
    #[error("{action}: {source}")]
    Windows { action: String, source: io::Error },
    #[error(transparent)]
    Config(#[from] ConfigError),
    #[error("{0}")]
    Refused(String),
    #[error("{cause}\nИзменения отменены.")]
    RolledBack { cause: Box<SetupError> },
    #[error(
        "{cause}\nОтменить изменения полностью не удалось: {rollback}\nЗапустите ds3-setup uninstall ещё раз."
    )]
    RollbackFailed {
        cause: Box<SetupError>,
        rollback: Box<SetupError>,
    },
}

pub type Result<T = ()> = std::result::Result<T, SetupError>;

/// A driver package in the Windows driver store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Package {
    /// Published name, such as `oem35.inf`.
    pub inf: String,
    pub catalog: String,
    pub version: Version,
    pub sha256: String,
}

/// A connected DualShock 3.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Controller {
    pub id: String,
    pub inf: String,
    pub provider: String,
    pub version: String,
    /// Device Manager problem code, 0 if it works.
    pub problem: u32,
}

/// The driver a controller had before the installation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OldDriver {
    inf: String,
    /// `None` for drivers that are part of Windows.
    sha256: Option<String>,
    provider: String,
    version: String,
}

/// Everything this program added. Saved before each change.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    /// Checksums of the added INF files, in the order of installation.
    packages: Vec<String>,
    /// Instance id of the ViGEmBus device.
    bus: Option<String>,
    config: Option<Previous>,
    old_drivers: Vec<OldDriver>,
}

/// Everything the installer needs from Windows. `bool` results tell whether
/// Windows asks for a restart.
pub trait System {
    fn packages(&self) -> Result<Vec<Package>>;
    fn controllers(&self) -> Result<Vec<Controller>>;
    fn has_bus(&self) -> Result<bool>;

    fn install(&mut self, bundle: &Bundle) -> Result<bool>;
    fn uninstall(&mut self, inf: &str) -> Result<bool>;
    /// Switches connected controllers to this driver even if Windows prefers another.
    fn bind_controllers(&mut self, inf: &str) -> Result<bool>;
    fn create_bus(&mut self) -> Result<String>;
    fn remove_bus(&mut self, id: &str) -> Result<bool>;
    fn rescan(&mut self) -> Result;
    fn pause(&mut self, time: Duration);

    fn read_config(&self) -> Result<Option<String>>;
    fn write_config(&mut self, text: &str) -> Result;
    fn remove_config(&mut self) -> Result;

    fn load_state(&self) -> Result<Option<State>>;
    fn save_state(&mut self, state: &State) -> Result;
    fn clear_state(&mut self) -> Result;
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub reboot: bool,
    pub warnings: Vec<String>,
    pub controllers: Vec<Controller>,
}

/// Packages that are missing, or the reason not to install at all.
pub fn plan(system: &impl System) -> Result<Vec<&'static Bundle>> {
    let packages = system.packages()?;
    let mut missing = Vec::new();
    for bundle in [&IGFILTER, &DSHIDMINI] {
        match newest(&packages, bundle) {
            None => missing.push(bundle),
            Some(found) if found.version < bundle.version => {
                let ours = system
                    .load_state()?
                    .is_some_and(|state| state.packages.contains(&found.sha256));
                let advice = if ours {
                    "Сначала выполните ds3-setup uninstall."
                } else {
                    "Его поставила другая программа. Обновите или удалите его сами и повторите."
                };
                return Err(SetupError::Refused(format!(
                    "Уже установлен старый {} {}, нужен {}. {advice} Ничего не изменено.",
                    bundle.name, found.version, bundle.version
                )));
            }
            Some(_) => {}
        }
    }
    // Any working ViGEmBus is good enough and may belong to another program.
    if !system.has_bus()? {
        missing.push(&VIGEMBUS);
    }
    Ok(missing)
}

/// Adds what is missing. If something fails, removes what this call added.
pub fn install(system: &mut impl System) -> Result<Report> {
    let missing = plan(system)?;
    if let Some(broken) = missing.iter().find(|bundle| !bundle.is_intact()) {
        return Err(SetupError::Refused(format!(
            "Файлы драйвера {} в установщике повреждены. Ничего не изменено.",
            broken.name
        )));
    }
    let text = system.read_config()?;
    let (new_text, previous) = config::enable(text.as_deref())?;
    let before = system.load_state()?.unwrap_or_default();

    let mut report = Report::default();
    if config::has_other_device_mode(&new_text) {
        report.warnings.push(
            "В DsHidMini.json у отдельного геймпада задан свой режим. Игры могут увидеть два геймпада."
                .into(),
        );
    }
    let mut state = before.clone();
    if state.old_drivers.is_empty() {
        state.old_drivers = old_drivers(system)?;
    }
    state.config.get_or_insert(previous);

    let mut replug = match add(system, &mut state, &missing, &new_text, &mut report) {
        Ok(replug) => replug,
        Err(cause) => {
            let cause = Box::new(cause);
            // The original error is what the user needs, so it is kept in both cases.
            return Err(match undo(system, state, &before, &mut report) {
                Ok(()) => SetupError::RolledBack { cause },
                Err(rollback) => SetupError::RollbackFailed {
                    cause,
                    rollback: Box::new(rollback),
                },
            });
        }
    };
    match switch_to_dshidmini(system) {
        Ok(more) => replug |= more,
        Err(error) => report
            .warnings
            .push(format!("Драйверы установлены, но {error}")),
    }
    report.controllers = system.controllers()?;
    if replug && !report.controllers.is_empty() {
        report.warnings.push(REPLUG.into());
    }
    Ok(report)
}

/// Removes everything recorded and returns controllers to their old driver.
pub fn uninstall(system: &mut impl System) -> Result<Report> {
    let mut report = Report::default();
    match system.load_state()? {
        Some(state) => undo(system, state, &State::default(), &mut report)?,
        None => report
            .warnings
            .push("ds3-setup ничего не устанавливал, удалять нечего.".into()),
    }
    report.controllers = system.controllers()?;
    Ok(report)
}

/// Tells whether the controller has to be replugged.
fn add(
    system: &mut impl System,
    state: &mut State,
    missing: &[&Bundle],
    config: &str,
    report: &mut Report,
) -> Result<bool> {
    // Written first: the driver reads the mode when it starts.
    system.save_state(state)?;
    system.write_config(config)?;
    let mut replug = false;
    for bundle in missing {
        if bundle.catalog == VIGEMBUS.catalog {
            state.bus = Some(system.create_bus()?);
            system.save_state(state)?;
        }
        let sha256 = bundle.inf_sha256();
        let was_there = system.packages()?.iter().any(|p| p.sha256 == sha256);
        if !was_there && !state.packages.iter().any(|known| known == sha256) {
            state.packages.push(sha256.to_owned());
            system.save_state(state)?;
        }
        let restart = system.install(bundle)?;
        // The other two serve only the controller, so a replug is enough. The
        // last answer counts: for igfilter alone Windows asks also about mice.
        if bundle.catalog == VIGEMBUS.catalog {
            report.reboot |= restart;
        } else {
            replug = restart;
        }
        if !system.packages()?.iter().any(|p| p.sha256 == sha256) {
            return Err(SetupError::Refused(format!(
                "Windows не добавила драйвер {}, хотя не сообщила об ошибке.",
                bundle.name
            )));
        }
    }
    Ok(replug)
}

/// Removes what is in `state` but not in `keep`.
fn undo(system: &mut impl System, mut state: State, keep: &State, report: &mut Report) -> Result {
    if state.bus != keep.bus
        && let Some(id) = &state.bus
    {
        report.reboot |= system.remove_bus(id)?;
        state.bus = None;
        system.save_state(&state)?;
    }
    // Backwards: DsHidMini goes before the filter it depends on.
    for sha256 in state.packages.clone().into_iter().rev() {
        if keep.packages.contains(&sha256) {
            continue;
        }
        let packages = system.packages()?;
        let still_needed =
            sha256 == IGFILTER.inf_sha256() && newest(&packages, &DSHIDMINI).is_some();
        if still_needed {
            report.warnings.push(
                "igfilter оставлен: он нужен драйверу DsHidMini, который поставила другая программа."
                    .into(),
            );
        } else if let Some(package) = packages.iter().find(|p| p.sha256 == sha256) {
            report.reboot |= system.uninstall(&package.inf)?;
        }
        state.packages.retain(|known| *known != sha256);
        system.save_state(&state)?;
    }
    if keep.config.is_none()
        && let Some(previous) = &state.config
    {
        restore_config(system, previous, report)?;
        state.config = None;
        system.save_state(&state)?;
    }
    if keep.packages.is_empty() {
        // The drivers are gone already, so a failure here is not an error.
        match return_old_drivers(system, &state.old_drivers, report) {
            Ok(()) => {}
            Err(error) => report.warnings.push(error.to_string()),
        }
    }
    if *keep == State::default() {
        system.clear_state()
    } else {
        system.save_state(keep)
    }
}

fn restore_config(system: &mut impl System, previous: &Previous, report: &mut Report) -> Result {
    let Some(text) = system.read_config()? else {
        return Ok(());
    };
    match config::restore(&text, previous) {
        Ok(Restored::Write(text)) => system.write_config(&text),
        Ok(Restored::Remove) => system.remove_config(),
        Ok(Restored::Unchanged) => Ok(()),
        Err(error) => {
            report.warnings.push(error.to_string());
            Ok(())
        }
    }
}

fn old_drivers(system: &impl System) -> Result<Vec<OldDriver>> {
    let packages = system.packages()?;
    Ok(system
        .controllers()?
        .into_iter()
        .filter(|controller| !controller.inf.is_empty())
        .filter(|controller| !uses(controller, &packages, &DSHIDMINI))
        .map(|controller| OldDriver {
            sha256: find(&packages, &controller.inf).map(|package| package.sha256.clone()),
            inf: controller.inf,
            provider: controller.provider,
            version: controller.version,
        })
        .collect())
}

/// Tells whether the controller has to be replugged.
fn switch_to_dshidmini(system: &mut impl System) -> Result<bool> {
    if system.controllers()?.is_empty() {
        return Ok(false);
    }
    let packages = system.packages()?;
    let Some(target) = newest(&packages, &DSHIDMINI) else {
        return Ok(false);
    };
    let switched = |controllers: &[Controller]| {
        !controllers.is_empty()
            && controllers
                .iter()
                .all(|controller| uses(controller, &packages, &DSHIDMINI))
    };
    if wait_for(system, switched)? {
        return Ok(false);
    }
    Ok(system.bind_controllers(&target.inf)? || !wait_for(system, switched)?)
}

fn return_old_drivers(
    system: &mut impl System,
    old_drivers: &[OldDriver],
    report: &mut Report,
) -> Result {
    let Some(old) = old_drivers.first() else {
        return Ok(());
    };
    // Compared without the instance id: it changes with the USB port.
    let returned = |controllers: &[Controller]| {
        !controllers.is_empty()
            && controllers.iter().all(|now| {
                old_drivers
                    .iter()
                    .any(|old| now.provider == old.provider && now.version == old.version)
            })
    };
    system.rescan()?;
    if system.controllers()?.is_empty() {
        report.warnings.push(format!(
            "Геймпад не подключён. Подключите его и проверьте командой ds3-setup status, \
             что вернулся прежний драйвер ({} {}).",
            old.provider, old.version
        ));
        return Ok(());
    }
    if wait_for(system, returned)? {
        return Ok(());
    }
    // `oemNN.inf` names are reused, so the content must match too.
    let packages = system.packages()?;
    let available = old_drivers.iter().find_map(|old| {
        packages
            .iter()
            .find(|package| Some(&package.sha256) == old.sha256.as_ref())
    });
    if let Some(package) = available {
        report.reboot |= system.bind_controllers(&package.inf)?;
        if wait_for(system, returned)? {
            return Ok(());
        }
    }
    report.warnings.push(format!(
        "Прежний драйвер ({} {}) пока не подхватился. Переподключите геймпад в тот же порт USB. \
         Если не поможет, верните драйвер из копии: scripts\\drivers.ps1 restore.",
        old.provider, old.version
    ));
    Ok(())
}

fn wait_for(system: &mut impl System, done: impl Fn(&[Controller]) -> bool) -> Result<bool> {
    for _ in 0..SWITCH_ATTEMPTS {
        if done(&system.controllers()?) {
            return Ok(true);
        }
        system.pause(SWITCH_INTERVAL);
    }
    Ok(false)
}

fn find<'a>(packages: &'a [Package], inf: &str) -> Option<&'a Package> {
    packages.iter().find(|p| p.inf.eq_ignore_ascii_case(inf))
}

/// The newest installed version of this driver, whoever installed it.
pub fn newest<'a>(packages: &'a [Package], bundle: &Bundle) -> Option<&'a Package> {
    packages
        .iter()
        .filter(|package| is_version_of(package, bundle))
        .max_by_key(|package| package.version)
}

pub fn uses(controller: &Controller, packages: &[Package], bundle: &Bundle) -> bool {
    find(packages, &controller.inf).is_some_and(|package| is_version_of(package, bundle))
}

fn is_version_of(package: &Package, bundle: &Bundle) -> bool {
    package.catalog.eq_ignore_ascii_case(bundle.catalog)
}

#[cfg(test)]
#[path = "setup_tests.rs"]
mod tests;
