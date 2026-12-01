/// Android/iOS cannot screenshot other apps from inside a sandboxed window.
/// The mobile panel offers a photo/file instead — same PNG data URL, same model call.
pub fn capture(_max_width: u32) -> Result<(String, u32, u32), String> {
    Err("azm-capture-desktop-only".into())
}
