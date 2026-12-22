use crate::smtc_audio::{
    focus_window_by_exe_preferring_title, process_image_path, send_ctrl_k_search_and_enter,
    window_title_matches_session,
};
use crate::winhttp::http_request;
use serde::{Deserialize, Serialize};
use std::ffi::{CStr, CString};
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write};
use std::net::TcpListener;
use std::os::raw::{c_char, c_int, c_void};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::ptr;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
use windows::Win32::System::Threading::CreateMutexW;

const SQLITE_OK: c_int = 0;
const SQLITE_ROW: c_int = 100;
const SQLITE_OPEN_READONLY: c_int = 0x0000_0001;

#[link(name = "winsqlite3", kind = "raw-dylib")]
extern "system" {
    fn sqlite3_open_v2(
        filename: *const c_char,
        pp_db: *mut *mut c_void,
        flags: c_int,
        z_vfs: *const c_char,
    ) -> c_int;
    fn sqlite3_busy_timeout(db: *mut c_void, ms: c_int) -> c_int;
    fn sqlite3_prepare_v2(
        db: *mut c_void,
        z_sql: *const c_char,
        n_byte: c_int,
        pp_stmt: *mut *mut c_void,
        pz_tail: *mut *const c_char,
    ) -> c_int;
    fn sqlite3_step(stmt: *mut c_void) -> c_int;
    fn sqlite3_column_text(stmt: *mut c_void, i_col: c_int) -> *const c_char;
    fn sqlite3_finalize(stmt: *mut c_void) -> c_int;
    fn sqlite3_close_v2(db: *mut c_void) -> c_int;
}

#[link(name = "bcrypt", kind = "raw-dylib")]
extern "system" {
    fn BCryptGenRandom(
        h_algorithm: *mut core::ffi::c_void,
        pb_buffer: *mut u8,
        cb_buffer: u32,
        dw_flags: u32,
    ) -> i32;
}

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct HubInfo {
    pub pid: u32,
    #[serde(rename = "httpPort")]
    pub http_port: u16,
    #[serde(rename = "httpsPort", default)]
    pub https_port: u16,
    #[serde(rename = "lsVersion", default)]
    pub ls_version: String,
    #[serde(rename = "csrfToken")]
    pub csrf_token: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct AgSessionSummary {
    pub id: String,
    pub title: String,
    pub run_state: String,
    pub update_time: String,
    pub project_id: String,
    #[serde(default)]
    pub has_pending_permission: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct AgOverview {
    pub connected: bool,
    pub ls_version: String,
    pub tokens_today: u64,
    pub active_model: String,
    #[serde(default)]
    pub available_models: Vec<String>,
    pub sessions: Vec<AgSessionSummary>,
    pub recent_project_ids: Vec<String>,
    pub error: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct AgMessage {
    /// "user" | "assistant"
    pub role: String,
    pub text: String,
    pub timestamp: String,
    pub via_island: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct AgThread {
    pub conversation_id: String,
    pub run_state: String,
    pub active_activity: String,
    pub model: String,
    pub messages: Vec<AgMessage>,
    #[serde(default)]
    pub pending_permission: Option<crate::agent_events::PendingPermission>,
    #[serde(default)]
    pub running_tasks: Vec<crate::agent_events::RunningTaskItem>,
    #[serde(default)]
    pub has_active_bg_task: bool,
}

pub fn default_ag_root() -> Option<PathBuf> {
    let home = std::env::var_os("USERPROFILE")?;
    Some(PathBuf::from(home).join(".gemini").join("antigravity"))
}

pub fn today_utc_date_prefix() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64;
    // Howard Hinnant civil-from-days algorithm
    let z = secs.div_euclid(86_400) + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u32;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    format!("{year:04}-{m:02}-{d:02}")
}

pub fn select_live_hub_with<F>(daemon_dir: &Path, is_live_ls_pid: F) -> Option<HubInfo>
where
    F: Fn(u32) -> bool,
{
    let entries = fs::read_dir(daemon_dir).ok()?;
    let mut candidates: Vec<(SystemTime, HubInfo)> = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let fname = entry.file_name().to_string_lossy().into_owned();
        if !fname.starts_with("hub_") || !fname.ends_with(".json") {
            continue;
        }
        let Ok(raw) = fs::read_to_string(&path) else {
            continue;
        };
        let Ok(hub) = serde_json::from_str::<HubInfo>(&raw) else {
            continue;
        };
        if hub.pid == 0 || hub.http_port == 0 || hub.csrf_token.trim().is_empty() {
            continue;
        }
        if !is_live_ls_pid(hub.pid) {
            continue;
        }
        let mtime = entry
            .metadata()
            .and_then(|m| m.modified())
            .unwrap_or(UNIX_EPOCH);
        candidates.push((mtime, hub));
    }
    candidates.sort_by(|a, b| b.0.cmp(&a.0));
    candidates.into_iter().next().map(|(_, h)| h)
}

pub fn discover_live_hub() -> Option<HubInfo> {
    let daemon_dir = default_ag_root()?.join("daemon");
    select_live_hub_with(&daemon_dir, |pid| {
        process_image_path(pid)
            .map(|img| img.to_ascii_lowercase().ends_with("language_server.exe"))
            .unwrap_or(false)
    })
}

fn extract_tag_inner<'a>(s: &'a str, open_tag: &str, close_tag: &str) -> Option<&'a str> {
    let start = s.find(open_tag)? + open_tag.len();
    let end = s[start..].find(close_tag)? + start;
    Some(s[start..end].trim())
}

fn strip_tag_block(s: &str, open_tag: &str, close_tag: &str) -> String {
    let mut cur = s.to_string();
    while let Some(start) = cur.find(open_tag) {
        if let Some(rel_end) = cur[start..].find(close_tag) {
            let end = start + rel_end + close_tag.len();
            cur.replace_range(start..end, "");
        } else {
            break;
        }
    }
    cur
}

fn clean_user_input_content(raw: &str) -> String {
    if let Some(req) = extract_tag_inner(raw, "<USER_REQUEST>", "</USER_REQUEST>") {
        return req.to_string();
    }
    let s = strip_tag_block(raw, "<CONTEXT_SUMMARY>", "</CONTEXT_SUMMARY>");
    let s = strip_tag_block(&s, "<ADDITIONAL_METADATA>", "</ADDITIONAL_METADATA>");
    let s = strip_tag_block(&s, "<USER_SETTINGS_CHANGE>", "</USER_SETTINGS_CHANGE>");
    s.trim().to_string()
}

fn extract_island_system_message(raw: &str) -> Option<String> {
    let body_slice = match raw.rfind("<SYSTEM_MESSAGE>") {
        Some(pos) => {
            let after_open = &raw[pos + "<SYSTEM_MESSAGE>".len()..];
            match after_open.find("</SYSTEM_MESSAGE>") {
                Some(end) => &after_open[..end],
                None => after_open,
            }
        }
        None => raw,
    };
    let trimmed = body_slice.trim();
    if !trimmed.starts_with("[Message] ") {
        return None;
    }
    let content_idx = trimmed.find(" content=")?;
    let header = &trimmed[..content_idx];
    let has_island_title =
        header.contains("title=\"Dynamic Island\"") || header.contains("title=Dynamic Island");
    let after = trimmed[content_idx + " content=".len()..].trim();
    if !has_island_title && !after.starts_with("[Dynamic Island]") {
        return None;
    }
    let cleaned = after
        .strip_prefix("[Dynamic Island]")
        .unwrap_or(after)
        .trim();
    if cleaned.is_empty() {
        None
    } else {
        Some(cleaned.to_string())
    }
}

fn unwrap_arg_string(v: &serde_json::Value) -> String {
    if let Some(s) = v.as_str() {
        let t = s.trim();
        if t.len() >= 2 && t.starts_with('"') && t.ends_with('"') {
            if let Ok(inner) = serde_json::from_str::<String>(t) {
                return inner.trim().to_string();
            }
        }
        return t.to_string();
    }
    if v.is_null() {
        String::new()
    } else {
        v.to_string()
    }
}

fn truncate_inline(s: &str, max_chars: usize) -> String {
    let flat = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= max_chars {
        flat
    } else {
        let short: String = flat.chars().take(max_chars.saturating_sub(1)).collect();
        format!("{short}…")
    }
}

fn remove_completed_bg_tasks_from_text(
    raw_c: &str,
    open_bg_tasks: &mut std::collections::HashSet<String>,
) {
    let mut rest = raw_c;
    while let Some(pos) = rest.find("Task id \"") {
        let after = &rest[pos + "Task id \"".len()..];
        if let Some(end_q) = after.find('"') {
            let tid = after[..end_q].trim();
            let tail = &after[end_q + 1..];
            if !tid.is_empty()
                && (tail.starts_with(" finished") || tail.starts_with(" was canceled"))
            {
                open_bg_tasks.remove(tid);
            }
            rest = tail;
        } else {
            break;
        }
    }
    let mut rest_kill = raw_c;
    while let Some(pos) = rest_kill.find("Task \"") {
        let after = &rest_kill[pos + "Task \"".len()..];
        if let Some(end_q) = after.find('"') {
            let tid = after[..end_q].trim();
            let tail = &after[end_q + 1..];
            if !tid.is_empty() && tail.starts_with(" cancelled") {
                open_bg_tasks.remove(tid);
            }
            rest_kill = tail;
        } else {
            break;
        }
    }
}

fn extract_created_subagent_id(raw_c: &str) -> Option<String> {
    let marker = "Created the following subagent:";
    let idx = raw_c.find(marker)?;
    let after = &raw_c[idx + marker.len()..];
    let key = "\"conversationId\"";
    let k_idx = after.find(key)?;
    let rest = &after[k_idx + key.len()..];
    let colon = rest.find(':')?;
    let val_part = rest[colon + 1..].trim_start();
    let inner = val_part.strip_prefix('"')?;
    let end_q = inner.find('"')?;
    let cid = inner[..end_q].trim();
    (!cid.is_empty()).then(|| cid.to_string())
}

fn extract_sent_message_recipient(raw_c: &str) -> Option<String> {
    let marker = "Message sent to \"";
    let idx = raw_c.find(marker)?;
    let after = &raw_c[idx + marker.len()..];
    let end_q = after.find('"')?;
    let cid = after[..end_q].trim();
    (!cid.is_empty()).then(|| cid.to_string())
}

fn apply_manage_subagents_list_output(
    raw_c: &str,
    known_roles: &mut std::collections::HashMap<String, String>,
    open_subagents: &mut Vec<(String, String)>,
) {
    if raw_c.contains("You have 0 active subagent(s)") || raw_c.contains("No active subagents") {
        open_subagents.clear();
        return;
    }
    let Some(marker_idx) = raw_c.find(" active subagent(s):") else {
        return;
    };
    let after = raw_c[marker_idx + " active subagent(s):".len()..].trim_start();
    if !after.starts_with('[') {
        return;
    }
    let slice = match after.rfind(']') {
        Some(end_b) => &after[..=end_b],
        None => return,
    };
    let Ok(arr) = serde_json::from_str::<Vec<serde_json::Value>>(slice) else {
        return;
    };
    open_subagents.clear();
    for item in arr {
        let cid = item
            .get("conversationId")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim();
        if cid.is_empty() {
            continue;
        }
        let role = item
            .get("role")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        if !role.is_empty() {
            known_roles.insert(cid.to_string(), role.clone());
        }
        let state = item
            .get("state")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        if matches!(
            state.as_str(),
            "running" | "working" | "resuming" | "starting" | "pending" | "in_progress"
        ) {
            let eff_role = if role.is_empty() {
                known_roles
                    .get(cid)
                    .cloned()
                    .unwrap_or_else(|| "Subagent".to_string())
            } else {
                role
            };
            open_subagents.push((cid.to_string(), eff_role));
        }
    }
}

fn upsert_open_subagent(open_subagents: &mut Vec<(String, String)>, cid: String, role: String) {
    if let Some(existing) = open_subagents.iter_mut().find(|(id, _)| id == &cid) {
        if !role.is_empty() && role != "Subagent" {
            existing.1 = role;
        }
    } else {
        open_subagents.push((cid, role));
    }
}

fn remove_completed_subagents_and_tasks_from_system_msg(
    raw_c: &str,
    open_bg_tasks: &mut std::collections::HashSet<String>,
    open_subagents: &mut Vec<(String, String)>,
) {
    remove_completed_bg_tasks_from_text(raw_c, open_bg_tasks);

    if raw_c.contains("All your subagents and background tasks have been stopped")
        || raw_c.contains("All your background tasks have been stopped")
    {
        open_bg_tasks.clear();
        if !raw_c.contains("Interrupted subagents are being resumed automatically") {
            open_subagents.clear();
        }
    }

    let mut rest = raw_c;
    while let Some(pos) = rest.find("sender=") {
        let after = &rest[pos + "sender=".len()..];
        let token_end = after
            .find(|c: char| c.is_whitespace() || c == '<' || c == '>')
            .unwrap_or(after.len());
        let sender = after[..token_end].trim_matches('"').trim();
        if !sender.is_empty() && sender != "system" && sender != "external" {
            open_bg_tasks.remove(sender);
            open_subagents.retain(|(id, _)| id != sender);
        }
        rest = &after[token_end..];
    }

    let mut rest_sub = raw_c;
    while let Some(pos) = rest_sub.find("Subagent ") {
        let after = &rest_sub[pos + "Subagent ".len()..];
        let token_end = after
            .find(|c: char| c.is_whitespace())
            .unwrap_or(after.len());
        let sub_id = after[..token_end].trim_matches('"').trim();
        let tail = &after[token_end..];
        if !sub_id.is_empty()
            && (tail.starts_with(" has gone idle")
                || tail.starts_with(" stopped")
                || tail.starts_with(" failed")
                || tail.starts_with(" finished"))
        {
            open_subagents.retain(|(id, _)| id != sub_id);
        }
        rest_sub = tail;
    }
}

pub fn parse_transcript_jsonl(
    conversation_id: &str,
    jsonl: &str,
    today_utc_prefix: &str,
) -> (AgThread, u64) {
    let (th, tok, _) = parse_transcript_jsonl_detailed(conversation_id, jsonl, today_utc_prefix);
    (th, tok)
}

fn parse_transcript_jsonl_detailed(
    conversation_id: &str,
    jsonl: &str,
    today_utc_prefix: &str,
) -> (AgThread, u64, Vec<String>) {
    use crate::agent_events::RunningTaskItem;

    let mut messages: Vec<AgMessage> = Vec::new();
    let mut tokens_today: u64 = 0;
    let mut latest_model = String::new();
    let mut active_activity = String::new();
    let mut latest_focus = String::new();
    let mut latest_in_progress_steps: Vec<RunningTaskItem> = Vec::new();
    let mut latest_tool_tasks: Vec<RunningTaskItem> = Vec::new();
    let mut last_step_had_daemon = false;
    let mut open_bg_tasks: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut known_subagent_roles: std::collections::HashMap<String, String> =
        std::collections::HashMap::new();
    let mut pending_invoked_roles: std::collections::VecDeque<String> =
        std::collections::VecDeque::new();
    let mut open_subagents: Vec<(String, String)> = Vec::new();

    for line in jsonl.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(val) = serde_json::from_str::<serde_json::Value>(trimmed) else {
            continue;
        };
        let step_type = val.get("type").and_then(|v| v.as_str()).unwrap_or("");
        let step_status = val.get("status").and_then(|v| v.as_str()).unwrap_or("");
        let created_at = val.get("created_at").and_then(|v| v.as_str()).unwrap_or("");

        if step_status == "CANCELED" {
            open_bg_tasks.clear();
            open_subagents.clear();
            pending_invoked_roles.clear();
            active_activity.clear();
            latest_tool_tasks.clear();
            latest_in_progress_steps.clear();
            continue;
        }

        if let Some(m) = val.get("model").and_then(|v| v.as_str()) {
            if !m.is_empty() {
                latest_model = m.to_string();
            }
        }

        if today_utc_prefix.is_empty() || created_at.starts_with(today_utc_prefix) {
            let inp = val.get("input_tokens").and_then(|v| v.as_u64()).unwrap_or(0);
            let out = val.get("output_tokens").and_then(|v| v.as_u64()).unwrap_or(0);
            tokens_today = tokens_today.saturating_add(inp).saturating_add(out);
        }

        match step_type {
            "USER_INPUT" => {
                last_step_had_daemon = false;
                if let Some(raw_c) = val.get("content").and_then(|v| v.as_str()) {
                    let text = clean_user_input_content(raw_c);
                    if !text.is_empty() {
                        messages.push(AgMessage {
                            role: "user".to_string(),
                            text,
                            timestamp: created_at.to_string(),
                            via_island: false,
                        });
                        active_activity.clear();
                        latest_focus.clear();
                        latest_tool_tasks.clear();
                        latest_in_progress_steps.clear();
                    }
                }
            }
            "SYSTEM_MESSAGE" => {
                if let Some(raw_c) = val.get("content").and_then(|v| v.as_str()) {
                    remove_completed_subagents_and_tasks_from_system_msg(
                        raw_c,
                        &mut open_bg_tasks,
                        &mut open_subagents,
                    );
                    if let Some(text) = extract_island_system_message(raw_c) {
                        messages.push(AgMessage {
                            role: "user".to_string(),
                            text,
                            timestamp: created_at.to_string(),
                            via_island: true,
                        });
                        active_activity.clear();
                        latest_focus.clear();
                        latest_tool_tasks.clear();
                    }
                }
            }
            "GENERIC" => {
                if let Some(raw_c) = val.get("content").and_then(|v| v.as_str()) {
                    remove_completed_bg_tasks_from_text(raw_c, &mut open_bg_tasks);
                    if let Some(sub_cid) = extract_created_subagent_id(raw_c) {
                        let role = pending_invoked_roles
                            .pop_front()
                            .filter(|r| !r.is_empty())
                            .or_else(|| known_subagent_roles.get(&sub_cid).cloned())
                            .unwrap_or_else(|| "Subagent".to_string());
                        known_subagent_roles.insert(sub_cid.clone(), role.clone());
                        upsert_open_subagent(&mut open_subagents, sub_cid, role);
                    } else if let Some(recipient_cid) = extract_sent_message_recipient(raw_c) {
                        if recipient_cid != conversation_id {
                            let role = known_subagent_roles
                                .get(&recipient_cid)
                                .cloned()
                                .unwrap_or_else(|| "Subagent".to_string());
                            upsert_open_subagent(&mut open_subagents, recipient_cid, role);
                        }
                    } else if raw_c.contains(" active subagent(s):")
                        || raw_c.contains("No active subagents")
                    {
                        apply_manage_subagents_list_output(
                            raw_c,
                            &mut known_subagent_roles,
                            &mut open_subagents,
                        );
                    }
                    if !last_step_had_daemon {
                        let marker = "Tool is running as a background task with task id: ";
                        if let Some(idx) = raw_c.find(marker) {
                            let tid = raw_c[idx + marker.len()..]
                                .lines()
                                .next()
                                .unwrap_or("")
                                .trim();
                            if !tid.is_empty() {
                                open_bg_tasks.insert(tid.to_string());
                            }
                        }
                    }
                }
            }
            "PLANNER_RESPONSE" => {
                last_step_had_daemon = false;
                if let Some(raw_c) = val.get("content").and_then(|v| v.as_str()) {
                    let text = raw_c.trim();
                    if !text.is_empty() {
                        messages.push(AgMessage {
                            role: "assistant".to_string(),
                            text: text.to_string(),
                            timestamp: created_at.to_string(),
                            via_island: false,
                        });
                        active_activity.clear();
                    }
                }
                latest_tool_tasks.clear();
                if let Some(calls) = val.get("tool_calls").and_then(|v| v.as_array()) {
                    let mut non_meta_names: Vec<&str> = Vec::new();
                    for c in calls {
                        let Some(name) = c.get("name").and_then(|n| n.as_str()) else {
                            continue;
                        };
                        let args = c.get("args");
                        match name {
                            "update_focus" => {
                                if let Some(fv) = args.and_then(|a| a.get("focus")) {
                                    let f = unwrap_arg_string(fv);
                                    if !f.is_empty() {
                                        latest_focus = f;
                                    }
                                }
                            }
                            "update_steps" => {
                                latest_in_progress_steps.clear();
                                let steps_val = args.and_then(|a| a.get("steps")).map(|sv| {
                                    if let Some(raw_s) = sv.as_str() {
                                        serde_json::from_str::<serde_json::Value>(raw_s)
                                            .unwrap_or_else(|_| sv.clone())
                                    } else {
                                        sv.clone()
                                    }
                                });
                                if let Some(arr) = steps_val.as_ref().and_then(|v| v.as_array()) {
                                    let total = arr.len();
                                    for (idx, st) in arr.iter().enumerate() {
                                        let status = st
                                            .get("status")
                                            .map(unwrap_arg_string)
                                            .unwrap_or_default();
                                        let title = st
                                            .get("title")
                                            .map(unwrap_arg_string)
                                            .unwrap_or_default();
                                        if status == "in_progress" && !title.is_empty() {
                                            latest_in_progress_steps.push(RunningTaskItem {
                                                kind: "step".to_string(),
                                                label: title,
                                                detail: format!("Step {}/{total}", idx + 1),
                                            });
                                        }
                                    }
                                }
                            }
                            "run_command" => {
                                let is_daemon = args
                                    .and_then(|a| a.get("IsDaemon"))
                                    .is_some_and(|v| {
                                        v.as_bool() == Some(true)
                                            || unwrap_arg_string(v).eq_ignore_ascii_case("true")
                                    });
                                if is_daemon {
                                    last_step_had_daemon = true;
                                }
                                non_meta_names.push(name);
                                let summary = args
                                    .and_then(|a| a.get("toolSummary"))
                                    .map(unwrap_arg_string)
                                    .unwrap_or_default();
                                let cmd = args
                                    .and_then(|a| a.get("CommandLine"))
                                    .map(unwrap_arg_string)
                                    .unwrap_or_default();
                                latest_tool_tasks.push(RunningTaskItem {
                                    kind: "command".to_string(),
                                    label: if !summary.is_empty() {
                                        summary
                                    } else {
                                        "Running command".to_string()
                                    },
                                    detail: truncate_inline(&cmd, 92),
                                });
                            }
                            "invoke_subagent" | "run_workflow" => {
                                non_meta_names.push(name);
                                let role = args
                                    .and_then(|a| {
                                        a.get("Role")
                                            .or_else(|| a.get("Description"))
                                            .or_else(|| a.get("TypeName"))
                                    })
                                    .map(unwrap_arg_string)
                                    .unwrap_or_default();
                                if name == "invoke_subagent" {
                                    pending_invoked_roles.push_back(role.clone());
                                }
                                latest_tool_tasks.push(RunningTaskItem {
                                    kind: "subagent".to_string(),
                                    label: if !role.is_empty() {
                                        format!("Subagent: {role}")
                                    } else {
                                        "Running subagent".to_string()
                                    },
                                    detail: "Working in background".to_string(),
                                });
                            }
                            "send_message" => {
                                non_meta_names.push(name);
                                let recipient = args
                                    .and_then(|a| a.get("Recipient"))
                                    .map(unwrap_arg_string)
                                    .unwrap_or_default();
                                let role = known_subagent_roles
                                    .get(&recipient)
                                    .cloned()
                                    .unwrap_or_default();
                                latest_tool_tasks.push(RunningTaskItem {
                                    kind: "subagent".to_string(),
                                    label: if !role.is_empty() {
                                        format!("Subagent: {role}")
                                    } else {
                                        "Waiting for subagent".to_string()
                                    },
                                    detail: "Working in background".to_string(),
                                });
                            }
                            "manage_subagents" => {
                                let action = args
                                    .and_then(|a| a.get("Action"))
                                    .map(unwrap_arg_string)
                                    .unwrap_or_default();
                                if action.eq_ignore_ascii_case("kill_all") {
                                    open_subagents.clear();
                                } else if action.eq_ignore_ascii_case("kill") {
                                    if let Some(ids_val) = args.and_then(|a| a.get("ConversationIds")) {
                                        let parsed_ids: Option<serde_json::Value> =
                                            if let Some(raw_s) = ids_val.as_str() {
                                                serde_json::from_str(raw_s).ok()
                                            } else {
                                                Some(ids_val.clone())
                                            };
                                        if let Some(arr) =
                                            parsed_ids.as_ref().and_then(|v| v.as_array())
                                        {
                                            for item in arr {
                                                let cid = unwrap_arg_string(item);
                                                if !cid.is_empty() {
                                                    open_subagents.retain(|(id, _)| id != &cid);
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                            "schedule" => {
                                let is_daemon = args
                                    .and_then(|a| a.get("IsDaemon"))
                                    .is_some_and(|v| {
                                        v.as_bool() == Some(true)
                                            || unwrap_arg_string(v).eq_ignore_ascii_case("true")
                                    });
                                if is_daemon {
                                    last_step_had_daemon = true;
                                }
                            }
                            "call_mcp_tool" => {
                                non_meta_names.push(name);
                                let srv = args
                                    .and_then(|a| a.get("ServerName"))
                                    .map(unwrap_arg_string)
                                    .unwrap_or_default();
                                let tname = args
                                    .and_then(|a| a.get("ToolName"))
                                    .map(unwrap_arg_string)
                                    .unwrap_or_else(|| "tool".to_string());
                                let label = if !srv.is_empty() {
                                    format!("MCP: {srv}/{tname}")
                                } else {
                                    format!("MCP: {tname}")
                                };
                                latest_tool_tasks.push(RunningTaskItem {
                                    kind: "tool".to_string(),
                                    label,
                                    detail: String::new(),
                                });
                            }
                            "read_file" | "write_file" | "edit_file" | "delete_file"
                            | "list_dir" | "grep_search" | "find_by_name" => {
                                non_meta_names.push(name);
                                let path = args
                                    .and_then(|a| {
                                        a.get("Path")
                                            .or_else(|| a.get("DirectoryPath"))
                                            .or_else(|| a.get("SearchPath"))
                                    })
                                    .map(unwrap_arg_string)
                                    .unwrap_or_default();
                                let short = Path::new(&path)
                                    .file_name()
                                    .map(|f| f.to_string_lossy().into_owned())
                                    .filter(|s| !s.is_empty())
                                    .unwrap_or_else(|| name.to_string());
                                let verb = if name.starts_with("read") || name == "list_dir" {
                                    "Reading"
                                } else if name.contains("search") || name.contains("find") {
                                    "Searching"
                                } else {
                                    "Editing"
                                };
                                latest_tool_tasks.push(RunningTaskItem {
                                    kind: "tool".to_string(),
                                    label: format!("{verb} {short}"),
                                    detail: truncate_inline(&path, 84),
                                });
                            }
                            "search_web" => {
                                non_meta_names.push(name);
                                let q = args
                                    .and_then(|a| a.get("query"))
                                    .map(unwrap_arg_string)
                                    .unwrap_or_default();
                                latest_tool_tasks.push(RunningTaskItem {
                                    kind: "tool".to_string(),
                                    label: "Searching web".to_string(),
                                    detail: truncate_inline(&q, 84),
                                });
                            }
                            "ask_question" => {}
                            other => {
                                non_meta_names.push(other);
                                latest_tool_tasks.push(RunningTaskItem {
                                    kind: "tool".to_string(),
                                    label: format!("Tool: {other}"),
                                    detail: String::new(),
                                });
                            }
                        }
                    }

                    if !latest_focus.is_empty() {
                        active_activity = latest_focus.clone();
                    } else if !non_meta_names.is_empty() {
                        active_activity = format!("Running tool: {}", non_meta_names.join(", "));
                    }
                }
            }
            _ => {}
        }
    }

    if messages.len() > 60 {
        let drop_count = messages.len() - 60;
        messages.drain(0..drop_count);
    }

    let mut running_tasks = Vec::new();
    for (_, role) in &open_subagents {
        let lbl = if role.is_empty() || role == "Subagent" {
            "Waiting for subagent".to_string()
        } else {
            format!("Subagent: {role}")
        };
        if running_tasks.len() < 5
            && !latest_tool_tasks
                .iter()
                .any(|t| t.kind == "subagent" && t.label == lbl)
        {
            running_tasks.push(RunningTaskItem {
                kind: "subagent".to_string(),
                label: lbl,
                detail: "Waiting for subagent".to_string(),
            });
        }
    }
    for t in latest_tool_tasks
        .into_iter()
        .chain(latest_in_progress_steps.into_iter())
    {
        if running_tasks.len() < 5 {
            running_tasks.push(t);
        }
    }

    let has_active_bg_task = !open_bg_tasks.is_empty() || !open_subagents.is_empty();
    if has_active_bg_task && active_activity.is_empty() {
        if !open_subagents.is_empty() {
            active_activity = if open_subagents.len() == 1 {
                let (_, ref role) = open_subagents[0];
                if role.is_empty() || role == "Subagent" {
                    "Waiting for subagent...".to_string()
                } else {
                    format!("Waiting for subagent: {role}")
                }
            } else {
                format!("Waiting for {} subagents...", open_subagents.len())
            };
        } else {
            active_activity = if !latest_focus.is_empty() {
                latest_focus
            } else {
                "Running background task...".to_string()
            };
        }
    }

    let active_subagent_ids: Vec<String> = open_subagents.into_iter().map(|(id, _)| id).collect();

    (
        AgThread {
            conversation_id: conversation_id.to_string(),
            run_state: String::new(),
            active_activity,
            model: latest_model,
            messages,
            pending_permission: None,
            running_tasks,
            has_active_bg_task,
        },
        tokens_today,
        active_subagent_ids,
    )
}

fn read_tail_utf8(path: &Path, max_bytes: u64) -> Option<String> {
    let mut f = File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    let mut buf = Vec::new();
    if len > max_bytes {
        f.seek(SeekFrom::End(-(max_bytes as i64))).ok()?;
        f.read_to_end(&mut buf).ok()?;
        // Advance past partial first line
        if let Some(pos) = buf.iter().position(|&b| b == b'\n') {
            buf.drain(0..=pos);
        }
    } else {
        f.read_to_end(&mut buf).ok()?;
    }
    Some(String::from_utf8_lossy(&buf).into_owned())
}

const DEFAULT_CURATED_MODELS: &[&str] = &[
    "gemini-4-neon-xhigh",
    "gemini-4-neon-high",
    "gemini-4-carbon-high",
    "gemini-helium-xhigh",
    "gemini-4-hydrogen-tiered-high",
    "claude-opus-5-5-high",
    "claude-sonnet-5-5-high",
    "gemini-pro-orchestrator",
];

fn aggregate_brain_tokens_today(
    brain_dir: &Path,
    today_utc_prefix: &str,
) -> (u64, String, Vec<String>) {
    let mut models: Vec<String> = DEFAULT_CURATED_MODELS
        .iter()
        .map(|s| (*s).to_string())
        .collect();
    let Ok(entries) = fs::read_dir(brain_dir) else {
        return (0, String::new(), models);
    };
    let mut total_tokens: u64 = 0;
    let mut newest_model = String::new();
    let mut newest_mtime = UNIX_EPOCH;

    for entry in entries.flatten() {
        let transcript = entry
            .path()
            .join(".system_generated")
            .join("logs")
            .join("transcript.jsonl");
        let Ok(meta) = transcript.metadata() else {
            continue;
        };
        let mtime = meta.modified().unwrap_or(UNIX_EPOCH);
        // Only inspect transcripts modified within the last 36 hours
        if let Ok(age) = SystemTime::now().duration_since(mtime) {
            if age.as_secs() > 36 * 3600 {
                continue;
            }
        }
        let Some(tail) = read_tail_utf8(&transcript, 512 * 1024) else {
            continue;
        };
        let (t, tok) = parse_transcript_jsonl("", &tail, today_utc_prefix);
        total_tokens = total_tokens.saturating_add(tok);
        if !t.model.is_empty() {
            if !models.contains(&t.model) {
                models.push(t.model.clone());
            }
            if mtime >= newest_mtime {
                newest_mtime = mtime;
                newest_model = t.model;
            }
        }
    }
    (total_tokens, newest_model, models)
}

pub fn is_valid_conversation_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 96
        && !id.starts_with('-')
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn is_transcript_or_subagents_fresh(
    conv_dir: &Path,
    transcript: &Path,
    subagent_ids: &[String],
    now: SystemTime,
) -> bool {
    const MAX_ACTIVE_AGE: Duration = Duration::from_secs(1800);
    let file_is_fresh = |p: &Path| -> bool {
        fs::metadata(p)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|m| now.duration_since(m).ok())
            .is_none_or(|age| age <= MAX_ACTIVE_AGE)
    };
    if file_is_fresh(transcript) {
        return true;
    }
    if let Some(brain_dir) = conv_dir.parent() {
        for sub_id in subagent_ids {
            let child_tp = brain_dir
                .join(sub_id)
                .join(".system_generated")
                .join("logs")
                .join("transcript.jsonl");
            if child_tp.is_file() && file_is_fresh(&child_tp) {
                return true;
            }
        }
    }
    false
}

fn conversation_has_fresh_bg_task(conv_dir: &Path, now: SystemTime) -> bool {
    let transcript = conv_dir
        .join(".system_generated")
        .join("logs")
        .join("transcript.jsonl");
    if !transcript.is_file() {
        return false;
    }
    let Some(tail) = read_tail_utf8(&transcript, 384 * 1024) else {
        return false;
    };
    let cid = conv_dir
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let (th, _, sub_ids) = parse_transcript_jsonl_detailed(&cid, &tail, "9999-99-99");
    th.has_active_bg_task && is_transcript_or_subagents_fresh(conv_dir, &transcript, &sub_ids, now)
}

pub fn list_conversations_from_endpoint(
    base_http_url: &str,
    csrf_token: &str,
    brain_dir: &Path,
    today_utc_prefix: &str,
) -> Result<AgOverview, String> {
    let url = format!(
        "{}/product.v1.ConversationService/ListConversations",
        base_http_url.trim_end_matches('/')
    );
    let body = serde_json::to_vec(&serde_json::json!({
        "pageSize": 25,
        "includeArchived": false
    }))
    .map_err(|e| e.to_string())?;
    let headers = [
        ("Content-Type", "application/json"),
        ("Connect-Protocol-Version", "1"),
        ("x-antigravity-csrf-token", csrf_token),
    ];
    let resp = http_request("POST", &url, &headers, Some(&body), 3500)?;
    if !(200..300).contains(&resp.status) {
        return Err(format!("ConversationService HTTP {}", resp.status));
    }
    let val: serde_json::Value = serde_json::from_str(&resp.body).map_err(|e| e.to_string())?;

    let mut sessions = Vec::new();
    let mut recent_project_ids: Vec<String> = Vec::new();

    if let Some(arr) = val.get("conversations").and_then(|v| v.as_array()) {
        for item in arr {
            let id = item
                .get("id")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            if id.is_empty() {
                continue;
            }
            let ann_title = item
                .get("annotations")
                .and_then(|a| a.get("title"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            let state_obj = item.get("state");
            let summary = state_obj
                .and_then(|s| s.get("summary"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            let title = if !ann_title.is_empty() {
                ann_title.to_string()
            } else if !summary.is_empty() {
                summary.to_string()
            } else {
                format!("Session {}", &id[..id.len().min(8)])
            };
            let mut run_state = state_obj
                .and_then(|s| s.get("runState"))
                .and_then(|v| v.as_str())
                .unwrap_or("RUN_STATE_IDLE")
                .to_string();
            if run_state != "RUN_STATE_RUNNING"
                && conversation_has_fresh_bg_task(&brain_dir.join(&id), SystemTime::now())
            {
                run_state = "RUN_STATE_RUNNING".to_string();
            }
            let update_time = state_obj
                .and_then(|s| s.get("updateTime"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let project_id = item
                .get("metadata")
                .and_then(|m| m.get("projectId"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();

            if !project_id.is_empty() && !recent_project_ids.contains(&project_id) {
                recent_project_ids.push(project_id.clone());
            }

            let has_pending_permission = run_state == "RUN_STATE_RUNNING"
                && crate::agent_events::inspect_conversation_pending_permission(
                    &brain_dir.join(&id),
                    SystemTime::now(),
                )
                .is_some();

            sessions.push(AgSessionSummary {
                id,
                title,
                run_state,
                update_time,
                project_id,
                has_pending_permission,
            });
        }
    }

    let (tokens_today, active_model, available_models) =
        aggregate_brain_tokens_today(brain_dir, today_utc_prefix);

    Ok(AgOverview {
        connected: true,
        ls_version: String::new(),
        tokens_today,
        active_model,
        available_models,
        sessions,
        recent_project_ids,
        error: String::new(),
    })
}

pub fn create_conversation_at_endpoint(
    base_http_url: &str,
    csrf_token: &str,
    prompt: &str,
    model: &str,
    project_id: Option<&str>,
) -> Result<String, String> {
    let clean_prompt = prompt.trim();
    if clean_prompt.is_empty() {
        return Err("Initial prompt cannot be empty".to_string());
    }
    let url = format!(
        "{}/product.v1.ConversationService/CreateConversation",
        base_http_url.trim_end_matches('/')
    );
    let chosen_model = if model.trim().is_empty() {
        "flash"
    } else {
        model.trim()
    };
    let mut payload = serde_json::json!({
        "model": chosen_model,
        "prompt": [{ "text": clean_prompt }]
    });
    if let Some(pid) = project_id.map(str::trim).filter(|s| !s.is_empty()) {
        payload["projectId"] = serde_json::json!(pid);
    }

    let body = serde_json::to_vec(&payload).map_err(|e| e.to_string())?;
    let headers = [
        ("Content-Type", "application/json"),
        ("Connect-Protocol-Version", "1"),
        ("x-antigravity-csrf-token", csrf_token),
    ];
    let resp = http_request("POST", &url, &headers, Some(&body), 6000)?;
    if !(200..300).contains(&resp.status) {
        return Err(format!(
            "CreateConversation HTTP {}: {}",
            resp.status, resp.body
        ));
    }
    let val: serde_json::Value = serde_json::from_str(&resp.body).map_err(|e| e.to_string())?;
    val.get("conversation")
        .and_then(|c| c.get("id"))
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .ok_or_else(|| "New conversation ID was not returned".to_string())
}

fn read_annotation_title(annotations_dir: &Path, cid: &str) -> Option<String> {
    let p = annotations_dir.join(format!("{cid}.pbtxt"));
    let raw = fs::read_to_string(p).ok()?;
    let idx = raw.find("title:\"")?;
    let after = &raw[idx + "title:\"".len()..];
    let mut out = String::new();
    let mut escaped = false;
    for ch in after.chars() {
        if escaped {
            out.push(ch);
            escaped = false;
        } else if ch == '\\' {
            escaped = true;
        } else if ch == '"' {
            break;
        } else {
            out.push(ch);
        }
    }
    let clean = out.trim();
    (!clean.is_empty()).then(|| clean.to_string())
}

fn sqlite_col_utf8(stmt: *mut c_void, col: c_int) -> String {
    unsafe {
        let ptr = sqlite3_column_text(stmt, col);
        if ptr.is_null() {
            String::new()
        } else {
            CStr::from_ptr(ptr).to_string_lossy().into_owned()
        }
    }
}

pub fn list_conversations_from_sqlite_db(
    ag_root: &Path,
    today_utc_prefix: &str,
) -> Result<AgOverview, String> {
    let db_path = ag_root.join("conversation_summaries.db");
    if !db_path.is_file() {
        return Err("Antigravity conversation database not found".to_string());
    }
    let c_path = CString::new(db_path.to_string_lossy().into_owned())
        .map_err(|_| "Invalid SQLite path".to_string())?;
    let sql = CString::new(
        "SELECT conversation_id, title, preview, last_modified_time, project_id \
         FROM conversation_summaries \
         WHERE app_data_dir = 'antigravity' \
           AND parent_conversation_id = '' \
           AND nesting_depth = 0 \
           AND killed = 0 \
         ORDER BY last_modified_time DESC \
         LIMIT 25",
    )
    .unwrap();

    let mut sessions = Vec::new();
    let mut recent_project_ids = Vec::new();
    let annotations_dir = ag_root.join("annotations");
    let brain_dir = ag_root.join("brain");

    unsafe {
        let mut db: *mut c_void = ptr::null_mut();
        if sqlite3_open_v2(
            c_path.as_ptr(),
            &mut db,
            SQLITE_OPEN_READONLY,
            ptr::null(),
        ) != SQLITE_OK
        {
            if !db.is_null() {
                let _ = sqlite3_close_v2(db);
            }
            return Err("Failed to open conversation_summaries.db".to_string());
        }
        let _ = sqlite3_busy_timeout(db, 400);

        let mut stmt: *mut c_void = ptr::null_mut();
        let rc = sqlite3_prepare_v2(db, sql.as_ptr(), -1, &mut stmt, ptr::null_mut());
        if rc == SQLITE_OK && !stmt.is_null() {
            while sqlite3_step(stmt) == SQLITE_ROW {
                let id = sqlite_col_utf8(stmt, 0);
                if id.is_empty() {
                    continue;
                }
                let db_title = sqlite_col_utf8(stmt, 1);
                let preview = sqlite_col_utf8(stmt, 2);
                let update_time = sqlite_col_utf8(stmt, 3);
                let project_id = sqlite_col_utf8(stmt, 4).trim().to_string();

                let title = read_annotation_title(&annotations_dir, &id)
                    .or_else(|| {
                        let t = db_title.trim();
                        (!t.is_empty()).then(|| t.to_string())
                    })
                    .or_else(|| {
                        let p = preview.trim();
                        (!p.is_empty()).then(|| p.chars().take(48).collect())
                    })
                    .unwrap_or_else(|| format!("Session {}", &id[..id.len().min(8)]));

                if !project_id.is_empty()
                    && project_id != "outside-of-project"
                    && project_id != "default-cli-project"
                    && !recent_project_ids.contains(&project_id)
                {
                    recent_project_ids.push(project_id.clone());
                }

                let conv_dir = brain_dir.join(&id);
                let is_running = conversation_has_fresh_bg_task(&conv_dir, SystemTime::now());
                let has_pending_permission = is_running
                    && crate::agent_events::inspect_conversation_pending_permission(
                        &conv_dir,
                        SystemTime::now(),
                    )
                    .is_some();

                sessions.push(AgSessionSummary {
                    id,
                    title,
                    run_state: if is_running {
                        "RUN_STATE_RUNNING".to_string()
                    } else {
                        "RUN_STATE_IDLE".to_string()
                    },
                    update_time,
                    project_id,
                    has_pending_permission,
                });
            }
            let _ = sqlite3_finalize(stmt);
        }
        let _ = sqlite3_close_v2(db);
    }

    let (tokens_today, active_model, available_models) =
        aggregate_brain_tokens_today(&brain_dir, today_utc_prefix);

    Ok(AgOverview {
        connected: true,
        ls_version: "agy-sqlite".to_string(),
        tokens_today,
        active_model,
        available_models,
        sessions,
        recent_project_ids,
        error: String::new(),
    })
}

pub fn list_conversations_and_stats() -> AgOverview {
    let today = today_utc_date_prefix();
    let ag_root_opt = default_ag_root();
    let brain_dir = ag_root_opt
        .as_ref()
        .map(|r| r.join("brain"))
        .unwrap_or_default();

    if let Some(hub) = discover_live_hub() {
        let base_url = format!("http://127.0.0.1:{}", hub.http_port);
        if let Ok(mut ov) =
            list_conversations_from_endpoint(&base_url, &hub.csrf_token, &brain_dir, &today)
        {
            ov.ls_version = hub.ls_version;
            return ov;
        }
    }

    // Offline fallback: read the exact same Desktop sessions directly from conversation_summaries.db
    // so Dynamic Island stays 100% synced even when Antigravity.exe Desktop is closed!
    if let Some(ref ag_root) = ag_root_opt {
        if let Ok(ov) = list_conversations_from_sqlite_db(ag_root, &today) {
            return ov;
        }
    }

    AgOverview {
        connected: false,
        error: "Antigravity is not running".to_string(),
        ..Default::default()
    }
}

pub fn read_conversation_thread(conversation_id: &str, run_state_hint: &str) -> AgThread {
    if !is_valid_conversation_id(conversation_id) {
        return AgThread::default();
    }
    let Some(ag_root) = default_ag_root() else {
        return AgThread::default();
    };
    let conv_dir = ag_root.join("brain").join(conversation_id);
    let transcript = conv_dir
        .join(".system_generated")
        .join("logs")
        .join("transcript.jsonl");
    let Some(tail) = read_tail_utf8(&transcript, 384 * 1024) else {
        return AgThread {
            conversation_id: conversation_id.to_string(),
            run_state: run_state_hint.to_string(),
            ..Default::default()
        };
    };
    let today = today_utc_date_prefix();
    let (mut thread, _, sub_ids) = parse_transcript_jsonl_detailed(conversation_id, &tail, &today);
    let bg_still_fresh = thread.has_active_bg_task
        && is_transcript_or_subagents_fresh(&conv_dir, &transcript, &sub_ids, SystemTime::now());
    thread.run_state = if run_state_hint == "RUN_STATE_RUNNING" || bg_still_fresh {
        "RUN_STATE_RUNNING".to_string()
    } else {
        run_state_hint.to_string()
    };
    if thread.run_state != "RUN_STATE_RUNNING" {
        thread.active_activity.clear();
        thread.pending_permission = None;
        thread.running_tasks.clear();
    } else {
        thread.pending_permission = crate::agent_events::inspect_conversation_pending_permission(
            &conv_dir,
            SystemTime::now(),
        );
        if let Some(ref perm) = thread.pending_permission {
            thread.active_activity = if perm.kind == "input" {
                format!("Waiting for response: {}", perm.title)
            } else {
                format!("Waiting for approval: {}", perm.title)
            };
        } else if thread.active_activity.is_empty() {
            thread.active_activity = "Antigravity is thinking...".to_string();
        }
    }
    thread
}

fn resolve_language_server_exe(hub_pid: u32) -> Option<PathBuf> {
    if let Some(p) = process_image_path(hub_pid) {
        let pb = PathBuf::from(p);
        if pb.is_file() {
            return Some(pb);
        }
    }
    let local_app = std::env::var_os("LOCALAPPDATA")?;
    let fallback = PathBuf::from(local_app)
        .join("Programs")
        .join("antigravity")
        .join("resources")
        .join("bin")
        .join("language_server.exe");
    fallback.is_file().then_some(fallback)
}

pub fn is_valid_model_id(m: &str) -> bool {
    !m.is_empty()
        && m.len() <= 80
        && !m.starts_with('-')
        && m.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct SidecarBridgeState {
    port: u16,
    token: String,
    pid: u32,
}

fn generate_csprng_hex_token() -> String {
    let mut bytes = [0u8; 24];
    let status = unsafe {
        BCryptGenRandom(
            core::ptr::null_mut(),
            bytes.as_mut_ptr(),
            bytes.len() as u32,
            0x0000_0002, // BCRYPT_USE_SYSTEM_PREFERRED_RNG
        )
    };
    if status != 0 {
        // Fallback mixing PID and nanosecond clock only if RNG returns non-zero NTSTATUS
        let ns = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let pid = std::process::id() as u128;
        let mixed = ns ^ (pid << 64) ^ 0xA5A5_5A5A_F0F0_0F0Fu128;
        bytes[..16].copy_from_slice(&mixed.to_le_bytes());
    }
    let mut out = String::with_capacity(48);
    for b in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

pub fn merge_sidecar_into_config_json(
    existing_raw: &str,
    sidecar_id: &str,
) -> Result<String, String> {
    let trimmed = existing_raw.trim();
    let mut root: serde_json::Value = if trimmed.is_empty() {
        serde_json::json!({})
    } else {
        serde_json::from_str(trimmed).map_err(|e| format!("config.json corrupt: {e}"))?
    };
    let Some(obj) = root.as_object_mut() else {
        return Err("config.json root must be a JSON object".to_string());
    };
    let sidecars = obj
        .entry("sidecars".to_string())
        .or_insert_with(|| serde_json::json!({}));
    let Some(sc_map) = sidecars.as_object_mut() else {
        return Err("config.json sidecars field must be an object".to_string());
    };
    let entry = sc_map
        .entry(sidecar_id.to_string())
        .or_insert_with(|| serde_json::json!({}));
    if let Some(e_obj) = entry.as_object_mut() {
        e_obj.insert("enabled".to_string(), serde_json::json!(true));
    } else {
        *entry = serde_json::json!({ "enabled": true });
    }
    serde_json::to_string_pretty(&root).map_err(|e| e.to_string())
}

/// Ensures the official Antigravity Global Sidecar (`~/.gemini/config/sidecars/dynamic-island/sidecar.json`)
/// is registered using a dedicated `metrolist-island-sidecar.exe` binary copy (so `metrolist-island-sync.exe`
/// never confuses the sidecar process with the GUI overlay) and enabled in `~/.gemini/config/config.json`.
pub fn ensure_antigravity_sidecar_registered(island_exe: &Path) -> Result<(), String> {
    let sidecar_exe = island_exe
        .parent()
        .map(|d| d.join("metrolist-island-sidecar.exe"))
        .unwrap_or_else(|| island_exe.to_path_buf());
    if sidecar_exe != island_exe && island_exe.is_file() {
        let src_len = island_exe.metadata().map(|m| m.len()).unwrap_or(0);
        let dst_len = sidecar_exe.metadata().map(|m| m.len()).unwrap_or(u64::MAX);
        if src_len != dst_len {
            let _ = fs::copy(island_exe, &sidecar_exe);
        }
    }
    let effective_exe = if sidecar_exe.is_file() {
        &sidecar_exe
    } else {
        island_exe
    };

    let home = std::env::var_os("USERPROFILE")
        .ok_or_else(|| "USERPROFILE tidak ditemukan".to_string())?;
    let cfg_root = PathBuf::from(home).join(".gemini").join("config");
    let sc_dir = cfg_root.join("sidecars").join("dynamic-island");
    fs::create_dir_all(&sc_dir).map_err(|e| e.to_string())?;

    let exe_norm = effective_exe.to_string_lossy().replace('\\', "/");
    let desired_sc = serde_json::to_string_pretty(&serde_json::json!({
        "display_name": "Dynamic Island Antigravity Bridge",
        "description": "Official Dynamic Island sidecar bridge for replying to chats and switching models.",
        "command": exe_norm,
        "args": ["--sidecar-bridge"],
        "restart_policy": "always"
    }))
    .map_err(|e| e.to_string())?;

    let sc_json_path = sc_dir.join("sidecar.json");
    let existing_sc = fs::read_to_string(&sc_json_path).unwrap_or_default();
    if existing_sc.trim() != desired_sc.trim() {
        fs::write(&sc_json_path, &desired_sc).map_err(|e| e.to_string())?;
    }

    let cfg_path = cfg_root.join("config.json");
    let existing_cfg = fs::read_to_string(&cfg_path).unwrap_or_default();
    let already_enabled = serde_json::from_str::<serde_json::Value>(&existing_cfg)
        .ok()
        .and_then(|v| {
            v.get("sidecars")
                .and_then(|s| s.get("dynamic-island"))
                .and_then(|d| d.get("enabled"))
                .and_then(|b| b.as_bool())
        })
        .unwrap_or(false);

    if !already_enabled {
        let bak_path = cfg_root.join("config.json.island.bak");
        if cfg_path.is_file() && !bak_path.exists() {
            let _ = fs::copy(&cfg_path, &bak_path);
        }
        let updated = merge_sidecar_into_config_json(&existing_cfg, "dynamic-island")?;
        let tmp = cfg_root.join("config.json.island.tmp");
        fs::write(&tmp, &updated).map_err(|e| e.to_string())?;
        fs::rename(&tmp, &cfg_path).map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub fn handle_sidecar_bridge_http_once<F>(
    raw_http_req: &str,
    expected_token: &str,
    exec_agentapi: F,
) -> (u16, String)
where
    F: FnOnce(&[String]) -> Result<(), String>,
{
    let (head, body) = match raw_http_req.split_once("\r\n\r\n") {
        Some((h, b)) => (h, b),
        None => return (400, r#"{"ok":false,"error":"Malformed HTTP request"}"#.to_string()),
    };

    let mut lines = head.lines();
    let req_line = lines.next().unwrap_or("");
    let path = req_line.split_whitespace().nth(1).unwrap_or("/");

    let mut has_origin = false;
    let mut provided_token = "";
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            let kl = k.trim().to_ascii_lowercase();
            if kl == "origin" {
                has_origin = true;
            } else if kl == "x-island-bridge-token" {
                provided_token = v.trim();
            }
        }
    }

    if has_origin {
        return (
            403,
            r#"{"ok":false,"error":"Browser Origin requests forbidden"}"#.to_string(),
        );
    }
    if expected_token.is_empty()
        || !constant_time_eq(provided_token.as_bytes(), expected_token.as_bytes())
    {
        return (
            401,
            r#"{"ok":false,"error":"Unauthorized sidecar bridge token"}"#.to_string(),
        );
    }

    if path == "/health" {
        return (200, r#"{"ok":true,"status":"ready"}"#.to_string());
    }

    let Ok(val) = serde_json::from_str::<serde_json::Value>(body.trim()) else {
        return (400, r#"{"ok":false,"error":"Invalid JSON payload"}"#.to_string());
    };
    let cid = val
        .get("conversation_id")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    if !is_valid_conversation_id(cid) {
        return (
            400,
            r#"{"ok":false,"error":"Invalid conversation ID"}"#.to_string(),
        );
    }
    let text = val
        .get("text")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    if text.is_empty() {
        return (
            400,
            r#"{"ok":false,"error":"Message cannot be empty"}"#.to_string(),
        );
    }
    let model_opt = val
        .get("model")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|m| is_valid_model_id(m));

    let mut args = vec![
        "agentapi".to_string(),
        "send-message".to_string(),
        "--as-user".to_string(),
    ];
    if let Some(m) = model_opt {
        args.push(format!("--model={m}"));
    }
    args.push(cid.to_string());
    args.push(text.to_string());

    match exec_agentapi(&args) {
        Ok(()) => (200, r#"{"ok":true}"#.to_string()),
        Err(e) => (
            500,
            serde_json::json!({ "ok": false, "error": e }).to_string(),
        ),
    }
}

/// Runs inside Antigravity's official Sidecar process (`metrolist-dynamic-island.exe --sidecar-bridge`),
/// inheriting Antigravity's sanctioned sidecar environment for `agentapi send-message --as-user`.
pub fn run_sidecar_bridge(island_dir: &Path) {
    let mutex_name: Vec<u16> = "Local\\MetrolistDynamicIslandV2SidecarBridgeMutex\0"
        .encode_utf16()
        .collect();
    let _guard = unsafe {
        let h = CreateMutexW(None, false, PCWSTR(mutex_name.as_ptr()));
        if GetLastError() == ERROR_ALREADY_EXISTS {
            return;
        }
        h
    };

    let Ok(listener) = TcpListener::bind(("127.0.0.1", 0)) else {
        return;
    };
    let Ok(addr) = listener.local_addr() else {
        return;
    };
    let token = generate_csprng_hex_token();
    let info = SidecarBridgeState {
        port: addr.port(),
        token: token.clone(),
        pid: std::process::id(),
    };
    let bridge_file = island_dir.join("sidecar-bridge.json");
    let tmp_file = island_dir.join("sidecar-bridge.json.tmp");
    if let Ok(serialized) = serde_json::to_string_pretty(&info) {
        if fs::write(&tmp_file, serialized).is_ok() {
            let _ = fs::rename(&tmp_file, &bridge_file);
        }
    }

    for stream in listener.incoming().flatten() {
        let _ = stream.set_read_timeout(Some(Duration::from_millis(2500)));
        let _ = stream.set_write_timeout(Some(Duration::from_millis(2500)));
        let mut s = stream;
        let mut buf = Vec::with_capacity(4096);
        let mut chunk = [0u8; 2048];
        let mut header_end = None;
        let mut content_len = 0usize;

        loop {
            match s.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => {
                    buf.extend_from_slice(&chunk[..n]);
                    if header_end.is_none() {
                        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            let hend = pos + 4;
                            header_end = Some(hend);
                            let head_str = String::from_utf8_lossy(&buf[..hend]);
                            for line in head_str.lines() {
                                if let Some(rest) =
                                    line.to_ascii_lowercase().strip_prefix("content-length:")
                                {
                                    content_len = rest.trim().parse::<usize>().unwrap_or(0);
                                }
                            }
                        }
                    }
                    if let Some(hend) = header_end {
                        if buf.len() >= hend + content_len || buf.len() > 256 * 1024 {
                            break;
                        }
                    }
                }
                Err(_) => break,
            }
        }

        let raw_req = String::from_utf8_lossy(&buf);
        let (status, resp_body) =
            handle_sidecar_bridge_http_once(&raw_req, &token, |argv| {
                let ls_exe = discover_live_hub()
                    .and_then(|h| resolve_language_server_exe(h.pid))
                    .or_else(|| resolve_language_server_exe(0))
                    .ok_or_else(|| "language_server.exe was not found".to_string())?;
                // Inherit official Sidecar environment variables directly without overwriting them!
                let out = Command::new(ls_exe)
                    .args(argv)
                    .creation_flags(CREATE_NO_WINDOW)
                    .output()
                    .map_err(|e| format!("Failed to invoke agentapi: {e}"))?;
                if !out.status.success() {
                    let stderr = String::from_utf8_lossy(&out.stderr);
                    let stdout = String::from_utf8_lossy(&out.stdout);
                    return Err(format!("{stderr}{stdout}").trim().to_string());
                }
                Ok(())
            });

        let reason = match status {
            200 => "OK",
            400 => "Bad Request",
            401 => "Unauthorized",
            403 => "Forbidden",
            _ => "Internal Server Error",
        };
        let wire = format!(
            "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{}",
            resp_body.len(),
            resp_body
        );
        let _ = s.write_all(wire.as_bytes());
        let _ = s.flush();
    }
}

pub fn send_reply(
    conversation_id: &str,
    text: &str,
    model: Option<&str>,
    island_dir: &Path,
) -> Result<(), String> {
    if !is_valid_conversation_id(conversation_id) {
        return Err("Invalid conversation ID".to_string());
    }
    let clean = text.trim();
    if clean.is_empty() {
        return Err("Message cannot be empty".to_string());
    }
    if discover_live_hub().is_none() {
        return Err("Antigravity is not running".to_string());
    }
    if let Ok(cur_exe) = std::env::current_exe() {
        let _ = ensure_antigravity_sidecar_registered(&cur_exe);
    }

    let bridge_file = island_dir.join("sidecar-bridge.json");
    let mut payload = serde_json::json!({
        "conversation_id": conversation_id,
        "text": clean,
    });
    if let Some(m) = model.map(str::trim).filter(|m| is_valid_model_id(m)) {
        payload["model"] = serde_json::json!(m);
    }
    let body_bytes = serde_json::to_vec(&payload).map_err(|e| e.to_string())?;

    // Wait up to ~4.5s if Antigravity is hot-starting the sidecar bridge for the first time
    let mut last_err = "Connecting to Antigravity Sidecar Bridge...".to_string();
    for attempt in 0..13 {
        if let Ok(raw) = fs::read_to_string(&bridge_file) {
            if let Ok(state) = serde_json::from_str::<SidecarBridgeState>(&raw) {
                if state.port > 0 && !state.token.is_empty() {
                    let url = format!("http://127.0.0.1:{}/send", state.port);
                    let headers = [
                        ("Content-Type", "application/json"),
                        ("X-Island-Bridge-Token", state.token.as_str()),
                    ];
                    match http_request("POST", &url, &headers, Some(&body_bytes), 15_000) {
                        Ok(resp) if (200..300).contains(&resp.status) => return Ok(()),
                        Ok(resp) => {
                            let msg = serde_json::from_str::<serde_json::Value>(&resp.body)
                                .ok()
                                .and_then(|v| {
                                    v.get("error").and_then(|e| e.as_str()).map(str::to_string)
                                })
                                .unwrap_or(resp.body);
                            return Err(format!("Gagal mengirim balasan: {msg}"));
                        }
                        Err(conn_err) => {
                            last_err = format!("Sidecar Bridge belum siap ({conn_err})");
                        }
                    }
                }
            }
        }
        if attempt < 12 {
            std::thread::sleep(Duration::from_millis(350));
        }
    }
    Err(last_err)
}

pub fn create_conversation(
    prompt: &str,
    model: &str,
    project_id: Option<&str>,
) -> Result<String, String> {
    let hub = discover_live_hub().ok_or_else(|| "Antigravity is not running".to_string())?;
    let base_url = format!("http://127.0.0.1:{}", hub.http_port);
    create_conversation_at_endpoint(&base_url, &hub.csrf_token, prompt, model, project_id)
}

pub fn focus_antigravity() -> Result<(), String> {
    open_antigravity_conversation("", "")
}

pub fn open_antigravity_conversation(conversation_id: &str, title_hint: &str) -> Result<(), String> {
    let cid = conversation_id.trim();
    let cleaned_hint = title_hint
        .trim()
        .trim_start_matches("● ")
        .trim_end_matches(" (Approval needed)")
        .trim();
    let is_placeholder = cleaned_hint.is_empty()
        || cleaned_hint == "Loading sessions..."
        || cleaned_hint == "New Headless Session"
        || cleaned_hint.starts_with("No sessions yet")
        || cleaned_hint.starts_with("Session ");

    let mut target_title = if is_placeholder {
        String::new()
    } else {
        cleaned_hint.to_string()
    };

    if target_title.is_empty() && !cid.is_empty() && !cid.starts_with("acp:") {
        if let Some(ag_root) = default_ag_root() {
            if let Some(ann) = read_annotation_title(&ag_root.join("annotations"), cid) {
                target_title = ann;
            }
        }
        if target_title.is_empty() {
            let th = read_conversation_thread(cid, "");
            if let Some(first_user) = th.messages.iter().find(|m| m.role == "user") {
                if let Some(line) = first_user.text.lines().map(str::trim).find(|l| !l.is_empty()) {
                    target_title = line.chars().take(44).collect();
                }
            }
        }
    }

    let fallback = std::env::var_os("LOCALAPPDATA").map(|la| {
        PathBuf::from(la)
            .join("Programs")
            .join("antigravity")
            .join("Antigravity.exe")
    });

    let (mut hwnd, mut cur_title, freshly_spawned) =
        focus_window_by_exe_preferring_title("antigravity.exe", &target_title, fallback.as_deref())?;

    if target_title.is_empty() {
        return Ok(());
    }

    if !freshly_spawned && hwnd != 0 && window_title_matches_session(&cur_title, &target_title) {
        return Ok(());
    }

    if freshly_spawned || hwnd == 0 {
        for _ in 0..34 {
            std::thread::sleep(Duration::from_millis(140));
            if let Ok((h, t, _)) =
                focus_window_by_exe_preferring_title("antigravity.exe", &target_title, None)
            {
                if h != 0 && !t.is_empty() {
                    hwnd = h;
                    cur_title = t;
                    break;
                }
            }
        }
        if hwnd == 0 {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(450));
        if window_title_matches_session(&cur_title, &target_title) {
            return Ok(());
        }
    }

    let query: String = target_title.chars().take(48).collect();
    let _ = send_ctrl_k_search_and_enter("antigravity.exe", query.trim());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread;
    use std::time::Duration;

    #[test]
    fn test_selects_only_live_language_server_hub() {
        let dir = std::env::temp_dir().join(format!("ag_hub_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        fs::write(
            dir.join("hub_65427.json"),
            r#"{"pid":11336,"httpsPort":65426,"httpPort":65427,"lsVersion":"2.34.0","csrfToken":"dead-tok"}"#,
        )
        .unwrap();

        fs::write(
            dir.join("hub_55459.json"),
            r#"{"pid":2992,"httpsPort":55458,"httpPort":55459,"lsVersion":"2.41.3","csrfToken":"old-live"}"#,
        )
        .unwrap();
        thread::sleep(Duration::from_millis(25));

        fs::write(
            dir.join("hub_62653.json"),
            r#"{"pid":25632,"httpsPort":62652,"httpPort":62653,"lsVersion":"2.41.3","csrfToken":"fresh-live"}"#,
        )
        .unwrap();

        let selected = select_live_hub_with(&dir, |pid| pid == 2992 || pid == 25632)
            .expect("Expected live hub");
        assert_eq!(selected.pid, 25632);
        assert_eq!(selected.http_port, 62653);
        assert_eq!(selected.csrf_token, "fresh-live");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_transcript_extracts_clean_user_island_and_assistant_turns() {
        let sample = concat!(
            r#"{"step_index":1,"source":"USER","type":"USER_INPUT","status":"DONE","created_at":"2026-12-19T01:00:00Z","content":"<CONTEXT_SUMMARY>old</CONTEXT_SUMMARY><USER_REQUEST>\nbuatkan fitur dynamic island rust\n</USER_REQUEST>\n<ADDITIONAL_METADATA>\ntime\n</ADDITIONAL_METADATA>"}"#, "\n",
            r#"{"step_index":2,"source":"MODEL","type":"PLANNER_RESPONSE","status":"DONE","created_at":"2026-12-19T01:00:05Z","model":"gemini-4-carbon-high","input_tokens":1200,"output_tokens":300,"content":"Siap, saya sedang memeriksa kode Anda."}"#, "\n",
            r#"{"step_index":3,"source":"SYSTEM","type":"SYSTEM_MESSAGE","status":"DONE","created_at":"2026-12-19T01:01:00Z","content":"The following is a <SYSTEM_MESSAGE> not actually sent by the user.\n\n<SYSTEM_MESSAGE>\n[Message] timestamp=2026-12-19T01:01:00Z sender=system priority=MESSAGE_PRIORITY_HIGH content=Subagent abc has gone idle.\n</SYSTEM_MESSAGE>"}"#, "\n",
            r#"{"step_index":4,"source":"SYSTEM","type":"SYSTEM_MESSAGE","status":"DONE","created_at":"2026-12-19T01:02:00Z","content":"The following is a <SYSTEM_MESSAGE> not actually sent by the user.\n\n<SYSTEM_MESSAGE>\n[Message] timestamp=2026-12-19T01:02:00Z sender=external title=\"Dynamic Island\" priority=MESSAGE_PRIORITY_HIGH content=[Dynamic Island] tambahkan posisi kiri kanan juga\n</SYSTEM_MESSAGE>"}"#, "\n",
            r#"{"step_index":5,"source":"MODEL","type":"PLANNER_RESPONSE","status":"DONE","created_at":"2026-12-19T01:02:04Z","model":"gemini-4-carbon-high","input_tokens":2000,"output_tokens":500,"tool_calls":[{"id":"c1","name":"run_command"}]}"#, "\n"
        );

        let (thread, tokens_today) = parse_transcript_jsonl("conv-1", sample, "2026-12-19");
        assert_eq!(tokens_today, 4000);
        assert_eq!(thread.model, "gemini-4-carbon-high");
        assert_eq!(thread.messages.len(), 3);

        assert_eq!(thread.messages[0].role, "user");
        assert_eq!(thread.messages[0].text, "buatkan fitur dynamic island rust");
        assert!(!thread.messages[0].via_island);

        assert_eq!(thread.messages[1].role, "assistant");
        assert_eq!(
            thread.messages[1].text,
            "Siap, saya sedang memeriksa kode Anda."
        );

        assert_eq!(thread.messages[2].role, "user");
        assert!(thread.messages[2].via_island);
        assert_eq!(thread.messages[2].text, "tambahkan posisi kiri kanan juga");

        assert!(
            thread.active_activity.contains("run_command"),
            "Expected active tool status, got: {}",
            thread.active_activity
        );
    }

    fn read_full_http_req(stream: &mut std::net::TcpStream) -> String {
        let mut buf = Vec::new();
        let mut chunk = [0u8; 2048];
        let mut expected_total: Option<usize> = None;
        loop {
            let n = stream.read(&mut chunk).unwrap_or(0);
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&chunk[..n]);
            if expected_total.is_none() {
                if let Some(hdr_end) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                    let body_start = hdr_end + 4;
                    let hdr_str = String::from_utf8_lossy(&buf[..hdr_end]).to_ascii_lowercase();
                    let cl = hdr_str
                        .lines()
                        .find_map(|l| l.strip_prefix("content-length:"))
                        .and_then(|v| v.trim().parse::<usize>().ok())
                        .unwrap_or(0);
                    expected_total = Some(body_start + cl);
                }
            }
            if let Some(tot) = expected_total {
                if buf.len() >= tot {
                    break;
                }
            }
        }
        String::from_utf8_lossy(&buf).into_owned()
    }

    #[test]
    fn test_conversation_service_list_and_create_passes_csrf_and_project_id() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let base_url = format!("http://127.0.0.1:{port}");

        let server = thread::spawn(move || {
            let (mut s1, _) = listener.accept().unwrap();
            let req1 = read_full_http_req(&mut s1);
            let lower1 = req1.to_ascii_lowercase();
            assert!(req1.contains("POST /product.v1.ConversationService/ListConversations"));
            assert!(lower1.contains("connect-protocol-version: 1"));
            assert!(lower1.contains("x-antigravity-csrf-token: ag-csrf-123"));

            let list_body = r#"{"conversations":[{"id":"c-100","metadata":{"projectId":"proj-metrolist"},"annotations":{"title":"Rombak Metrolist"},"state":{"summary":"Rust Island","runState":"RUN_STATE_RUNNING","updateTime":"2026-12-19T02:00:00Z"}}]}"#;
            let resp1 = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                list_body.len(),
                list_body
            );
            s1.write_all(resp1.as_bytes()).unwrap();

            let (mut s2, _) = listener.accept().unwrap();
            let req2 = read_full_http_req(&mut s2);
            assert!(req2.contains("POST /product.v1.ConversationService/CreateConversation"));
            assert!(req2.contains(r#""projectId":"proj-metrolist""#));
            assert!(req2.contains(r#""Halo dari Dynamic Island""#));

            let create_body = r#"{"conversation":{"id":"c-200"}}"#;
            let resp2 = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                create_body.len(),
                create_body
            );
            s2.write_all(resp2.as_bytes()).unwrap();
        });

        let brain_dir = std::env::temp_dir().join(format!("ag_brain_test_{}", std::process::id()));
        let logs_dir = brain_dir.join("c-100").join(".system_generated").join("logs");
        fs::create_dir_all(&logs_dir).unwrap();
        fs::write(
            logs_dir.join("transcript.jsonl"),
            r#"{"step_index":1,"source":"MODEL","type":"PLANNER_RESPONSE","status":"DONE","created_at":"2026-12-19T02:00:00Z","model":"gemini-4-carbon-high","input_tokens":500,"output_tokens":150,"content":"Halo"}"#,
        )
        .unwrap();

        let overview = list_conversations_from_endpoint(
            &base_url,
            "ag-csrf-123",
            &brain_dir,
            "2026-12-19",
        )
        .expect("list_conversations should succeed");
        assert!(overview.connected);
        assert_eq!(overview.tokens_today, 650);
        assert_eq!(overview.sessions.len(), 1);
        assert_eq!(overview.sessions[0].title, "Rombak Metrolist");
        assert_eq!(overview.sessions[0].project_id, "proj-metrolist");
        assert_eq!(
            overview.recent_project_ids,
            vec!["proj-metrolist".to_string()]
        );

        let new_id = create_conversation_at_endpoint(
            &base_url,
            "ag-csrf-123",
            "Halo dari Dynamic Island",
            "flash",
            Some("proj-metrolist"),
        )
        .expect("create_conversation should succeed");
        assert_eq!(new_id, "c-200");

        server.join().unwrap();
        let _ = fs::remove_dir_all(&brain_dir);
    }

    #[test]
    fn test_rejects_quoted_dynamic_island_system_message_and_leading_dash_id() {
        assert!(!is_valid_conversation_id("--help"));
        assert!(!is_valid_conversation_id("-rf"));
        assert!(is_valid_conversation_id("2dc01bed-3be7-4e68-bce3-1f9808ac5ad5"));

        // Internal subagent notification mentioning title="Dynamic Island" in body must NOT become a user chat bubble!
        let quoted_subagent = r#"{"step_index":10,"source":"SYSTEM","type":"SYSTEM_MESSAGE","status":"DONE","created_at":"2026-12-19T03:00:00Z","content":"The following is a <SYSTEM_MESSAGE> not actually sent by the user.\n\n<SYSTEM_MESSAGE>\n[Message] timestamp=2026-12-19T03:00:00Z sender=4efd459f priority=MESSAGE_PRIORITY_HIGH content=Reviewer checked title=\"Dynamic Island\" and content=foo in src/antigravity.rs\n</SYSTEM_MESSAGE>"}"#;
        let (th, _) = parse_transcript_jsonl("conv-2", quoted_subagent, "2026-12-19");
        assert!(
            th.messages.is_empty(),
            "Subagent message quoting Dynamic Island must not render as a user bubble: {:?}",
            th.messages
        );
    }

    #[test]
    fn test_sidecar_bridge_auth_and_model_forwarding_and_config_merge() {
        // 1. Config merge preserves swarm/swarm_board and userSettings while enabling dynamic-island sidecar
        let orig = r#"{"plugins":{"swarm":{"enabled":true}},"sidecars":{"swarm/swarm_board":{"projectId":"p-1"}},"userSettings":{"foo":1}}"#;
        let merged = merge_sidecar_into_config_json(orig, "dynamic-island").unwrap();
        let parsed: serde_json::Value = serde_json::from_str(&merged).unwrap();
        assert_eq!(parsed["sidecars"]["dynamic-island"]["enabled"], true);
        assert_eq!(parsed["sidecars"]["swarm/swarm_board"]["projectId"], "p-1");
        assert_eq!(parsed["userSettings"]["foo"], 1);

        // 2. Rejects Origin header (browser CSRF defense)
        let csrf_req = "POST /send HTTP/1.1\r\nHost: 127.0.0.1\r\nOrigin: http://evil.example\r\nX-Island-Bridge-Token: secret-123\r\nContent-Length: 2\r\n\r\n{}";
        let (st_csrf, _) = handle_sidecar_bridge_http_once(csrf_req, "secret-123", |_| Ok(()));
        assert_eq!(st_csrf, 403);

        // 3. Rejects wrong token
        let bad_tok_req = "POST /send HTTP/1.1\r\nHost: 127.0.0.1\r\nX-Island-Bridge-Token: wrong\r\nContent-Length: 2\r\n\r\n{}";
        let (st_tok, _) = handle_sidecar_bridge_http_once(bad_tok_req, "secret-123", |_| Ok(()));
        assert_eq!(st_tok, 401);

        // 4. Forwards --as-user --model=<chosen> and exact text without shell mangling
        let body = r#"{"conversation_id":"2dc01bed-3be7-4e68-bce3-1f9808ac5ad5","text":"Cek a & b \"kutip\"","model":"claude-opus-5-5-high"}"#;
        let valid_req = format!(
            "POST /send HTTP/1.1\r\nHost: 127.0.0.1\r\nX-Island-Bridge-Token: secret-123\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
            body.len(),
            body
        );
        let mut captured: Vec<String> = Vec::new();
        let (st_ok, resp_json) = handle_sidecar_bridge_http_once(&valid_req, "secret-123", |args| {
            captured = args.to_vec();
            Ok(())
        });
        assert_eq!(st_ok, 200, "Expected 200 OK, got {st_ok}: {resp_json}");
        assert_eq!(
            captured,
            vec![
                "agentapi",
                "send-message",
                "--as-user",
                "--model=claude-opus-5-5-high",
                "2dc01bed-3be7-4e68-bce3-1f9808ac5ad5",
                "Cek a & b \"kutip\"",
            ]
        );
    }

    #[test]
    fn test_transcript_extracts_live_running_tasks_focus_and_steps() {
        let sample = concat!(
            r#"{"step_index":1,"source":"USER","type":"USER_INPUT","created_at":"2026-12-19T06:00:00Z","content":"Build and test project"}"#, "\n",
            r#"{"step_index":2,"source":"MODEL","type":"PLANNER_RESPONSE","created_at":"2026-12-19T06:00:03Z","tool_calls":[{"name":"update_focus","args":{"focus":"\"Compiling release binary\""}},{"name":"update_steps","args":{"steps":[{"status":"done","title":"Run unit tests"},{"status":"in_progress","title":"Build release binary"},{"status":"pending","title":"Deploy live"}]}},{"name":"run_command","args":{"CommandLine":"\"cargo build --release\"","toolSummary":"\"Build release binary\""}}]}"#, "\n"
        );
        let (thread, _) = parse_transcript_jsonl("conv-tasks", sample, "2026-12-19");
        assert!(
            thread.active_activity.contains("Compiling release binary"),
            "Expected focus phrase in active_activity, got: {}",
            thread.active_activity
        );
        assert!(
            thread
                .running_tasks
                .iter()
                .any(|t| t.kind == "command" && t.label.contains("Build release binary")),
            "Expected active run_command in running_tasks, got: {:?}",
            thread.running_tasks
        );
        assert!(
            thread
                .running_tasks
                .iter()
                .any(|t| t.kind == "step" && t.detail.contains("2/3")),
            "Expected in_progress step with progress ratio in running_tasks, got: {:?}",
            thread.running_tasks
        );
    }

    #[test]
    fn test_intermediate_chat_message_stays_visible_and_loading_continues_during_bg_task() {
        let now_iso = "2026-12-19T07:30:00Z";
        let mid_work = format!(
            concat!(
                r#"{{"step_index":1,"source":"USER","type":"USER_INPUT","created_at":"{0}","content":"Compile release and deploy"}}"#, "\n",
                r#"{{"step_index":2,"source":"MODEL","type":"PLANNER_RESPONSE","created_at":"{0}","tool_calls":[{{"name":"run_command","args":{{"CommandLine":"\"cargo build --release\"","toolSummary":"\"Build release\""}}}}]}}"#, "\n",
                r#"{{"step_index":3,"source":"MODEL","type":"GENERIC","created_at":"{0}","content":"Tool is running as a background task with task id: conv-bg/task-10\nLog output:\nCompiling..."}}"#, "\n",
                r#"{{"step_index":4,"source":"MODEL","type":"PLANNER_RESPONSE","created_at":"{0}","content":"Sedang mengompilasi binary release di background, mohon tunggu sebentar."}}"#, "\n"
            ),
            now_iso
        );
        let (th_mid, _) = parse_transcript_jsonl("conv-bg", &mid_work, "2026-12-19");
        assert_eq!(th_mid.messages.len(), 2);
        assert_eq!(
            th_mid.messages[1].text,
            "Sedang mengompilasi binary release di background, mohon tunggu sebentar."
        );
        assert!(
            th_mid.has_active_bg_task,
            "Session waiting on non-daemon background task must remain marked active so loading continues below sent message"
        );

        // Once task-10 finishes and a daemon (IsDaemon: true) is launched + final reply sent, has_active_bg_task becomes false
        let finished = format!(
            concat!(
                "{1}",
                r#"{{"step_index":5,"source":"SYSTEM","type":"SYSTEM_MESSAGE","created_at":"{0}","content":"<SYSTEM_MESSAGE>\nTask id \"conv-bg/task-10\" finished with result:\nFinished release\n</SYSTEM_MESSAGE>"}}"#, "\n",
                r#"{{"step_index":6,"source":"MODEL","type":"PLANNER_RESPONSE","created_at":"{0}","tool_calls":[{{"name":"run_command","args":{{"CommandLine":"\"daemon.exe\"","IsDaemon":"true","toolSummary":"\"Start daemon\""}}}}]}}"#, "\n",
                r#"{{"step_index":7,"source":"MODEL","type":"GENERIC","created_at":"{0}","content":"Tool is running as a background task with task id: conv-bg/task-11"}}"#, "\n",
                r#"{{"step_index":8,"source":"MODEL","type":"PLANNER_RESPONSE","created_at":"{0}","content":"Selesai dipasang live!"}}"#, "\n"
            ),
            now_iso, mid_work
        );
        let (th_done, _) = parse_transcript_jsonl("conv-bg", &finished, "2026-12-19");
        assert_eq!(th_done.messages.len(), 3);
        assert!(
            !th_done.has_active_bg_task,
            "Finished background task + IsDaemon=true task must not keep session stuck loading"
        );
    }

    #[test]
    fn test_waiting_for_subagent_via_invoke_and_send_message_marks_session_working() {
        let brain = std::env::temp_dir().join(format!(
            "ag_subagent_wait_{}_{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let parent_id = "d4fa1156-asta-parent";
        let sub_id = "6fff3f76-asta-sub";
        let parent_logs = brain.join(parent_id).join(".system_generated").join("logs");
        let sub_logs = brain.join(sub_id).join(".system_generated").join("logs");
        fs::create_dir_all(&parent_logs).unwrap();
        fs::create_dir_all(&sub_logs).unwrap();
        let tp = parent_logs.join("transcript.jsonl");
        fs::write(&sub_logs.join("transcript.jsonl"), "{}\n").unwrap();

        // Phase 1: invoke_subagent -> Created the following subagent -> parent emits text-only status and waits
        let phase1 = concat!(
            r#"{"step_index":1,"source":"USER","type":"USER_INPUT","status":"DONE","created_at":"2026-12-19T12:10:00Z","content":"Tambahkan OAuth multi-provider ke Asta"}"#, "\n",
            r#"{"step_index":2,"source":"MODEL","type":"PLANNER_RESPONSE","status":"DONE","created_at":"2026-12-19T12:10:05Z","tool_calls":[{"name":"invoke_subagent","args":{"Role":"\"Task A OAuth & Wire Adapter Implementer\"","TypeName":"\"self\""}}]}"#, "\n",
            r#"{"step_index":3,"source":"MODEL","type":"GENERIC","status":"DONE","created_at":"2026-12-19T12:10:06Z","content":"Created At: 2026-12-19T19:10:06+07:00\nCompleted At: 2026-12-19T19:10:06+07:00\nCreated the following subagent:\n{\n  \"conversationId\": \"6fff3f76-asta-sub\",\n  \"logAbsoluteUri\": \"file:///tmp/transcript.jsonl\"\n}"}"#, "\n",
            r#"{"step_index":4,"source":"MODEL","type":"PLANNER_RESPONSE","status":"DONE","created_at":"2026-12-19T12:10:07Z","content":"Subagen sedang mengerjakan modul OAuth."}"#, "\n"
        );
        fs::write(&tp, phase1).unwrap();
        assert!(
            conversation_has_fresh_bg_task(&brain.join(parent_id), SystemTime::now()),
            "Session waiting on newly invoked subagent must be treated as working (RUN_STATE_RUNNING)"
        );
        let (th1, _) = parse_transcript_jsonl(parent_id, phase1, "2026-12-19");
        assert!(th1.has_active_bg_task);
        assert!(th1.active_activity.contains("Waiting for subagent"));
        assert!(th1.running_tasks.iter().any(|t| t.kind == "subagent"));

        // Phase 2: Subagent replies -> parent sends follow-up via send_message -> parent waits again (exact ASTA screenshot!)
        let phase2 = format!(
            concat!(
                "{0}",
                r#"{{"step_index":5,"source":"SYSTEM","type":"SYSTEM_MESSAGE","status":"DONE","created_at":"2026-12-19T12:17:14Z","content":"<SYSTEM_MESSAGE>\n[Message] timestamp=2026-12-19T12:17:14Z sender=6fff3f76-asta-sub priority=MESSAGE_PRIORITY_HIGH content=Initial OAuth adapter implemented.\n</SYSTEM_MESSAGE>"}}"#, "\n",
                r#"{{"step_index":6,"source":"MODEL","type":"PLANNER_RESPONSE","status":"DONE","created_at":"2026-12-19T12:25:13Z","tool_calls":[{{"name":"send_message","args":{{"Recipient":"\"6fff3f76-asta-sub\"","Message":"\"Fix 7 review findings\""}}}}]}}"#, "\n",
                r#"{{"step_index":7,"source":"MODEL","type":"GENERIC","status":"DONE","created_at":"2026-12-19T12:25:37Z","content":"Created At: 2026-12-19T19:25:37+07:00\nCompleted At: 2026-12-19T19:25:38+07:00\nMessage sent to \"6fff3f76-asta-sub\"."}}"#, "\n",
                r#"{{"step_index":8,"source":"MODEL","type":"PLANNER_RESPONSE","status":"DONE","created_at":"2026-12-19T12:25:38Z","content":"Audit kode menemukan detail protokol penting. Saya sedang menerapkan perbaikan."}}"#, "\n"
            ),
            phase1
        );
        fs::write(&tp, &phase2).unwrap();
        assert!(
            conversation_has_fresh_bg_task(&brain.join(parent_id), SystemTime::now()),
            "Session waiting on subagent after send_message must stay RUN_STATE_RUNNING (blinking green dot)"
        );
        let (th2, _) = parse_transcript_jsonl(parent_id, &phase2, "2026-12-19");
        assert!(th2.has_active_bg_task);
        assert!(
            th2.active_activity
                .contains("Task A OAuth & Wire Adapter Implementer"),
            "Expected remembered subagent role in waiting activity, got: {}",
            th2.active_activity
        );

        // Phase 3: Subagent replies and parent finishes final turn -> no longer working!
        let phase3 = format!(
            concat!(
                "{0}",
                r#"{{"step_index":9,"source":"SYSTEM","type":"SYSTEM_MESSAGE","status":"DONE","created_at":"2026-12-19T12:31:17Z","content":"<SYSTEM_MESSAGE>\n[Message] timestamp=2026-12-19T12:31:17Z sender=6fff3f76-asta-sub priority=MESSAGE_PRIORITY_HIGH content=All 7 findings fixed.\n</SYSTEM_MESSAGE>"}}"#, "\n",
                r#"{{"step_index":10,"source":"MODEL","type":"PLANNER_RESPONSE","status":"DONE","created_at":"2026-12-19T12:31:25Z","content":"Semua modul OAuth sudah selesai dan lulus 60/60 unit test."}}"#, "\n"
            ),
            phase2
        );
        fs::write(&tp, &phase3).unwrap();
        assert!(
            !conversation_has_fresh_bg_task(&brain.join(parent_id), SystemTime::now()),
            "Completed subagent + final parent reply must return to RUN_STATE_IDLE"
        );

        let _ = fs::remove_dir_all(&brain);
    }
}
