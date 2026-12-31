//! Parsing of the raw DualShock 3 input report.

use serde::{Deserialize, Serialize};

/// Size of the raw input report, including the report id.
pub const REPORT_LEN: usize = 49;

const REPORT_ID: u8 = 0x01;
const PRESSURE_OFFSET: usize = 14;
const BATTERY_OFFSET: usize = 30;
const MOTION_OFFSET: usize = 41;

/// Raw accelerometer value at 0 g.
const ACCEL_ZERO: f32 = 512.0;
/// Raw accelerometer distance between 0 g and 1 g.
const ACCEL_ONE_G: f32 = 113.0;

/// Physical buttons. The discriminant is the bit number in the raw report.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum Button {
    Select = 0,
    L3 = 1,
    R3 = 2,
    Start = 3,
    Up = 4,
    Right = 5,
    Down = 6,
    Left = 7,
    L2 = 8,
    R2 = 9,
    L1 = 10,
    R1 = 11,
    Triangle = 12,
    Circle = 13,
    Cross = 14,
    Square = 15,
    Ps = 16,
}

impl Button {
    pub const ALL: [Button; 17] = [
        Button::Select,
        Button::L3,
        Button::R3,
        Button::Start,
        Button::Up,
        Button::Right,
        Button::Down,
        Button::Left,
        Button::L2,
        Button::R2,
        Button::L1,
        Button::R1,
        Button::Triangle,
        Button::Circle,
        Button::Cross,
        Button::Square,
        Button::Ps,
    ];

    /// Whether the controller has a pressure sensor under this button.
    /// Those are exactly bits 4 to 15, in the same order as the pressure bytes.
    pub fn has_pressure(self) -> bool {
        (4..=15).contains(&(self as u8))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Battery {
    /// Charge level from 1 (almost empty) to 5 (full).
    Level(u8),
    Charging,
    Charged,
    Unknown,
}

impl From<u8> for Battery {
    fn from(raw: u8) -> Self {
        match raw {
            1..=5 => Battery::Level(raw),
            0xEE => Battery::Charging,
            0xEF => Battery::Charged,
            _ => Battery::Unknown,
        }
    }
}

/// One decoded input report.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct InputState {
    pub buttons: u32,
    /// Left X, left Y, right X, right Y. 128 is the center, 0 is left or up.
    pub sticks: [u8; 4],
    /// Up, right, down, left, L2, R2, L1, R1, triangle, circle, cross, square.
    pub pressure: [u8; 12],
    /// Raw X, Y, Z accelerometer values, about 512 at 0 g.
    pub accel: [u16; 3],
    pub battery: Battery,
}

impl InputState {
    pub fn parse(raw: &[u8; REPORT_LEN]) -> Option<Self> {
        if raw[0] != REPORT_ID {
            return None;
        }

        let mut pressure = [0; 12];
        pressure.copy_from_slice(&raw[PRESSURE_OFFSET..PRESSURE_OFFSET + 12]);

        let accel = std::array::from_fn(|axis| {
            let at = MOTION_OFFSET + axis * 2;
            u16::from_be_bytes([raw[at], raw[at + 1]])
        });

        Some(Self {
            buttons: u32::from_le_bytes([raw[2], raw[3], raw[4], raw[5]]) & 0x1_FFFF,
            sticks: [raw[6], raw[7], raw[8], raw[9]],
            pressure,
            accel,
            battery: raw[BATTERY_OFFSET].into(),
        })
    }

    pub fn is_pressed(&self, button: Button) -> bool {
        self.buttons & (1 << button as u32) != 0
    }

    /// Pressure from 0.0 to 1.0. Buttons without a sensor report 0.0 or 1.0.
    pub fn pressure(&self, button: Button) -> f32 {
        if button.has_pressure() {
            f32::from(self.pressure[button as usize - 4]) / 255.0
        } else if self.is_pressed(button) {
            1.0
        } else {
            0.0
        }
    }

    /// Acceleration along X and Y in g. Zero when the controller lies flat.
    pub fn tilt(&self) -> [f32; 2] {
        [self.accel[0], self.accel[1]].map(|raw| (f32::from(raw) - ACCEL_ZERO) / ACCEL_ONE_G)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A report of an untouched controller lying flat.
    pub fn idle() -> [u8; REPORT_LEN] {
        let mut raw = [0; REPORT_LEN];
        raw[0] = REPORT_ID;
        raw[6..10].fill(128);
        raw[BATTERY_OFFSET] = 5;
        for (axis, value) in [512u16, 512, 399].into_iter().enumerate() {
            let at = MOTION_OFFSET + axis * 2;
            raw[at..at + 2].copy_from_slice(&value.to_be_bytes());
        }
        raw
    }

    pub fn press(raw: &mut [u8; REPORT_LEN], button: Button, pressure: u8) {
        let bit = button as usize;
        raw[2 + bit / 8] |= 1 << (bit % 8);
        if button.has_pressure() {
            raw[PRESSURE_OFFSET + bit - 4] = pressure;
        }
    }

    pub fn set_accel(raw: &mut [u8; REPORT_LEN], axis: usize, value: u16) {
        let at = MOTION_OFFSET + axis * 2;
        raw[at..at + 2].copy_from_slice(&value.to_be_bytes());
    }

    #[test]
    fn every_button_is_decoded_alone() {
        for button in Button::ALL {
            let mut raw = idle();
            press(&mut raw, button, 200);
            let state = InputState::parse(&raw).unwrap();
            for other in Button::ALL {
                assert_eq!(state.is_pressed(other), other == button);
            }
            assert!(state.pressure(button) > 0.7);
        }
    }

    #[test]
    fn foreign_report_id_is_rejected() {
        let mut raw = idle();
        raw[0] = 0;
        assert_eq!(InputState::parse(&raw), None);
    }

    #[test]
    fn battery_codes() {
        assert_eq!(Battery::from(1), Battery::Level(1));
        assert_eq!(Battery::from(0xEE), Battery::Charging);
        assert_eq!(Battery::from(0xEF), Battery::Charged);
        assert_eq!(Battery::from(0), Battery::Unknown);
    }

    #[test]
    fn flat_controller_has_no_tilt() {
        assert_eq!(InputState::parse(&idle()).unwrap().tilt(), [0.0, 0.0]);
    }
}
