//! Virtual gamepad for games. The only crate that knows about ViGEmBus, so the
//! driver can be replaced here without touching the rest.

#[cfg(windows)]
mod vigem;

#[cfg(windows)]
pub use vigem::{PadError, RumbleEvents, VigemPad};
