/* Push-to-talk, not a permanent listener: the owner presses, talks, and the bytes go
to the first transcriber that honestly answers — their own sidecar, then a provider
that really has a whisper endpoint. No guessed engine, no silent stub. */

use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::brain::Cfg;

const LISTEN: Duration = Duration::from_secs(60);
/// Four minutes of opus is already far past anything said to a bubble.
const MAX_BYTES: usize = 4_000_000;

fn client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .timeout(LISTEN)
        .build()
        .map_err(|_| "azm-ear-client".to_string())
}

/// The sidecar says whether it can transcribe — `stt:false` is not a maybe.
pub fn via_sidecar(clone: &Value) -> Option<String> {
    if !clone["stt"].as_bool().unwrap_or(false) {
        return None;
    }
    clone["url"].as_str().filter(|u| !u.trim().is_empty()).map(str::to_string)
}

/// Groq exposes whisper on the key the bubble already holds. Anything else gets no
/// invented endpoint: a provider without speech-to-text stays off the list.
pub fn via_provider(cfg: &Cfg, key: &str) -> Option<String> {
    let base = cfg.base_url.trim().trim_end_matches('/');
    if base.is_empty() || key.trim().is_empty() {
        return None;
    }
    if !base.to_lowercase().contains("api.groq.com") {
        return None;
    }
    Some(base.to_string())
}

pub fn pick(cfg: &Cfg, key: &str, clone: &Value) -> Option<(&'static str, String)> {
    via_sidecar(clone)
        .map(|u| ("sidecar", u))
        .or_else(|| via_provider(cfg, key).map(|u| ("groq", u)))
}

/// The gap, in the words that fix it — the honest version of «not supported».
fn gap(cfg: &Cfg, key: &str, clone: &Value) -> String {
    if clone["stt"].as_bool() == Some(false) && clone["ready"].as_bool() == Some(true) {
        return "خادم صوتك شغال لكن بلا محرّك تحويل — ثبّت faster-whisper في بيئته.".into();
    }
    if key.trim().is_empty() {
        return "ما فيه مفتاح للمزوّد — اللوحة ← الإعدادات.".into();
    }
    if cfg.base_url.to_lowercase().contains("api.groq.com") {
        return "خادم الصوت مطفأ، وGroq ما ردّ على مسار الصوت.".into();
    }
    "المزوّد الحالي لا يحوّل الصوت: بدّل إلى Groq أو شغّل خادم الصوت المحلي.".into()
}

pub fn report(cfg: &Cfg, key: &str, clone: &Value) -> Value {
    let off = || json!({ "ready": false, "via": "none", "mic": "", "note": gap(cfg, key, clone) });
    match pick(cfg, key, clone) {
        Some(("sidecar", url)) => json!({
            "ready": true, "via": "sidecar", "mic": "whisper محلي على جهازك", "url": url,
            "note": format!("على {url} — كلامك لا يخرج من الجهاز."),
        }),
        Some(("groq", _)) => json!({
            "ready": true, "via": "groq", "mic": "whisper-large-v3",
            "note": "عبر مفتاح Groq الذي ضبطته — ينتقل الصوت للمزوّد.",
        }),
        // A borrowed &str is never exhaustive on its own; any other answer is still «off».
        _ => off(),
    }
}

/// Container the browser actually recorded, so the upload names itself truthfully.
pub fn ext_for(mime: &str) -> &'static str {
    let m = mime.to_lowercase();
    if m.contains("webm") {
        "webm"
    } else if m.contains("ogg") {
        "ogg"
    } else if m.contains("mp4") || m.contains("m4a") {
        "m4a"
    } else if m.contains("wav") {
        "wav"
    } else if m.contains("mpeg") || m.contains("mp3") {
        "mp3"
    } else if m.contains("flac") {
        "flac"
    } else {
        "webm"
    }
}

async fn sidecar(base: &str, bytes: &[u8], mime: &str) -> Result<String, String> {
    let url = format!("{base}/listen");
    let res = client()?
        .post(&url)
        .header("Content-Type", if mime.is_empty() { "audio/webm" } else { mime })
        .body(bytes.to_vec())
        .send()
        .await
        .map_err(|_| "azm-ear-off")?;
    if !res.status().is_success() {
        return Err(format!("azm-ear-{}", res.status().as_u16()));
    }
    let body: Value = res.json().await.map_err(|_| "azm-ear-json")?;
    Ok(body["text"].as_str().unwrap_or_default().trim().to_string())
}

async fn provider(base: &str, key: &str, bytes: &[u8], mime: &str) -> Result<String, String> {
    let url = format!("{base}/audio/transcriptions");
    let ext = ext_for(mime);
    let form = reqwest::multipart::Form::new()
        .text("model", "whisper-large-v3")
        .part(
            "file",
            reqwest::multipart::Part::bytes(bytes.to_vec())
                .file_name(format!("hali.{ext}"))
                .mime_str(if mime.is_empty() { "audio/webm" } else { mime })
                .map_err(|_| "azm-ear-mime")?,
        );
    let res = client()?
        .post(&url)
        .header("Authorization", format!("Bearer {}", key.trim()))
        .multipart(form)
        .send()
        .await
        .map_err(|_| "azm-ear-send")?;
    if !res.status().is_success() {
        return Err(format!("azm-ear-{}", res.status().as_u16()));
    }
    let body: Value = res.json().await.map_err(|_| "azm-ear-json")?;
    Ok(body["text"].as_str().unwrap_or_default().trim().to_string())
}

pub async fn listen(cfg: &Cfg, key: &str, clone: &Value, bytes: &[u8], mime: &str) -> Result<Value, String> {
    if bytes.is_empty() {
        return Err("azm-ear-empty".into());
    }
    if bytes.len() > MAX_BYTES {
        return Err("azm-ear-large".into());
    }
    let (via, base) = pick(cfg, key, clone).ok_or_else(|| "azm-ear-none".to_string())?;
    let started = Instant::now();
    let text = match via {
        "sidecar" => sidecar(&base, bytes, mime).await,
        _ => provider(&base, key, bytes, mime).await,
    };
    match text {
        Ok(t) if !t.is_empty() => Ok(json!({
            "text": t, "via": via, "ms": started.elapsed().as_millis(),
        })),
        Ok(_) => Err("azm-ear-silent".into()),
        Err(err) => Err(err),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(base: &str) -> Cfg {
        Cfg {
            base_url: base.into(),
            ..Default::default()
        }
    }

    #[test]
    fn the_sidecar_only_counts_when_it_says_it_transcribes() {
        assert_eq!(via_sidecar(&json!({ "stt": true, "url": "http://127.0.0.1:8765" })).as_deref(), Some("http://127.0.0.1:8765"));
        assert!(via_sidecar(&json!({ "stt": false, "url": "http://127.0.0.1:8765" })).is_none());
        assert!(via_sidecar(&json!({ "url": "http://127.0.0.1:8765" })).is_none(), "a silent health reply is not consent");
        assert!(via_sidecar(&json!({ "stt": true, "url": "" })).is_none());
    }

    #[test]
    fn only_a_provider_with_a_real_whisper_path_qualifies() {
        assert!(via_provider(&cfg("https://api.groq.com/openai/v1"), "gsk_x").is_some());
        assert!(via_provider(&cfg("https://api.groq.com/openai/v1"), "").is_none(), "no key, no call");
        assert!(via_provider(&cfg("https://api.deepseek.com/v1"), "sk_x").is_none(), "no invented endpoint");
        assert!(via_provider(&cfg(""), "gsk_x").is_none());
    }

    #[test]
    fn the_local_engine_wins_over_the_cloud() {
        let hit = pick(&cfg("https://api.groq.com/openai/v1"), "gsk_x", &json!({ "stt": true, "url": "http://127.0.0.1:8765" }));
        assert_eq!(hit.unwrap().0, "sidecar");
        let cloud = pick(&cfg("https://api.groq.com/openai/v1"), "gsk_x", &json!({ "stt": false }));
        assert_eq!(cloud.unwrap().0, "groq");
        assert!(pick(&cfg("https://api.deepseek.com/v1"), "", &json!({})).is_none());
    }

    #[test]
    fn the_report_names_the_gap_that_can_be_fixed() {
        let live = report(&cfg("https://api.groq.com/openai/v1"), "gsk_x", &json!({ "stt": true, "url": "http://127.0.0.1:8765" }));
        assert_eq!(live["ready"], json!(true));
        assert_eq!(live["via"], json!("sidecar"));
        let cloud = report(&cfg("https://api.groq.com/openai/v1"), "gsk_x", &json!({ "ready": true, "stt": false }));
        assert_eq!(cloud["via"], json!("groq"));
        let dead = report(&cfg("https://api.deepseek.com/v1"), "sk_x", &json!({ "ready": true, "stt": false }));
        assert_eq!(dead["ready"], json!(false));
        assert!(dead["note"].as_str().unwrap().contains("faster-whisper"), "{dead}");
        let nokey = report(&cfg("https://api.groq.com/openai/v1"), "", &json!({}));
        assert!(nokey["note"].as_str().unwrap().contains("مفتاح"), "{nokey}");
    }

    #[test]
    fn the_upload_keeps_the_container_the_browser_recorded() {
        assert_eq!(ext_for("audio/webm;codecs=opus"), "webm");
        assert_eq!(ext_for("audio/ogg;codecs=opus"), "ogg");
        assert_eq!(ext_for("audio/mp4"), "m4a");
        assert_eq!(ext_for("audio/wav"), "wav");
        assert_eq!(ext_for(""), "webm");
    }

    #[test]
    fn an_empty_take_and_an_oversized_one_are_refused_before_any_call() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let groq = cfg("https://api.groq.com/openai/v1");
        let clone = json!({});
        assert_eq!(
            rt.block_on(listen(&groq, "gsk_x", &clone, b"", "audio/webm")).unwrap_err(),
            "azm-ear-empty"
        );
        assert_eq!(
            rt.block_on(listen(&groq, "gsk_x", &clone, &vec![7u8; MAX_BYTES + 1], "audio/webm")).unwrap_err(),
            "azm-ear-large"
        );
        assert_eq!(
            rt.block_on(listen(&cfg("https://api.x.ai/v1"), "", &clone, b"take", "audio/webm")).unwrap_err(),
            "azm-ear-none"
        );
    }

    /// The sidecar route end to end, against the contract stub: it proves the
    /// bubble really prefers its own machine over the cloud — no model, no key.
    #[test]
    #[ignore = "starts tools/voice-stub.py on 127.0.0.1:8798"]
    fn a_live_sidecar_answers_before_the_provider_is_tried() {
        use std::path::Path;

        let script = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("tools")
            .join("voice-stub.py");
        assert!(script.exists(), "missing {}", script.display());
        let mut child = std::process::Command::new("py")
            .args(["-3", &script.to_string_lossy(), "--port", "8798"])
            .spawn()
            .expect("python 3 is needed for the contract stub");

        let rt = tokio::runtime::Runtime::new().unwrap();
        let base = "http://127.0.0.1:8798".to_string();
        let mut clone = json!({});
        for _ in 0..40 {
            std::thread::sleep(Duration::from_millis(100));
            clone = rt.block_on(crate::voice::clone::probe(&base));
            if clone["stt"].as_bool() == Some(true) {
                break;
            }
        }
        assert_eq!(clone["stt"], json!(true), "{clone}");

        let out = rt.block_on(listen(
            &cfg("https://api.groq.com/openai/v1"),
            "gsk_never_used",
            &clone,
            b"a take the stub has never heard",
            "audio/webm;codecs=opus",
        ));
        let _ = child.kill();
        let _ = child.wait();

        let out = out.unwrap();
        assert_eq!(out["via"], json!("sidecar"), "{out}");
        assert!(!out["text"].as_str().unwrap().is_empty(), "{out}");
    }
}
