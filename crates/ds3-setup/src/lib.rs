//! Installs and removes the drivers ds3-app needs.
//!
//! Drivers of other programs are never removed: everything added here is
//! recorded, and only recorded things are undone.

pub mod bundle;
pub mod config;
pub mod inf;
pub mod setup;
#[cfg(windows)]
pub mod windows;
