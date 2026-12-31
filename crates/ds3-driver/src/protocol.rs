//! Byte layout of the driver's messages.

use std::time::Duration;

use ds3_core::input::{Battery, REPORT_LEN};
use ds3_core::profile::Leds;

/// Slots are numbered from 1; the driver uses 255 as the array size.
pub const MAX_SLOT: u32 = 254;

/// Size of one record in the shared input region.
pub const SLOT_SIZE: usize = 60;
pub const SLOT_SEQUENCE_OFFSET: usize = 4;
pub const SLOT_REPORT_OFFSET: usize = 8;

const _: () = assert!(SLOT_REPORT_OFFSET + REPORT_LEN + 3 == SLOT_SIZE);

pub const HEADER_LEN: usize = 20;
/// Largest message this client sends or receives.
pub const MAX_MESSAGE_LEN: usize = 48;

const TYPE_REQUEST_RESPONSE: u32 = 2;
const TYPE_REQUEST_REPLY: u32 = 4;
const TARGET_DRIVER: u32 = 1;
const TARGET_DEVICE: u32 = 2;
const TARGET_CLIENT: u32 = 3;
const CMD_DRIVER_PING: u32 = 1;
const CMD_DEVICE_SET_RUMBLE: u32 = 4;
const CMD_DEVICE_SET_LED_PATTERN: u32 = 8;

const LED_BITS: [u8; 4] = [0x02, 0x04, 0x08, 0x10];
/// Total duration, base duration, off and on multipliers of a steady LED.
const LED_STEADY: (u8, u16, u8, u8) = (0xFF, 0x0001, 0x00, 0x01);
const LED_SLOW_FLASH: (u8, u16, u8, u8) = (0xFF, 0x000F, 0x7F, 0x7F);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Ping,
    /// Strengths of the heavy (left) and light (right) motor.
    Rumble {
        slot: u32,
        left: u8,
        right: u8,
    },
    Leds {
        slot: u32,
        leds: LedState,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LedState {
    pub on: [bool; 4],
    pub flashing: bool,
}

impl LedState {
    /// `elapsed` is the time since the animation started.
    pub fn from_profile(leds: Leds, battery: Battery, elapsed: Duration) -> Self {
        let steady = |on| Self {
            on,
            flashing: false,
        };
        match (leds, battery) {
            (Leds::Custom(on), _) => steady(on),
            (Leds::Animation(animation), _) => steady(animation.at(elapsed)),
            (Leds::Battery, Battery::Charging) => Self {
                on: [true; 4],
                flashing: true,
            },
            (Leds::Battery, Battery::Level(level)) => {
                // Levels 1 and 2 are both nearly empty and light one LED.
                let lit = usize::from(level.saturating_sub(1)).clamp(1, 4);
                steady(std::array::from_fn(|led| led < lit))
            }
            (Leds::Battery, Battery::Charged) => steady([true; 4]),
            (Leds::Battery, Battery::Unknown) => steady([true, false, false, false]),
        }
    }
}

impl Command {
    fn ids(&self) -> (u32, u32, u32) {
        match *self {
            Command::Ping => (TARGET_DRIVER, CMD_DRIVER_PING, 0),
            Command::Rumble { slot, .. } => (TARGET_DEVICE, CMD_DEVICE_SET_RUMBLE, slot),
            Command::Leds { slot, .. } => (TARGET_DEVICE, CMD_DEVICE_SET_LED_PATTERN, slot),
        }
    }

    /// Writes the message and returns its length.
    pub fn encode(&self, out: &mut [u8; MAX_MESSAGE_LEN]) -> usize {
        out.fill(0);
        let len = match *self {
            Command::Ping => HEADER_LEN,
            Command::Rumble { left, right, .. } => {
                out[HEADER_LEN] = left;
                out[HEADER_LEN + 1] = right;
                // The C struct is padded to a multiple of 4.
                HEADER_LEN + 4
            }
            Command::Leds { leds, .. } => {
                let effect = if leds.flashing {
                    LED_SLOW_FLASH
                } else {
                    LED_STEADY
                };
                for (led, bit) in LED_BITS.into_iter().enumerate() {
                    if leds.on[led] {
                        out[HEADER_LEN] |= bit;
                        let at = HEADER_LEN + 4 + led * 6;
                        out[at] = effect.0;
                        out[at + 2..at + 4].copy_from_slice(&effect.1.to_le_bytes());
                        out[at + 4] = effect.2;
                        out[at + 5] = effect.3;
                    }
                }
                HEADER_LEN + 4 + 4 * 6
            }
        };

        let (target, command, slot) = self.ids();
        let header = [TYPE_REQUEST_RESPONSE, target, command, slot, len as u32];
        for (at, value) in header.into_iter().enumerate() {
            out[at * 4..at * 4 + 4].copy_from_slice(&value.to_le_bytes());
        }
        len
    }

    /// Checks that `reply` answers this command and returns its NTSTATUS.
    pub fn decode_reply(&self, reply: &[u8; MAX_MESSAGE_LEN]) -> Option<i32> {
        let word = |at: usize| {
            u32::from_le_bytes([reply[at], reply[at + 1], reply[at + 2], reply[at + 3]])
        };
        let (_, command, slot) = self.ids();
        let expected_len = match self {
            Command::Ping => HEADER_LEN,
            _ => HEADER_LEN + 4,
        };
        let expected = [
            TYPE_REQUEST_REPLY,
            TARGET_CLIENT,
            command,
            slot,
            expected_len as u32,
        ];
        if (0..5).any(|at| word(at * 4) != expected[at]) {
            return None;
        }
        Some(match self {
            Command::Ping => 0,
            _ => word(HEADER_LEN) as i32,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rumble_message_layout() {
        let mut out = [0xAA; MAX_MESSAGE_LEN];
        let command = Command::Rumble {
            slot: 1,
            left: 200,
            right: 7,
        };
        let len = command.encode(&mut out);
        assert_eq!(
            out[..len],
            [
                2, 0, 0, 0, 2, 0, 0, 0, 4, 0, 0, 0, 1, 0, 0, 0, 24, 0, 0, 0, 200, 7, 0, 0
            ]
        );
    }

    #[test]
    fn led_message_layout() {
        let mut out = [0; MAX_MESSAGE_LEN];
        let leds = LedState {
            on: [true, false, false, true],
            flashing: false,
        };
        let len = Command::Leds { slot: 1, leds }.encode(&mut out);
        assert_eq!(len, 48);
        assert_eq!(out[20], 0x02 | 0x10);
        assert_eq!(out[24..30], [0xFF, 0, 1, 0, 0, 1]);
        assert_eq!(out[30..36], [0; 6]);
        assert_eq!(out[42..48], [0xFF, 0, 1, 0, 0, 1]);
    }

    #[test]
    fn only_a_matching_reply_is_accepted() {
        let command = Command::Rumble {
            slot: 2,
            left: 0,
            right: 0,
        };
        let mut reply = [0; MAX_MESSAGE_LEN];
        for (at, value) in [4u32, 3, 4, 2, 24, 0xC000_00BB].into_iter().enumerate() {
            reply[at * 4..at * 4 + 4].copy_from_slice(&value.to_le_bytes());
        }
        assert_eq!(command.decode_reply(&reply), Some(0xC000_00BB_u32 as i32));
        assert_eq!(Command::Ping.decode_reply(&reply), None);
        let other_slot = Command::Rumble {
            slot: 1,
            left: 0,
            right: 0,
        };
        assert_eq!(other_slot.decode_reply(&reply), None);
    }

    #[test]
    fn battery_leds() {
        let lit = |battery| {
            let state = LedState::from_profile(Leds::Battery, battery, Duration::ZERO);
            (state.on.iter().filter(|on| **on).count(), state.flashing)
        };
        assert_eq!(lit(Battery::Level(1)), (1, false));
        assert_eq!(lit(Battery::Level(5)), (4, false));
        assert_eq!(lit(Battery::Charging), (4, true));
        assert_eq!(lit(Battery::Charged), (4, false));
    }
}
