use super::*;

const PAD: &str = r"USB\VID_054C&PID_0268\5&1";

/// A PC in memory. Windows prefers DsHidMini unless `stubborn` is set.
#[derive(Default)]
struct FakePc {
    store: Vec<Package>,
    pad_connected: bool,
    pad_inf: String,
    stubborn: bool,
    bus: Option<String>,
    config: Option<String>,
    state: Option<State>,
    fail_on: Option<&'static str>,
    ignore_installs: bool,
    /// Some program holds the controller, so Windows asks for a restart.
    busy: bool,
    next_inf: u32,
    log: Vec<String>,
}

fn package(inf: &str, catalog: &str, version: Version) -> Package {
    Package {
        inf: inf.into(),
        catalog: catalog.into(),
        version,
        sha256: format!("sha of {catalog} {version}"),
    }
}

fn motioninjoy() -> Package {
    package("oem35.inf", "mij.cat", Version(0, 6, 5, 0))
}

impl FakePc {
    /// The user's PC: MotioninJoy, an old ViGEmBus and somebody's audio driver.
    fn with_motioninjoy() -> Self {
        Self {
            store: vec![
                motioninjoy(),
                package("oem40.inf", "vigembus.cat", Version(1, 17, 333, 0)),
                package("oem1.inf", "audio.cat", Version(1, 0, 0, 0)),
            ],
            pad_connected: true,
            pad_inf: "oem35.inf".into(),
            bus: Some("old bus".into()),
            ..Self::default()
        }
    }

    fn clean() -> Self {
        Self::default()
    }

    fn check(&self, action: &str) -> Result {
        if self.fail_on == Some(action) {
            return Err(SetupError::Windows {
                action: action.into(),
                source: io::Error::other("fake"),
            });
        }
        Ok(())
    }

    fn snapshot(&self) -> (Vec<Package>, String, Option<String>, Option<String>) {
        let mut store = self.store.clone();
        store.sort_by(|a, b| a.inf.cmp(&b.inf));
        (
            store,
            self.pad_inf.clone(),
            self.bus.clone(),
            self.config.clone(),
        )
    }

    fn pad_catalog(&self) -> &str {
        find(&self.store, &self.pad_inf).map_or("", |package| &package.catalog)
    }

    fn changed(&self) -> bool {
        !self.log.is_empty()
    }
}

impl System for FakePc {
    fn packages(&self) -> Result<Vec<Package>> {
        Ok(self.store.clone())
    }
    fn controllers(&self) -> Result<Vec<Controller>> {
        let driver = find(&self.store, &self.pad_inf);
        let pad = Controller {
            id: PAD.into(),
            inf: self.pad_inf.clone(),
            provider: driver.map_or(String::new(), |p| p.catalog.clone()),
            version: driver.map_or(String::new(), |p| p.version.to_string()),
            problem: 0,
        };
        Ok(self.pad_connected.then_some(pad).into_iter().collect())
    }
    fn has_bus(&self) -> Result<bool> {
        Ok(self.bus.is_some())
    }
    fn install(&mut self, bundle: &Bundle) -> Result<bool> {
        let sha256 = bundle.inf_sha256().to_owned();
        let saved = self.state.as_ref().expect("the state is saved first");
        assert!(saved.packages.contains(&sha256));
        self.log.push(format!("install {}", bundle.name));
        self.check(bundle.name)?;
        if self.ignore_installs {
            return Ok(false);
        }
        self.next_inf += 1;
        let inf = format!("oem{}.inf", 50 + self.next_inf);
        if bundle.catalog == DSHIDMINI.catalog && self.pad_connected && !self.stubborn {
            self.pad_inf = inf.clone();
        }
        self.store.push(Package {
            inf,
            catalog: bundle.catalog.into(),
            version: bundle.version,
            sha256,
        });
        Ok(self.busy)
    }
    fn uninstall(&mut self, inf: &str) -> Result<bool> {
        self.log.push(format!("uninstall {inf}"));
        self.check("uninstall")?;
        self.store.retain(|package| package.inf != inf);
        if self.pad_inf == inf {
            self.pad_inf = String::new();
            if !self.stubborn && find(&self.store, "oem35.inf").is_some() {
                self.pad_inf = "oem35.inf".into();
            }
        }
        Ok(false)
    }
    fn bind_controllers(&mut self, inf: &str) -> Result<bool> {
        self.log.push(format!("bind {inf}"));
        self.pad_inf = inf.into();
        Ok(false)
    }
    fn create_bus(&mut self) -> Result<String> {
        self.bus = Some("new bus".into());
        Ok("new bus".into())
    }
    fn remove_bus(&mut self, id: &str) -> Result<bool> {
        assert_eq!(self.bus.take().as_deref(), Some(id));
        Ok(false)
    }
    fn rescan(&mut self) -> Result {
        Ok(())
    }
    fn pause(&mut self, _: Duration) {}
    fn read_config(&self) -> Result<Option<String>> {
        Ok(self.config.clone())
    }
    fn write_config(&mut self, text: &str) -> Result {
        self.log.push("write config".into());
        self.config = Some(text.into());
        Ok(())
    }
    fn remove_config(&mut self) -> Result {
        self.config = None;
        Ok(())
    }
    fn load_state(&self) -> Result<Option<State>> {
        // Through JSON, as in the registry.
        Ok(self
            .state
            .as_ref()
            .map(|state| serde_json::from_str(&serde_json::to_string(state).unwrap()).unwrap()))
    }
    fn save_state(&mut self, state: &State) -> Result {
        self.state = Some(state.clone());
        Ok(())
    }
    fn clear_state(&mut self) -> Result {
        self.state = None;
        Ok(())
    }
}

#[test]
fn installs_next_to_motioninjoy_and_returns_to_it() {
    let mut pc = FakePc::with_motioninjoy();
    let before = pc.snapshot();

    let report = install(&mut pc).unwrap();
    assert_eq!(report.warnings, [""; 0]);
    assert_eq!(pc.pad_catalog(), "dshidmini.cat");
    assert_eq!(pc.bus.as_deref(), Some("old bus"));
    assert!(pc.store.contains(&motioninjoy()));
    assert_eq!(
        pc.log,
        ["write config", "install igfilter", "install DsHidMini"]
    );

    let report = uninstall(&mut pc).unwrap();
    assert_eq!(report.warnings, [""; 0]);
    assert_eq!(pc.snapshot(), before);
    assert_eq!(pc.state, None);
}

#[test]
fn clean_pc_gets_everything_and_loses_everything() {
    let mut pc = FakePc::clean();
    install(&mut pc).unwrap();
    assert_eq!(pc.store.len(), 3);
    assert_eq!(pc.bus.as_deref(), Some("new bus"));
    uninstall(&mut pc).unwrap();
    assert_eq!(pc.snapshot(), FakePc::clean().snapshot());
}

#[test]
fn forces_the_switch_when_windows_keeps_the_old_driver() {
    let mut pc = FakePc::with_motioninjoy();
    pc.stubborn = true;
    let before = pc.snapshot();
    install(&mut pc).unwrap();
    assert_eq!(pc.pad_catalog(), "dshidmini.cat");
    uninstall(&mut pc).unwrap();
    assert_eq!(pc.snapshot(), before);
}

#[test]
fn a_busy_controller_needs_a_replug_and_not_a_restart() {
    let mut pc = FakePc::with_motioninjoy();
    pc.busy = true;
    let report = install(&mut pc).unwrap();
    assert_eq!(report.warnings, [REPLUG]);
    assert!(!report.reboot);
}

#[test]
fn without_a_controller_there_is_nothing_to_replug() {
    let mut pc = FakePc::with_motioninjoy();
    pc.pad_connected = false;
    pc.busy = true;
    let report = install(&mut pc).unwrap();
    assert_eq!(report.warnings, [""; 0]);
    assert!(!report.reboot);
}

#[test]
fn does_not_bind_a_reused_inf_name() {
    let mut pc = FakePc::with_motioninjoy();
    pc.stubborn = true;
    install(&mut pc).unwrap();
    pc.store.retain(|package| package.inf != "oem35.inf");
    pc.store
        .push(package("oem35.inf", "printer.cat", Version(1, 0, 0, 0)));
    pc.log.clear();
    let report = uninstall(&mut pc).unwrap();
    assert!(!pc.log.iter().any(|line| line.starts_with("bind")));
    assert_eq!(report.warnings.len(), 1);
}

#[test]
fn removal_without_the_controller_says_what_to_check() {
    let mut pc = FakePc::with_motioninjoy();
    install(&mut pc).unwrap();
    pc.pad_connected = false;
    let report = uninstall(&mut pc).unwrap();
    assert!(report.warnings[0].contains("не подключён"));
    assert_eq!(pc.state, None);
}

#[test]
fn failed_installation_leaves_no_trace() {
    for step in ["igfilter", "DsHidMini", "ViGEmBus"] {
        let mut pc = FakePc::with_motioninjoy();
        pc.bus = None;
        pc.config = Some("{\n  \"IPCEnabled\": false\n}\n".into());
        let before = pc.snapshot();
        pc.fail_on = Some(step);
        let error = install(&mut pc).unwrap_err();
        assert!(matches!(error, SetupError::RolledBack { .. }), "{error}");
        assert_eq!(pc.snapshot(), before, "{step}");
        assert_eq!(pc.state, None);
    }
}

#[test]
fn success_without_a_driver_is_a_failure() {
    let mut pc = FakePc::with_motioninjoy();
    pc.ignore_installs = true;
    let before = pc.snapshot();
    install(&mut pc).unwrap_err();
    assert_eq!(pc.snapshot(), before);
}

#[test]
fn failed_repair_keeps_the_earlier_installation() {
    let mut pc = FakePc::with_motioninjoy();
    install(&mut pc).unwrap();
    let state = pc.state.clone();
    pc.bus = None;
    pc.fail_on = Some("ViGEmBus");
    install(&mut pc).unwrap_err();
    assert_eq!(pc.pad_catalog(), "dshidmini.cat");
    assert_eq!(pc.state, state);
}

#[test]
fn interrupted_removal_can_be_repeated() {
    let mut pc = FakePc::with_motioninjoy();
    let before = pc.snapshot();
    install(&mut pc).unwrap();
    pc.fail_on = Some("uninstall");
    uninstall(&mut pc).unwrap_err();
    pc.fail_on = None;
    uninstall(&mut pc).unwrap();
    assert_eq!(pc.snapshot(), before);
}

#[test]
fn second_installation_changes_nothing_and_keeps_the_way_back() {
    let mut pc = FakePc::with_motioninjoy();
    let before = pc.snapshot();
    install(&mut pc).unwrap();
    let state = pc.state.clone();
    pc.log.clear();
    install(&mut pc).unwrap();
    assert_eq!(pc.log, ["write config"]);
    assert_eq!(pc.state, state);
    uninstall(&mut pc).unwrap();
    assert_eq!(pc.snapshot(), before);
}

#[test]
fn drivers_of_the_official_installer_stay() {
    let mut pc = FakePc::with_motioninjoy();
    pc.store
        .push(package("oem60.inf", "dshidmini.cat", Version(3, 99, 0, 0)));
    pc.store
        .push(package("oem61.inf", "igfilter.cat", IGFILTER.version));
    let before = pc.snapshot();
    install(&mut pc).unwrap();
    uninstall(&mut pc).unwrap();
    assert_eq!(pc.snapshot().0, before.0);
}

#[test]
fn filter_stays_while_another_dshidmini_needs_it() {
    let mut pc = FakePc::with_motioninjoy();
    install(&mut pc).unwrap();
    pc.store
        .push(package("oem60.inf", "dshidmini.cat", Version(3, 99, 0, 0)));
    let report = uninstall(&mut pc).unwrap();
    assert!(newest(&pc.store, &IGFILTER).is_some());
    assert!(report.warnings[0].contains("igfilter"));
}

#[test]
fn refuses_before_any_change() {
    let mut old_version = FakePc::with_motioninjoy();
    old_version
        .store
        .push(package("oem60.inf", "dshidmini.cat", Version(3, 0, 0, 0)));
    let mut broken_config = FakePc::with_motioninjoy();
    broken_config.config = Some("{".into());
    for mut pc in [old_version, broken_config] {
        install(&mut pc).unwrap_err();
        assert!(!pc.changed());
        assert_eq!(pc.state, None);
    }
}

#[test]
fn nothing_to_remove_is_not_an_error() {
    let mut pc = FakePc::with_motioninjoy();
    let report = uninstall(&mut pc).unwrap();
    assert_eq!(report.warnings.len(), 1);
    assert!(!pc.changed());
}
