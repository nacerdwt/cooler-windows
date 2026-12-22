//! The Cooler Windows helper that runs inside Explorer and restyles the
//! Windows 11 taskbar. See `win.rs` for how it gets there.

pub mod geo;

#[cfg(windows)]
mod win;
