//! Turns controller input into the state of the virtual gamepad.

use crate::input::{Button, InputState};
use crate::profile::{
    AxisMap, Directions, PadAxis, PadButton, Profile, StickRange, Target, TriggerPercents,
    ZoneShape,
};

/// How far a stick or tilt must move before it presses a button.
const AXIS_PRESS_POINT: f32 = 0.5;
/// Keeps the scale finite when the dead zone reaches the maximum zone.
const MIN_TRAVEL: f32 = 0.01;

/// State of the virtual gamepad.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PadState {
    buttons: u16,
    axes: [f32; 10],
}

impl PadState {
    pub fn is_pressed(&self, button: PadButton) -> bool {
        self.buttons & (1 << button as u16) != 0
    }

    /// Value of a trigger or of one stick direction, from 0.0 to 1.0.
    pub fn axis(&self, axis: PadAxis) -> f32 {
        self.axes[axis as usize]
    }

    /// Left stick, X then Y, from -1.0 to 1.0. Right and up are positive.
    pub fn left_stick(&self) -> [f32; 2] {
        [
            self.axis(PadAxis::LeftRight) - self.axis(PadAxis::LeftLeft),
            self.axis(PadAxis::LeftUp) - self.axis(PadAxis::LeftDown),
        ]
    }

    /// Right stick, X then Y, from -1.0 to 1.0. Right and up are positive.
    pub fn right_stick(&self) -> [f32; 2] {
        [
            self.axis(PadAxis::RightRight) - self.axis(PadAxis::RightLeft),
            self.axis(PadAxis::RightUp) - self.axis(PadAxis::RightDown),
        ]
    }

    fn press(&mut self, button: PadButton) {
        self.buttons |= 1 << button as u16;
    }

    /// Several controls may drive one axis; the strongest one wins.
    fn push(&mut self, axis: PadAxis, value: f32) {
        let slot = &mut self.axes[axis as usize];
        *slot = slot.max(value);
    }

    fn shape(&mut self, axis: PadAxis, response: &Response, anti_deadzone: f32) {
        let slot = &mut self.axes[axis as usize];
        *slot = raised(response.of(*slot), anti_deadzone);
    }
}

/// How gently a control starts and how gently it reaches the end.
#[derive(Clone, Copy)]
struct Curve {
    /// 1.0 is a straight line, more makes the start slower.
    exponent: f32,
    /// The same for the approach to full output. Together they make an S.
    end_exponent: f32,
}

impl Curve {
    fn new(smoothness: u8, end_smoothness: u8) -> Self {
        Self {
            exponent: 1.0 + 2.0 * percent(smoothness),
            end_exponent: 1.0 + 2.0 * percent(end_smoothness),
        }
    }

    /// `travel` is from 0.0 to 1.0, and so is the result.
    fn of(self, travel: f32) -> f32 {
        // Most controls are straight lines, and those stay exact.
        let mut value = travel;
        if self.exponent > 1.0 {
            value = value.powf(self.exponent);
        }
        if self.end_exponent > 1.0 {
            value = 1.0 - (1.0 - value).powf(self.end_exponent);
        }
        value
    }
}

/// From how hard something is pressed to what it gives. The window has the
/// same formula in `pad.js`.
struct Response {
    deadzone: f32,
    max_zone: f32,
    curve: Curve,
}

impl Response {
    fn of(&self, press: f32) -> f32 {
        let range = (self.max_zone - self.deadzone).max(MIN_TRAVEL);
        self.curve
            .of(((press - self.deadzone) / range).clamp(0.0, 1.0))
    }
}

struct CompiledButton {
    source: Button,
    digital: Option<PadButton>,
    analog: Option<PadAxis>,
    threshold: f32,
    response: Response,
}

#[derive(Clone, Copy)]
struct CompiledAxis {
    target: Target,
    deadzone: f32,
}

struct CompiledDirections {
    /// Up, down, left, right.
    axes: [Option<CompiledAxis>; 4],
    shape: ZoneShape,
    anti_deadzone: f32,
    max_zone: f32,
    curve: Curve,
}

struct CompiledTrigger {
    response: Response,
    anti_deadzone: f32,
}

impl CompiledTrigger {
    fn new(profile: &Profile, side: fn(&TriggerPercents) -> u8) -> Self {
        Self {
            response: Response {
                deadzone: percent(side(&profile.trigger_deadzone)),
                max_zone: percent(side(&profile.trigger_max_zone)),
                curve: Curve::new(
                    side(&profile.trigger_smoothness),
                    side(&profile.trigger_end_smoothness),
                ),
            },
            anti_deadzone: percent(side(&profile.trigger_anti_deadzone)),
        }
    }
}

/// A profile prepared for fast use. [`Mapper::map`] does not allocate.
pub struct Mapper {
    buttons: Vec<CompiledButton>,
    left_stick: CompiledDirections,
    right_stick: CompiledDirections,
    tilt: CompiledDirections,
    left_trigger: CompiledTrigger,
    right_trigger: CompiledTrigger,
}

impl Mapper {
    pub fn new(profile: &Profile) -> Self {
        Self {
            buttons: profile
                .buttons
                .iter()
                .filter(|(_, map)| map.digital.is_some() || map.analog.is_some())
                .map(|(&source, map)| CompiledButton {
                    source,
                    digital: map.digital,
                    analog: map.analog,
                    threshold: percent(map.threshold),
                    response: Response {
                        deadzone: percent(map.deadzone),
                        max_zone: percent(map.max_zone),
                        curve: Curve::new(map.smoothness, map.end_smoothness),
                    },
                })
                .collect(),
            left_stick: compile(&profile.left_stick, profile.left_shape, profile.left_range),
            right_stick: compile(
                &profile.right_stick,
                profile.right_shape,
                profile.right_range,
            ),
            tilt: compile(&profile.tilt, ZoneShape::Cross, StickRange::default()),
            left_trigger: CompiledTrigger::new(profile, |sides| sides.left),
            right_trigger: CompiledTrigger::new(profile, |sides| sides.right),
        }
    }

    pub fn map(&self, input: &InputState) -> PadState {
        let mut pad = PadState::default();

        for map in &self.buttons {
            let pressure = input.pressure(map.source);
            if let Some(button) = map.digital
                && input.is_pressed(map.source)
                && (!map.source.has_pressure() || pressure >= map.threshold)
            {
                pad.press(button);
            }
            if let Some(axis) = map.analog {
                pad.push(axis, map.response.of(pressure));
            }
        }

        let [lx, ly, rx, ry] = input.sticks.map(center);
        apply(&mut pad, &self.left_stick, lx, -ly);
        apply(&mut pad, &self.right_stick, rx, -ry);

        // X grows with the left grip down, Y with the trigger edge up.
        let [x, y] = input.tilt();
        apply(&mut pad, &self.tilt, -x, y);

        let triggers = [
            (PadAxis::LeftTrigger, &self.left_trigger),
            (PadAxis::RightTrigger, &self.right_trigger),
        ];
        for (axis, trigger) in triggers {
            pad.shape(axis, &trigger.response, trigger.anti_deadzone);
        }

        pad
    }
}

fn percent(value: u8) -> f32 {
    f32::from(value) / 100.0
}

/// Moves everything above zero into the part from `anti_deadzone` to 1.0.
fn raised(value: f32, anti_deadzone: f32) -> f32 {
    if value > 0.0 {
        anti_deadzone + (1.0 - anti_deadzone) * value
    } else {
        0.0
    }
}

fn compile(directions: &Directions, shape: ZoneShape, range: StickRange) -> CompiledDirections {
    let compile = |map: AxisMap| {
        map.target.map(|target| CompiledAxis {
            target,
            deadzone: percent(map.deadzone),
        })
    };
    CompiledDirections {
        axes: [
            compile(directions.up),
            compile(directions.down),
            compile(directions.left),
            compile(directions.right),
        ],
        shape,
        anti_deadzone: percent(range.anti_deadzone),
        max_zone: percent(range.max_zone),
        curve: Curve::new(range.smoothness, range.end_smoothness),
    }
}

/// Converts a stick byte to -1.0..=1.0 so that both ends are reachable.
fn center(raw: u8) -> f32 {
    let offset = f32::from(raw) - 128.0;
    if offset < 0.0 {
        offset / 128.0
    } else {
        offset / 127.0
    }
}

/// `x` is positive to the right, `y` is positive up.
fn apply(pad: &mut PadState, maps: &CompiledDirections, x: f32, y: f32) {
    let values = [y, -y, -x, x];
    let travel = match maps.shape {
        ZoneShape::Direct => values.map(|value| value.max(0.0)),
        ZoneShape::Cross => {
            let mut travel = [0.0; 4];
            for ((out, map), value) in travel.iter_mut().zip(&maps.axes).zip(values) {
                let deadzone = map.map_or(0.0, |map| map.deadzone);
                let range = (maps.max_zone - deadzone).max(MIN_TRAVEL);
                *out = ((value - deadzone) / range).clamp(0.0, 1.0);
            }
            travel
        }
        ZoneShape::Round => scaled(values, zone_scale(maps, values, f32::hypot)),
        ZoneShape::Square => scaled(values, zone_scale(maps, values, f32::max)),
    };
    let output = match maps.shape {
        ZoneShape::Direct => travel,
        ZoneShape::Cross => travel.map(|value| raised(maps.curve.of(value), maps.anti_deadzone)),
        ZoneShape::Round | ZoneShape::Square => {
            let length = travel.into_iter().fold(0.0, f32::hypot);
            // The corners are farther than 1.0 and need no help.
            if length > 0.0 && length < 1.0 {
                scaled(
                    travel,
                    raised(maps.curve.of(length), maps.anti_deadzone) / length,
                )
            } else {
                travel
            }
        }
    };
    for ((map, travel), output) in maps.axes.iter().zip(travel).zip(output) {
        let Some(map) = map else { continue };
        match map.target {
            Target::Axis(axis) => pad.push(axis, output),
            // Neither the curve nor the anti dead zone moves the point
            // where buttons are pressed.
            Target::Button(button) if travel >= AXIS_PRESS_POINT => pad.press(button),
            Target::Button(_) => {}
        }
    }
}

/// Multiplies all directions. If one would exceed 1.0, all shrink together so
/// that the stick keeps its direction.
fn scaled(values: [f32; 4], scale: f32) -> [f32; 4] {
    let values = values.map(|value| value.max(0.0) * scale);
    let largest = values.into_iter().fold(1.0, f32::max);
    values.map(|value| value / largest)
}

/// Factor for both axes that removes the dead zone and keeps the direction.
/// `measure` joins the axes to a distance: `hypot` makes the zone round (an
/// oval if the directions differ), `max` makes it square.
fn zone_scale(maps: &CompiledDirections, values: [f32; 4], measure: fn(f32, f32) -> f32) -> f32 {
    let length = values
        .into_iter()
        .fold(0.0, |all, v| measure(all, v.max(0.0)));
    // How many times the stick is farther out than the edge of the zone.
    let times = maps
        .axes
        .iter()
        .zip(values)
        .filter(|(_, value)| *value > 0.0)
        .map(|(map, value)| value / map.map_or(0.0, |map| map.deadzone))
        .fold(0.0, measure);
    if times <= 1.0 {
        return 0.0;
    }
    let edge = length / times;
    (length - edge) / (maps.max_zone - edge).max(MIN_TRAVEL) / length
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::tests::{idle, press, set_accel};
    use crate::profile::ButtonMap;

    fn map(profile: &Profile, raw: &[u8; 49]) -> PadState {
        Mapper::new(profile).map(&InputState::parse(raw).unwrap())
    }

    #[test]
    fn idle_controller_gives_neutral_pad() {
        assert_eq!(map(&Profile::xbox360("x"), &idle()), PadState::default());
    }

    #[test]
    fn default_layout() {
        let mut raw = idle();
        press(&mut raw, Button::Cross, 10);
        press(&mut raw, Button::R2, 255);
        press(&mut raw, Button::Ps, 0);
        let pad = map(&Profile::xbox360("x"), &raw);
        assert!(pad.is_pressed(PadButton::A));
        assert!(pad.is_pressed(PadButton::Guide));
        assert!(!pad.is_pressed(PadButton::B));
        assert_eq!(pad.axis(PadAxis::RightTrigger), 1.0);
        assert_eq!(pad.axis(PadAxis::LeftTrigger), 0.0);
    }

    #[test]
    fn stick_reaches_both_ends() {
        let mut raw = idle();
        let profile = Profile::xbox360("x");
        (raw[6], raw[7]) = (0, 0);
        assert_eq!(map(&profile, &raw).left_stick(), [-1.0, 1.0]);
        (raw[6], raw[7]) = (255, 255);
        assert_eq!(map(&profile, &raw).left_stick(), [1.0, -1.0]);
    }

    #[test]
    fn deadzone_hides_drift_and_keeps_full_range() {
        let mut profile = Profile::xbox360("x");
        profile.left_stick.right.deadzone = 20;
        let mut raw = idle();
        raw[6] = 128 + 20;
        assert_eq!(map(&profile, &raw).left_stick(), [0.0, 0.0]);
        raw[6] = 255;
        assert_eq!(map(&profile, &raw).left_stick(), [1.0, 0.0]);
    }

    fn left_stick(shape: ZoneShape, deadzone: u8, x: u8, y: u8) -> [f32; 2] {
        let mut profile = Profile::xbox360("x");
        profile.left_shape = shape;
        let stick = &mut profile.left_stick;
        for map in [
            &mut stick.up,
            &mut stick.down,
            &mut stick.left,
            &mut stick.right,
        ] {
            map.deadzone = deadzone;
        }
        let mut raw = idle();
        (raw[6], raw[7]) = (x, y);
        map(&profile, &raw).left_stick()
    }

    #[test]
    fn direct_stick_is_passed_on_unchanged() {
        for raw in 0..=255 {
            let [x, y] = left_stick(ZoneShape::Direct, 40, raw, raw);
            assert_eq!([x, y], [center(raw), -center(raw)]);
        }
    }

    #[test]
    fn round_and_square_zones_keep_the_direction() {
        // 100 to the right and 25 up: the cross loses the way up.
        let (x, y) = (128 + 100, 128 - 25);
        assert_eq!(left_stick(ZoneShape::Cross, 25, x, y)[1], 0.0);
        let expected = (25.0 / 128.0) / (100.0 / 127.0);
        for shape in [ZoneShape::Round, ZoneShape::Square] {
            let [x, y] = left_stick(shape, 25, x, y);
            assert!((y / x - expected).abs() < 1e-5, "{shape:?} {x} {y}");
        }
    }

    #[test]
    fn round_zone_hides_drift_and_keeps_full_range() {
        assert_eq!(left_stick(ZoneShape::Round, 25, 128, 128), [0.0, 0.0]);
        // Inside the square of 25 % and also inside the circle.
        assert_eq!(left_stick(ZoneShape::Round, 25, 148, 148), [0.0, 0.0]);
        // Inside the square, but outside the circle.
        assert_eq!(left_stick(ZoneShape::Square, 25, 156, 156), [0.0, 0.0]);
        assert!(left_stick(ZoneShape::Round, 25, 156, 156)[0] > 0.0);
        assert_eq!(left_stick(ZoneShape::Round, 25, 255, 128), [1.0, 0.0]);
        assert_eq!(left_stick(ZoneShape::Round, 25, 0, 0), [-1.0, 1.0]);
        // Without a size it changes nothing.
        let [x, y] = left_stick(ZoneShape::Round, 0, 160, 128);
        assert!((x - center(160)).abs() < 1e-6 && y == 0.0);
    }

    #[test]
    fn square_zone_keeps_full_range() {
        assert_eq!(left_stick(ZoneShape::Square, 25, 255, 128), [1.0, 0.0]);
        assert_eq!(left_stick(ZoneShape::Square, 25, 0, 0), [-1.0, 1.0]);
        // Just outside the edge it starts from almost nothing.
        let [x, _] = left_stick(ZoneShape::Square, 25, 161, 128);
        assert!(x > 0.0 && x < 0.02, "{x}");
    }

    fn with_range(shape: ZoneShape, range: StickRange, x: u8, y: u8) -> [f32; 2] {
        let mut profile = Profile::xbox360("x");
        (profile.left_shape, profile.left_range) = (shape, range);
        let mut raw = idle();
        (raw[6], raw[7]) = (x, y);
        map(&profile, &raw).left_stick()
    }

    const SHAPES: [ZoneShape; 3] = [ZoneShape::Cross, ZoneShape::Square, ZoneShape::Round];

    #[test]
    fn anti_deadzone_starts_high_and_ends_full() {
        let range = StickRange {
            anti_deadzone: 20,
            max_zone: 100,
            ..Default::default()
        };
        for shape in SHAPES {
            assert_eq!(with_range(shape, range, 128, 128), [0.0, 0.0]);
            // The dead zone of 5 % ends between 134 and 135.
            assert_eq!(with_range(shape, range, 134, 128), [0.0, 0.0]);
            let [x, _] = with_range(shape, range, 135, 128);
            assert!(x > 0.2 && x < 0.21, "{shape:?} {x}");
            assert_eq!(with_range(shape, range, 255, 128), [1.0, 0.0]);
            assert_eq!(with_range(shape, range, 0, 0), [-1.0, 1.0]);
        }
    }

    #[test]
    fn anti_deadzone_keeps_the_direction_of_round_and_square() {
        let range = StickRange {
            anti_deadzone: 30,
            max_zone: 80,
            ..Default::default()
        };
        let expected = (25.0 / 128.0) / (60.0 / 127.0);
        for shape in [ZoneShape::Round, ZoneShape::Square] {
            for (x, y) in [(128 + 60, 128 - 25), (128 + 120, 128 - 50)] {
                let [x, y] = with_range(shape, range, x, y);
                assert!((y / x - expected).abs() < 1e-5, "{shape:?} {x} {y}");
            }
        }
    }

    #[test]
    fn max_zone_gives_full_output_early() {
        let range = StickRange {
            anti_deadzone: 0,
            max_zone: 80,
            ..Default::default()
        };
        for shape in SHAPES {
            assert_eq!(with_range(shape, range, 128 + 102, 128), [1.0, 0.0]);
            assert!(with_range(shape, range, 128 + 95, 128)[0] < 1.0);
        }
    }

    #[test]
    fn direct_stick_ignores_the_range() {
        let range = StickRange {
            anti_deadzone: 50,
            max_zone: 50,
            ..Default::default()
        };
        assert_eq!(
            with_range(ZoneShape::Direct, range, 160, 128),
            [center(160), 0.0]
        );
    }

    #[test]
    fn deadzone_beyond_the_max_zone_stays_finite() {
        for shape in SHAPES {
            let mut profile = Profile::xbox360("x");
            profile.left_shape = shape;
            profile.left_range.max_zone = 50;
            profile.left_stick.right.deadzone = 90;
            let mut raw = idle();
            raw[6] = 255;
            assert_eq!(map(&profile, &raw).left_stick(), [1.0, 0.0]);
        }
    }

    #[test]
    fn anti_deadzone_does_not_press_buttons() {
        let mut profile = Profile::xbox360("x");
        profile.left_range.anti_deadzone = 80;
        profile.left_stick.right.target = Some(Target::Button(PadButton::A));
        let mut raw = idle();
        raw[6] = 150;
        assert!(!map(&profile, &raw).is_pressed(PadButton::A));
    }

    #[test]
    fn trigger_anti_deadzone_is_separate_for_each_side() {
        let mut profile = Profile::xbox360("x");
        profile.trigger_anti_deadzone.right = 20;
        let mut raw = idle();
        assert_eq!(map(&profile, &raw).axis(PadAxis::RightTrigger), 0.0);
        press(&mut raw, Button::L2, 51);
        press(&mut raw, Button::R2, 51);
        let pad = map(&profile, &raw);
        assert_eq!(pad.axis(PadAxis::LeftTrigger), 0.2);
        assert!((pad.axis(PadAxis::RightTrigger) - 0.36).abs() < 1e-6);
        press(&mut raw, Button::R2, 255);
        assert_eq!(map(&profile, &raw).axis(PadAxis::RightTrigger), 1.0);
    }

    #[test]
    fn smooth_trigger_starts_slowly_and_ends_full() {
        let mut profile = Profile::xbox360("x");
        profile.trigger_smoothness.right = 50;
        let value = |profile: &Profile, pressure| {
            let mut raw = idle();
            press(&mut raw, Button::R2, pressure);
            map(profile, &raw).axis(PadAxis::RightTrigger)
        };
        // 50 % makes a square curve.
        assert!((value(&profile, 51) - 0.04).abs() < 1e-6);
        assert_eq!(value(&profile, 255), 1.0);
        for pressure in 1..=255 {
            assert!(value(&profile, pressure) > value(&profile, pressure - 1));
        }
        // The anti dead zone lifts the finished curve.
        profile.trigger_anti_deadzone.right = 20;
        assert!((value(&profile, 51) - 0.232).abs() < 1e-6);
        assert_eq!(value(&profile, 0), 0.0);
        assert_eq!(value(&profile, 255), 1.0);
    }

    #[test]
    fn trigger_deadzone_hides_a_light_touch_and_keeps_full_range() {
        let mut profile = Profile::xbox360("x");
        profile.trigger_deadzone.right = 20;
        profile.trigger_anti_deadzone.right = 10;
        let value = |pressure| {
            let mut raw = idle();
            press(&mut raw, Button::R2, pressure);
            map(&profile, &raw).axis(PadAxis::RightTrigger)
        };
        assert_eq!(value(51), 0.0);
        assert!(value(52) > 0.1 && value(52) < 0.11);
        // 60 % of the travel is half of what is left.
        assert!((value(153) - 0.55).abs() < 1e-6);
        assert_eq!(value(255), 1.0);
    }

    #[test]
    fn trigger_max_zone_gives_full_output_early() {
        let mut profile = Profile::xbox360("x");
        profile.trigger_max_zone.right = 60;
        profile.trigger_deadzone.right = 20;
        let value = |profile: &Profile, pressure| {
            let mut raw = idle();
            press(&mut raw, Button::R2, pressure);
            map(profile, &raw).axis(PadAxis::RightTrigger)
        };
        assert_eq!(value(&profile, 51), 0.0);
        assert!((value(&profile, 102) - 0.5).abs() < 1e-6);
        assert!(value(&profile, 150) < 1.0);
        assert_eq!(value(&profile, 154), 1.0);
        assert_eq!(value(&profile, 255), 1.0);
        // A dead zone beyond the maximum zone stays usable.
        profile.trigger_deadzone.right = 90;
        assert_eq!(value(&profile, 200), 0.0);
        assert_eq!(value(&profile, 255), 1.0);
    }

    #[test]
    fn smooth_trigger_end_slows_down_near_full() {
        let mut profile = Profile::xbox360("x");
        profile.trigger_end_smoothness.right = 50;
        let value = |profile: &Profile, pressure| {
            let mut raw = idle();
            press(&mut raw, Button::R2, pressure);
            map(profile, &raw).axis(PadAxis::RightTrigger)
        };
        assert!((value(&profile, 204) - 0.96).abs() < 1e-6);
        // With a smooth start it is an S: flat, steep, flat.
        profile.trigger_smoothness.right = 50;
        assert!(value(&profile, 51) < 0.1);
        assert!(value(&profile, 153) - value(&profile, 102) > 0.25);
        assert!(value(&profile, 230) > 0.95);
        assert_eq!(value(&profile, 0), 0.0);
        assert_eq!(value(&profile, 255), 1.0);
        for pressure in 1..=255 {
            assert!(value(&profile, pressure) >= value(&profile, pressure - 1));
        }
    }

    #[test]
    fn threshold_delays_the_digital_button() {
        let mut profile = Profile::xbox360("x");
        profile.buttons.get_mut(&Button::Cross).unwrap().threshold = 50;
        let mut raw = idle();
        press(&mut raw, Button::Cross, 100);
        assert!(!map(&profile, &raw).is_pressed(PadButton::A));
        press(&mut raw, Button::Cross, 200);
        assert!(map(&profile, &raw).is_pressed(PadButton::A));
    }

    #[test]
    fn threshold_does_not_block_buttons_without_a_sensor() {
        let mut profile = Profile::xbox360("x");
        profile.buttons.get_mut(&Button::Start).unwrap().threshold = 100;
        let mut raw = idle();
        press(&mut raw, Button::Start, 0);
        assert!(map(&profile, &raw).is_pressed(PadButton::Start));
    }

    #[test]
    fn pressure_can_drive_a_trigger() {
        let mut profile = Profile::xbox360("x");
        profile.buttons.insert(
            Button::Cross,
            ButtonMap {
                analog: Some(PadAxis::RightTrigger),
                ..Default::default()
            },
        );
        let mut raw = idle();
        press(&mut raw, Button::Cross, 51);
        let pad = map(&profile, &raw);
        assert_eq!(pad.axis(PadAxis::RightTrigger), 0.2);
        assert!(!pad.is_pressed(PadButton::A));
    }

    #[test]
    fn button_max_zone_gives_full_output_early() {
        let mut profile = Profile::xbox360("x");
        let r1 = profile.buttons.get_mut(&Button::R1).unwrap();
        r1.analog = Some(PadAxis::RightRight);
        let value = |profile: &Profile, pressure| {
            let mut raw = idle();
            press(&mut raw, Button::R1, pressure);
            map(profile, &raw).axis(PadAxis::RightRight)
        };
        for pressure in 0..=255 {
            assert_eq!(value(&profile, pressure), f32::from(pressure) / 255.0);
        }

        profile.buttons.get_mut(&Button::R1).unwrap().max_zone = 70;
        assert_eq!(value(&profile, 0), 0.0);
        // 35 % of 255 lies between 89 and 90.
        assert!(value(&profile, 89) < 0.5 && value(&profile, 90) > 0.5);
        assert!((value(&profile, 89) - 0.5).abs() < 0.003);
        assert!(value(&profile, 178) < 1.0);
        assert_eq!(value(&profile, 179), 1.0);
        assert_eq!(value(&profile, 255), 1.0);
    }

    #[test]
    fn smooth_stick_starts_slowly_and_ends_full() {
        let straight = StickRange::default();
        let start = StickRange {
            smoothness: 50,
            ..straight
        };
        let end = StickRange {
            end_smoothness: 50,
            ..straight
        };
        for shape in [ZoneShape::Cross, ZoneShape::Round, ZoneShape::Square] {
            let x = |range, x| with_range(shape, range, x, 128)[0];
            let plain = x(straight, 192);
            assert!((x(start, 192) - plain * plain).abs() < 1e-5);
            assert!((x(end, 192) - (1.0 - (1.0 - plain).powi(2))).abs() < 1e-5);
            for range in [start, end] {
                assert_eq!(x(range, 128), 0.0);
                assert!((x(range, 255) - 1.0).abs() < 1e-5);
                assert!((x(range, 0) + 1.0).abs() < 1e-5);
            }
        }
        // Outside the cross the direction stays, also in a corner.
        for shape in [ZoneShape::Round, ZoneShape::Square] {
            for (x, y) in [(220, 100), (255, 0)] {
                let [ax, ay] = with_range(shape, straight, x, y);
                let [bx, by] = with_range(shape, start, x, y);
                assert!((ax * by - ay * bx).abs() < 1e-5);
            }
        }
        let direct = |range| with_range(ZoneShape::Direct, range, 192, 128);
        assert_eq!(direct(start), direct(straight));
    }

    #[test]
    fn smoothness_does_not_move_the_point_where_a_stick_presses() {
        let mut profile = Profile::xbox360("x");
        profile.left_stick.right.target = Some(Target::Button(PadButton::A));
        profile.left_range.smoothness = 100;
        let mut raw = idle();
        raw[6] = 200;
        assert!(map(&profile, &raw).is_pressed(PadButton::A));
    }

    #[test]
    fn button_dead_zone_and_smoothness_shape_the_axis_only() {
        let mut profile = Profile::xbox360("x");
        let r1 = profile.buttons.get_mut(&Button::R1).unwrap();
        r1.analog = Some(PadAxis::RightRight);
        r1.deadzone = 20;
        r1.max_zone = 60;
        let value = |profile: &Profile, pressure| {
            let mut raw = idle();
            press(&mut raw, Button::R1, pressure);
            let pad = map(profile, &raw);
            assert!(pad.is_pressed(PadButton::RightBumper));
            pad.axis(PadAxis::RightRight)
        };
        assert_eq!(value(&profile, 51), 0.0);
        assert!((value(&profile, 102) - 0.5).abs() < 1e-6);
        assert_eq!(value(&profile, 154), 1.0);

        let r1 = |profile: &mut Profile, start, end| {
            let r1 = profile.buttons.get_mut(&Button::R1).unwrap();
            (r1.smoothness, r1.end_smoothness) = (start, end);
        };
        r1(&mut profile, 50, 0);
        assert!((value(&profile, 102) - 0.25).abs() < 1e-6);
        r1(&mut profile, 0, 50);
        assert!((value(&profile, 102) - 0.75).abs() < 1e-6);
        assert_eq!(value(&profile, 51), 0.0);
        assert_eq!(value(&profile, 154), 1.0);
        // A dead zone beyond the maximum zone stays usable.
        profile.buttons.get_mut(&Button::R1).unwrap().deadzone = 90;
        assert_eq!(value(&profile, 200), 0.0);
        assert_eq!(value(&profile, 255), 1.0);
    }

    #[test]
    fn button_max_zone_does_not_move_the_threshold() {
        let mut profile = Profile::xbox360("x");
        let cross = profile.buttons.get_mut(&Button::Cross).unwrap();
        cross.analog = Some(PadAxis::RightDown);
        cross.threshold = 60;
        cross.max_zone = 50;
        let mut raw = idle();
        press(&mut raw, Button::Cross, 152);
        let pad = map(&profile, &raw);
        assert_eq!(pad.axis(PadAxis::RightDown), 1.0);
        assert!(!pad.is_pressed(PadButton::A));
        press(&mut raw, Button::Cross, 153);
        assert!(map(&profile, &raw).is_pressed(PadButton::A));
    }

    #[test]
    fn button_max_zone_comes_before_the_trigger_settings() {
        let mut profile = Profile::xbox360("x");
        profile.buttons.get_mut(&Button::R2).unwrap().max_zone = 50;
        profile.trigger_deadzone.right = 60;
        let value = |pressure| {
            let mut raw = idle();
            press(&mut raw, Button::R2, pressure);
            map(&profile, &raw).axis(PadAxis::RightTrigger)
        };
        // 40 % pressed counts as 80 %, half of what the dead zone leaves.
        assert!((value(102) - 0.5).abs() < 1e-6);
        assert_eq!(value(128), 1.0);
    }

    #[test]
    fn tilt_works_only_when_mapped() {
        let mut raw = idle();
        set_accel(&mut raw, 0, 512 + 113); // left grip down
        let mut profile = Profile::xbox360("x");
        assert_eq!(map(&profile, &raw), PadState::default());

        profile.tilt.left.target = Some(Target::Axis(PadAxis::LeftLeft));
        profile.tilt.right.target = Some(Target::Button(PadButton::B));
        let pad = map(&profile, &raw);
        assert_eq!(pad.left_stick(), [-1.0, 0.0]);
        assert!(!pad.is_pressed(PadButton::B));
    }

    #[test]
    fn stick_direction_can_press_a_button() {
        let mut profile = Profile::xbox360("x");
        profile.right_stick.up.target = Some(Target::Button(PadButton::Y));
        let mut raw = idle();
        raw[9] = 0;
        assert!(map(&profile, &raw).is_pressed(PadButton::Y));
    }
}
