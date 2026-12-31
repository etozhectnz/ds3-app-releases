//! The real controller through DsHidMini and the virtual one through ViGEmBus.

use std::thread;
use std::time::Duration;

use ds3_core::profile::OutputKind;
use ds3_driver::protocol::LedState;
use ds3_driver::{Commands, Reader};
use ds3_pad::VigemPad;

use crate::engine::{Backend, Device, SharedRumble};

pub struct Hardware;

impl Backend for Hardware {
    type Source = Reader;
    type Pad = VigemPad;
    type Device = Commands;

    fn open(&self) -> (Reader, Commands) {
        let reader = Reader::new();
        let commands = reader.commands();
        (reader, commands)
    }

    fn plug(
        &self,
        kind: OutputKind,
        device: &Commands,
        rumble: &SharedRumble,
    ) -> Result<VigemPad, String> {
        let pad = VigemPad::plug(kind).map_err(|error| error.to_string())?;
        let events = pad.rumble_events().map_err(|error| error.to_string())?;
        let (device, rumble) = (device.clone(), rumble.clone());
        // Ends by itself: once the pad is unplugged, `next` returns an error.
        thread::spawn(move || {
            let (mut asked, mut last) = ((0, 0), (0, 0));
            while let Ok(event) = events.next(Duration::from_millis(500)) {
                // Without an event too: the profile may have changed meanwhile.
                asked = event.unwrap_or(asked);
                let strengths = rumble.get().scale(asked.0, asked.1);
                if strengths != last {
                    last = strengths;
                    Device::set_rumble(&device, strengths.0, strengths.1);
                }
            }
            if last != (0, 0) {
                Device::set_rumble(&device, 0, 0);
            }
        });
        Ok(pad)
    }
}

impl Device for Commands {
    // A failed command is not worth interrupting a game: the next one comes soon.
    fn set_leds(&self, leds: LedState) {
        let _ = Commands::set_leds(self, leds);
    }

    fn set_rumble(&self, left: u8, right: u8) {
        let _ = Commands::set_rumble(self, left, right);
    }
}
