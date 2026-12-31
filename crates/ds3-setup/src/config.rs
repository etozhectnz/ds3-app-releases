//! Settings of DsHidMini in `%ProgramData%\DsHidMini\DsHidMini.json`.
//!
//! Only two values are changed, the rest of the file belongs to the user.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use thiserror::Error;

/// Games do not see the controller itself in this mode (D-004).
const MODE: &str = "DS4Windows";
const MODE_KEY: &str = "HidDeviceMode";
const IPC_KEY: &str = "IPCEnabled";

#[derive(Debug, Error)]
#[error("файл настроек DsHidMini.json повреждён, исправьте или удалите его: {0}")]
pub struct ConfigError(String);

/// What was in the file before.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Previous {
    file_existed: bool,
    mode: Option<Value>,
    ipc: Option<Value>,
}

#[derive(Debug, PartialEq)]
pub enum Restored {
    Unchanged,
    Write(String),
    Remove,
}

/// Turns on the mode and the shared memory the app reads.
pub fn enable(text: Option<&str>) -> Result<(String, Previous), ConfigError> {
    let mut root = parse(text.unwrap_or("{}"))?;
    let ipc = root.insert(IPC_KEY.into(), true.into());
    let global = root
        .entry("Global")
        .or_insert_with(|| Map::new().into())
        .as_object_mut()
        .ok_or_else(|| ConfigError("Global".into()))?;
    let mode = global.insert(MODE_KEY.into(), MODE.into());
    let previous = Previous {
        file_existed: text.is_some(),
        mode,
        ipc,
    };
    Ok((print(root), previous))
}

/// Undoes [`enable`]. Values changed by someone else since then are kept.
pub fn restore(text: &str, previous: &Previous) -> Result<Restored, ConfigError> {
    let original = parse(text)?;
    let mut root = original.clone();
    if let Some(global) = root.get_mut("Global").and_then(Value::as_object_mut) {
        put_back(global, MODE_KEY, &MODE.into(), &previous.mode);
        if global.is_empty() {
            root.remove("Global");
        }
    }
    put_back(&mut root, IPC_KEY, &true.into(), &previous.ipc);
    Ok(if root.is_empty() && !previous.file_existed {
        Restored::Remove
    } else if root == original {
        Restored::Unchanged
    } else {
        Restored::Write(print(root))
    })
}

/// Whether some controller has its own mode, which wins over the common one.
pub fn has_other_device_mode(text: &str) -> bool {
    let Ok(root) = parse(text) else { return false };
    let Some(devices) = root.get("Devices").and_then(Value::as_object) else {
        return false;
    };
    devices
        .values()
        .filter_map(|device| device.get(MODE_KEY))
        .any(|mode| mode != MODE)
}

fn put_back(object: &mut Map<String, Value>, key: &str, ours: &Value, previous: &Option<Value>) {
    if object.get(key) != Some(ours) {
        return;
    }
    match previous {
        Some(value) => object.insert(key.into(), value.clone()),
        None => object.remove(key),
    };
}

fn parse(text: &str) -> Result<Map<String, Value>, ConfigError> {
    let text = text.trim_start_matches('\u{feff}');
    serde_json::from_str(text).map_err(|error| ConfigError(error.to_string()))
}

fn print(root: Map<String, Value>) -> String {
    format!("{:#}\n", Value::Object(root))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_file_is_removed_again() {
        let (text, previous) = enable(None).unwrap();
        assert!(text.contains(r#""HidDeviceMode": "DS4Windows""#));
        assert!(text.contains(r#""IPCEnabled": true"#));
        assert_eq!(restore(&text, &previous).unwrap(), Restored::Remove);
    }

    #[test]
    fn users_values_come_back() {
        let old = "\u{feff}{\"IPCEnabled\":false,\"Global\":{\"HidDeviceMode\":\"SXS\",\"X\":1},\"Devices\":{}}";
        let (text, previous) = enable(Some(old)).unwrap();
        let Restored::Write(back) = restore(&text, &previous).unwrap() else {
            panic!("the file must be rewritten");
        };
        assert_eq!(parse(&back).unwrap(), parse(old).unwrap());
    }

    #[test]
    fn later_changes_are_kept() {
        let (text, previous) = enable(Some("{}")).unwrap();
        let changed = text.replace("DS4Windows", "SDF");
        let Restored::Write(back) = restore(&changed, &previous).unwrap() else {
            panic!("the file must be rewritten");
        };
        assert!(back.contains("SDF"));
    }

    #[test]
    fn broken_file_is_an_error() {
        assert!(enable(Some("{")).is_err());
        assert!(enable(Some("[]")).is_err());
        assert!(enable(Some(r#"{"Global":1}"#)).is_err());
    }

    #[test]
    fn finds_a_controller_with_its_own_mode() {
        let with = |mode| format!(r#"{{"Devices":{{"AA":{{"HidDeviceMode":"{mode}"}}}}}}"#);
        assert!(has_other_device_mode(&with("SDF")));
        assert!(!has_other_device_mode(&with("DS4Windows")));
        assert!(!has_other_device_mode("{}"));
    }
}
