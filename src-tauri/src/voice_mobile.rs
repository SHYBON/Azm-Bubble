use std::sync::atomic::{AtomicBool, AtomicU64};

use super::Spoken;

/// Android has no SAPI. The panel speaks through the WebView's own
/// `speechSynthesis` (the phone's installed voices) and reports this honestly.
pub fn ready() -> bool {
    false
}

pub fn speak(
    _text: &str,
    _persona: &str,
    _clone_url: &str,
    _request: u64,
    _current: &AtomicU64,
    _cancel: &AtomicBool,
) -> Result<Spoken, String> {
    Err("azm-tts-webview".into())
}
