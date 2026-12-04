/* One «عزم» voice, three honest sources: the owner's cloned voice if their own
sidecar answers, otherwise the same SAPI voice the personal-assistant app uses,
otherwise the device's own speech. Whatever is used is reported back. */

#[path = "voice_clone.rs"]
pub mod clone;

#[cfg(windows)]
#[path = "voice_windows.rs"]
mod imp;

#[cfg(not(windows))]
#[path = "voice_mobile.rs"]
mod imp;

/// (rate, pitch) per persona — the same three temperaments on every platform.
#[cfg(windows)]
pub fn tone(persona: &str) -> (i32, i32) {
    match persona {
        "nashit" => (3, 2),
        "naeis" => (-4, -3),
        _ => (-1, 0),
    }
}

/// Arabic-first: the reply keeps عزم's Arabic voice unless it is clearly Latin.
#[cfg(windows)]
pub fn is_arabic(text: &str) -> bool {
    let mut ar = 0usize;
    let mut la = 0usize;
    for c in text.chars().take(600) {
        if ('\u{0600}'..='\u{06FF}').contains(&c) || ('\u{0750}'..='\u{077F}').contains(&c) {
            ar += 1;
        } else if c.is_ascii_alphabetic() {
            la += 1;
        }
    }
    if ar == 0 && la == 0 {
        return true;
    }
    ar >= la
}

/// XTTS language id for a reply, so the clone keeps عزم's own register per script.
pub fn lang(text: &str) -> &'static str {
    #[cfg(windows)]
    {
        if is_arabic(text) {
            "ar"
        } else {
            "en"
        }
    }
    #[cfg(not(windows))]
    {
        let _ = text;
        "en"
    }
}

/// Which source actually spoke, and why a fallback happened.
#[derive(Debug)]
pub struct Spoken {
    pub via: &'static str,
    pub fallback: Option<String>,
}

pub use imp::{ready, speak};

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn arabic_reply_keeps_naayf_route() {
        assert!(is_arabic("أبشر، هذا رد من عزم."));
        assert!(!is_arabic("Done. The file is exported as PNG."));
        assert!(is_arabic("تم export الملف"));
        assert!(is_arabic(""), "silence stays Arabic-first");
    }

    #[test]
    fn personas_keep_their_tone_in_both_languages() {
        assert_eq!(tone("rabeen"), (-1, 0));
        assert_eq!(tone("nashit"), (3, 2));
        assert_eq!(tone("naeis"), (-4, -3));
        assert_eq!(tone("unknown"), tone("rabeen"));
    }

    #[test]
    fn the_clone_follows_the_reply_language() {
        assert_eq!(lang("أبشر، هذا صوتك المستنسخ."), "ar");
        assert_eq!(lang("Here is your cloned voice."), "en");
    }
}
