//! An imaginary controller that presses its own buttons. Shows the interface
//! without drivers and hardware; games receive nothing.

use std::f32::consts::TAU;
use std::thread;
use std::time::{Duration, Instant};

use ds3_core::input::{Button, REPORT_LEN};
use ds3_core::mapper::PadState;
use ds3_core::profile::OutputKind;
use ds3_core::session::{InputSource, Poll, VirtualPad};
use ds3_driver::protocol::LedState;

use crate::engine::{Backend, Device, SharedRumble};

/// Like a real DualShock 3, about 100 reports a second.
const REPORT_INTERVAL: Duration = Duration::from_millis(10);
/// Seconds one button is held.
const PRESS_TIME: f32 = 0.9;

pub struct Demo;
#[derive(Clone)]
pub struct DemoDevice;
pub struct DemoPad;
pub struct DemoSource {
    started: Instant,
}

impl Backend for Demo {
    type Source = DemoSource;
    type Pad = DemoPad;
    type Device = DemoDevice;

    fn open(&self) -> (DemoSource, DemoDevice) {
        let started = Instant::now();
        (DemoSource { started }, DemoDevice)
    }

    fn plug(&self, _: OutputKind, _: &DemoDevice, _: &SharedRumble) -> Result<DemoPad, String> {
        Ok(DemoPad)
    }
}

impl Device for DemoDevice {
    fn set_leds(&self, _: LedState) {}
    fn set_rumble(&self, _: u8, _: u8) {}
}

impl VirtualPad for DemoPad {
    fn send(&mut self, _: &PadState) -> bool {
        true
    }
}

impl InputSource for DemoSource {
    fn poll(&mut self, _: Duration) -> Poll {
        thread::sleep(REPORT_INTERVAL);
        Poll::Report(report(self.started.elapsed().as_secs_f32()))
    }

    fn reset(&mut self) {}
}

fn report(time: f32) -> [u8; REPORT_LEN] {
    let mut raw = [0; REPORT_LEN];
    raw[0] = 1;
    raw[30] = 4;

    let turn = time / PRESS_TIME;
    let button = Button::ALL[turn as usize % Button::ALL.len()];
    let bit = button as usize;
    raw[2 + bit / 8] |= 1 << (bit % 8);
    if button.has_pressure() {
        let pressure = (turn.fract() * TAU / 2.0).sin();
        raw[14 + bit - 4] = (pressure * 255.0) as u8;
    }

    // The sticks draw circles in turn, then rest.
    let wave = |angle: f32| (128.0 + angle * 115.0) as u8;
    let phase = time % 9.0;
    let angle = phase * TAU / 3.0;
    raw[6..10].fill(128);
    match phase {
        0.0..3.0 => (raw[6], raw[7]) = (wave(angle.sin()), wave(-angle.cos())),
        3.0..6.0 => (raw[8], raw[9]) = (wave(-angle.sin()), wave(-angle.cos())),
        _ => {}
    }

    let tilt = [(time * 0.7).sin() * 60.0, (time * 0.5).cos() * 45.0, -113.0];
    for (axis, offset) in tilt.into_iter().enumerate() {
        let value = (512.0 + offset) as u16;
        raw[41 + axis * 2..43 + axis * 2].copy_from_slice(&value.to_be_bytes());
    }
    raw
}

#[cfg(test)]
mod tests {
    use ds3_core::input::InputState;

    use super::*;

    #[test]
    fn every_button_gets_its_turn() {
        for (at, button) in Button::ALL.into_iter().enumerate() {
            let raw = report((at as f32 + 0.5) * PRESS_TIME);
            let input = InputState::parse(&raw).unwrap();
            assert!(input.is_pressed(button));
            assert!(input.pressure(button) > 0.9);
        }
    }
}
