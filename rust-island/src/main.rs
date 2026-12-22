#![cfg_attr(not(test), windows_subsystem = "windows")]

use metrolist_dynamic_island::acp_client::{
    is_acp_conversation_id, is_agy_acp_available, AcpManager, AcpUiEvent,
};
use metrolist_dynamic_island::agent_events::{
    ensure_codex_hooks_registered, ensure_gemini_cli_hooks_registered,
    focus_external_agent_window_with_title, forward_cli_agent_hook, start_agent_hook_server,
    AgentAlert, AgentHookOutcome, AgentPermissionBroker, AgentTracker,
};
use metrolist_dynamic_island::antigravity::{
    create_conversation, default_ag_root, ensure_antigravity_sidecar_registered,
    list_conversations_and_stats, open_antigravity_conversation, read_conversation_thread,
    run_sidecar_bridge, send_reply, AgOverview, AgSessionSummary, AgThread,
};
use metrolist_dynamic_island::api_agents::{
    connect_provider_with_api_key, disconnect_provider_api_key, get_api_agent_view,
    load_provider_statuses, send_api_agent_message_with_broker, set_api_agent_model,
    set_provider_api_mode, set_provider_enabled, ApiAgentProgressEvent,
};
use metrolist_dynamic_island::lyrics::{
    default_metrolist_db_path, fetch_lrclib_with_retry, query_metrolist_db_lyrics,
    should_upgrade_lyrics, LyricsPayload,
};
use metrolist_dynamic_island::metrolist_api::{is_unauthorized_error, MetrolistClient};
use metrolist_dynamic_island::metrolist_pair::{
    dpapi_decrypt, dpapi_encrypt, ensure_paired, update_state_json_locked, METROLIST_DPAPI_ENTROPY,
};
use metrolist_dynamic_island::smtc_audio::{
    control_smtc, focus_metrolist, is_metrolist_running, metrolist_peak_and_volume,
    poll_metrolist_media, set_metrolist_volume, sync_metrolist_window_icon,
};
use metrolist_dynamic_island::window::{
    assemble_embedded_html, compute_canvas_rect, get_cursor_pos, is_foreground_fullscreen,
    make_overlay_hwnd, query_primary_monitor_bounds, set_activation_allowed,
    should_enable_click_through_hysteresis, DipHitRect, DockEdge, IslandStyle, MonitorBounds,
    PhysicalRect,
};
use metrolist_dynamic_island::winsqlite_version;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use tao::dpi::{PhysicalPosition, PhysicalSize};
use tao::event::{Event, StartCause, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
use tao::platform::windows::{WindowBuilderExtWindows, WindowExtWindows};
use tao::window::WindowBuilder;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS, HWND, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{CreateEventW, CreateMutexW, WaitForSingleObject};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetWindowLongW, SetWindowLongW, SetWindowPos, GWL_EXSTYLE, HWND_TOPMOST,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
};
use wry::{WebContext, WebViewBuilder};

#[derive(Debug)]
enum UserEvent {
    PushJson(String),
    ApplyLayout(DockEdge, IslandStyle, String),
    SetClickThrough(bool),
    SetFullscreenHidden(bool),
    SetExpandedInteractive(bool),
    RaiseTopmost,
    Shutdown,
}

#[derive(Default)]
struct SharedRuntime {
    edge: DockEdge,
    style: IslandStyle,
    rim_preset: String,
    canvas: PhysicalRect,
    scale_factor: f64,
    hit_dip: DipHitRect,
    keyboard_active: bool,
    paired: bool,
    pair_error: String,
    client: Option<MetrolistClient>,
    latest_np_video_id: String,
    latest_np_title: String,
    latest_np_artist: String,
    latest_np_queue_index: i64,
    latest_np_queue_length: i64,
    selected_ag_id: String,
    selected_ag_run_state: String,
    local_ag_connected: bool,
}

fn api_chats_path(state_path: &Path) -> PathBuf {
    state_path.with_file_name("api-agent-chats.json")
}

fn combined_ag_overview(acp_mgr: &AcpManager) -> AgOverview {
    let mut ov = list_conversations_and_stats();
    acp_mgr.overlay_overview(&mut ov);
    if !ov.connected && is_agy_acp_available() {
        ov.connected = true;
        ov.error.clear();
    }
    if ov.active_model.is_empty() && ov.connected {
        ov.active_model = "gemini-4-neon-high".to_string();
    }
    ov
}

fn combined_ag_thread(acp_mgr: &AcpManager, cid: &str, run_state_hint: &str) -> AgThread {
    if is_acp_conversation_id(cid) {
        return acp_mgr.read_thread(cid).unwrap_or_else(|| AgThread {
            conversation_id: cid.to_string(),
            run_state: run_state_hint.to_string(),
            ..Default::default()
        });
    }
    let mut th = read_conversation_thread(cid, run_state_hint);
    acp_mgr.overlay_thread(cid, &mut th);
    th
}

fn exe_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."))
}

fn resolve_metrolist_exe(island_dir: &Path) -> PathBuf {
    if let Some(root) = island_dir.parent() {
        let candidate = root.join("app").join("Metrolist.exe");
        if candidate.is_file() {
            return candidate;
        }
    }
    if let Some(la) = std::env::var_os("LOCALAPPDATA") {
        let didynamic_app = PathBuf::from(&la)
            .join("Programs")
            .join("Didynamic")
            .join("app")
            .join("Metrolist.exe");
        if didynamic_app.is_file() {
            return didynamic_app;
        }
        let fallback = PathBuf::from(la)
            .join("Programs")
            .join("Metrolist")
            .join("app")
            .join("Metrolist.exe");
        if fallback.is_file() {
            return fallback;
        }
    }
    island_dir
        .parent()
        .unwrap_or(island_dir)
        .join("app")
        .join("Metrolist.exe")
}

fn load_layout_from_state(state_path: &Path) -> (DockEdge, IslandStyle, String) {
    let Ok(raw) = fs::read_to_string(state_path) else {
        return (DockEdge::Top, IslandStyle::Pill, "intelligence".to_string());
    };
    let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return (DockEdge::Top, IslandStyle::Pill, "intelligence".to_string());
    };
    let edge = val
        .get("edge")
        .and_then(|v| v.as_str())
        .map(DockEdge::from_str_lossy)
        .unwrap_or(DockEdge::Top);
    let style = val
        .get("style")
        .and_then(|v| v.as_str())
        .map(IslandStyle::from_str_lossy)
        .unwrap_or(IslandStyle::Pill);
    let rim = val
        .get("rim")
        .and_then(|v| v.as_str())
        .unwrap_or("intelligence")
        .to_string();
    (edge, style, rim)
}

fn save_layout_to_state(state_path: &Path, edge: DockEdge, style: IslandStyle, rim: &str) {
    let _ = update_state_json_locked(state_path, |map| {
        map.insert("edge".to_string(), serde_json::json!(edge.as_str()));
        map.insert("style".to_string(), serde_json::json!(style.as_str()));
        map.insert("rim".to_string(), serde_json::json!(rim));
    });
}

fn push_to_ui(proxy: &EventLoopProxy<UserEvent>, value: serde_json::Value) {
    if let Ok(json) = serde_json::to_string(&value) {
        let _ = proxy.send_event(UserEvent::PushJson(json));
    }
}

fn set_hwnd_noactivate(hwnd_raw: isize, no_activate: bool) {
    set_activation_allowed(!no_activate);
    if hwnd_raw == 0 {
        return;
    }
    unsafe {
        let hwnd = HWND(hwnd_raw as *mut _);
        let cur = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        let mut next = cur | WS_EX_TOOLWINDOW.0;
        if no_activate {
            next |= WS_EX_NOACTIVATE.0;
        } else {
            next &= !WS_EX_NOACTIVATE.0;
        }
        let _ = SetWindowLongW(hwnd, GWL_EXSTYLE, next as i32);
    }
}

fn run_self_test() -> Result<(), String> {
    let ver = winsqlite_version();
    if !ver.starts_with("3.") {
        return Err(format!("Unexpected winsqlite3 version: {ver}"));
    }
    let sample = b"self-test-dpapi";
    let enc = dpapi_encrypt(sample, METROLIST_DPAPI_ENTROPY)?;
    let dec = dpapi_decrypt(&enc, METROLIST_DPAPI_ENTROPY)?;
    if dec != sample {
        return Err("DPAPI round-trip mismatch".to_string());
    }
    let bounds = MonitorBounds {
        monitor: PhysicalRect {
            x: 0,
            y: 0,
            w: 1920,
            h: 1080,
        },
        work_area: PhysicalRect {
            x: 0,
            y: 0,
            w: 1920,
            h: 1032,
        },
        scale_factor: 1.25,
    };
    for e in [
        DockEdge::Top,
        DockEdge::Bottom,
        DockEdge::Left,
        DockEdge::Right,
    ] {
        let r = compute_canvas_rect(e, IslandStyle::Pill, bounds);
        if r.w <= 0 || r.h <= 0 {
            return Err("Invalid 4-edge canvas rect".to_string());
        }
    }
    let html = assemble_embedded_html();
    if !html.contains("btn-expand-pill") || html.contains('\u{2014}') {
        return Err("Embedded UI bundle failed self-test".to_string());
    }
    Ok(())
}

fn spawn_lyrics_resolver(
    proxy: EventLoopProxy<UserEvent>,
    gen_counter: Arc<AtomicU64>,
    my_gen: u64,
    video_id: String,
    title: String,
    artist: String,
    duration_sec: i64,
) {
    thread::spawn(move || {
        let db_opt = default_metrolist_db_path();

        // 1. Immediate local metrolist.db check (< 2 ms)
        if let Some(ref db_path) = db_opt {
            if let Some(hit) = query_metrolist_db_lyrics(db_path, &video_id, &title, &artist) {
                if gen_counter.load(Ordering::SeqCst) == my_gen {
                    push_to_ui(
                        &proxy,
                        serde_json::json!({ "type": "lyrics", "lyrics": hit }),
                    );
                }
                return;
            }
        }

        // 2. Parallel background convergence: LRCLIB auto-retry + 8x800ms metrolist.db poll
        let lrc_title = title.clone();
        let lrc_artist = artist.clone();
        let lrc_proxy = proxy.clone();
        let lrc_gen = Arc::clone(&gen_counter);
        let delivered_kind = Arc::new(Mutex::new(String::new()));
        let delivered_kind_lrc = Arc::clone(&delivered_kind);
        let db_upgraded = Arc::new(AtomicBool::new(false));
        let db_upgraded_flag = Arc::clone(&db_upgraded);
        let lrc_resolved = Arc::new(AtomicBool::new(false));
        let lrc_resolved_flag = Arc::clone(&lrc_resolved);

        let lrc_handle = thread::spawn(move || {
            if let Some(lrc_hit) = fetch_lrclib_with_retry(&lrc_title, &lrc_artist, duration_sec) {
                lrc_resolved_flag.store(true, Ordering::SeqCst);
                if lrc_gen.load(Ordering::SeqCst) == my_gen
                    && !db_upgraded_flag.load(Ordering::SeqCst)
                {
                    if let Ok(mut dk) = delivered_kind_lrc.lock() {
                        *dk = lrc_hit.kind.clone();
                    }
                    push_to_ui(
                        &lrc_proxy,
                        serde_json::json!({ "type": "lyrics", "lyrics": lrc_hit }),
                    );
                }
            }
        });

        if let Some(ref db_path) = db_opt {
            for _ in 0..8 {
                thread::sleep(Duration::from_millis(800));
                if gen_counter.load(Ordering::SeqCst) != my_gen {
                    return;
                }
                if let Some(hit) = query_metrolist_db_lyrics(db_path, &video_id, &title, &artist) {
                    let can_upgrade = delivered_kind
                        .lock()
                        .map(|cur| should_upgrade_lyrics(&cur, &hit.kind))
                        .unwrap_or(true);
                    if can_upgrade {
                        db_upgraded.store(true, Ordering::SeqCst);
                        if gen_counter.load(Ordering::SeqCst) == my_gen {
                            push_to_ui(
                                &proxy,
                                serde_json::json!({ "type": "lyrics", "lyrics": hit }),
                            );
                        }
                    }
                    return;
                }
            }
        }

        let _ = lrc_handle.join();
        if gen_counter.load(Ordering::SeqCst) == my_gen
            && !db_upgraded.load(Ordering::SeqCst)
            && !lrc_resolved.load(Ordering::SeqCst)
        {
            let empty = LyricsPayload {
                kind: "empty".to_string(),
                source: String::new(),
                lines: Vec::new(),
                plain_text: String::new(),
            };
            push_to_ui(
                &proxy,
                serde_json::json!({ "type": "lyrics", "lyrics": empty }),
            );
        }
    });
}

fn handle_ipc_message(
    raw_msg: &str,
    runtime: &Arc<Mutex<SharedRuntime>>,
    perm_broker: &AgentPermissionBroker,
    acp_mgr: &AcpManager,
    proxy: &EventLoopProxy<UserEvent>,
    state_path: &Path,
    metrolist_exe: &Path,
) {
    let Ok(val) = serde_json::from_str::<serde_json::Value>(raw_msg) else {
        return;
    };
    let cmd = val.get("cmd").and_then(|v| v.as_str()).unwrap_or("");

    match cmd {
        "ui_ready" => {
            let (edge, style, rim, paired) = {
                let g = runtime.lock().unwrap();
                (g.edge, g.style, g.rim_preset.clone(), g.paired)
            };
            push_to_ui(
                proxy,
                serde_json::json!({
                    "type": "init",
                    "edge": edge.as_str(),
                    "style": style.as_str(),
                    "rim": rim,
                    "paired": paired,
                }),
            );
            push_to_ui(
                proxy,
                serde_json::json!({
                    "type": "ext_agent_sessions",
                    "sessions": perm_broker.snapshot_active_sessions(),
                }),
            );
            let p2 = proxy.clone();
            let rt2 = Arc::clone(runtime);
            let sp2 = state_path.to_path_buf();
            let acp2 = acp_mgr.clone();
            thread::spawn(move || {
                let ov = combined_ag_overview(&acp2);
                let first_id = ov
                    .sessions
                    .first()
                    .map(|s| (s.id.clone(), s.run_state.clone()));
                {
                    let mut g = rt2.lock().unwrap();
                    g.local_ag_connected = ov.connected;
                    if let Some((ref cid, ref rs)) = first_id {
                        if g.selected_ag_id.is_empty() {
                            g.selected_ag_id = cid.clone();
                            g.selected_ag_run_state = rs.clone();
                        }
                    }
                }
                let cp2 = api_chats_path(&sp2);
                let providers = load_provider_statuses(&sp2, &cp2, ov.connected);
                push_to_ui(
                    &p2,
                    serde_json::json!({ "type": "agent_providers", "providers": providers }),
                );
                push_to_ui(&p2, serde_json::json!({ "type": "ag_overview", "overview": ov }));
                let (sel_id, sel_rs) = {
                    let g = rt2.lock().unwrap();
                    (g.selected_ag_id.clone(), g.selected_ag_run_state.clone())
                };
                if !sel_id.is_empty() {
                    let th = combined_ag_thread(&acp2, &sel_id, &sel_rs);
                    push_to_ui(&p2, serde_json::json!({ "type": "ag_thread", "thread": th }));
                }
            });
        }
        "set_hit_rect" => {
            let x = val.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0);
            let y = val.get("y").and_then(|v| v.as_f64()).unwrap_or(0.0);
            let w = val.get("w").and_then(|v| v.as_f64()).unwrap_or(250.0);
            let h = val.get("h").and_then(|v| v.as_f64()).unwrap_or(40.0);
            if let Ok(mut g) = runtime.lock() {
                g.hit_dip = DipHitRect { x, y, w, h };
            }
        }
        "set_expanded" => {
            let expanded = val.get("expanded").and_then(|v| v.as_bool()).unwrap_or(false);
            if !expanded {
                if let Ok(mut g) = runtime.lock() {
                    g.keyboard_active = false;
                }
            }
            let _ = proxy.send_event(UserEvent::SetExpandedInteractive(expanded));
        }
        "set_keyboard_focus" => {
            let active = val.get("active").and_then(|v| v.as_bool()).unwrap_or(false);
            if let Ok(mut g) = runtime.lock() {
                g.keyboard_active = active;
            }
            if active {
                let _ = proxy.send_event(UserEvent::SetExpandedInteractive(true));
            }
        }
        "set_layout" => {
            let (cur_edge, cur_style, cur_rim) = {
                let g = runtime.lock().unwrap();
                (g.edge, g.style, g.rim_preset.clone())
            };
            let edge = val
                .get("edge")
                .and_then(|v| v.as_str())
                .map(DockEdge::from_str_lossy)
                .unwrap_or(cur_edge);
            let style = val
                .get("style")
                .and_then(|v| v.as_str())
                .map(IslandStyle::from_str_lossy)
                .unwrap_or(cur_style);
            let rim = val
                .get("rim")
                .and_then(|v| v.as_str())
                .unwrap_or(&cur_rim)
                .to_string();
            save_layout_to_state(state_path, edge, style, &rim);
            let _ = proxy.send_event(UserEvent::ApplyLayout(edge, style, rim));
        }
        "media_control" => {
            let action = val
                .get("action")
                .and_then(|v| v.as_str())
                .unwrap_or("toggle")
                .to_string();
            let client_opt = runtime.lock().ok().and_then(|g| g.client.clone());
            thread::spawn(move || {
                // Prefer Remote API when paired so Metrolist starts/toggles reliably even before SMTC activates
                if let Some(c) = client_opt {
                    if c.playback_control(&action).is_ok() {
                        return;
                    }
                }
                let _ = control_smtc(&action, None);
            });
        }
        "media_seek" => {
            let pos = val.get("position_ms").and_then(|v| v.as_i64()).unwrap_or(0);
            thread::spawn(move || {
                let _ = control_smtc("seek", Some(pos));
            });
        }
        "media_volume" => {
            let level = val.get("level").and_then(|v| v.as_f64()).unwrap_or(1.0) as f32;
            thread::spawn(move || {
                let _ = set_metrolist_volume(level);
            });
        }
        "focus_metrolist" => {
            let exe = metrolist_exe.to_path_buf();
            thread::spawn(move || {
                let _ = focus_metrolist(&exe);
            });
        }
        "focus_antigravity" => {
            let cid = val
                .get("conversation_id")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            let title = val
                .get("title")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            let effective_cid = if !cid.is_empty() {
                cid
            } else {
                runtime
                    .lock()
                    .map(|g| g.selected_ag_id.clone())
                    .unwrap_or_default()
            };
            thread::spawn(move || {
                let _ = open_antigravity_conversation(&effective_cid, &title);
            });
        }
        "focus_agent" => {
            let agent = val
                .get("agent")
                .and_then(|v| v.as_str())
                .unwrap_or("Antigravity")
                .to_string();
            let cid = val
                .get("conversation_id")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            let title = val
                .get("title")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            thread::spawn(move || {
                if agent.eq_ignore_ascii_case("Antigravity") {
                    let _ = open_antigravity_conversation(&cid, &title);
                } else {
                    let _ = focus_external_agent_window_with_title(&agent, &title);
                }
            });
        }
        "resolve_permission" => {
            let req_id = val
                .get("request_id")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            let conv_id = val
                .get("conversation_id")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            let agent = val
                .get("agent")
                .and_then(|v| v.as_str())
                .unwrap_or("Antigravity")
                .to_string();
            let choice = val.get("choice").and_then(|v| v.as_u64()).unwrap_or(1) as u8;
            let feedback = val
                .get("feedback")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            let defer_to_app = val
                .get("defer_to_app")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);

            let is_in_island_perm = req_id.starts_with("in-island-perm:");
            let effective_choice = if defer_to_app { 0 } else { choice };
            let mut handled_via_hook = false;
            if !req_id.is_empty() {
                if let Some(session_key) =
                    perm_broker.resolve_decision_with_session(&req_id, effective_choice, &feedback)
                {
                    handled_via_hook = true;
                    push_to_ui(
                        proxy,
                        serde_json::json!({
                            "type": "agent_alert_clear",
                            "conversation_id": session_key
                        }),
                    );
                    let status_note = match effective_choice {
                        1 => format!("{agent}: Allowed once."),
                        2 => format!("{agent}: Allowed for this conversation."),
                        3 => format!("{agent}: Saved to Always Allow."),
                        4 => format!("{agent}: Denied request."),
                        0 if is_in_island_perm => format!("{agent}: Skipped tool action."),
                        _ => format!("{agent}: Opened in application."),
                    };
                    push_to_ui(
                        proxy,
                        serde_json::json!({
                            "type": "permission_resolved",
                            "conversation_id": conv_id,
                            "message": status_note
                        }),
                    );
                }
            }

            // Never open or focus any external app for in-island headless permissions (agy acp / API tool runner).
            if !is_in_island_perm && (defer_to_app || !handled_via_hook) {
                let conv_for_open = conv_id.clone();
                thread::spawn(move || {
                    if agent.eq_ignore_ascii_case("Antigravity") {
                        let _ = open_antigravity_conversation(&conv_for_open, "");
                    } else {
                        let _ = focus_external_agent_window_with_title(&agent, "");
                    }
                });
            }
        }
        "metrolist_search" => {
            let query = val
                .get("query")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            let client_opt = runtime.lock().ok().and_then(|g| g.client.clone());
            let p2 = proxy.clone();
            thread::spawn(move || {
                let Some(client) = client_opt else {
                    push_to_ui(
                        &p2,
                        serde_json::json!({
                            "type": "explore_error",
                            "error": "Open Metrolist first to enable instant song search."
                        }),
                    );
                    return;
                };
                match client.search_songs(&query, 18) {
                    Ok(songs) => push_to_ui(
                        &p2,
                        serde_json::json!({
                            "type": "explore_songs",
                            "heading": format!("Results for \"{query}\" ({})", songs.len()),
                            "songs": songs
                        }),
                    ),
                    Err(e) => push_to_ui(
                        &p2,
                        serde_json::json!({ "type": "explore_error", "error": e }),
                    ),
                }
            });
        }
        "metrolist_playlists" => {
            let client_opt = runtime.lock().ok().and_then(|g| g.client.clone());
            let p2 = proxy.clone();
            thread::spawn(move || {
                let Some(client) = client_opt else {
                    push_to_ui(
                        &p2,
                        serde_json::json!({
                            "type": "explore_error",
                            "error": "Waiting for Metrolist..."
                        }),
                    );
                    return;
                };
                match client.list_playlists() {
                    Ok(playlists) => push_to_ui(
                        &p2,
                        serde_json::json!({
                            "type": "explore_playlists",
                            "playlists": playlists
                        }),
                    ),
                    Err(e) => push_to_ui(
                        &p2,
                        serde_json::json!({ "type": "explore_error", "error": e }),
                    ),
                }
            });
        }
        "metrolist_playlist_detail" => {
            let pid = val
                .get("playlist_id")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let title = val
                .get("title")
                .and_then(|v| v.as_str())
                .unwrap_or("Playlist")
                .to_string();
            let client_opt = runtime.lock().ok().and_then(|g| g.client.clone());
            let p2 = proxy.clone();
            thread::spawn(move || {
                let Some(client) = client_opt else {
                    return;
                };
                match client.get_playlist(&pid) {
                    Ok(detail) => push_to_ui(
                        &p2,
                        serde_json::json!({
                            "type": "explore_songs",
                            "heading": format!("Playlist: {title} ({} tracks)", detail.songs.len()),
                            "songs": detail.songs
                        }),
                    ),
                    Err(e) => push_to_ui(
                        &p2,
                        serde_json::json!({ "type": "explore_error", "error": e }),
                    ),
                }
            });
        }
        "metrolist_play_songs" => {
            let ids: Vec<String> = val
                .get("video_ids")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|x| x.as_str().map(|s| s.to_string()))
                        .collect()
                })
                .unwrap_or_default();
            let shuffle = val.get("shuffle").and_then(|v| v.as_bool()).unwrap_or(false);
            let client_opt = runtime.lock().ok().and_then(|g| g.client.clone());
            let p2 = proxy.clone();
            thread::spawn(move || {
                if let Some(client) = client_opt {
                    if let Err(e) = client.play_songs(&ids, shuffle) {
                        push_to_ui(&p2, serde_json::json!({ "type": "explore_error", "error": e }));
                    }
                }
            });
        }
        "metrolist_play_playlist" => {
            let pid = val
                .get("playlist_id")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let shuffle = val.get("shuffle").and_then(|v| v.as_bool()).unwrap_or(false);
            let client_opt = runtime.lock().ok().and_then(|g| g.client.clone());
            let p2 = proxy.clone();
            thread::spawn(move || {
                if let Some(client) = client_opt {
                    if let Err(e) = client.play_playlist(&pid, shuffle) {
                        push_to_ui(&p2, serde_json::json!({ "type": "explore_error", "error": e }));
                    }
                }
            });
        }
        "ag_select_session" | "ag_refresh" => {
            let cid = val
                .get("conversation_id")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            if !cid.is_empty() {
                if let Ok(mut g) = runtime.lock() {
                    g.selected_ag_id = cid.clone();
                }
            }
            let rt2 = Arc::clone(runtime);
            push_to_ui(
                proxy,
                serde_json::json!({
                    "type": "ext_agent_sessions",
                    "sessions": perm_broker.snapshot_active_sessions(),
                }),
            );
            let p2 = proxy.clone();
            let acp2 = acp_mgr.clone();
            thread::spawn(move || {
                let ov = combined_ag_overview(&acp2);
                let (target_id, run_state) = {
                    let mut g = rt2.lock().unwrap();
                    g.local_ag_connected = ov.connected;
                    if g.selected_ag_id.is_empty() {
                        if let Some(first) = ov.sessions.first() {
                            g.selected_ag_id = first.id.clone();
                        }
                    }
                    let rs = ov
                        .sessions
                        .iter()
                        .find(|s| s.id == g.selected_ag_id)
                        .map(|s| s.run_state.clone())
                        .unwrap_or_default();
                    g.selected_ag_run_state = rs.clone();
                    (g.selected_ag_id.clone(), rs)
                };
                push_to_ui(&p2, serde_json::json!({ "type": "ag_overview", "overview": ov }));
                if !target_id.is_empty() {
                    let th = combined_ag_thread(&acp2, &target_id, &run_state);
                    push_to_ui(&p2, serde_json::json!({ "type": "ag_thread", "thread": th }));
                }
            });
        }
        "ag_send" => {
            let cid = val
                .get("conversation_id")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let text = val
                .get("text")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let model = val
                .get("model")
                .and_then(|v| v.as_str())
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            let island_dir_buf = state_path
                .parent()
                .map(|p| p.to_path_buf())
                .unwrap_or_else(exe_dir);
            push_to_ui(
                proxy,
                serde_json::json!({
                    "type": "ext_agent_sessions",
                    "sessions": perm_broker.snapshot_active_sessions(),
                }),
            );
            let p2 = proxy.clone();
            let acp2 = acp_mgr.clone();
            let rt2 = Arc::clone(runtime);
            thread::spawn(move || {
                if is_acp_conversation_id(&cid) {
                    match acp2.send_message(&cid, &text, model.as_deref()) {
                        Ok(()) => {
                            let ov = combined_ag_overview(&acp2);
                            let th = combined_ag_thread(&acp2, &cid, "RUN_STATE_RUNNING");
                            push_to_ui(&p2, serde_json::json!({ "type": "ag_overview", "overview": ov }));
                            push_to_ui(&p2, serde_json::json!({ "type": "ag_thread", "thread": th }));
                            push_to_ui(&p2, serde_json::json!({ "type": "ag_sent_ok" }));
                        }
                        Err(e) => {
                            push_to_ui(&p2, serde_json::json!({ "type": "ag_error", "error": e }));
                        }
                    }
                    return;
                }

                if cid.is_empty() && is_agy_acp_available() {
                    match acp2.create_session_and_prompt(&text, model.as_deref(), None) {
                        Ok(new_id) => {
                            if let Ok(mut g) = rt2.lock() {
                                g.selected_ag_id = new_id.clone();
                                g.selected_ag_run_state = "RUN_STATE_RUNNING".to_string();
                            }
                            let ov = combined_ag_overview(&acp2);
                            let th = combined_ag_thread(&acp2, &new_id, "RUN_STATE_RUNNING");
                            push_to_ui(
                                &p2,
                                serde_json::json!({ "type": "ag_created", "conversation_id": new_id }),
                            );
                            push_to_ui(&p2, serde_json::json!({ "type": "ag_overview", "overview": ov }));
                            push_to_ui(&p2, serde_json::json!({ "type": "ag_thread", "thread": th }));
                            push_to_ui(&p2, serde_json::json!({ "type": "ag_sent_ok" }));
                        }
                        Err(e) => {
                            push_to_ui(&p2, serde_json::json!({ "type": "ag_error", "error": e }));
                        }
                    }
                    return;
                }

                if is_agy_acp_available() {
                    match acp2.send_message(&cid, &text, model.as_deref()) {
                        Ok(()) => {
                            let ov = combined_ag_overview(&acp2);
                            let th = combined_ag_thread(&acp2, &cid, "RUN_STATE_RUNNING");
                            push_to_ui(&p2, serde_json::json!({ "type": "ag_overview", "overview": ov }));
                            push_to_ui(&p2, serde_json::json!({ "type": "ag_thread", "thread": th }));
                            push_to_ui(&p2, serde_json::json!({ "type": "ag_sent_ok" }));
                        }
                        Err(e) => {
                            push_to_ui(&p2, serde_json::json!({ "type": "ag_error", "error": e }));
                        }
                    }
                    return;
                }

                match send_reply(&cid, &text, model.as_deref(), &island_dir_buf) {
                    Ok(()) => {
                        thread::sleep(Duration::from_millis(280));
                        let th = combined_ag_thread(&acp2, &cid, "RUN_STATE_RUNNING");
                        push_to_ui(&p2, serde_json::json!({ "type": "ag_thread", "thread": th }));
                        push_to_ui(&p2, serde_json::json!({ "type": "ag_sent_ok" }));
                    }
                    Err(e) => {
                        push_to_ui(&p2, serde_json::json!({ "type": "ag_error", "error": e }));
                    }
                }
            });
        }
        "ag_takeover_permission" => {
            let cid = val
                .get("conversation_id")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            let choice = val.get("choice").and_then(|v| v.as_u64()).unwrap_or(1) as u8;
            let tool_name = val
                .get("tool_name")
                .and_then(|v| v.as_str())
                .unwrap_or("tool")
                .to_string();
            let scope = val
                .get("target_scope")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let feedback = val
                .get("feedback")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let model = val
                .get("model")
                .and_then(|v| v.as_str())
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            if !cid.is_empty() {
                push_to_ui(
                    proxy,
                    serde_json::json!({
                        "type": "agent_alert_clear",
                        "conversation_id": cid,
                    }),
                );
                let p2 = proxy.clone();
                let acp2 = acp_mgr.clone();
                thread::spawn(move || {
                    match acp2.takeover_desktop_permission(
                        &cid,
                        choice,
                        &tool_name,
                        &scope,
                        &feedback,
                        model.as_deref(),
                    ) {
                        Ok(()) => {
                            let ov = combined_ag_overview(&acp2);
                            let th = combined_ag_thread(&acp2, &cid, "RUN_STATE_RUNNING");
                            push_to_ui(&p2, serde_json::json!({ "type": "ag_overview", "overview": ov }));
                            push_to_ui(&p2, serde_json::json!({ "type": "ag_thread", "thread": th }));
                            push_to_ui(&p2, serde_json::json!({ "type": "ag_sent_ok" }));
                        }
                        Err(e) => {
                            push_to_ui(&p2, serde_json::json!({ "type": "ag_error", "error": e }));
                        }
                    }
                });
            }
        }
        "ag_new" => {
            let prompt = val
                .get("prompt")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let model = val
                .get("model")
                .and_then(|v| v.as_str())
                .unwrap_or("gemini-4-neon-high")
                .to_string();
            let project_id = val
                .get("project_id")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string())
                .filter(|s| !s.trim().is_empty());
            let rt2 = Arc::clone(runtime);
            push_to_ui(
                proxy,
                serde_json::json!({
                    "type": "ext_agent_sessions",
                    "sessions": perm_broker.snapshot_active_sessions(),
                }),
            );
            let p2 = proxy.clone();
            let acp2 = acp_mgr.clone();
            thread::spawn(move || {
                let create_res = if is_agy_acp_available() {
                    acp2.create_session_and_prompt(&prompt, Some(&model), project_id.as_deref())
                } else {
                    create_conversation(&prompt, &model, project_id.as_deref())
                };
                match create_res {
                    Ok(new_id) => {
                        if let Ok(mut g) = rt2.lock() {
                            g.selected_ag_id = new_id.clone();
                            g.selected_ag_run_state = "RUN_STATE_RUNNING".to_string();
                        }
                        push_to_ui(
                            &p2,
                            serde_json::json!({ "type": "ag_created", "conversation_id": new_id }),
                        );
                        let ov = combined_ag_overview(&acp2);
                        let th = combined_ag_thread(&acp2, &new_id, "RUN_STATE_RUNNING");
                        push_to_ui(&p2, serde_json::json!({ "type": "ag_overview", "overview": ov }));
                        push_to_ui(&p2, serde_json::json!({ "type": "ag_thread", "thread": th }));
                        push_to_ui(&p2, serde_json::json!({ "type": "ag_sent_ok" }));
                    }
                    Err(e) => {
                        push_to_ui(&p2, serde_json::json!({ "type": "ag_error", "error": e }));
                    }
                }
            });
        }
        "agent_providers_get" => {
            let local_ok = runtime.lock().map(|g| g.local_ag_connected).unwrap_or(false);
            let cp = api_chats_path(state_path);
            let providers = load_provider_statuses(state_path, &cp, local_ok);
            push_to_ui(
                proxy,
                serde_json::json!({ "type": "agent_providers", "providers": providers }),
            );
        }
        "agent_provider_toggle" => {
            let provider = val
                .get("provider")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let enabled = val.get("enabled").and_then(|v| v.as_bool()).unwrap_or(false);
            let _ = set_provider_enabled(state_path, &provider, enabled);
            let local_ok = runtime.lock().map(|g| g.local_ag_connected).unwrap_or(false);
            let cp = api_chats_path(state_path);
            let providers = load_provider_statuses(state_path, &cp, local_ok);
            push_to_ui(
                proxy,
                serde_json::json!({ "type": "agent_providers", "providers": providers }),
            );
        }
        "agent_provider_set_mode" => {
            let provider = val
                .get("provider")
                .and_then(|v| v.as_str())
                .unwrap_or("antigravity")
                .to_string();
            let use_api = val
                .get("use_api_mode")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let _ = set_provider_api_mode(state_path, &provider, use_api);
            let local_ok = runtime.lock().map(|g| g.local_ag_connected).unwrap_or(false);
            let cp = api_chats_path(state_path);
            let providers = load_provider_statuses(state_path, &cp, local_ok);
            push_to_ui(
                proxy,
                serde_json::json!({ "type": "agent_providers", "providers": providers }),
            );
            if use_api {
                let view = get_api_agent_view(state_path, &cp, &provider, None);
                push_to_ui(
                    proxy,
                    serde_json::json!({ "type": "api_agent_view", "view": view }),
                );
            }
        }
        "agent_provider_connect" => {
            let provider = val
                .get("provider")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let api_key = val
                .get("api_key")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let base_url = val
                .get("base_url")
                .and_then(|v| v.as_str())
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            let sp2 = state_path.to_path_buf();
            let rt2 = Arc::clone(runtime);
            push_to_ui(
                proxy,
                serde_json::json!({
                    "type": "ext_agent_sessions",
                    "sessions": perm_broker.snapshot_active_sessions(),
                }),
            );
            let p2 = proxy.clone();
            thread::spawn(move || {
                match connect_provider_with_api_key(&sp2, &provider, &api_key, base_url.as_deref())
                {
                    Ok(_) => {
                        let local_ok = rt2.lock().map(|g| g.local_ag_connected).unwrap_or(false);
                        let cp2 = api_chats_path(&sp2);
                        let providers = load_provider_statuses(&sp2, &cp2, local_ok);
                        let view = get_api_agent_view(&sp2, &cp2, &provider, None);
                        push_to_ui(
                            &p2,
                            serde_json::json!({ "type": "agent_providers", "providers": providers }),
                        );
                        push_to_ui(
                            &p2,
                            serde_json::json!({ "type": "api_agent_view", "view": view }),
                        );
                        push_to_ui(
                            &p2,
                            serde_json::json!({ "type": "agent_provider_connected", "provider": provider }),
                        );
                    }
                    Err(e) => {
                        push_to_ui(
                            &p2,
                            serde_json::json!({
                                "type": "agent_provider_auth_error",
                                "provider": provider,
                                "error": e,
                            }),
                        );
                    }
                }
            });
        }
        "agent_provider_disconnect" => {
            let provider = val
                .get("provider")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let _ = disconnect_provider_api_key(state_path, &provider);
            let local_ok = runtime.lock().map(|g| g.local_ag_connected).unwrap_or(false);
            let cp = api_chats_path(state_path);
            let providers = load_provider_statuses(state_path, &cp, local_ok);
            push_to_ui(
                proxy,
                serde_json::json!({ "type": "agent_providers", "providers": providers }),
            );
        }
        "api_agent_load" => {
            let provider = val
                .get("provider")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let sid = val
                .get("session_id")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string())
                .filter(|s| !s.is_empty());
            let cp = api_chats_path(state_path);
            let view = get_api_agent_view(state_path, &cp, &provider, sid.as_deref());
            push_to_ui(
                proxy,
                serde_json::json!({ "type": "api_agent_view", "view": view }),
            );
        }
        "api_agent_set_model" => {
            let provider = val
                .get("provider")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let sid = val
                .get("session_id")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string())
                .filter(|s| !s.is_empty());
            let model = val
                .get("model")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let cp = api_chats_path(state_path);
            if let Ok(view) = set_api_agent_model(state_path, &cp, &provider, sid.as_deref(), &model)
            {
                let local_ok = runtime.lock().map(|g| g.local_ag_connected).unwrap_or(false);
                let providers = load_provider_statuses(state_path, &cp, local_ok);
                push_to_ui(
                    proxy,
                    serde_json::json!({ "type": "agent_providers", "providers": providers }),
                );
                push_to_ui(
                    proxy,
                    serde_json::json!({ "type": "api_agent_view", "view": view }),
                );
            }
        }
        "api_agent_send" => {
            let provider = val
                .get("provider")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let sid = val
                .get("session_id")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string())
                .filter(|s| !s.is_empty());
            let text = val
                .get("text")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let model = val
                .get("model")
                .and_then(|v| v.as_str())
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            let sp2 = state_path.to_path_buf();
            let rt2 = Arc::clone(runtime);
            push_to_ui(
                proxy,
                serde_json::json!({
                    "type": "ext_agent_sessions",
                    "sessions": perm_broker.snapshot_active_sessions(),
                }),
            );
            let p2 = proxy.clone();
            let p_prog = proxy.clone();
            let broker_api = perm_broker.clone();
            thread::spawn(move || {
                let cp2 = api_chats_path(&sp2);
                match send_api_agent_message_with_broker(
                    &sp2,
                    &cp2,
                    &provider,
                    sid.as_deref(),
                    &text,
                    model.as_deref(),
                    Some(&broker_api),
                    move |prog| match prog {
                        ApiAgentProgressEvent::ViewUpdated(v) => {
                            push_to_ui(
                                &p_prog,
                                serde_json::json!({ "type": "api_agent_view", "view": v }),
                            );
                        }
                        ApiAgentProgressEvent::LiveState {
                            provider: pr,
                            session_id: s_id,
                            running_tasks,
                            activity,
                            pending_permission,
                        } => {
                            push_to_ui(
                                &p_prog,
                                serde_json::json!({
                                    "type": "api_agent_live_state",
                                    "provider": pr,
                                    "session_id": s_id,
                                    "running_tasks": running_tasks,
                                    "activity": activity,
                                    "pending_permission": pending_permission,
                                }),
                            );
                        }
                        ApiAgentProgressEvent::Alert(alert) => {
                            push_to_ui(
                                &p_prog,
                                serde_json::json!({ "type": "agent_alert", "alert": alert }),
                            );
                        }
                        ApiAgentProgressEvent::ClearAlert(sk) => {
                            push_to_ui(
                                &p_prog,
                                serde_json::json!({
                                    "type": "agent_alert_clear",
                                    "conversation_id": sk,
                                }),
                            );
                        }
                    },
                ) {
                    Ok((view, reply_text)) => {
                        let done_sid = if !view.updated_session_id.is_empty() {
                            view.updated_session_id.clone()
                        } else {
                            view.active_session_id.clone()
                        };
                        let req_sid = sid.clone().unwrap_or_default();
                        let local_ok = rt2.lock().map(|g| g.local_ag_connected).unwrap_or(false);
                        let providers = load_provider_statuses(&sp2, &cp2, local_ok);
                        let agent_label = providers
                            .iter()
                            .find(|x| x.id == provider)
                            .map(|x| x.name.clone())
                            .unwrap_or_else(|| provider.clone());
                        push_to_ui(
                            &p2,
                            serde_json::json!({ "type": "agent_providers", "providers": providers }),
                        );
                        push_to_ui(
                            &p2,
                            serde_json::json!({ "type": "api_agent_view", "view": view }),
                        );
                        push_to_ui(
                            &p2,
                            serde_json::json!({
                                "type": "api_agent_sent_ok",
                                "provider": provider,
                                "session_id": done_sid,
                                "requested_session_id": req_sid,
                            }),
                        );

                        let preview: String = reply_text
                            .lines()
                            .find(|l| !l.trim().is_empty())
                            .unwrap_or(&reply_text)
                            .chars()
                            .take(96)
                            .collect();
                        let now_ns = SystemTime::now()
                            .duration_since(SystemTime::UNIX_EPOCH)
                            .unwrap_or_default()
                            .as_nanos();
                        let alert = AgentAlert {
                            id: format!("api-done:{provider}:{done_sid}:{now_ns}"),
                            agent: agent_label.clone(),
                            kind: "done".to_string(),
                            title: agent_label,
                            detail: preview,
                            conversation_id: format!("api:{provider}:{done_sid}"),
                            interactive_hook: false,
                            pending_permission: None,
                        };
                        push_to_ui(
                            &p2,
                            serde_json::json!({ "type": "agent_alert", "alert": alert }),
                        );
                    }
                    Err(e) => {
                        let req_sid = sid.clone().unwrap_or_default();
                        let view = get_api_agent_view(&sp2, &cp2, &provider, None);
                        push_to_ui(
                            &p2,
                            serde_json::json!({ "type": "api_agent_view", "view": view }),
                        );
                        push_to_ui(
                            &p2,
                            serde_json::json!({
                                "type": "api_agent_error",
                                "provider": provider,
                                "session_id": req_sid,
                                "error": e,
                            }),
                        );
                    }
                }
            });
        }
        _ => {}
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--version") {
        println!("didynamic 0.1.0");
        return;
    }
    if args.iter().any(|a| a == "--preseed-pairing") {
        let dir = exe_dir();
        let sp = dir.join("island-state.json");
        let ml = resolve_metrolist_exe(&dir);
        let _ = ensure_paired(&sp, &ml);
        return;
    }
    if args.iter().any(|a| a == "--claude-statusline") {
        return;
    }
    if args.iter().any(|a| a == "--sidecar-bridge") {
        let dir = exe_dir();
        run_sidecar_bridge(&dir);
        return;
    }
    if let Some(idx) = args.iter().position(|a| a == "--agent-hook") {
        let agent_name = args
            .get(idx + 1)
            .map(|s| s.as_str())
            .unwrap_or("agent");
        forward_cli_agent_hook(agent_name);
        return;
    }
    if args.iter().any(|a| a == "--self-test") {
        match run_self_test() {
            Ok(()) => {
                println!("SELF_TEST_OK");
                std::process::exit(0);
            }
            Err(e) => {
                eprintln!("SELF_TEST_FAIL: {e}");
                std::process::exit(1);
            }
        }
    }

    // Single-instance mutex so duplicate launches exit cleanly
    let mutex_name: Vec<u16> = "Local\\MetrolistDynamicIslandV2Mutex\0"
        .encode_utf16()
        .collect();
    let _single_instance_mutex = unsafe {
        let h = CreateMutexW(None, false, PCWSTR(mutex_name.as_ptr()));
        if GetLastError() == ERROR_ALREADY_EXISTS {
            return;
        }
        h
    };

    let island_dir = exe_dir();
    let state_path = island_dir.join("island-state.json");
    let metrolist_exe = resolve_metrolist_exe(&island_dir);
    let (initial_edge, initial_style, initial_rim) = load_layout_from_state(&state_path);

    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();

    let initial_bounds = query_primary_monitor_bounds(None, 1.0);
    let initial_canvas = compute_canvas_rect(initial_edge, initial_style, initial_bounds);

    // Create hidden + non-resizable/minimizable/maximizable first, subclass via make_overlay_hwnd
    // BEFORE set_visible(true) so Windows 11 DWM never attaches a rectangular frame or close button.
    let window = WindowBuilder::new()
        .with_title("Didynamic")
        .with_decorations(false)
        .with_transparent(true)
        .with_always_on_top(true)
        .with_resizable(false)
        .with_maximizable(false)
        .with_minimizable(false)
        .with_focused(false)
        .with_visible(false)
        .with_skip_taskbar(true)
        .with_undecorated_shadow(false)
        .with_inner_size(PhysicalSize::new(
            initial_canvas.w as u32,
            initial_canvas.h as u32,
        ))
        .with_position(PhysicalPosition::new(initial_canvas.x, initial_canvas.y))
        .build(&event_loop)
        .expect("Failed to build Dynamic Island window");

    let hwnd_raw = window.hwnd();
    make_overlay_hwnd(hwnd_raw);

    // Recompute exact DPI-aware bounds using actual HWND DPI
    let real_bounds = query_primary_monitor_bounds(Some(hwnd_raw), window.scale_factor());
    let real_canvas = compute_canvas_rect(initial_edge, initial_style, real_bounds);
    window.set_inner_size(PhysicalSize::new(real_canvas.w as u32, real_canvas.h as u32));
    window.set_outer_position(PhysicalPosition::new(real_canvas.x, real_canvas.y));
    let _ = window.set_ignore_cursor_events(true);

    let runtime = Arc::new(Mutex::new(SharedRuntime {
        edge: initial_edge,
        style: initial_style,
        rim_preset: initial_rim,
        canvas: real_canvas,
        scale_factor: real_bounds.scale_factor,
        hit_dip: DipHitRect {
            x: 190.0,
            y: 0.0,
            w: 260.0,
            h: 40.0,
        },
        ..Default::default()
    }));

    let perm_broker = AgentPermissionBroker::new(Some(island_dir.join("island-permissions.json")));
    let acp_mgr = AcpManager::new_with_storage(
        perm_broker.clone(),
        Some(island_dir.join("acp-sessions.json")),
    );
    {
        let acp_cb_mgr = acp_mgr.clone();
        let acp_cb_rt = Arc::clone(&runtime);
        let acp_cb_proxy = proxy.clone();
        acp_mgr.set_ui_callback(move |ev| match ev {
            AcpUiEvent::ThreadChanged(cid) => {
                let ov = combined_ag_overview(&acp_cb_mgr);
                let should_push_thread = {
                    let mut g = acp_cb_rt.lock().unwrap();
                    g.local_ag_connected = ov.connected;
                    if g.selected_ag_id.is_empty() {
                        g.selected_ag_id = cid.clone();
                    }
                    if g.selected_ag_id == cid {
                        if let Some(s) = ov.sessions.iter().find(|s| s.id == cid) {
                            g.selected_ag_run_state = s.run_state.clone();
                        }
                        true
                    } else {
                        false
                    }
                };
                push_to_ui(
                    &acp_cb_proxy,
                    serde_json::json!({ "type": "ag_overview", "overview": ov }),
                );
                if should_push_thread {
                    let th = combined_ag_thread(&acp_cb_mgr, &cid, "");
                    push_to_ui(
                        &acp_cb_proxy,
                        serde_json::json!({ "type": "ag_thread", "thread": th }),
                    );
                }
            }
            AcpUiEvent::Alert(alert) => {
                push_to_ui(
                    &acp_cb_proxy,
                    serde_json::json!({ "type": "agent_alert", "alert": alert }),
                );
            }
            AcpUiEvent::ClearAlert(sk) => {
                push_to_ui(
                    &acp_cb_proxy,
                    serde_json::json!({ "type": "agent_alert_clear", "conversation_id": sk }),
                );
            }
        });
    }

    // Build WebView2 with portable data directory inside island/webview2-data
    let mut web_context = WebContext::new(Some(island_dir.join("webview2-data")));
    let ipc_runtime = Arc::clone(&runtime);
    let ipc_broker = perm_broker.clone();
    let ipc_acp = acp_mgr.clone();
    let ipc_proxy = proxy.clone();
    let ipc_state_path = state_path.clone();
    let ipc_metrolist_exe = metrolist_exe.clone();

    let html_bundle = assemble_embedded_html();
    let webview = WebViewBuilder::new_with_web_context(&mut web_context)
        .with_transparent(true)
        .with_background_color((0, 0, 0, 0))
        .with_autoplay(true)
        .with_html(html_bundle)
        .with_ipc_handler(move |req| {
            handle_ipc_message(
                req.body(),
                &ipc_runtime,
                &ipc_broker,
                &ipc_acp,
                &ipc_proxy,
                &ipc_state_path,
                &ipc_metrolist_exe,
            );
        })
        .build(&window)
        .expect("Failed to initialize WebView2");
    window.set_visible(true);

    // Worker 1: Zero-Login Metrolist DPAPI Auto-Pairing & Remote API Poller
    {
        let rt = Arc::clone(&runtime);
        let sp = state_path.clone();
        let ml_exe = metrolist_exe.clone();
        let ico_path = island_dir
            .parent()
            .unwrap_or(&island_dir)
            .join("didynamic.ico");
        thread::spawn(move || {
            let mut last_pair_attempt: Option<Instant> = None;
            loop {
                sync_metrolist_window_icon(&ico_path);
                let current_client = rt.lock().ok().and_then(|g| g.client.clone());
                let mut client_ok = false;
                let mut got_unauthorized = false;

                if let Some(ref client) = current_client {
                    match client.now_playing() {
                        Ok(np) => {
                            client_ok = true;
                            if let Ok(mut g) = rt.lock() {
                                g.paired = true;
                                g.pair_error.clear();
                                g.latest_np_queue_index = np.queue_index;
                                g.latest_np_queue_length = np.queue_length;
                                if let Some(song) = np.song {
                                    g.latest_np_video_id = song.video_id;
                                    g.latest_np_title = song.title;
                                    g.latest_np_artist = song.artists;
                                } else {
                                    g.latest_np_video_id.clear();
                                    g.latest_np_title.clear();
                                    g.latest_np_artist.clear();
                                    g.latest_np_queue_index = 0;
                                    g.latest_np_queue_length = 0;
                                }
                            }
                        }
                        Err(err) => {
                            got_unauthorized = is_unauthorized_error(&err);
                        }
                    }
                }

                let cooldown_passed = last_pair_attempt
                    .map(|t| t.elapsed() >= Duration::from_secs(20))
                    .unwrap_or(true);
                let should_attempt_pair = !client_ok
                    && (current_client.is_none() || got_unauthorized)
                    && cooldown_passed;

                if should_attempt_pair {
                    last_pair_attempt = Some(Instant::now());
                    match ensure_paired(&sp, &ml_exe) {
                        Ok(ps) => {
                            let c = MetrolistClient::new(ps.port, ps.token);
                            let live = c.now_playing().is_ok();
                            if let Ok(mut g) = rt.lock() {
                                g.client = Some(c);
                                g.paired = live || ps.paired;
                                g.pair_error.clear();
                            }
                        }
                        Err(e) => {
                            if let Ok(mut g) = rt.lock() {
                                g.paired = false;
                                g.pair_error = format!("Auto-connect issue: {e}");
                            }
                        }
                    }
                } else if !client_ok && !is_metrolist_running() {
                    if let Ok(mut g) = rt.lock() {
                        g.paired = false;
                        g.latest_np_video_id.clear();
                        g.latest_np_title.clear();
                        g.latest_np_artist.clear();
                        g.latest_np_queue_index = 0;
                        g.latest_np_queue_length = 0;
                    }
                }

                thread::sleep(Duration::from_millis(1400));
            }
        });
    }

    // Worker 2: Strict Metrolist-Only SMTC + Per-PID WASAPI Audio Peak + Lyrics Convergence
    {
        let rt = Arc::clone(&runtime);
        let p2 = proxy.clone();
        let lyrics_gen = Arc::new(AtomicU64::new(0));
        let w2_ico_path = island_dir
            .parent()
            .unwrap_or(&island_dir)
            .join("didynamic.ico");
        thread::spawn(move || {
            let mut last_track_sig = String::new();
            let mut tick: u64 = 0;
            let mut last_playing = false;

            loop {
                if tick % 2 == 0 {
                    sync_metrolist_window_icon(&w2_ico_path);
                }
                if tick % 5 == 0 {
                    let mut snap = poll_metrolist_media();
                    let (paired, pair_error, vid, np_title, np_artist, q_idx, q_len) = {
                        let g = rt.lock().unwrap();
                        (
                            g.paired,
                            g.pair_error.clone(),
                            g.latest_np_video_id.clone(),
                            g.latest_np_title.clone(),
                            g.latest_np_artist.clone(),
                            g.latest_np_queue_index,
                            g.latest_np_queue_length,
                        )
                    };
                    snap.video_id = vid.clone();
                    snap.queue_index = q_idx;
                    snap.queue_length = q_len;
                    if snap.title.is_empty() && !np_title.is_empty() && paired {
                        snap.available = true;
                        snap.title = np_title;
                        snap.artist = np_artist;
                    }
                    last_playing = snap.playing;

                    let sig = if snap.available && (!snap.video_id.is_empty() || !snap.title.is_empty())
                    {
                        format!("{}|{}|{}", snap.video_id, snap.title, snap.artist)
                    } else {
                        String::new()
                    };

                    if sig != last_track_sig {
                        last_track_sig = sig.clone();
                        let next_gen = lyrics_gen.fetch_add(1, Ordering::SeqCst) + 1;
                        if sig.is_empty() {
                            push_to_ui(
                                &p2,
                                serde_json::json!({
                                    "type": "lyrics",
                                    "lyrics": LyricsPayload {
                                        kind: "empty".to_string(),
                                        source: String::new(),
                                        lines: Vec::new(),
                                        plain_text: String::new(),
                                    }
                                }),
                            );
                        } else {
                            push_to_ui(
                                &p2,
                                serde_json::json!({
                                    "type": "lyrics",
                                    "lyrics": LyricsPayload {
                                        kind: "loading".to_string(),
                                        source: "Metrolist DB".to_string(),
                                        lines: Vec::new(),
                                        plain_text: String::new(),
                                    }
                                }),
                            );
                            spawn_lyrics_resolver(
                                p2.clone(),
                                Arc::clone(&lyrics_gen),
                                next_gen,
                                snap.video_id.clone(),
                                snap.title.clone(),
                                snap.artist.clone(),
                                snap.duration_ms / 1000,
                            );
                        }
                    }

                    push_to_ui(
                        &p2,
                        serde_json::json!({
                            "type": "media",
                            "paired": paired,
                            "pair_error": pair_error,
                            "media": snap,
                        }),
                    );
                } else if last_playing {
                    let (peak, _) = metrolist_peak_and_volume();
                    push_to_ui(
                        &p2,
                        serde_json::json!({
                            "type": "peak",
                            "peak": peak,
                            "playing": true,
                        }),
                    );
                }

                tick = tick.wrapping_add(1);
                thread::sleep(Duration::from_millis(if last_playing { 75 } else { 220 }));
            }
        });
    }

    // Worker 3: Live Antigravity Sessions, Multi-Agent Permission/Completion Alerts & Hook Server
    {
        if let Ok(cur_exe) = std::env::current_exe() {
            thread::spawn(move || {
                let _ = ensure_antigravity_sidecar_registered(&cur_exe);
                ensure_codex_hooks_registered(&cur_exe);
                ensure_gemini_cli_hooks_registered(&cur_exe);
            });
        }

        let hook_proxy = proxy.clone();
        let hook_broker = perm_broker.clone();
        start_agent_hook_server(perm_broker.clone(), move |outcome| {
            match outcome {
                AgentHookOutcome::Show(alert) => {
                    push_to_ui(
                        &hook_proxy,
                        serde_json::json!({ "type": "agent_alert", "alert": alert }),
                    );
                }
                AgentHookOutcome::ClearSession(session_key) => {
                    push_to_ui(
                        &hook_proxy,
                        serde_json::json!({ "type": "agent_alert_clear", "conversation_id": session_key }),
                    );
                }
                AgentHookOutcome::Ignore => {}
            }
            push_to_ui(
                &hook_proxy,
                serde_json::json!({
                    "type": "ext_agent_sessions",
                    "sessions": hook_broker.snapshot_active_sessions(),
                }),
            );
        });

        let rt = Arc::clone(&runtime);
        let p2 = proxy.clone();
        let sp_worker = state_path.clone();
        let worker_broker = perm_broker.clone();
        let worker_acp = acp_mgr.clone();
        thread::spawn(move || {
            let mut tracker = AgentTracker::new();
            let brain_dir = default_ag_root().map(|r| r.join("brain"));
            let mut prev_connected: Option<bool> = None;
            loop {
                thread::sleep(Duration::from_millis(1250));

                let ov = combined_ag_overview(&worker_acp);
                if let Ok(mut g) = rt.lock() {
                    g.local_ag_connected = ov.connected;
                    if g.selected_ag_id.is_empty() {
                        if let Some(first) = ov.sessions.first() {
                            g.selected_ag_id = first.id.clone();
                        }
                    }
                    g.selected_ag_run_state = ov
                        .sessions
                        .iter()
                        .find(|s| s.id == g.selected_ag_id)
                        .map(|s| s.run_state.clone())
                        .unwrap_or_default();
                }
                if prev_connected != Some(ov.connected) {
                    prev_connected = Some(ov.connected);
                    let cp = api_chats_path(&sp_worker);
                    let providers = load_provider_statuses(&sp_worker, &cp, ov.connected);
                    push_to_ui(
                        &p2,
                        serde_json::json!({ "type": "agent_providers", "providers": providers }),
                    );
                }

                if ov.connected {
                    if let Some(ref bdir) = brain_dir {
                        let desktop_sessions: Vec<AgSessionSummary> = ov
                            .sessions
                            .iter()
                            .filter(|s| {
                                !is_acp_conversation_id(&s.id)
                                    && !worker_acp.is_session_running_in_acp(&s.id)
                            })
                            .cloned()
                            .collect();
                        let (alerts, cleared) = tracker.evaluate_antigravity_sessions(
                            &desktop_sessions,
                            bdir,
                            SystemTime::now(),
                        );
                        for cid in cleared {
                            push_to_ui(
                                &p2,
                                serde_json::json!({ "type": "agent_alert_clear", "conversation_id": cid }),
                            );
                        }
                        for alert in alerts {
                            push_to_ui(
                                &p2,
                                serde_json::json!({ "type": "agent_alert", "alert": alert }),
                            );
                        }
                    }
                }

                push_to_ui(&p2, serde_json::json!({ "type": "ag_overview", "overview": ov }));
                push_to_ui(
                    &p2,
                    serde_json::json!({
                        "type": "ext_agent_sessions",
                        "sessions": worker_broker.snapshot_active_sessions(),
                    }),
                );

                let (sel_id, sel_rs) = {
                    let g = rt.lock().unwrap();
                    (g.selected_ag_id.clone(), g.selected_ag_run_state.clone())
                };
                if !sel_id.is_empty() {
                    let th = combined_ag_thread(&worker_acp, &sel_id, &sel_rs);
                    push_to_ui(&p2, serde_json::json!({ "type": "ag_thread", "thread": th }));
                }
            }
        });
    }

    // Worker 4: 40 Hz Hysteresis Cursor Hit-Test, Stop Event Listener & Fullscreen Auto-Hide
    {
        let rt = Arc::clone(&runtime);
        let p2 = proxy.clone();
        let mut monitor_rect = real_bounds.monitor;

        thread::spawn(move || {
            let stop_event_name: Vec<u16> = "Local\\MetrolistDynamicIslandV2Stop\0"
                .encode_utf16()
                .collect();
            let stop_event_handle =
                unsafe { CreateEventW(None, true, false, PCWSTR(stop_event_name.as_ptr())).ok() };
            let mut last_ignore = true;
            let mut last_fs_hidden = false;
            let mut last_fg: isize = 0;
            let mut fs_tick: u32 = 0;

            loop {
                thread::sleep(Duration::from_millis(25));
                if let Some(h) = stop_event_handle {
                    if unsafe { WaitForSingleObject(h, 0) } == WAIT_OBJECT_0 {
                        let _ = p2.send_event(UserEvent::Shutdown);
                        break;
                    }
                }
                fs_tick = fs_tick.wrapping_add(1);
                if fs_tick % 80 == 0 {
                    monitor_rect = query_primary_monitor_bounds(Some(hwnd_raw), 1.0).monitor;
                }
                if fs_tick % 16 == 0 {
                    let fg = unsafe { GetForegroundWindow().0 as isize };
                    if fg != last_fg {
                        last_fg = fg;
                        if !last_fs_hidden {
                            let _ = p2.send_event(UserEvent::RaiseTopmost);
                        }
                    }
                }
                if fs_tick % 20 == 0 {
                    let fs_now = is_foreground_fullscreen(hwnd_raw, monitor_rect);
                    if fs_now != last_fs_hidden {
                        last_fs_hidden = fs_now;
                        let _ = p2.send_event(UserEvent::SetFullscreenHidden(fs_now));
                    }
                }
                if last_fs_hidden {
                    continue;
                }
                let Some((cx, cy)) = get_cursor_pos() else {
                    continue;
                };
                let (canvas, hit_dip, scale) = {
                    let g = rt.lock().unwrap();
                    (g.canvas, g.hit_dip, g.scale_factor)
                };
                let ignore = should_enable_click_through_hysteresis(
                    cx,
                    cy,
                    canvas,
                    hit_dip,
                    scale,
                    last_ignore,
                );
                if ignore != last_ignore {
                    last_ignore = ignore;
                    let _ = p2.send_event(UserEvent::SetClickThrough(ignore));
                }
            }
        });
    }

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;

        match event {
            Event::NewEvents(StartCause::Init) => {}
            Event::UserEvent(ue) => match ue {
                UserEvent::PushJson(json) => {
                    let script = format!("window.__islandPush && window.__islandPush({json});");
                    let _ = webview.evaluate_script(&script);
                }
                UserEvent::SetClickThrough(ignore) => {
                    let _ = window.set_ignore_cursor_events(ignore);
                }
                UserEvent::SetFullscreenHidden(hidden) => {
                    window.set_visible(!hidden);
                }
                UserEvent::SetExpandedInteractive(expanded) => {
                    // Flipping WS_EX_NOACTIVATE without synchronous SetForegroundWindow / webview.focus()
                    // allows native WebView2 <input> clicks while preventing cross-process COM deadlocks (AppHangB1).
                    set_hwnd_noactivate(hwnd_raw, !expanded);
                }
                UserEvent::RaiseTopmost => unsafe {
                    let _ = SetWindowPos(
                        HWND(hwnd_raw as *mut _),
                        Some(HWND_TOPMOST),
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
                    );
                },
                UserEvent::ApplyLayout(edge, style, rim) => {
                    let bounds = query_primary_monitor_bounds(Some(hwnd_raw), window.scale_factor());
                    let rect = compute_canvas_rect(edge, style, bounds);
                    window.set_inner_size(PhysicalSize::new(rect.w as u32, rect.h as u32));
                    window.set_outer_position(PhysicalPosition::new(rect.x, rect.y));
                    if let Ok(mut g) = runtime.lock() {
                        g.edge = edge;
                        g.style = style;
                        g.rim_preset = rim.clone();
                        g.canvas = rect;
                        g.scale_factor = bounds.scale_factor;
                    }
                    let msg = serde_json::json!({
                        "type": "layout",
                        "edge": edge.as_str(),
                        "style": style.as_str(),
                        "rim": rim,
                    });
                    if let Ok(s) = serde_json::to_string(&msg) {
                        let _ = webview.evaluate_script(&format!(
                            "window.__islandPush && window.__islandPush({s});"
                        ));
                    }
                }
                UserEvent::Shutdown => {
                    *control_flow = ControlFlow::Exit;
                }
            },
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                *control_flow = ControlFlow::Exit;
            }
            _ => {}
        }
    });
}
