//! What each system does its own way.
#[cfg(windows)]
#[path = "system/windows.rs"]
mod current;
#[cfg(not(windows))]
#[path = "system/linux.rs"]
mod current;

pub use current::*;
