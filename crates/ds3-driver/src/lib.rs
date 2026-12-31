//! Client for the DsHidMini driver. Reads raw reports and sends commands
//! through the driver's shared memory, without administrator rights.
//!
//! The layout follows `driver/IPC.h` and `driver/Device.h` of DsHidMini 3.28.

pub mod protocol;

#[cfg(windows)]
mod connection;
#[cfg(all(windows, test))]
mod fake_driver;
#[cfg(windows)]
mod presence;
#[cfg(windows)]
mod reader;

#[cfg(windows)]
pub use connection::{Connection, DriverError};
#[cfg(windows)]
pub use presence::is_plugged_in;
#[cfg(windows)]
pub use reader::{Commands, Reader};
