mod brain;
mod capture;
mod voice;

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Arc;

use serde_json::{json, Value};
#[cfg(desktop)]
use tauri::menu::{MenuBuilder, MenuItemBuilder};
#[cfg(desktop)]
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, RunEvent, State, WebviewWindow};
#[cfg(desktop)]
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Modifiers, Shortcut};

use brain::{Abort, Shared};

const PANEL: &str = "panel";
const BUBBLE: &str = "bubble";

/// Preset map — a typed-in string never reaches the shortcut parser directly.
#[cfg(desktop)]
fn shortcut_for(text: &str) -> Shortcut {
    match text.trim().to_ascii_lowercase().as_str() {
        "alt+q" => Shortcut::new(Some(Modifiers::ALT), Code::KeyQ),
        "ctrl+shift+space" => {
            Shortcut::new(Some(Modifiers::CONTROL | Modifiers::SHIFT), Code::Space)
        }
        "ctrl+alt+c" => Shortcut::new(Some(Modifiers::CONTROL | Modifiers::ALT), Code::KeyC),
        _ => Shortcut::new(Some(Modifiers::CONTROL | Modifiers::ALT), Code::Space),
    }
}

fn bubble(app: &AppHandle) -> Option<WebviewWindow> {
    app.get_webview_window(BUBBLE)
}

fn panel(app: &AppHandle) -> Option<WebviewWindow> {
    app.get_webview_window(PANEL)
}

#[cfg(desktop)]
fn remember_bubble_spot(app: &AppHandle) {
    let Some(shared) = app.try_state::<Arc<Shared>>() else {
        return;
    };
    let Some(b) = bubble(app) else { return };
    let Ok(pos) = b.outer_position() else { return };
    let mut cfg = shared.cfg();
    if cfg.bubble_x == Some(pos.x) && cfg.bubble_y == Some(pos.y) {
        return;
    }
    cfg.bubble_x = Some(pos.x);
    cfg.bubble_y = Some(pos.y);
    if let Ok(mut guard) = shared.cfg.lock() {
        *guard = cfg.clone();
    }
    let _ = brain::save_cfg(&shared.dir, &cfg);
}

#[cfg(desktop)]
fn place_panel(app: &AppHandle) {
    let (Some(b), Some(p)) = (bubble(app), panel(app)) else {
        return;
    };
    let (Ok(bp), Ok(bs), Ok(ps)) = (b.outer_position(), b.outer_size(), p.outer_size()) else {
        return;
    };
    let (bw, bh) = (bs.width as i32, bs.height as i32);
    let (pw, ph) = (ps.width as i32, ps.height as i32);

    let mut x = bp.x + bw - pw;
    let mut y = bp.y + bh + 10;

    if let Ok(Some(m)) = b.current_monitor() {
        let (mx, my) = (m.position().x, m.position().y);
        let (mw, mh) = (m.size().width as i32, m.size().height as i32);
        if y + ph > my + mh - 12 {
            y = bp.y - ph - 10;
        }
        if y < my + 12 {
            y = my + mh - ph - 12;
        }
        if x + pw > mx + mw - 12 {
            x = mx + mw - pw - 12;
        }
        if x < mx + 12 {
            x = mx + 12;
        }
    }
    let _ = p.set_position(PhysicalPosition::new(x, y));
}

#[cfg(desktop)]
fn show(app: &AppHandle) {
    remember_bubble_spot(app);
    let Some(p) = panel(app) else { return };
    place_panel(app);
    let _ = p.show();
    let _ = p.set_focus();
    let _ = app.emit("azm://visibility", json!({ "open": true }));
}

#[cfg(desktop)]
fn hide(app: &AppHandle) {
    if let Some(p) = panel(app) {
        let _ = p.hide();
    }
    let _ = app.emit("azm://visibility", json!({ "open": false }));
}

/// The phone has one ordinary window: the panel already fills it, so showing is
/// just telling the page to reveal itself.
#[cfg(mobile)]
fn show(app: &AppHandle) {
    let _ = app.emit("azm://visibility", json!({ "open": true }));
}

#[cfg(mobile)]
fn hide(app: &AppHandle) {
    let _ = app.emit("azm://visibility", json!({ "open": false }));
}

#[cfg(desktop)]
fn register_shortcut(app: &AppHandle, shortcut: &str) -> Result<(), String> {
    let plugin = app.global_shortcut();
    plugin.unregister_all().map_err(|e| e.to_string())?;
    plugin
        .register(shortcut_for(shortcut))
        .map_err(|e| e.to_string())
}

#[cfg(mobile)]
fn register_shortcut(_app: &AppHandle, _shortcut: &str) -> Result<(), String> {
    Ok(())
}

/* ---------------- commands ---------------- */

/// What the bubble can actually speak with right now, including the cloned voice
/// if the owner's own sidecar answered.
fn voice_state(state: &Arc<Shared>) -> Value {
    let clone = state.clone_state();
    let clone_on = clone["ready"].as_bool().unwrap_or(false);
    let local = if cfg!(mobile) { "device" } else { "sapi" };
    let mut out = json!({
        "ready": clone_on || voice::ready(),
        "via": if clone_on { "clone" } else if voice::ready() { local } else { "none" },
        "url": brain::voice_url(&state.cfg()),
        "clone": clone,
    });
    if cfg!(mobile) {
        out["note"] = json!("النطق على الجوال بصوت الجهاز، لا صوت «عزم» الويندوزي");
    }
    out
}

/// Talks to the sidecar off the panel's thread — a dead server answers in
/// milliseconds, so the panel never waits on it.
fn probe_clone(app: &AppHandle, state: &Arc<Shared>) -> Value {
    let url = brain::voice_url(&state.cfg());
    let snap = match tokio::runtime::Runtime::new() {
        Ok(rt) => rt.block_on(voice::clone::probe(&url)),
        Err(_) => json!({ "ready": false, "note": "azm-clone-rt", "url": url }),
    };
    state.set_clone_state(&snap);
    let out = voice_state(state);
    let _ = app.emit("azm://voice", out.clone());
    out
}

#[tauri::command]
fn status(app: AppHandle, state: State<'_, Arc<Shared>>) -> Value {
    let mut snap = state.snapshot();
    snap["platform"] = json!(if cfg!(mobile) { "mobile" } else { "desktop" });
    let visible = if cfg!(mobile) {
        true
    } else {
        panel(&app)
            .and_then(|p| p.is_visible().ok())
            .unwrap_or(false)
    };
    snap["panelOpen"] = json!(visible);
    snap["voice"] = voice_state(state.inner());
    snap["capture"] = json!({
        "ready": cfg!(windows),
        "note": if cfg!(windows) { "" } else { "قراءة شاشة الجهاز متاحة على ويندوز فقط — على الجوال أرفق صورة" }
    });
    snap["stt"] = json!({ "ready": false, "note": "الدخول بالكتابة — المايك المرحلة التالية" });
    // `shortcut` stays the plain string the settings form writes back; the live
    // registration state gets its own key.
    snap["shortcutState"] = json!({
        "active": cfg!(desktop),
        "keys": state.cfg().shortcut
    });
    snap["bubble"] = json!({
        "onTop": bubble(&app).and_then(|b| b.is_always_on_top().ok()).unwrap_or(false)
    });
    snap
}

#[tauri::command]
fn save_settings(
    app: AppHandle,
    state: State<'_, Arc<Shared>>,
    base_url: String,
    model: String,
    persona: String,
    auto_speak: bool,
    shortcut: String,
    voice_url: Option<String>,
    gaming: Option<bool>,
    screen_on: Option<bool>,
    quiet_notes: Option<bool>,
) -> Result<Value, String> {
    let previous = state.cfg();
    if base_url.trim().is_empty() && !model.trim().is_empty() {
        return Err("azm-needs-endpoint".into());
    }
    if brain::is_openai(&base_url) {
        return Err("azm-openai-blocked".into());
    }
    let voice = voice_url.unwrap_or_else(|| previous.voice_url.clone());
    if !brain::voice_url_ok(&voice) {
        return Err("azm-voice-url".into());
    }
    let next = brain::Cfg {
        base_url: base_url.trim().to_string(),
        model: model.trim().to_string(),
        persona,
        auto_speak,
        shortcut: shortcut.trim().to_string(),
        gaming: gaming.unwrap_or(previous.gaming),
        screen_on: screen_on.unwrap_or(previous.screen_on),
        quiet_notes: quiet_notes.unwrap_or(previous.quiet_notes),
        voice_url: voice.trim().to_string(),
        bubble_x: previous.bubble_x,
        bubble_y: previous.bubble_y,
    };
    {
        let mut guard = state.cfg.lock().map_err(|_| "azm-lock")?;
        *guard = next.clone();
    }
    if let Ok(mut flag) = state.inherited.lock() {
        *flag = false;
    }
    brain::save_cfg(&state.dir, &next)?;
    if previous.shortcut != next.shortcut {
        register_shortcut(&app, &next.shortcut)?;
    }
    if previous.voice_url != next.voice_url {
        let handle = app.clone();
        let shared = state.inner().clone();
        std::thread::spawn(move || {
            probe_clone(&handle, &shared);
        });
    }
    Ok(state.snapshot())
}

#[tauri::command]
fn save_note(
    app: AppHandle,
    state: State<'_, Arc<Shared>>,
    text: String,
) -> Result<Value, String> {
    let clean = text.trim().chars().take(600).collect::<String>();
    if clean.is_empty() {
        return Err("azm-empty-note".into());
    }
    let mut notes = state.notes.lock().map_err(|_| "azm-lock")?;
    if let Some(existing) = notes.iter_mut().find(|n| n.text == clean) {
        existing.at = now();
    } else {
        notes.push(brain::Note { text: clean, at: now() });
        let overflow = notes.len().saturating_sub(brain::NOTE_CAP);
        if overflow > 0 {
            notes.drain(..overflow);
        }
    }
    brain::save_notes(&state.dir, &notes)?;
    let count = notes.len();
    let _ = app.emit("azm://notice", json!({ "m": format!("حفظتها في ذاكرة الفقاعة ({count}).") }));
    Ok(state.snapshot())
}

#[tauri::command]
fn clear_notes(state: State<'_, Arc<Shared>>) -> Result<Value, String> {
    let mut notes = state.notes.lock().map_err(|_| "azm-lock")?;
    notes.clear();
    brain::save_notes(&state.dir, &notes)?;
    Ok(state.snapshot())
}

#[tauri::command]
fn save_key(state: State<'_, Arc<Shared>>, key: String) -> Result<Value, String> {
    let clean = key.trim().to_string();
    brain::save_key(&state.dir, &clean)?;
    {
        let mut guard = state.key.lock().map_err(|_| "azm-lock")?;
        *guard = clean;
    }
    Ok(state.snapshot())
}

#[tauri::command]
fn open_panel(app: AppHandle) {
    show(&app);
}

#[tauri::command]
fn close_panel(app: AppHandle) {
    hide(&app);
}

#[tauri::command]
fn toggle_panel(app: AppHandle) {
    if panel(&app).and_then(|p| p.is_visible().ok()).unwrap_or(false) {
        hide(&app);
    } else {
        show(&app);
    }
}

#[tauri::command]
fn start_drag(app: AppHandle) {
    #[cfg(desktop)]
    if let Some(b) = bubble(&app) {
        let _ = b.start_dragging();
    }
    #[cfg(mobile)]
    let _ = app;
}

#[tauri::command]
fn probe_screen() -> Value {
    match capture::capture(1400) {
        Ok((url, w, h)) => json!({ "ok": true, "width": w, "height": h, "chars": url.len() }),
        Err(err) => json!({ "ok": false, "error": err }),
    }
}

#[tauri::command]
fn stop_speak(app: AppHandle, state: State<'_, Arc<Shared>>) {
    state.speak_cancel.store(true, Ordering::Release);
    state.speak_id.fetch_add(1, Ordering::AcqRel);
    let _ = app.emit("azm://speaking", json!({ "on": false }));
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or_default()
}

fn speak_now(
    app: &AppHandle,
    shared: &Arc<Shared>,
    text: &str,
    persona: Option<String>,
) -> Result<(), String> {
    let cfg = shared.cfg();
    let persona = persona.unwrap_or_else(|| cfg.persona.clone());
    let clone_url = brain::voice_url(&cfg);
    let id = shared.speak_id.fetch_add(1, Ordering::AcqRel) + 1;
    shared.speak_cancel.store(false, Ordering::Release);
    let current = shared.speak_id.clone();
    let cancel = shared.speak_cancel.clone();
    let handle = app.clone();
    let text = text.to_string();
    std::thread::Builder::new()
        .name("azm-speak".into())
        .spawn(move || {
            let out = voice::speak(&text, &persona, &clone_url, id, &current, &cancel);
            match out {
                Ok(spoken) => {
                    // The panel shows which source actually spoke, and why we fell back.
                    let _ = handle.emit(
                        "azm://speaking",
                        json!({ "on": false, "via": spoken.via, "fallback": spoken.fallback }),
                    );
                    if let Some(reason) = spoken.fallback {
                        let _ = handle.emit(
                            "azm://notice",
                            json!({ "m": format!("صوتك المستنسخ ما رّد ({reason}) — نطقتُ بنايف.") }),
                        );
                    }
                }
                Err(err) => {
                    let _ = handle.emit("azm://speaking", json!({ "on": false }));
                    let _ = handle.emit("azm://error", json!({ "m": format!("النطق: {err}") }));
                }
            }
        })
        .map_err(|_| "azm-thread")?;
    let _ = app.emit("azm://speaking", json!({ "on": true }));
    Ok(())
}

#[tauri::command]
fn voice_probe(app: AppHandle, state: State<'_, Arc<Shared>>) -> Value {
    probe_clone(&app, state.inner())
}

#[tauri::command]
fn speak_text(
    app: AppHandle,
    state: State<'_, Arc<Shared>>,
    text: String,
    persona: Option<String>,
) -> Result<(), String> {
    speak_now(&app, &state, &text, persona)
}

#[tauri::command]
fn stop_turn(app: AppHandle, state: State<'_, Arc<Shared>>) {
    if let Ok(slot) = state.turn.lock() {
        if let Some(abort) = slot.as_ref() {
            abort.fire();
        }
    }
    state.speak_cancel.store(true, Ordering::Release);
    let _ = app.emit("azm://status", json!({ "s": "idle" }));
}

#[tauri::command]
async fn ask(
    app: AppHandle,
    state: State<'_, Arc<Shared>>,
    text: String,
    with_screen: bool,
    image: Option<String>,
) -> Result<Value, String> {
    let question = text.trim().to_string();
    if question.is_empty() {
        return Err("azm-empty-question".into());
    }
    let cfg = state.cfg();
    let key = state.key();
    if let Some(missing) = brain::honest_missing(&cfg, &key) {
        let _ = app.emit("azm://need-setup", json!({ "m": missing }));
        return Err("azm-need-setup".into());
    }
    if let Some(door) = state.mem.blocked_door(&question) {
        let notice = brain::block_notice(&door);
        let _ = app.emit("azm://answer", json!({ "t": notice, "blocked": true }));
        let _ = app.emit("azm://status", json!({ "s": "idle" }));
        return Ok(json!({ "blocked": door }));
    }

    let url = brain::endpoint(&cfg.base_url)?;
    let system = brain::system_prompt(&state.mem, &state.notes(), &cfg, &question);

    let wants_picture = with_screen || image.is_some();
    let attached = image.filter(|i| i.starts_with("data:image/") && (i.len() as u64) <= 7_000_000);
    let blind = wants_picture && !brain::allows_vision(&cfg);
    if blind {
        let _ = app.emit(
            "azm://notice",
            json!({ "m": format!("الموديل «{}» ما يشوف الصور — بدّله من الإعدادات أو اسأل بلا صورة.", cfg.model) }),
        );
    }
    let image = if attached.is_some() && !blind {
        attached
    } else if with_screen && !blind {
        let _ = app.emit("azm://status", json!({ "s": "screen" }));
        match tokio::task::spawn_blocking(|| capture::capture(1400)).await {
            Ok(Ok((data, _, _))) => Some(data),
            Ok(Err(err)) => {
                let _ = app.emit("azm://notice", json!({ "m": format!("لقطة الشاشة: {err}") }));
                None
            }
            Err(_) => {
                let _ = app.emit("azm://notice", json!({ "m": "لقطة الشاشة: انقطع الخيط" }));
                None
            }
        }
    } else {
        None
    };

    let abort = Abort::new();
    {
        let mut slot = state.turn.lock().map_err(|_| "azm-lock")?;
        *slot = Some(abort.clone());
    }
    let _ = app.emit(
        "azm://status",
        json!({ "s": if image.is_some() { "reading" } else { "thinking" } }),
    );

    let out = brain::complete(
        &app,
        &url,
        &key,
        &cfg.model,
        &system,
        &question,
        image.as_deref(),
        &abort,
    )
    .await;

    if let Ok(mut slot) = state.turn.lock() {
        *slot = None;
    }

    match out {
        Ok(turn) => {
            let answer = turn.text;
            // In-game the bubble answers out loud and gets out of the way.
            let spoken = (cfg.auto_speak || cfg.gaming) && !answer.is_empty();
            let _ = app.emit(
                "azm://answer",
                json!({ "t": answer, "blocked": turn.blocked, "speak": spoken, "gaming": cfg.gaming }),
            );
            if spoken {
                let _ = speak_now(&app, &state, &answer, None);
            } else {
                let _ = app.emit("azm://status", json!({ "s": "idle" }));
            }
            if cfg.gaming {
                let handle = app.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_millis(900));
                    hide(&handle);
                });
            }
            Ok(json!({ "screen": with_screen, "gaming": cfg.gaming }))
        }
        Err(err) => {
            let _ = app.emit("azm://error", json!({ "m": err }));
            Err(err)
        }
    }
}

/// «إيقاد» is the renamed «Azm Bubble», which kept its files under
/// %APPDATA%\com.azm.bubble. Copy them once on first launch and leave the old
/// folder alone: a rename must never be the reason a note disappears.
#[cfg(desktop)]
fn adopt_legacy_config(dir: &Path, legacy: &Path) {
    const FILES: [&str; 3] = ["config.json", "notes.json", "secrets.json"];
    if dir.join("config.json").is_file() || dir.join("notes.json").is_file() {
        return;
    }
    if !FILES.iter().any(|f| legacy.join(f).is_file()) {
        return;
    }
    if std::fs::create_dir_all(dir).is_err() {
        return;
    }
    for file in FILES {
        let from = legacy.join(file);
        if from.is_file() {
            let _ = std::fs::copy(&from, dir.join(file));
        }
    }
}

#[cfg(desktop)]
fn legacy_config_dir() -> Option<PathBuf> {
    let app_data = std::env::var_os("APPDATA")?;
    Some(PathBuf::from(app_data).join("com.azm.bubble"))
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default();

    #[cfg(desktop)]
    let builder = builder
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, _shortcut, event| {
                    if event.state() == tauri_plugin_global_shortcut::ShortcutState::Pressed {
                        if panel(app)
                            .and_then(|p| p.is_visible().ok())
                            .unwrap_or(false)
                        {
                            hide(app);
                        } else {
                            show(app);
                        }
                    }
                })
                .build(),
        )
        .plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| {
            show(app);
        }));

    let app = builder
        .invoke_handler(tauri::generate_handler![
            status,
            save_settings,
            save_key,
            save_note,
            clear_notes,
            open_panel,
            close_panel,
            toggle_panel,
            start_drag,
            probe_screen,
            speak_text,
            stop_speak,
            stop_turn,
            voice_probe,
            ask
        ])
        .setup(|app| {
            let dir: PathBuf = app.path().app_config_dir().map_err(|e| e.to_string())?;
            #[cfg(desktop)]
            {
                if let Some(legacy) = legacy_config_dir() {
                    adopt_legacy_config(&dir, &legacy);
                }
            }
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            let shared = Arc::new(brain::new_shared(dir));
            let handle = app.handle().clone();
            app.manage(shared.clone());

            // Know the truth about the cloned voice before the panel opens.
            {
                let boot = handle.clone();
                let owner = shared.clone();
                std::thread::spawn(move || {
                    probe_clone(&boot, &owner);
                });
            }

            if let Some(b) = bubble(&handle) {
                let cfg = shared.cfg();
                if let (Some(x), Some(y)) = (cfg.bubble_x, cfg.bubble_y) {
                    let _ = b.set_position(PhysicalPosition::new(x, y));
                }
            }

            if let Err(err) = register_shortcut(&handle, &shared.cfg().shortcut) {
                let _ = handle.emit("azm://error", json!({ "m": format!("الاختصار العام: {err}") }));
            }

            #[cfg(desktop)]
            {
                let open = MenuItemBuilder::with_id("open", "افتح لوحة إيقاد").build(app)?;
                let hide = MenuItemBuilder::with_id("hide", "أخفِ اللوحة").build(app)?;
                let quit = MenuItemBuilder::with_id("quit", "إنهاء").build(app)?;
                let menu = MenuBuilder::new(app).items(&[&open, &hide, &quit]).build()?;
                if let Some(icon) = app.default_window_icon().cloned() {
                    let tray = TrayIconBuilder::with_id("iqad-tray")
                        .icon(icon)
                        .tooltip("إيقاد — الفقاعة")
                        .menu(&menu)
                        .show_menu_on_left_click(true)
                        .build(app)?;
                    let _ = tray;
                }
            }
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("iqad-boot");

    app.run(move |app_handle, event| match event {
        RunEvent::Exit => {
            if let Some(shared) = app_handle.try_state::<Arc<Shared>>() {
                shared.speak_cancel.store(true, Ordering::Release);
            }
        }
        _ => {}
    });
}

#[cfg(all(test, desktop))]
mod tests {
    use super::adopt_legacy_config;
    use std::fs;

    fn sandbox(tag: &str) -> std::path::PathBuf {
        let root = std::env::temp_dir().join(format!("iqad-migrate-{}-{}", tag, std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("sandbox");
        root
    }

    #[test]
    fn first_launch_carries_notes_and_key_across_the_rename() {
        let root = sandbox("adopt");
        let legacy = root.join("com.azm.bubble");
        let fresh = root.join("app.iqad");
        fs::create_dir_all(&legacy).unwrap();
        fs::write(legacy.join("notes.json"), r#"["ملاحظة قديمة"]"#).unwrap();
        fs::write(legacy.join("secrets.json"), r#"{"key":"sk-test"}"#).unwrap();
        fs::write(legacy.join("config.json"), "{}").unwrap();

        adopt_legacy_config(&fresh, &legacy);

        assert_eq!(
            fs::read_to_string(fresh.join("notes.json")).unwrap(),
            r#"["ملاحظة قديمة"]"#,
            "the bubble notes must survive the rename"
        );
        assert!(fresh.join("secrets.json").is_file(), "the api key must survive");
        assert!(
            legacy.join("notes.json").is_file(),
            "copy, never move: the old folder stays intact"
        );

        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_live_install_is_never_overwritten_by_the_old_folder() {
        let root = sandbox("guard");
        let legacy = root.join("com.azm.bubble");
        let live = root.join("app.iqad");
        fs::create_dir_all(&legacy).unwrap();
        fs::create_dir_all(&live).unwrap();
        fs::write(legacy.join("notes.json"), r#"["قديم"]"#).unwrap();
        fs::write(live.join("notes.json"), r#"["اليوم"]"#).unwrap();

        adopt_legacy_config(&live, &legacy);

        assert_eq!(
            fs::read_to_string(live.join("notes.json")).unwrap(),
            r#"["اليوم"]"#,
            "a renamed install that already has data keeps its own"
        );

        fs::remove_dir_all(&root).unwrap();
    }
}
