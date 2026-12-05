/* Voice cloning: the model and the owner's samples never ship with the app.
The bubble only talks to a sidecar on the owner's own machine, and falls back to
«نايف» the moment that sidecar is not running. */

use std::sync::atomic::{AtomicBool, AtomicU64};
use std::time::Duration;

use serde_json::{json, Value};

/// Generation is slow on CPU boxes; a probe must not stall the panel.
const PROBE: Duration = Duration::from_millis(600);
const GENERATE: Duration = Duration::from_secs(120);

fn client(timeout: Duration) -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .timeout(timeout)
        .build()
        .map_err(|_| "azm-clone-client".to_string())
}

/// `{  "ready": … }` — never guesses: an unreachable sidecar is reported as such.
pub async fn probe(base: &str) -> Value {
    if base.is_empty() {
        return json!({ "ready": false, "note": "خادم الصوت مطفأ من الإعدادات" });
    }
    let url = format!("{base}/health");
    let got: Result<Value, String> = async {
        let res = client(PROBE)?
            .get(&url)
            .send()
            .await
            .map_err(|_| "azm-clone-off".to_string())?;
        if !res.status().is_success() {
            return Err(format!("azm-clone-{}", res.status().as_u16()));
        }
        res.json::<Value>().await.map_err(|_| "azm-clone-json".to_string())
    }
    .await;
    match got {
        Ok(body) => {
            let model = body["model"].as_str().unwrap_or("clone").to_string();
            let device = body["device"].as_str().unwrap_or("").to_string();
            let mut snap = json!({
                "ready": body["ok"].as_bool().unwrap_or(false),
                "model": model,
                "seconds": body["referenceSeconds"].as_f64().unwrap_or_default(),
                "device": device,
                "label": if device.is_empty() { model.clone() } else { format!("{model} · {device}") },
                "url": base,
                // Speech-to-text is a separate promise from the clone: the microphone
                // is only routed here when the sidecar says it can transcribe.
                "stt": body["stt"].as_bool().unwrap_or(false),
                "sttNote": body["sttNote"].as_str().unwrap_or_default(),
            });
            if !snap["ready"].as_bool().unwrap_or(false) {
                snap["note"] = json!(body["note"].as_str().unwrap_or("الخادم يقول إن الموديل غير جاهز"));
            }
            snap
        }
        Err(err) => json!({ "ready": false, "note": err, "url": base }),
    }
}

/// Asks the sidecar to speak one reply and returns PCM wav bytes.
pub async fn synthesize(base: &str, text: &str, lang: &str, persona: &str) -> Result<Vec<u8>, String> {
    if base.is_empty() {
        return Err("azm-clone-off".into());
    }
    let url = format!("{base}/say");
    let res = client(GENERATE)?
        .post(&url)
        .json(&json!({ "text": text, "lang": lang, "persona": persona }))
        .send()
        .await
        .map_err(|_| "azm-clone-off")?;
    if !res.status().is_success() {
        return Err(format!("azm-clone-{}", res.status().as_u16()));
    }
    let bytes = res.bytes().await.map_err(|_| "azm-clone-body")?;
    if bytes.len() < 44 || &bytes[0..4] != b"RIFF" {
        return Err("azm-clone-wav".into());
    }
    Ok(bytes.to_vec())
}

#[cfg(windows)]
mod play {
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

    use windows::core::PCWSTR;
    use windows::Win32::Media::Multimedia::mciSendStringW;

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// MCI answers 0 on success; anything else carries the winmm error code.
    fn mci(cmd: &str) -> Result<String, String> {
        let line = wide(cmd);
        let mut buf = [0u16; 512];
        let ret = unsafe { mciSendStringW(PCWSTR(line.as_ptr()), Some(&mut buf), None) };
        if ret != 0 {
            return Err(format!("azm-mci-{ret:#010x}"));
        }
        let end = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
        Ok(String::from_utf16_lossy(&buf[..end]).trim().to_string())
    }

    /// Plays on a dedicated thread and honours a newer request or a cancel press.
    pub fn wav(
        bytes: &[u8],
        request: u64,
        current: &AtomicU64,
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        let path = PathBuf::from(std::env::temp_dir())
            .join(format!("hali-{request}.wav"));
        std::fs::write(&path, bytes).map_err(|_| "azm-clone-write")?;
        let alias = format!("hali{request}");
        let file = path.to_string_lossy().replace('"', "");
        let opened = mci(&format!("open \"{file}\" type waveaudio alias {alias}"));
        if opened.is_err() {
            std::fs::remove_file(&path).ok();
            return Err("azm-clone-play".into());
        }
        if mci(&format!("play {alias}")).is_err() {
            let _ = mci(&format!("close {alias}"));
            std::fs::remove_file(&path).ok();
            return Err("azm-clone-play".into());
        }
        loop {
            if cancel.load(Ordering::Acquire) || current.load(Ordering::Acquire) != request {
                let _ = mci(&format!("stop {alias}"));
                break;
            }
            match mci(&format!("status {alias} mode")) {
                Ok(mode) if mode == "playing" => {}
                Ok(_) => break,
                Err(_) => break,
            }
            std::thread::sleep(std::time::Duration::from_millis(120));
        }
        let _ = mci(&format!("close {alias}"));
        std::fs::remove_file(&path).ok();
        Ok(())
    }
}

#[cfg(windows)]
pub fn play(
    bytes: &[u8],
    request: u64,
    current: &AtomicU64,
    cancel: &AtomicBool,
) -> Result<(), String> {
    play::wav(bytes, request, current, cancel)
}

#[cfg(not(windows))]
pub fn play(
    _bytes: &[u8],
    _request: u64,
    _current: &AtomicU64,
    _cancel: &AtomicBool,
) -> Result<(), String> {
    Err("azm-clone-no-playback".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dead_sidecar_is_reported_not_guessed() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let snap = rt.block_on(probe("http://127.0.0.1:1"));
        assert_eq!(snap["ready"], json!(false));
        assert!(snap["note"].is_string(), "{snap}");
    }

    #[test]
    fn an_empty_url_disables_the_clone_without_erroring() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        assert_eq!(rt.block_on(probe(""))["ready"], json!(false));
        assert_eq!(
            rt.block_on(synthesize("", "مرحبا", "ar", "rabeen")).unwrap_err(),
            "azm-clone-off"
        );
    }

    #[test]
    fn non_wav_bytes_are_rejected_before_playback() {
        let current = AtomicU64::new(1);
        let cancel = AtomicBool::new(false);
        assert!(play(b"not a wav at all, no header here", 1, &current, &cancel).is_err());
    }

    /// The whole chain — probe, generate, play — against the silent contract stub.
    /// Ignored by default because it starts a local python process.
    #[test]
    #[ignore = "starts tools/voice-stub.py on 127.0.0.1:8799"]
    fn the_stub_answers_the_contract_and_plays_silently() {
        use std::path::Path;
        use std::time::Instant;

        let script = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("tools")
            .join("voice-stub.py");
        assert!(script.exists(), "missing {}", script.display());
        let mut child = std::process::Command::new("py")
            .args(["-3", &script.to_string_lossy(), "--port", "8799"])
            .spawn()
            .expect("python 3 is needed for the contract stub");
        let base = "http://127.0.0.1:8799".to_string();
        let rt = tokio::runtime::Runtime::new().unwrap();

        let mut health = serde_json::json!({ "ready": false });
        for _ in 0..40 {
            std::thread::sleep(Duration::from_millis(100));
            health = rt.block_on(probe(&base));
            if health["ready"].as_bool() == Some(true) {
                break;
            }
        }
        assert_eq!(health["ready"], json!(true), "{health}");
        assert_eq!(health["model"], json!("stub-silent"));

        let bytes = rt
            .block_on(synthesize(&base, "أبشر، هذا اختبار العقد.", "ar", "rabeen"))
            .unwrap();
        assert_eq!(&bytes[0..4], b"RIFF");
        // 0.6 s of 24 kHz mono 16-bit plus the header.
        assert!(bytes.len() > 28_000 && bytes.len() < 40_000, "{}", bytes.len());

        let current = AtomicU64::new(3);
        let cancel = AtomicBool::new(false);
        let started = Instant::now();
        play(&bytes, 3, &current, &cancel).unwrap();
        let took = started.elapsed();
        assert!(took > Duration::from_millis(300), "{took:?}");
        assert!(took < Duration::from_secs(5), "{took:?}");

        let _ = child.kill();
        let _ = child.wait();
    }
}
