#[cfg(windows)]
#[path = "capture_windows.rs"]
mod imp;

#[cfg(not(windows))]
#[path = "capture_mobile.rs"]
mod imp;

pub use imp::capture;
