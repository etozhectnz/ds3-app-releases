//! User profiles: what every physical control does. Stored as JSON.

use std::collections::BTreeMap;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::input::Button;

/// Version of the JSON format. Increase it when old files stop being readable.
pub const FORMAT_VERSION: u32 = 1;

/// Lowest maximum zone of a stick, a trigger or a pressure sensor, in percent.
pub const MIN_MAX_ZONE: u8 = 50;

/// Highest rumble strength, in percent.
pub const MAX_RUMBLE: u8 = 150;

/// Buttons of the virtual gamepad, named after the Xbox 360 layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum PadButton {
    A,
    B,
    X,
    Y,
    LeftBumper,
    RightBumper,
    Back,
    Start,
    Guide,
    LeftStick,
    RightStick,
    DpadUp,
    DpadDown,
    DpadLeft,
    DpadRight,
}

/// Triggers and stick directions of the virtual gamepad.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum PadAxis {
    LeftTrigger,
    RightTrigger,
    LeftUp,
    LeftDown,
    LeftLeft,
    LeftRight,
    RightUp,
    RightDown,
    RightLeft,
    RightRight,
}

/// What a stick direction or a tilt drives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    Button(PadButton),
    Axis(PadAxis),
}

/// Which virtual gamepad games see.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutputKind {
    /// Xbox 360, for XInput games.
    #[default]
    Xbox360,
    /// DualShock 4, for DirectInput games.
    DualShock4,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ButtonMap {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub digital: Option<PadButton>,
    /// Axis driven by the pressure sensor. `None` keeps the sensor off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub analog: Option<PadAxis>,
    /// Pressure in percent needed before the digital button counts as pressed.
    #[serde(default)]
    pub threshold: u8,
    // The rest shapes what the axis gets, in percent. It is left out of the file
    // while unused, because older versions of the app reject unknown fields.
    /// Pressure that is ignored.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub deadzone: u8,
    /// Pressure at which the axis is already full.
    #[serde(default = "full", skip_serializing_if = "is_full")]
    pub max_zone: u8,
    /// How slowly the axis starts: 0 is a straight line, 100 the most curved.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub smoothness: u8,
    /// How slowly the axis approaches the end, on the same scale.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub end_smoothness: u8,
}

impl Default for ButtonMap {
    fn default() -> Self {
        Self {
            digital: None,
            analog: None,
            threshold: 0,
            deadzone: 0,
            max_zone: 100,
            smoothness: 0,
            end_smoothness: 0,
        }
    }
}

fn full() -> u8 {
    100
}

fn is_zero(percent: &u8) -> bool {
    *percent == 0
}

fn is_full(percent: &u8) -> bool {
    *percent == 100
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AxisMap {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<Target>,
    /// Part of the travel, in percent, that is ignored.
    #[serde(default)]
    pub deadzone: u8,
}

/// How a stick treats its dead zone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ZoneShape {
    /// Each axis on its own. Small sideways movement is lost, which keeps
    /// the stick on straight lines.
    #[default]
    Cross,
    /// Both axes are ignored inside a square. Outside it the direction never
    /// changes.
    Square,
    /// By distance from the center. The direction never changes.
    Round,
    /// No dead zone at all: games get exactly what the stick reports.
    Direct,
}

/// How the travel left after the dead zone is spread over what games get.
/// [`ZoneShape::Direct`] ignores it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StickRange {
    /// Lowest value, in percent, that games get once the stick moves. Skips
    /// the dead zone built into a game.
    pub anti_deadzone: u8,
    /// Travel, in percent, that already counts as full.
    pub max_zone: u8,
    /// How slowly the stick starts: 0 is a straight line, 100 the most curved.
    /// Left out of the file while unused, like the fields of [`ButtonMap`].
    #[serde(default, skip_serializing_if = "is_zero")]
    pub smoothness: u8,
    /// How slowly the stick approaches the end, on the same scale.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub end_smoothness: u8,
}

impl Default for StickRange {
    fn default() -> Self {
        Self {
            anti_deadzone: 0,
            max_zone: 100,
            smoothness: 0,
            end_smoothness: 0,
        }
    }
}

/// One setting of both triggers that games see, in percent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TriggerPercents {
    pub left: u8,
    pub right: u8,
}

impl TriggerPercents {
    fn full() -> Self {
        Self {
            left: 100,
            right: 100,
        }
    }
}

/// Four directions of a stick or of the tilt sensor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Directions {
    pub up: AxisMap,
    pub down: AxisMap,
    pub left: AxisMap,
    pub right: AxisMap,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rumble {
    /// Switches both motors off without losing their strengths.
    #[serde(default = "yes")]
    pub enabled: bool,
    pub left: u8,
    pub right: u8,
}

fn yes() -> bool {
    true
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Leds {
    Battery,
    Custom([bool; 4]),
    Animation(LedAnimation),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LedAnimation {
    pub effect: LedEffect,
    #[serde(default)]
    pub speed: LedSpeed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LedEffect {
    Chase,
    Bounce,
    Fill,
    Blink,
    Alternate,
    Twinkle,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LedSpeed {
    Slow,
    #[default]
    Normal,
    Fast,
}

impl LedAnimation {
    /// Which LEDs are lit this long after the start.
    pub fn at(self, elapsed: Duration) -> [bool; 4] {
        let frames = self.effect.frames();
        let step = elapsed.as_millis() / self.speed.step().as_millis();
        let frame = frames[(step % frames.len() as u128) as usize];
        std::array::from_fn(|led| frame & (1 << led) != 0)
    }
}

impl LedEffect {
    /// Bit 0 is the first LED. The window has the same table in `labels.js`.
    fn frames(self) -> &'static [u8] {
        match self {
            Self::Chase => &[1, 2, 4, 8],
            Self::Bounce => &[1, 2, 4, 8, 4, 2],
            Self::Fill => &[0, 1, 3, 7, 15, 14, 12, 8],
            Self::Blink => &[15, 0],
            Self::Alternate => &[5, 10],
            Self::Twinkle => &[1, 4, 10, 2, 9, 4, 3, 8],
        }
    }
}

impl LedSpeed {
    /// Every step is a command to the controller, so none is very short.
    fn step(self) -> Duration {
        Duration::from_millis(match self {
            Self::Slow => 500,
            Self::Normal => 250,
            Self::Fast => 150,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    pub version: u32,
    pub name: String,
    #[serde(default)]
    pub auto_apply: bool,
    #[serde(default)]
    pub output: OutputKind,
    pub buttons: BTreeMap<Button, ButtonMap>,
    pub left_stick: Directions,
    pub right_stick: Directions,
    #[serde(default)]
    pub left_shape: ZoneShape,
    #[serde(default)]
    pub right_shape: ZoneShape,
    #[serde(default)]
    pub left_range: StickRange,
    #[serde(default)]
    pub right_range: StickRange,
    /// Part of the travel of the triggers that is ignored.
    #[serde(default)]
    pub trigger_deadzone: TriggerPercents,
    /// Travel of the triggers that already counts as full.
    #[serde(default = "TriggerPercents::full")]
    pub trigger_max_zone: TriggerPercents,
    #[serde(default)]
    pub trigger_anti_deadzone: TriggerPercents,
    /// How slowly the triggers start: 0 is a straight line, 100 the most curved.
    #[serde(default)]
    pub trigger_smoothness: TriggerPercents,
    /// How slowly the triggers approach the end, on the same scale.
    #[serde(default)]
    pub trigger_end_smoothness: TriggerPercents,
    /// Tilt sensor. Every direction is off by default.
    #[serde(default)]
    pub tilt: Directions,
    pub rumble: Rumble,
    pub leds: Leds,
}

#[derive(Debug, Error)]
pub enum ProfileError {
    #[error("profile is not valid JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("profile format {0} is not supported")]
    Version(u32),
    #[error("profile name is empty")]
    EmptyName,
    #[error("{0} is out of range")]
    OutOfRange(&'static str),
}

impl Profile {
    /// The standard Xbox 360 layout. Only the sticks, L2 and R2 are analog.
    pub fn xbox360(name: impl Into<String>) -> Self {
        let digital = |button| ButtonMap {
            digital: Some(button),
            ..Default::default()
        };
        let analog = |axis| ButtonMap {
            analog: Some(axis),
            ..Default::default()
        };
        let stick = |up, down, left, right| {
            let map = |axis| AxisMap {
                target: Some(Target::Axis(axis)),
                deadzone: 5,
            };
            Directions {
                up: map(up),
                down: map(down),
                left: map(left),
                right: map(right),
            }
        };

        Self {
            version: FORMAT_VERSION,
            name: name.into(),
            auto_apply: true,
            output: OutputKind::Xbox360,
            buttons: BTreeMap::from([
                (Button::Cross, digital(PadButton::A)),
                (Button::Circle, digital(PadButton::B)),
                (Button::Square, digital(PadButton::X)),
                (Button::Triangle, digital(PadButton::Y)),
                (Button::L1, digital(PadButton::LeftBumper)),
                (Button::R1, digital(PadButton::RightBumper)),
                (Button::L2, analog(PadAxis::LeftTrigger)),
                (Button::R2, analog(PadAxis::RightTrigger)),
                (Button::Select, digital(PadButton::Back)),
                (Button::Start, digital(PadButton::Start)),
                (Button::Ps, digital(PadButton::Guide)),
                (Button::L3, digital(PadButton::LeftStick)),
                (Button::R3, digital(PadButton::RightStick)),
                (Button::Up, digital(PadButton::DpadUp)),
                (Button::Down, digital(PadButton::DpadDown)),
                (Button::Left, digital(PadButton::DpadLeft)),
                (Button::Right, digital(PadButton::DpadRight)),
            ]),
            left_stick: stick(
                PadAxis::LeftUp,
                PadAxis::LeftDown,
                PadAxis::LeftLeft,
                PadAxis::LeftRight,
            ),
            right_stick: stick(
                PadAxis::RightUp,
                PadAxis::RightDown,
                PadAxis::RightLeft,
                PadAxis::RightRight,
            ),
            left_shape: ZoneShape::default(),
            right_shape: ZoneShape::default(),
            left_range: StickRange::default(),
            right_range: StickRange::default(),
            trigger_deadzone: TriggerPercents::default(),
            trigger_max_zone: TriggerPercents::full(),
            trigger_anti_deadzone: TriggerPercents::default(),
            trigger_smoothness: TriggerPercents::default(),
            trigger_end_smoothness: TriggerPercents::default(),
            tilt: Directions::default(),
            rumble: Rumble {
                enabled: true,
                left: 100,
                right: 100,
            },
            leds: Leds::Custom([true, false, false, false]),
        }
    }

    pub fn from_json(json: &str) -> Result<Self, ProfileError> {
        let profile: Self = serde_json::from_str(json)?;
        profile.validate()?;
        Ok(profile)
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("a profile always serializes")
    }

    fn validate(&self) -> Result<(), ProfileError> {
        if self.version != FORMAT_VERSION {
            return Err(ProfileError::Version(self.version));
        }
        if self.name.trim().is_empty() {
            return Err(ProfileError::EmptyName);
        }
        if self.buttons.values().any(|map| map.threshold > 100) {
            return Err(ProfileError::OutOfRange("threshold"));
        }
        let deadzone_ok = [&self.left_stick, &self.right_stick, &self.tilt]
            .iter()
            .flat_map(|d| [d.up, d.down, d.left, d.right])
            .map(|map| map.deadzone)
            .chain(self.buttons.values().map(|map| map.deadzone))
            .all(|percent| percent < 100);
        if !deadzone_ok {
            return Err(ProfileError::OutOfRange("deadzone"));
        }
        let anti_deadzones = [
            self.left_range.anti_deadzone,
            self.right_range.anti_deadzone,
            self.trigger_anti_deadzone.left,
            self.trigger_anti_deadzone.right,
        ];
        if anti_deadzones.iter().any(|&percent| percent >= 100) {
            return Err(ProfileError::OutOfRange("anti_deadzone"));
        }
        if self.trigger_deadzone.left >= 100 || self.trigger_deadzone.right >= 100 {
            return Err(ProfileError::OutOfRange("trigger_deadzone"));
        }
        let smoothness = [self.trigger_smoothness, self.trigger_end_smoothness];
        if smoothness
            .iter()
            .any(|sides| sides.left > 100 || sides.right > 100)
        {
            return Err(ProfileError::OutOfRange("trigger_smoothness"));
        }
        let ranges = [&self.left_range, &self.right_range];
        let smoothness_ok = ranges
            .iter()
            .flat_map(|range| [range.smoothness, range.end_smoothness])
            .chain(
                self.buttons
                    .values()
                    .flat_map(|map| [map.smoothness, map.end_smoothness]),
            )
            .all(|percent| percent <= 100);
        if !smoothness_ok {
            return Err(ProfileError::OutOfRange("smoothness"));
        }
        let max_zones = [
            self.left_range.max_zone,
            self.right_range.max_zone,
            self.trigger_max_zone.left,
            self.trigger_max_zone.right,
        ];
        if max_zones
            .iter()
            .chain(self.buttons.values().map(|map| &map.max_zone))
            .any(|percent| !(MIN_MAX_ZONE..=100).contains(percent))
        {
            return Err(ProfileError::OutOfRange("max_zone"));
        }
        if self.rumble.left > MAX_RUMBLE || self.rumble.right > MAX_RUMBLE {
            return Err(ProfileError::OutOfRange("rumble"));
        }
        Ok(())
    }
}

impl Rumble {
    /// Scales the strengths a game asked for, without exceeding the motor limit.
    pub fn scale(&self, left: u8, right: u8) -> (u8, u8) {
        if !self.enabled {
            return (0, 0);
        }
        let scale =
            |value: u8, percent: u8| (u32::from(value) * u32::from(percent) / 100).min(255) as u8;
        (scale(left, self.left), scale(right, self.right))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_round_trip() {
        let profile = Profile::xbox360("GTA");
        assert_eq!(Profile::from_json(&profile.to_json()).unwrap(), profile);
    }

    #[test]
    fn invalid_values_are_rejected() {
        let check = |change: fn(&mut Profile)| {
            let mut profile = Profile::xbox360("x");
            change(&mut profile);
            Profile::from_json(&profile.to_json()).unwrap_err()
        };
        assert!(matches!(check(|p| p.version = 2), ProfileError::Version(2)));
        assert!(matches!(
            check(|p| p.name = " ".into()),
            ProfileError::EmptyName
        ));
        assert!(matches!(
            check(|p| p.left_stick.up.deadzone = 100),
            ProfileError::OutOfRange("deadzone")
        ));
        assert!(matches!(
            check(|p| p.trigger_anti_deadzone.right = 100),
            ProfileError::OutOfRange("anti_deadzone")
        ));
        assert!(matches!(
            check(|p| p.trigger_deadzone.left = 100),
            ProfileError::OutOfRange("trigger_deadzone")
        ));
        assert!(matches!(
            check(|p| p.trigger_max_zone.right = 101),
            ProfileError::OutOfRange("max_zone")
        ));
        assert!(matches!(
            check(|p| p.trigger_end_smoothness.right = 101),
            ProfileError::OutOfRange("trigger_smoothness")
        ));
        assert!(matches!(
            check(|p| p.trigger_smoothness.left = 101),
            ProfileError::OutOfRange("trigger_smoothness")
        ));
        assert!(matches!(
            check(|p| p.left_range.max_zone = 49),
            ProfileError::OutOfRange("max_zone")
        ));
        assert!(matches!(
            check(|p| p.rumble.left = 151),
            ProfileError::OutOfRange("rumble")
        ));
        assert!(matches!(
            check(|p| p.buttons.get_mut(&Button::L1).unwrap().threshold = 101),
            ProfileError::OutOfRange("threshold")
        ));
        assert!(matches!(
            check(|p| p.buttons.get_mut(&Button::R1).unwrap().max_zone = 49),
            ProfileError::OutOfRange("max_zone")
        ));
        assert!(matches!(
            check(|p| p.buttons.get_mut(&Button::R1).unwrap().max_zone = 101),
            ProfileError::OutOfRange("max_zone")
        ));
        assert!(matches!(
            check(|p| p.buttons.get_mut(&Button::R1).unwrap().deadzone = 100),
            ProfileError::OutOfRange("deadzone")
        ));
        assert!(matches!(
            check(|p| p.buttons.get_mut(&Button::R1).unwrap().end_smoothness = 101),
            ProfileError::OutOfRange("smoothness")
        ));
        assert!(matches!(
            check(|p| p.right_range.smoothness = 101),
            ProfileError::OutOfRange("smoothness")
        ));
    }

    #[test]
    fn newer_settings_are_written_only_when_they_are_used() {
        let old = r#"{"anti_deadzone":10,"max_zone":90}"#;
        let range: StickRange = serde_json::from_str(old).unwrap();
        assert_eq!((range.smoothness, range.end_smoothness), (0, 0));
        assert_eq!(serde_json::to_string(&range).unwrap(), old);

        let old = r#"{"digital":"right_bumper","analog":"right_right","threshold":30}"#;
        let mut map: ButtonMap = serde_json::from_str(old).unwrap();
        assert_eq!((map.deadzone, map.max_zone), (0, 100));
        assert_eq!((map.smoothness, map.end_smoothness), (0, 0));
        assert_eq!(serde_json::to_string(&map).unwrap(), old);

        let mut profile = Profile::xbox360("x");
        map.max_zone = 70;
        map.deadzone = 5;
        map.end_smoothness = 40;
        profile.buttons.insert(Button::R1, map);
        profile.left_range.smoothness = 30;
        let json = profile.to_json();
        assert!(json.contains(r#""max_zone": 70"#));
        assert_eq!(Profile::from_json(&json).unwrap(), profile);
    }

    #[test]
    fn only_triggers_use_pressure_by_default() {
        let analog: Vec<_> = Profile::xbox360("x")
            .buttons
            .into_iter()
            .filter_map(|(button, map)| map.analog.map(|_| button))
            .collect();
        assert_eq!(analog, [Button::L2, Button::R2]);
    }

    #[test]
    fn rumble_is_scaled_and_limited() {
        let rumble = Rumble {
            enabled: true,
            left: 150,
            right: 50,
        };
        assert_eq!(rumble.scale(100, 100), (150, 50));
        assert_eq!(rumble.scale(255, 0), (255, 0));
        let off = Rumble {
            enabled: false,
            ..rumble
        };
        assert_eq!(off.scale(255, 255), (0, 0));
    }

    #[test]
    fn profiles_without_the_newer_fields_still_load() {
        let mut json: serde_json::Value =
            serde_json::from_str(&Profile::xbox360("x").to_json()).unwrap();
        let fields = json.as_object_mut().unwrap();
        for name in [
            "left_shape",
            "right_shape",
            "left_range",
            "right_range",
            "trigger_deadzone",
            "trigger_max_zone",
            "trigger_anti_deadzone",
            "trigger_smoothness",
            "trigger_end_smoothness",
        ] {
            fields.remove(name).unwrap();
        }
        let rumble = fields["rumble"].as_object_mut().unwrap();
        rumble.remove("enabled").unwrap();
        assert_eq!(
            Profile::from_json(&json.to_string()).unwrap(),
            Profile::xbox360("x")
        );
    }

    #[test]
    fn led_animation_steps_and_repeats() {
        let json = r#"{"animation":{"effect":"chase"}}"#;
        let Leds::Animation(chase) = serde_json::from_str(json).unwrap() else {
            panic!("an animation");
        };
        let lit = |millis| chase.at(Duration::from_millis(millis));
        assert_eq!(lit(0), [true, false, false, false]);
        assert_eq!(lit(249), lit(0));
        assert_eq!(lit(250), [false, true, false, false]);
        assert_eq!(lit(1000), lit(0));
    }
}
