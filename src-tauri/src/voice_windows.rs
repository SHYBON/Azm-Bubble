use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use windows::core::HSTRING;
use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
use windows::Win32::Media::Speech::{
    ISpObjectToken, ISpVoice, SpObjectToken, SpVoice, SPF_ASYNC, SPF_IS_NOT_XML, SPRS_DONE,
    SPVOICESTATUS,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
    COINIT_APARTMENTTHREADED,
};

use super::Spoken;

/// The voice «عزم» already has in the personal-assistant app.
const NAAYF: &str = "MSTTS_V110_arSA_NaayfM";
/// Same engine, same register (adult male, calm) — English keeps the same نبرة.
const DAVID: &str = "MSTTS_V110_enUS_DavidM";
const MARK: &str = "MSTTS_V110_enUS_MarkM";
const ONECORE: &str = r"HKEY_LOCAL_MACHINE\SOFTWARE\Microsoft\Speech_OneCore\Voices";
const DESKTOP: &str = r"HKEY_LOCAL_MACHINE\SOFTWARE\Microsoft\Speech\Voices";

pub struct Com(bool);

impl Com {
    pub fn new() -> Result<Self, String> {
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        if hr.is_ok() {
            Ok(Self(true))
        } else if hr == RPC_E_CHANGED_MODE {
            Ok(Self(false))
        } else {
            Err("azm-tts-failed".into())
        }
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

fn token_for(id: &str) -> Option<ISpObjectToken> {
    for category in [ONECORE, DESKTOP] {
        let made: Result<ISpObjectToken, _> =
            unsafe { CoCreateInstance(&SpObjectToken, None, CLSCTX_ALL) };
        let Ok(candidate) = made else {
            return None;
        };
        let tid = HSTRING::from(format!(r"{category}\Tokens\{id}"));
        let group = HSTRING::from(category);
        if unsafe { candidate.SetId(&group, &tid, false) }.is_ok() {
            return Some(candidate);
        }
    }
    None
}

/// Tries each candidate token in order so a missing voice never silences the bubble.
fn open(persona: &str, ids: &[&str]) -> Result<ISpVoice, String> {
    let token = ids.iter().find_map(|id| token_for(id)).ok_or("azm-tts-no-voice")?;
    let voice: ISpVoice =
        unsafe { CoCreateInstance(&SpVoice, None, CLSCTX_ALL).map_err(|_| "azm-tts-failed")? };
    unsafe { voice.SetVoice(&token) }.map_err(|_| "azm-tts-failed")?;
    let (rate, pitch) = super::tone(persona);
    unsafe {
        voice.SetRate(rate).map_err(|_| "azm-tts-failed")?;
    }
    // ISpVoice has no pitch API — pitch lives in the prosody markup instead.
    let _ = pitch;
    Ok(voice)
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// Wraps the reply in a `<pitch>` span so the three personas sound genuinely
/// different, not merely faster or slower.
fn marked(text: &str, persona: &str) -> String {
    let (_, pitch) = super::tone(persona);
    let body = escape(text);
    if pitch == 0 {
        return body;
    }
    let amount = (pitch * 7).clamp(-40, 40);
    format!("<pitch style=\"default\" amount=\"{amount:+}%\">{body}</pitch>")
}

pub fn ready() -> bool {
    let Ok(_com) = Com::new() else {
        return false;
    };
    open("rabeen", &[NAAYF, DAVID]).is_ok()
}

fn superseded(request: u64, current: &AtomicU64, cancel: &AtomicBool) -> bool {
    cancel.load(Ordering::Acquire) || current.load(Ordering::Acquire) != request
}

/// The owner's cloned voice: sidecar generates, MCI plays. Any failure returns a
/// reason so «نايف» can speak instead of the bubble going quiet.
fn via_clone(
    text: &str,
    persona: &str,
    base: &str,
    request: u64,
    current: &AtomicU64,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let bytes = {
        let runtime = tokio::runtime::Runtime::new().map_err(|_| "azm-clone-rt".to_string())?;
        let out = runtime.block_on(super::clone::synthesize(
            base,
            text,
            super::lang(text),
            persona,
        ));
        drop(runtime);
        out?
    };
    if superseded(request, current, cancel) {
        return Err("azm-clone-skipped".into());
    }
    super::clone::play(&bytes, request, current, cancel)
}

/// Speaks on the calling thread; returns when done, skipped, or superseded.
pub fn speak(
    text: &str,
    persona: &str,
    clone_url: &str,
    request: u64,
    current: &AtomicU64,
    cancel: &AtomicBool,
) -> Result<Spoken, String> {
    let clipped: String = text.chars().take(1400).collect();
    let clipped = clipped.trim();
    if clipped.is_empty() {
        return Ok(Spoken { via: "none", fallback: None });
    }
    if superseded(request, current, cancel) {
        return Ok(Spoken { via: "none", fallback: None });
    }
    if !clone_url.is_empty() {
        return match via_clone(clipped, persona, clone_url, request, current, cancel) {
            Ok(()) => Ok(Spoken { via: "clone", fallback: None }),
            Err(reason) if reason == "azm-clone-skipped" => {
                Ok(Spoken { via: "none", fallback: None })
            }
            Err(reason) => match sapi(clipped, persona, request, current, cancel) {
                Ok(spoke) => Ok(Spoken {
                    via: if spoke { "sapi" } else { "none" },
                    fallback: Some(reason),
                }),
                Err(tts) => Err(format!("{reason} · {tts}")),
            },
        };
    }
    let spoke = sapi(clipped, persona, request, current, cancel)?;
    Ok(Spoken { via: if spoke { "sapi" } else { "none" }, fallback: None })
}

/// «نايف» for Arabic, the same male register for English. `false` means the turn
/// was superseded before a word was spoken.
fn sapi(
    text: &str,
    persona: &str,
    request: u64,
    current: &AtomicU64,
    cancel: &AtomicBool,
) -> Result<bool, String> {
    let _com = Com::new()?;
    let ids: &[&str] = if super::is_arabic(text) {
        &[NAAYF, DAVID]
    } else {
        &[DAVID, MARK, NAAYF]
    };
    let voice = open(persona, ids)?;
    let xml = HSTRING::from(marked(text, persona));
    let markup = unsafe { voice.Speak(&xml, SPF_ASYNC.0 as u32, None) };
    if markup.is_err() {
        // Bad prosody markup must never cost the owner his reply.
        let plain = HSTRING::from(text);
        unsafe {
            voice
                .Speak(&plain, (SPF_ASYNC.0 | SPF_IS_NOT_XML.0) as u32, None)
                .map_err(|_| "azm-tts-failed")?
        };
    }
    let skip = HSTRING::new();
    let mut skipped = 0u32;
    loop {
        if superseded(request, current, cancel) {
            unsafe {
                let _ = voice.Skip(&skip, i32::MAX, &mut skipped);
            }
            return Ok(false);
        }
        let mut status = SPVOICESTATUS::default();
        let mut bookmark = windows::core::PWSTR::null();
        unsafe {
            voice
                .GetStatus(&mut status, &mut bookmark)
                .map_err(|_| "azm-tts-failed")?;
            if !bookmark.is_null() {
                CoTaskMemFree(Some(bookmark.0.cast()));
            }
        }
        if status.dwRunningState == SPRS_DONE.0 as u32 {
            return Ok(true);
        }
        std::thread::sleep(std::time::Duration::from_millis(60));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prosody_markup_escapes_and_signs_the_pitch() {
        assert_eq!(marked("أبشر <ok> & thanks", "rabeen"), "أبشر &lt;ok&gt; &amp; thanks");
        let hot = marked("يلا", "nashit");
        assert!(hot.contains("amount=\"+14%\""), "{hot}");
        assert!(hot.starts_with("<pitch") && hot.ends_with("</pitch>"));
        assert!(marked("نام", "naeis").contains("amount=\"-21%\""));
    }

    #[test]
    fn english_and_arabic_tokens_both_resolve() {
        let _com = Com::new().unwrap();
        assert!(open("rabeen", &[NAAYF]).is_ok(), "Naayf must be عزم's Arabic voice");
        assert!(open("rabeen", &[DAVID, MARK]).is_ok(), "an English male voice should exist");
    }

    #[test]
    fn missing_voice_reports_instead_of_panicking() {
        let _com = Com::new().unwrap();
        assert_eq!(
            open("rabeen", &["MSTTS_V110_xxYY_NobodyM"]).unwrap_err(),
            "azm-tts-no-voice"
        );
    }

    #[test]
    fn a_dead_clone_reports_instead_of_hanging() {
        let current = std::sync::atomic::AtomicU64::new(7);
        let cancel = AtomicBool::new(false);
        // No audio here: only the sidecar leg, so the suite stays silent.
        assert_eq!(
            via_clone("مرحبا", "rabeen", "http://127.0.0.1:1", 7, &current, &cancel).unwrap_err(),
            "azm-clone-off"
        );
    }

    #[test]
    fn a_superseded_turn_silences_itself_without_speaking() {
        let current = std::sync::atomic::AtomicU64::new(9);
        let cancel = AtomicBool::new(false);
        let out = speak("لن تُنطق", "rabeen", "", 4, &current, &cancel).unwrap();
        assert_eq!(out.via, "none");
        assert!(out.fallback.is_none());
    }

    #[test]
    #[ignore = "plays audio through the local Windows voice"]
    fn local_voice_speaks_offline() {
        let current = std::sync::atomic::AtomicU64::new(1);
        let cancel = AtomicBool::new(false);
        assert_eq!(
            speak("أبشر، هذا صوت عزم من الفقاعة.", "rabeen", "", 1, &current, &cancel)
                .unwrap()
                .via,
            "sapi"
        );
        assert_eq!(
            speak("Same tone, English reply.", "rabeen", "", 1, &current, &cancel)
                .unwrap()
                .via,
            "sapi"
        );
    }
}
