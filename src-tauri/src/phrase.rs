/* A canned line is the same words every time, so the cloned voice renders it once
and the bubble replays that file: the greeting lands immediately, and nothing waits
on a synthesis pass for text that never changes. */

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64};

use crate::voice;

/// Spoken as «هالي»: XTTS reads Latin letters one by one, and that is not his name.
pub const WELCOME: &str = "أهلاً بعودتك، أنا هالي، جاهز.";
pub const READY: &str = "اضغط الميكروفون وتكلّم، أنا أسمعك.";

pub const LINES: [(&str, &str); 2] = [("welcome", WELCOME), ("ready", READY)];

/// A different persona is a different take, so رزين and ناعس never share a file.
pub fn key(line: &str, persona: &str, lang: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in format!("{line}|{persona}|{lang}").as_bytes() {
        hash = (hash ^ (*byte as u64)).wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}")
}

fn path(dir: &Path, line: &str, persona: &str, lang: &str) -> PathBuf {
    dir.join("voice").join(format!("hali-{}.wav", key(line, persona, lang)))
}

/// Only a take that is big enough to be real audio counts as cached.
pub fn cached(dir: &Path, line: &str, persona: &str, lang: &str) -> Option<PathBuf> {
    let hit = path(dir, line, persona, lang);
    std::fs::metadata(&hit).ok().filter(|m| m.len() > 1024).map(|_| hit)
}

pub fn text_for(id: &str) -> Option<&'static str> {
    LINES.iter().find(|(name, _)| *name == id).map(|(_, text)| *text)
}

/// Asks the sidecar for the take and keeps it under the app's own folder.
pub async fn render(dir: &Path, base: &str, line: &str, persona: &str) -> Result<PathBuf, String> {
    let lang = voice::lang(line);
    if let Some(hit) = cached(dir, line, persona, lang) {
        return Ok(hit);
    }
    let bytes = voice::clone::synthesize(base, line, lang, persona).await?;
    if bytes.len() < 44 || &bytes[0..4] != b"RIFF" {
        return Err("azm-phrase-wav".into());
    }
    let folder = dir.join("voice");
    std::fs::create_dir_all(&folder).map_err(|_| "azm-phrase-dir")?;
    let final_path = path(dir, line, persona, lang);
    let temp = folder.join(format!("hali-{}.part", key(line, persona, lang)));
    std::fs::write(&temp, &bytes).map_err(|_| "azm-phrase-write")?;
    std::fs::rename(&temp, &final_path).map_err(|_| "azm-phrase-move")?;
    Ok(final_path)
}

/// `false` means "no take on disk yet" — the caller then speaks the normal way.
pub fn replay(
    dir: &Path,
    line: &str,
    persona: &str,
    request: u64,
    current: &AtomicU64,
    cancel: &AtomicBool,
) -> Result<bool, String> {
    let Some(hit) = cached(dir, line, persona, voice::lang(line)) else {
        return Ok(false);
    };
    let bytes = std::fs::read(&hit).map_err(|_| "azm-phrase-read")?;
    voice::clone::play(&bytes, request, current, cancel)?;
    Ok(true)
}

/// Renders the fixed lines while the sidecar is already awake, off the reply path.
pub async fn warm(dir: PathBuf, base: String, persona: String) {
    for (_, text) in LINES {
        let _ = render(&dir, &base, text, &persona).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sandbox(tag: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("hali-phrase-{}-{}", tag, std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("sandbox");
        root
    }

    #[test]
    fn the_key_follows_the_words_the_persona_and_the_language() {
        let base = key(WELCOME, "rabeen", "ar");
        assert_eq!(base, key(WELCOME, "rabeen", "ar"), "the cache must survive restarts");
        assert_ne!(base, key(WELCOME, "naeis", "ar"), "a different tone is a different take");
        assert_ne!(base, key(READY, "rabeen", "ar"));
        assert_ne!(base, key(WELCOME, "rabeen", "en"));
        assert_eq!(base.len(), 16);
    }

    #[test]
    fn a_short_or_absent_file_is_never_treated_as_a_take() {
        let lang = voice::lang(WELCOME);
        let dir = sandbox("cache");
        let folder = dir.join("voice");
        std::fs::create_dir_all(&folder).unwrap();
        assert!(cached(&dir, WELCOME, "rabeen", lang).is_none(), "nothing rendered yet");
        std::fs::write(folder.join(format!("hali-{}.wav", key(WELCOME, "rabeen", lang))), b"tiny").unwrap();
        assert!(cached(&dir, WELCOME, "rabeen", lang).is_none(), "a truncated take is not audio");
        std::fs::write(
            folder.join(format!("hali-{}.wav", key(WELCOME, "rabeen", lang))),
            vec![0u8; 4096],
        )
        .unwrap();
        assert!(cached(&dir, WELCOME, "rabeen", lang).is_some());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_stored_take_is_played_as_a_file_and_a_missing_one_is_not() {
        let lang = voice::lang(WELCOME);
        let dir = sandbox("replay");
        let current = AtomicU64::new(1);
        let cancel = AtomicBool::new(false);
        assert_eq!(replay(&dir, WELCOME, "rabeen", 1, &current, &cancel).unwrap(), false);

        let folder = dir.join("voice");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join(format!("hali-{}.wav", key(WELCOME, "rabeen", lang))), vec![0u8; 4096])
            .unwrap();
        assert!(cached(&dir, WELCOME, "rabeen", "ar").is_some());
        // A header-less payload cannot reach the player, so the chain must fall back.
        let err = replay(&dir, WELCOME, "rabeen", 1, &current, &cancel).unwrap_err();
        assert!(err.starts_with("azm-"), "{err}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn a_dead_sidecar_renders_nothing_and_leaves_no_half_file() {
        let dir = sandbox("dead");
        let err = render(&dir, "", WELCOME, "rabeen").await.unwrap_err();
        assert_eq!(err, "azm-clone-off");
        assert!(!dir.join("voice").exists(), "a failed render must not create folders");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn a_take_on_disk_is_returned_without_calling_anyone() {
        let lang = voice::lang(WELCOME);
        let dir = sandbox("hit");
        let folder = dir.join("voice");
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join(format!("hali-{}.wav", key(WELCOME, "rabeen", lang)));
        std::fs::write(&file, vec![0u8; 4096]).unwrap();
        // Empty base would error if it tried to synthesise — it must read the file instead.
        assert_eq!(render(&dir, "", WELCOME, "rabeen").await.unwrap(), file);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn only_the_two_known_lines_are_addressable() {
        assert_eq!(text_for("welcome"), Some(WELCOME));
        assert_eq!(text_for("ready"), Some(READY));
        assert_eq!(text_for("anything else"), None);
        assert!(LINES.iter().all(|(_, t)| t.chars().count() < 90), "the sidecar caps a request");
    }
}
