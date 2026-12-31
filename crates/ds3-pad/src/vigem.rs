use std::time::Duration;

use ds3_core::mapper::PadState;
use ds3_core::profile::{OutputKind, PadAxis, PadButton};
use ds3_core::session::VirtualPad;
use vigem_rust::target::NotificationReceiver;
use vigem_rust::{
    Client, Ds4ButtonFlags, Ds4Dpad, Ds4Notification, Ds4Report, Ds4SpecialButton, DualShock4,
    RecvTimeoutError, TargetHandle, X360Button, X360Notification, X360Report, Xbox360,
};

pub use vigem_rust::ClientError as PadError;

/// A plugged virtual gamepad. Unplugged when dropped.
pub struct VigemPad {
    // Declared before `client`: the pad must be unplugged first.
    target: Target,
    /// A fresh pad shows tilted sticks, and ViGEmBus drops a neutral first
    /// report as unchanged. A slightly different one makes the center arrive.
    nudged: bool,
    _client: Client,
}

enum Target {
    Xbox360(TargetHandle<Xbox360>),
    DualShock4(TargetHandle<DualShock4>),
}

/// Rumble strengths requested by the game.
pub enum RumbleEvents {
    Xbox360(NotificationReceiver<X360Notification>),
    DualShock4(NotificationReceiver<Ds4Notification>),
}

impl VigemPad {
    pub fn plug(kind: OutputKind) -> Result<Self, PadError> {
        let client = Client::connect()?;
        let target = match kind {
            OutputKind::Xbox360 => {
                Target::Xbox360(client.new_x360_target().plug()?.wait_for_ready()?)
            }
            OutputKind::DualShock4 => {
                Target::DualShock4(client.new_ds4_target().plug()?.wait_for_ready()?)
            }
        };
        Ok(Self {
            target,
            nudged: false,
            _client: client,
        })
    }

    pub fn rumble_events(&self) -> Result<RumbleEvents, PadError> {
        Ok(match &self.target {
            Target::Xbox360(pad) => RumbleEvents::Xbox360(pad.register_notification()?),
            Target::DualShock4(pad) => RumbleEvents::DualShock4(pad.register_notification()?),
        })
    }
}

impl VirtualPad for VigemPad {
    /// Fails for a moment after plugging in, until Windows has read the pad's
    /// description. The caller sends the state again.
    fn send(&mut self, state: &PadState) -> bool {
        match &self.target {
            Target::Xbox360(pad) => {
                let report = x360_report(state);
                if !self.nudged {
                    let mut other = report;
                    other.thumb_lx ^= 1;
                    self.nudged = pad.update(&other).is_ok();
                }
                self.nudged && pad.update(&report).is_ok()
            }
            Target::DualShock4(pad) => {
                let report = ds4_report(state);
                if !self.nudged {
                    let mut other = report;
                    other.thumb_lx ^= 1;
                    self.nudged = pad.update(&other).is_ok();
                }
                self.nudged && pad.update(&report).is_ok()
            }
        }
    }
}

impl RumbleEvents {
    /// Waits for the newest left and right strength, skipping outdated ones.
    /// `Ok(None)` means nothing happened; an error means the pad is unplugged.
    pub fn next(&self, timeout: Duration) -> Result<Option<(u8, u8)>, RecvTimeoutError> {
        match self {
            RumbleEvents::Xbox360(events) => {
                newest(events, timeout, |n| (n.large_motor, n.small_motor))
            }
            RumbleEvents::DualShock4(events) => {
                newest(events, timeout, |n| (n.large_motor, n.small_motor))
            }
        }
    }
}

fn newest<N>(
    events: &NotificationReceiver<N>,
    timeout: Duration,
    strengths: impl Fn(N) -> (u8, u8),
) -> Result<Option<(u8, u8)>, RecvTimeoutError> {
    let mut latest = match events.recv_timeout(timeout) {
        Ok(event) => event,
        Err(RecvTimeoutError::Timeout) => return Ok(None),
        Err(error) => return Err(error),
    };
    while let Ok(event) = events.try_recv() {
        latest = event;
    }
    Ok(Some(strengths(latest)))
}

fn x360_report(state: &PadState) -> X360Report {
    const BUTTONS: [(PadButton, X360Button); 15] = [
        (PadButton::A, X360Button::A),
        (PadButton::B, X360Button::B),
        (PadButton::X, X360Button::X),
        (PadButton::Y, X360Button::Y),
        (PadButton::LeftBumper, X360Button::LEFT_SHOULDER),
        (PadButton::RightBumper, X360Button::RIGHT_SHOULDER),
        (PadButton::Back, X360Button::BACK),
        (PadButton::Start, X360Button::START),
        (PadButton::Guide, X360Button::GUIDE),
        (PadButton::LeftStick, X360Button::LEFT_THUMB),
        (PadButton::RightStick, X360Button::RIGHT_THUMB),
        (PadButton::DpadUp, X360Button::DPAD_UP),
        (PadButton::DpadDown, X360Button::DPAD_DOWN),
        (PadButton::DpadLeft, X360Button::DPAD_LEFT),
        (PadButton::DpadRight, X360Button::DPAD_RIGHT),
    ];
    let axis = |value: f32| (value * f32::from(i16::MAX)).round() as i16;

    let [lx, ly] = state.left_stick();
    let [rx, ry] = state.right_stick();
    let mut report = X360Report::default();
    for (button, flag) in BUTTONS {
        report.buttons.set(flag, state.is_pressed(button));
    }
    report.left_trigger = trigger(state, PadAxis::LeftTrigger);
    report.right_trigger = trigger(state, PadAxis::RightTrigger);
    report.thumb_lx = axis(lx);
    report.thumb_ly = axis(ly);
    report.thumb_rx = axis(rx);
    report.thumb_ry = axis(ry);
    report
}

fn ds4_report(state: &PadState) -> Ds4Report {
    const BUTTONS: [(PadButton, Ds4ButtonFlags); 10] = [
        (PadButton::A, Ds4ButtonFlags::CROSS),
        (PadButton::B, Ds4ButtonFlags::CIRCLE),
        (PadButton::X, Ds4ButtonFlags::SQUARE),
        (PadButton::Y, Ds4ButtonFlags::TRIANGLE),
        (PadButton::LeftBumper, Ds4ButtonFlags::SHOULDER_LEFT),
        (PadButton::RightBumper, Ds4ButtonFlags::SHOULDER_RIGHT),
        (PadButton::Back, Ds4ButtonFlags::SHARE),
        (PadButton::Start, Ds4ButtonFlags::OPTIONS),
        (PadButton::LeftStick, Ds4ButtonFlags::THUMB_LEFT),
        (PadButton::RightStick, Ds4ButtonFlags::THUMB_RIGHT),
    ];
    // 128 is the center and up is 0.
    let axis = |value: f32| (128.0 + value * 128.0).round().clamp(0.0, 255.0) as u8;

    let left_trigger = trigger(state, PadAxis::LeftTrigger);
    let right_trigger = trigger(state, PadAxis::RightTrigger);
    let mut flags = Ds4ButtonFlags::empty();
    for (button, flag) in BUTTONS {
        flags.set(flag, state.is_pressed(button));
    }
    // A real DualShock 4 also reports pulled triggers as buttons.
    flags.set(Ds4ButtonFlags::TRIGGER_LEFT, left_trigger > 0);
    flags.set(Ds4ButtonFlags::TRIGGER_RIGHT, right_trigger > 0);

    let [lx, ly] = state.left_stick();
    let [rx, ry] = state.right_stick();
    let mut report = Ds4Report::default();
    report.set_buttons(flags);
    report.set_dpad(dpad(state));
    report
        .special
        .set(Ds4SpecialButton::PS, state.is_pressed(PadButton::Guide));
    report.trigger_left = left_trigger;
    report.trigger_right = right_trigger;
    report.thumb_lx = axis(lx);
    report.thumb_ly = axis(-ly);
    report.thumb_rx = axis(rx);
    report.thumb_ry = axis(-ry);
    report
}

fn trigger(state: &PadState, axis: PadAxis) -> u8 {
    (state.axis(axis) * 255.0).round() as u8
}

/// Opposite directions cancel each other out.
fn dpad(state: &PadState) -> Ds4Dpad {
    let direction =
        |plus, minus| i8::from(state.is_pressed(plus)) - i8::from(state.is_pressed(minus));
    let x = direction(PadButton::DpadRight, PadButton::DpadLeft);
    let y = direction(PadButton::DpadUp, PadButton::DpadDown);
    match (x, y) {
        (0, 1) => Ds4Dpad::North,
        (1, 1) => Ds4Dpad::NorthEast,
        (1, 0) => Ds4Dpad::East,
        (1, -1) => Ds4Dpad::SouthEast,
        (0, -1) => Ds4Dpad::South,
        (-1, -1) => Ds4Dpad::SouthWest,
        (-1, 0) => Ds4Dpad::West,
        (-1, 1) => Ds4Dpad::NorthWest,
        _ => Ds4Dpad::Neutral,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ds3_core::input::{InputState, REPORT_LEN};
    use ds3_core::mapper::Mapper;
    use ds3_core::profile::Profile;

    /// Up, right, cross, a half-pulled L2, left stick fully up and right.
    fn sample() -> PadState {
        let mut raw = [0; REPORT_LEN];
        raw[0] = 1;
        raw[2] = 0x10 | 0x20;
        raw[3] = 0x01 | 0x40;
        (raw[6], raw[7], raw[8], raw[9]) = (255, 0, 128, 128);
        raw[18] = 128;
        for at in [41, 43, 45] {
            raw[at] = 2;
        }
        Mapper::new(&Profile::xbox360("x")).map(&InputState::parse(&raw).unwrap())
    }

    #[test]
    fn xbox_report() {
        let report = x360_report(&sample());
        assert_eq!(
            report.buttons,
            X360Button::A | X360Button::DPAD_UP | X360Button::DPAD_RIGHT
        );
        assert_eq!(report.left_trigger, 128);
        assert_eq!((report.thumb_lx, report.thumb_ly), (i16::MAX, i16::MAX));
        assert_eq!((report.thumb_rx, report.thumb_ry), (0, 0));
    }

    #[test]
    fn dualshock4_report() {
        let report = ds4_report(&sample());
        assert_eq!(
            report.buttons.flags(),
            Ds4ButtonFlags::CROSS | Ds4ButtonFlags::TRIGGER_LEFT
        );
        assert_eq!(report.buttons.dpad(), Ds4Dpad::NorthEast);
        assert_eq!((report.thumb_lx, report.thumb_ly), (255, 0));
        assert_eq!((report.thumb_rx, report.thumb_ry), (128, 128));
    }

    #[test]
    fn neutral_state_matches_the_default_reports() {
        let state = PadState::default();
        assert_eq!(x360_report(&state), X360Report::default());
        assert_eq!(ds4_report(&state), Ds4Report::default());
    }
}
