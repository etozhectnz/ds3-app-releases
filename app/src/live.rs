//! What the window shows in real time, shared between the input thread and
//! the interface.

use std::sync::{Mutex, MutexGuard, PoisonError};

use ds3_core::input::{Battery, InputState};
use ds3_core::mapper::PadState;
use ds3_core::profile::{PadAxis, PadButton};
use serde::Serialize;

/// Order of bits in [`LiveView::pad_buttons`].
const PAD_BUTTONS: [PadButton; 15] = [
    PadButton::A,
    PadButton::B,
    PadButton::X,
    PadButton::Y,
    PadButton::LeftBumper,
    PadButton::RightBumper,
    PadButton::Back,
    PadButton::Start,
    PadButton::Guide,
    PadButton::LeftStick,
    PadButton::RightStick,
    PadButton::DpadUp,
    PadButton::DpadDown,
    PadButton::DpadLeft,
    PadButton::DpadRight,
];

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Live {
    /// `None` while no controller is connected.
    pub input: Option<InputState>,
    /// What games receive.
    pub pad: PadState,
    /// Why there is no virtual gamepad.
    pub output_error: Option<String>,
}

#[derive(Default)]
pub struct SharedLive(Mutex<Live>);

impl SharedLive {
    fn lock(&self) -> MutexGuard<'_, Live> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn get(&self) -> Live {
        self.lock().clone()
    }

    /// For rare changes that must not be lost.
    pub fn update(&self, change: impl FnOnce(&mut Live)) {
        change(&mut self.lock());
    }

    /// For every report. Skips the update instead of making input wait.
    pub fn offer(&self, change: impl FnOnce(&mut Live)) {
        if let Ok(mut live) = self.0.try_lock() {
            change(&mut live);
        }
    }
}

/// [`Live`] in the form the interface reads.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LiveView {
    controller: Option<ControllerView>,
    /// Plugged in, but its driver has not started yet.
    starting: bool,
    pad_buttons: u16,
    triggers: [f32; 2],
    left_stick: [f32; 2],
    right_stick: [f32; 2],
    output_error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
struct ControllerView {
    /// Bits are numbered like `ds3_core::input::Button`.
    buttons: u32,
    sticks: [u8; 4],
    pressure: [u8; 12],
    tilt: [f32; 2],
    battery: BatteryView,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", content = "level", rename_all = "snake_case")]
enum BatteryView {
    Level(u8),
    Charging,
    Charged,
    Unknown,
}

impl LiveView {
    pub fn is_connected(&self) -> bool {
        self.controller.is_some()
    }

    pub fn with_starting(self, starting: bool) -> Self {
        Self { starting, ..self }
    }
}

impl From<Live> for LiveView {
    fn from(live: Live) -> Self {
        let pad = live.pad;
        Self {
            controller: live.input.map(|input| ControllerView {
                buttons: input.buttons,
                sticks: input.sticks,
                pressure: input.pressure,
                // Rounded, otherwise sensor noise would redraw the window.
                tilt: input.tilt().map(|g| (g * 50.0).round() / 50.0),
                battery: match input.battery {
                    Battery::Level(level) => BatteryView::Level(level),
                    Battery::Charging => BatteryView::Charging,
                    Battery::Charged => BatteryView::Charged,
                    Battery::Unknown => BatteryView::Unknown,
                },
            }),
            starting: false,
            pad_buttons: PAD_BUTTONS
                .into_iter()
                .enumerate()
                .filter(|(_, button)| pad.is_pressed(*button))
                .fold(0, |bits, (at, _)| bits | 1 << at),
            triggers: [
                pad.axis(PadAxis::LeftTrigger),
                pad.axis(PadAxis::RightTrigger),
            ],
            left_stick: pad.left_stick(),
            right_stick: pad.right_stick(),
            output_error: live.output_error,
        }
    }
}
