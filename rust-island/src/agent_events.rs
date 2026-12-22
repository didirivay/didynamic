use crate::antigravity::AgSessionSummary;
use crate::smtc_audio::{
    focus_window_by_exe, focus_window_by_exe_preferring_title, window_title_matches_session,
};
use crate::winhttp::http_request;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, SyncSender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const PERMISSION_WAIT_THRESHOLD: Duration = Duration::from_millis(3200);
pub const AGENT_HOOK_PORT: u16 = 47823;
static HOOK_REQ_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct RunningTaskItem {
    /// "command" | "tool" | "step" | "subagent" | "api"
    pub kind: String,
    pub label: String,
    pub detail: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct ExternalChatMsg {
    pub role: String,
    pub text: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct ExternalAgentLiveSession {
    pub session_key: String,
    pub agent: String,
    pub title: String,
    pub working: bool,
    pub activity: String,
    pub running_tasks: Vec<RunningTaskItem>,
    pub last_message: String,
    #[serde(default)]
    pub messages: Vec<ExternalChatMsg>,
    pub updated_ms: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct PendingPermission {
    pub step_index: u64,
    /// "permission" | "input"
    pub kind: String,
    pub tool_name: String,
    pub title: String,
    pub command_or_detail: String,
    #[serde(default)]
    pub options: Vec<String>,
    #[serde(default)]
    pub target_scope: String,
    #[serde(default)]
    pub request_id: String,
    #[serde(default)]
    pub interactive_hook: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AgentAlert {
    pub id: String,
    pub agent: String,
    /// "permission" | "input" | "done"
    pub kind: String,
    pub title: String,
    pub detail: String,
    pub conversation_id: String,
    #[serde(default)]
    pub interactive_hook: bool,
    #[serde(default)]
    pub pending_permission: Option<PendingPermission>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentHookOutcome {
    Show(AgentAlert),
    ClearSession(String),
    Ignore,
}

#[derive(Default)]
pub struct AgentTracker {
    seeded: bool,
    last_states: HashMap<String, String>,
    pending_step_since: HashMap<String, (u64, SystemTime)>,
    emitted_ids: HashMap<String, SystemTime>,
    active_alert_by_session: HashMap<String, String>,
}

fn read_tail_utf8(path: &Path, max_bytes: u64) -> Option<String> {
    let mut f = File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    let mut buf = Vec::new();
    if len > max_bytes {
        f.seek(SeekFrom::End(-(max_bytes as i64))).ok()?;
        f.read_to_end(&mut buf).ok()?;
        if let Some(pos) = buf.iter().position(|&b| b == b'\n') {
            buf.drain(0..=pos);
        }
    } else {
        f.read_to_end(&mut buf).ok()?;
    }
    Some(String::from_utf8_lossy(&buf).into_owned())
}

fn collapse_markdown_links(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let chars: Vec<char> = input.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '[' {
            if let Some(close_br) = chars[i + 1..].iter().position(|&c| c == ']') {
                let close_idx = i + 1 + close_br;
                if close_idx + 1 < chars.len() && chars[close_idx + 1] == '(' {
                    if let Some(close_par) = chars[close_idx + 2..].iter().position(|&c| c == ')') {
                        let label: String = chars[i + 1..close_idx].iter().collect();
                        out.push_str(&label);
                        i = close_idx + 2 + close_par + 1;
                        continue;
                    }
                }
            }
        }
        if chars[i] != '`' && chars[i] != '*' {
            out.push(chars[i]);
        }
        i += 1;
    }
    out
}

fn strip_ponytail_footer(text: &str) -> &str {
    if let Some(idx) = text.rfind("*Ponytail check") {
        text[..idx].trim()
    } else {
        text.trim()
    }
}

fn clean_snippet(raw: &str, max_chars: usize) -> String {
    let body = strip_ponytail_footer(raw);
    let first_meaningful = body
        .lines()
        .map(|l| l.trim().trim_start_matches('#').trim_start_matches('-').trim())
        .find(|l| !l.is_empty())
        .unwrap_or(body);
    let collapsed = collapse_markdown_links(first_meaningful);
    let trimmed = collapsed.split_whitespace().collect::<Vec<_>>().join(" ");
    if trimmed.chars().count() <= max_chars {
        trimmed
    } else {
        let short: String = trimmed.chars().take(max_chars.saturating_sub(1)).collect();
        format!("{short}…")
    }
}

fn text_asks_user_question(raw: &str) -> bool {
    let body = strip_ponytail_footer(raw);
    if body.is_empty() {
        return false;
    }
    let last_line = body
        .lines()
        .rev()
        .map(|l| l.trim())
        .find(|l| !l.is_empty())
        .unwrap_or("");
    last_line.ends_with('?')
}

fn inspect_finished_turn(transcript_path: &Path) -> (u64, bool, String) {
    let Some(tail) = read_tail_utf8(transcript_path, 96 * 1024) else {
        return (0, false, "Chat selesai dikerjakan.".to_string());
    };
    let mut last_step_idx: u64 = 0;
    let mut last_assistant_text = String::new();
    let mut request_feedback = false;

    for line in tail.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(val) = serde_json::from_str::<serde_json::Value>(trimmed) else {
            continue;
        };
        if let Some(idx) = val.get("step_index").and_then(|v| v.as_u64()) {
            last_step_idx = idx;
        }
        match val.get("type").and_then(|v| v.as_str()).unwrap_or("") {
            "USER_INPUT" => {
                request_feedback = false;
                last_assistant_text.clear();
            }
            "PLANNER_RESPONSE" => {
                if let Some(c) = val.get("content").and_then(|v| v.as_str()) {
                    let t = c.trim();
                    if !t.is_empty() {
                        last_assistant_text = t.to_string();
                    }
                }
                if trimmed.contains("\"RequestFeedback\":true")
                    || trimmed.contains("\"RequestFeedback\": true")
                    || trimmed.contains("\"RequestFeedback\":\"true\"")
                {
                    request_feedback = true;
                }
            }
            _ => {}
        }
    }

    let is_input = request_feedback || text_asks_user_question(&last_assistant_text);
    let snippet = if !last_assistant_text.is_empty() {
        clean_snippet(&last_assistant_text, 108)
    } else if request_feedback {
        "Waiting for your review or feedback.".to_string()
    } else {
        "Task completed.".to_string()
    };
    (last_step_idx, is_input, snippet)
}

fn has_tool_call_started(
    sys_gen_dir: &Path,
    planner_step_idx: u64,
    call_idx_in_batch: usize,
    batch_len: usize,
) -> bool {
    let tool_step_idx = planner_step_idx
        .saturating_add(1)
        .saturating_add(call_idx_in_batch as u64);
    let max_batch_step = planner_step_idx.saturating_add(batch_len.max(1) as u64);

    let tasks_dir = sys_gen_dir.join("tasks");
    if let Ok(entries) = fs::read_dir(&tasks_dir) {
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if let Some(num_part) = name
                .strip_prefix("task-")
                .and_then(|s| s.strip_suffix(".log"))
            {
                if let Ok(idx) = num_part.parse::<u64>() {
                    if idx == tool_step_idx || idx > max_batch_step {
                        return true;
                    }
                }
            }
        }
    }
    let steps_dir = sys_gen_dir.join("steps");
    if let Ok(entries) = fs::read_dir(&steps_dir) {
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if let Ok(idx) = name.parse::<u64>() {
                if idx == tool_step_idx || idx > max_batch_step {
                    return true;
                }
            }
        }
    }
    false
}

fn unwrap_json_arg_str(v: &serde_json::Value) -> String {
    if let Some(s) = v.as_str() {
        let trimmed = s.trim();
        if trimmed.len() >= 2 && trimmed.starts_with('"') && trimmed.ends_with('"') {
            if let Ok(inner) = serde_json::from_str::<String>(trimmed) {
                return inner.trim().to_string();
            }
        }
        return trimmed.to_string();
    }
    if v.is_null() {
        String::new()
    } else {
        v.to_string()
    }
}

fn parse_rfc3339_utc(raw: &str) -> Option<SystemTime> {
    let s = raw.trim();
    if s.len() < 19 {
        return None;
    }
    let b = s.as_bytes();
    if b[4] != b'-' || b[7] != b'-' || (b[10] != b'T' && b[10] != b' ') || b[13] != b':' || b[16] != b':' {
        return None;
    }
    let year: i64 = s[0..4].parse().ok()?;
    let month: u32 = s[5..7].parse().ok()?;
    let day: u32 = s[8..10].parse().ok()?;
    let hour: u64 = s[11..13].parse().ok()?;
    let min: u64 = s[14..16].parse().ok()?;
    let sec: u64 = s[17..19].parse().ok()?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 23 || min > 59 || sec > 60 {
        return None;
    }

    let mut millis: u64 = 0;
    let rest = &s[19..];
    if let Some(frac) = rest.strip_prefix('.') {
        let digits: String = frac.chars().take_while(|c| c.is_ascii_digit()).take(3).collect();
        if !digits.is_empty() {
            if let Ok(v) = digits.parse::<u64>() {
                millis = match digits.len() {
                    1 => v * 100,
                    2 => v * 10,
                    _ => v,
                };
            }
        }
    }

    // Howard Hinnant civil-to-days (UTC)
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u32;
    let mp = if month > 2 { month - 3 } else { month + 9 };
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + (doe as i64) - 719_468;
    if days < 0 {
        return None;
    }
    let total_secs = (days as u64)
        .saturating_mul(86_400)
        .saturating_add(hour * 3600 + min * 60 + sec);
    Some(UNIX_EPOCH + Duration::from_secs(total_secs) + Duration::from_millis(millis))
}

fn is_non_gated_orchestration_tool(name: &str) -> bool {
    matches!(
        name,
        "invoke_subagent"
            | "manage_subagents"
            | "manage_task"
            | "send_message"
            | "schedule"
            | "run_workflow"
            | "update_focus"
            | "update_steps"
            | "list_resources"
            | "list_plugin_accounts"
            | "search_marketplace"
    )
}

enum RunningStepCheck {
    ImmediateInput {
        perm: PendingPermission,
        detail: String,
    },
    MaybePermissionGate {
        perm: PendingPermission,
        detail: String,
        created_at: Option<SystemTime>,
    },
    ActiveOrClear,
}

fn inspect_running_last_step(conv_brain_dir: &Path) -> RunningStepCheck {
    let sys_gen = conv_brain_dir.join(".system_generated");
    let transcript = sys_gen.join("logs").join("transcript.jsonl");
    let Some(tail) = read_tail_utf8(&transcript, 32 * 1024) else {
        return RunningStepCheck::ActiveOrClear;
    };
    let Some(last_line) = tail.lines().rev().map(|l| l.trim()).find(|l| !l.is_empty()) else {
        return RunningStepCheck::ActiveOrClear;
    };
    let Ok(val) = serde_json::from_str::<serde_json::Value>(last_line) else {
        return RunningStepCheck::ActiveOrClear;
    };

    let step_idx = val.get("step_index").and_then(|v| v.as_u64()).unwrap_or(0);
    let step_type = val.get("type").and_then(|v| v.as_str()).unwrap_or("");
    if step_type != "PLANNER_RESPONSE" {
        return RunningStepCheck::ActiveOrClear;
    }

    let Some(calls) = val.get("tool_calls").and_then(|v| v.as_array()) else {
        return RunningStepCheck::ActiveOrClear;
    };
    if calls.is_empty() {
        return RunningStepCheck::ActiveOrClear;
    }
    let created_at = val
        .get("created_at")
        .and_then(|v| v.as_str())
        .and_then(parse_rfc3339_utc);

    // 1. Direct user question / feedback tools
    for tc in calls {
        let name = tc.get("name").and_then(|v| v.as_str()).unwrap_or("");
        let args = tc.get("args");
        if name == "ask_question" || name.contains("ask_user") {
            let parsed_qs: Option<serde_json::Value> = args
                .and_then(|a| a.get("questions"))
                .map(|qv| {
                    if let Some(raw_s) = qv.as_str() {
                        serde_json::from_str::<serde_json::Value>(raw_s).unwrap_or_else(|_| qv.clone())
                    } else {
                        qv.clone()
                    }
                });
            let first_q = parsed_qs
                .as_ref()
                .and_then(|qs| qs.as_array())
                .and_then(|arr| arr.first());
            let q_text = first_q
                .and_then(|f| f.get("question"))
                .map(unwrap_json_arg_str)
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "Waiting for your answer".to_string());
            let opts_vec: Vec<String> = first_q
                .and_then(|f| f.get("options"))
                .and_then(|o| o.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|item| {
                            let t = unwrap_json_arg_str(item);
                            (!t.is_empty()).then_some(t)
                        })
                        .collect()
                })
                .unwrap_or_default();
            let opts_text = opts_vec
                .iter()
                .enumerate()
                .map(|(idx, t)| format!("{}. {t}", idx + 1))
                .collect::<Vec<_>>()
                .join("\n");
            let detail = clean_snippet(&q_text, 108);
            return RunningStepCheck::ImmediateInput {
                perm: PendingPermission {
                    step_index: step_idx,
                    kind: "input".to_string(),
                    tool_name: name.to_string(),
                    title: q_text,
                    command_or_detail: opts_text,
                    options: opts_vec,
                    ..Default::default()
                },
                detail,
            };
        }
        if (name == "write_file" || name == "edit_file")
            && (last_line.contains("\"RequestFeedback\":true")
                || last_line.contains("\"RequestFeedback\": true")
                || last_line.contains("\"RequestFeedback\":\"true\"")
                || last_line.contains("\\\"RequestFeedback\\\":true"))
        {
            let target_path = args
                .and_then(|a| a.get("Path"))
                .map(unwrap_json_arg_str)
                .unwrap_or_default();
            return RunningStepCheck::ImmediateInput {
                perm: PendingPermission {
                    step_index: step_idx,
                    kind: "input".to_string(),
                    tool_name: name.to_string(),
                    title: "Review requested for plan or document".to_string(),
                    command_or_detail: target_path,
                    ..Default::default()
                },
                detail: "Waiting for your review on plan or artifact.".to_string(),
            };
        }
    }

    // 2. Permission-gated tools (checked per tool call index in batch)
    let batch_len = calls.len();
    for (call_idx, tc) in calls.iter().enumerate() {
        let name = tc.get("name").and_then(|v| v.as_str()).unwrap_or("");
        if name.is_empty() || is_non_gated_orchestration_tool(name) {
            continue;
        }
        if has_tool_call_started(&sys_gen, step_idx, call_idx, batch_len) {
            continue;
        }
        let args = tc.get("args");
        match name {
            "run_command" => {
                let summary = args
                    .and_then(|a| a.get("toolSummary"))
                    .map(unwrap_json_arg_str)
                    .unwrap_or_default();
                let cmd_line = args
                    .and_then(|a| a.get("CommandLine"))
                    .map(unwrap_json_arg_str)
                    .unwrap_or_default();
                let title = if !summary.is_empty() {
                    format!("Allow {summary}?")
                } else {
                    "Allow running terminal command?".to_string()
                };
                let preview_src = if !summary.is_empty() {
                    summary.as_str()
                } else if !cmd_line.is_empty() {
                    cmd_line.as_str()
                } else {
                    "run_command"
                };
                let detail = format!("Allow command: {}", clean_snippet(preview_src, 84));
                let scope = if !cmd_line.is_empty() {
                    cmd_line.clone()
                } else {
                    summary.clone()
                };
                return RunningStepCheck::MaybePermissionGate {
                    perm: PendingPermission {
                        step_index: step_idx,
                        kind: "permission".to_string(),
                        tool_name: name.to_string(),
                        title,
                        command_or_detail: scope.clone(),
                        target_scope: scope,
                        ..Default::default()
                    },
                    detail,
                    created_at,
                };
            }
            "read_file" | "view_file" | "view_file_outline" | "view_code_item" | "list_dir"
            | "grep_search" | "find_by_name" | "read_resource" => {
                let full_path = args
                    .and_then(|a| {
                        a.get("Path")
                            .or_else(|| a.get("DirectoryPath"))
                            .or_else(|| a.get("SearchPath"))
                            .or_else(|| a.get("File"))
                            .or_else(|| a.get("Uri"))
                    })
                    .map(unwrap_json_arg_str)
                    .unwrap_or_default();
                let short_name = Path::new(&full_path)
                    .file_name()
                    .map(|f| f.to_string_lossy().into_owned())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| {
                        if !full_path.is_empty() {
                            full_path.clone()
                        } else {
                            name.to_string()
                        }
                    });
                let scope = if !full_path.is_empty() {
                    full_path
                } else {
                    short_name.clone()
                };
                return RunningStepCheck::MaybePermissionGate {
                    perm: PendingPermission {
                        step_index: step_idx,
                        kind: "permission".to_string(),
                        tool_name: name.to_string(),
                        title: format!("Allow reading {short_name}?"),
                        command_or_detail: scope.clone(),
                        target_scope: scope,
                        ..Default::default()
                    },
                    detail: format!("Allow read access: {}", clean_snippet(&short_name, 78)),
                    created_at,
                };
            }
            "write_file"
            | "edit_file"
            | "replace_file_content"
            | "multi_replace_file_content"
            | "delete_file" => {
                let full_path = args
                    .and_then(|a| a.get("Path").or_else(|| a.get("TargetFile")))
                    .map(unwrap_json_arg_str)
                    .unwrap_or_default();
                let short_name = Path::new(&full_path)
                    .file_name()
                    .map(|f| f.to_string_lossy().into_owned())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| name.to_string());
                let scope = if !full_path.is_empty() {
                    full_path
                } else {
                    short_name.clone()
                };
                return RunningStepCheck::MaybePermissionGate {
                    perm: PendingPermission {
                        step_index: step_idx,
                        kind: "permission".to_string(),
                        tool_name: name.to_string(),
                        title: format!("Allow modifying {short_name}?"),
                        command_or_detail: scope.clone(),
                        target_scope: scope,
                        ..Default::default()
                    },
                    detail: format!("Allow file modification: {short_name}"),
                    created_at,
                };
            }
            "call_mcp_tool" => {
                let server = args
                    .and_then(|a| a.get("ServerName"))
                    .map(unwrap_json_arg_str)
                    .unwrap_or_default();
                let tname = args
                    .and_then(|a| a.get("ToolName"))
                    .map(unwrap_json_arg_str)
                    .unwrap_or_else(|| "MCP tool".to_string());
                let label = if !server.is_empty() && !tname.is_empty() {
                    format!("{server}/{tname}")
                } else if !tname.is_empty() {
                    tname
                } else {
                    "MCP tool".to_string()
                };
                let mcp_args = args
                    .and_then(|a| a.get("Arguments"))
                    .map(unwrap_json_arg_str)
                    .unwrap_or_default();
                let cmd_box = if !mcp_args.is_empty() {
                    format!("{label}\n{mcp_args}")
                } else {
                    label.clone()
                };
                return RunningStepCheck::MaybePermissionGate {
                    perm: PendingPermission {
                        step_index: step_idx,
                        kind: "permission".to_string(),
                        tool_name: name.to_string(),
                        title: "Allow using this MCP tool?".to_string(),
                        command_or_detail: cmd_box,
                        target_scope: label.clone(),
                        ..Default::default()
                    },
                    detail: format!("Allow MCP tool: {label}"),
                    created_at,
                };
            }
            other => {
                let arg_preview = args.map(unwrap_json_arg_str).unwrap_or_default();
                return RunningStepCheck::MaybePermissionGate {
                    perm: PendingPermission {
                        step_index: step_idx,
                        kind: "permission".to_string(),
                        tool_name: other.to_string(),
                        title: format!("Allow using tool {other}?"),
                        command_or_detail: arg_preview,
                        target_scope: other.to_string(),
                        ..Default::default()
                    },
                    detail: format!("Allow tool: {other}"),
                    created_at,
                };
            }
        }
    }

    RunningStepCheck::ActiveOrClear
}

impl AgentTracker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn evaluate_antigravity_sessions(
        &mut self,
        sessions: &[AgSessionSummary],
        brain_dir: &Path,
        now: SystemTime,
    ) -> (Vec<AgentAlert>, Vec<String>) {
        let mut alerts = Vec::new();
        let mut cleared = Vec::new();

        for s in sessions {
            let prev_state = self.last_states.insert(s.id.clone(), s.run_state.clone());
            let conv_dir = brain_dir.join(&s.id);

            if self.seeded
                && prev_state.as_deref() == Some("RUN_STATE_RUNNING")
                && s.run_state != "RUN_STATE_RUNNING"
            {
                self.pending_step_since.remove(&s.id);
                if self.active_alert_by_session.remove(&s.id).is_some() {
                    cleared.push(s.id.clone());
                }

                if s.run_state == "RUN_STATE_IDLE" {
                    let transcript = conv_dir
                        .join(".system_generated")
                        .join("logs")
                        .join("transcript.jsonl");
                    let (step_idx, is_input, detail) = inspect_finished_turn(&transcript);
                    let alert_id = format!("ag-finish:{}:{}:{}", s.id, step_idx, s.update_time);
                    if !self.emitted_ids.contains_key(&alert_id) {
                        self.emitted_ids.insert(alert_id.clone(), now);
                        if is_input {
                            self.active_alert_by_session
                                .insert(s.id.clone(), alert_id.clone());
                        }
                        alerts.push(AgentAlert {
                            id: alert_id,
                            agent: "Antigravity".to_string(),
                            kind: if is_input {
                                "input".to_string()
                            } else {
                                "done".to_string()
                            },
                            title: s.title.clone(),
                            detail,
                            conversation_id: s.id.clone(),
                            interactive_hook: false,
                            pending_permission: None,
                        });
                    }
                }
                continue;
            }

            if s.run_state == "RUN_STATE_RUNNING" {
                let transcript_len = fs::metadata(
                    conv_dir
                        .join(".system_generated")
                        .join("logs")
                        .join("transcript.jsonl"),
                )
                .map(|m| m.len())
                .unwrap_or(0);
                match inspect_running_last_step(&conv_dir) {
                    RunningStepCheck::ImmediateInput { perm, detail } => {
                        let step_idx = perm.step_index;
                        self.pending_step_since.remove(&s.id);
                        let alert_id = format!("ag-input:{}:{}:{}", s.id, step_idx, transcript_len);
                        if !self.emitted_ids.contains_key(&alert_id) {
                            self.emitted_ids.insert(alert_id.clone(), now);
                            self.active_alert_by_session
                                .insert(s.id.clone(), alert_id.clone());
                            alerts.push(AgentAlert {
                                id: alert_id,
                                agent: "Antigravity".to_string(),
                                kind: "input".to_string(),
                                title: s.title.clone(),
                                detail,
                                conversation_id: s.id.clone(),
                                interactive_hook: false,
                                pending_permission: Some(perm),
                            });
                        }
                    }
                    RunningStepCheck::MaybePermissionGate {
                        perm,
                        detail,
                        ..
                    } => {
                        let step_idx = perm.step_index;
                        let step_sig = step_idx ^ (transcript_len << 16);
                        let first_seen = match self.pending_step_since.get(&s.id) {
                            Some(&(seen_sig, ts)) if seen_sig == step_sig => ts,
                            _ => {
                                self.pending_step_since.insert(s.id.clone(), (step_sig, now));
                                now
                            }
                        };
                        if now.duration_since(first_seen).unwrap_or_default()
                            >= PERMISSION_WAIT_THRESHOLD
                        {
                            let alert_id =
                                format!("ag-perm:{}:{}:{}", s.id, step_idx, transcript_len);
                            if !self.emitted_ids.contains_key(&alert_id) {
                                self.emitted_ids.insert(alert_id.clone(), now);
                                self.active_alert_by_session
                                    .insert(s.id.clone(), alert_id.clone());
                                alerts.push(AgentAlert {
                                    id: alert_id,
                                    agent: "Antigravity".to_string(),
                                    kind: "permission".to_string(),
                                    title: s.title.clone(),
                                    detail,
                                    conversation_id: s.id.clone(),
                                    interactive_hook: false,
                                    pending_permission: Some(perm),
                                });
                            }
                        }
                    }
                    RunningStepCheck::ActiveOrClear => {
                        self.pending_step_since.remove(&s.id);
                        if self.active_alert_by_session.remove(&s.id).is_some() {
                            cleared.push(s.id.clone());
                        }
                    }
                }
            } else {
                self.pending_step_since.remove(&s.id);
            }
        }

        self.seeded = true;
        (alerts, cleared)
    }
}

fn parse_query_params(query: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for pair in query.split('&') {
        if pair.is_empty() {
            continue;
        }
        let mut parts = pair.splitn(2, '=');
        let k = parts.next().unwrap_or("").trim().to_string();
        let v = parts.next().unwrap_or("").trim().replace("%20", " ");
        if !k.is_empty() {
            map.insert(k, v);
        }
    }
    map
}

fn normalize_agent_name(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "claude" | "claude-code" | "claudecode" => "Claude Code".to_string(),
        "codex" | "openai-codex" => "Codex".to_string(),
        "gemini" | "gemini-cli" | "geminicli" => "Gemini".to_string(),
        "hermes" | "hermes-agent" | "hermes-cli" => "Hermes".to_string(),
        "cursor" => "Cursor".to_string(),
        "opencode" => "OpenCode".to_string(),
        "gpt" | "chatgpt" | "openai" => "GPT".to_string(),
        "antigravity" | "agy" => "Antigravity".to_string(),
        other if !other.is_empty() => {
            let mut ch = other.chars();
            match ch.next() {
                Some(first) => format!("{}{}", first.to_ascii_uppercase(), ch.as_str()),
                None => "Agent".to_string(),
            }
        }
        _ => "Agent".to_string(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HookReplyDialect {
    PermissionRequest,
    GeminiBeforeTool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UserPermVerdict {
    Allow,
    Deny(String),
    DeferToApp,
}

fn format_hook_verdict_json(dialect: HookReplyDialect, verdict: &UserPermVerdict) -> String {
    match (dialect, verdict) {
        (_, UserPermVerdict::DeferToApp) => "{}".to_string(),
        (HookReplyDialect::PermissionRequest, UserPermVerdict::Allow) => serde_json::json!({
            "hookSpecificOutput": {
                "hookEventName": "PermissionRequest",
                "decision": {
                    "behavior": "allow"
                }
            }
        })
        .to_string(),
        (HookReplyDialect::PermissionRequest, UserPermVerdict::Deny(msg)) => {
            let reason = if msg.trim().is_empty() {
                "Rejected by user from Dynamic Island."
            } else {
                msg.trim()
            };
            serde_json::json!({
                "hookSpecificOutput": {
                    "hookEventName": "PermissionRequest",
                    "decision": {
                        "behavior": "deny",
                        "message": reason
                    }
                }
            })
            .to_string()
        }
        (HookReplyDialect::GeminiBeforeTool, UserPermVerdict::Allow) => {
            serde_json::json!({ "decision": "allow" }).to_string()
        }
        (HookReplyDialect::GeminiBeforeTool, UserPermVerdict::Deny(msg)) => {
            let reason = if msg.trim().is_empty() {
                "Rejected by user from Dynamic Island."
            } else {
                msg.trim()
            };
            serde_json::json!({
                "decision": "deny",
                "reason": reason
            })
            .to_string()
        }
    }
}

struct PendingHookWaiter {
    tx: SyncSender<UserPermVerdict>,
    session_key: String,
    agent_lower: String,
    rule_key: String,
}

#[derive(Default)]
struct PermissionBrokerInner {
    pending: HashMap<String, PendingHookWaiter>,
    once_allow_rules: HashMap<String, HashSet<String>>,
    session_allow_rules: HashMap<String, HashSet<String>>,
    global_allow_rules: HashMap<String, HashSet<String>>,
    live_sessions: HashMap<String, ExternalAgentLiveSession>,
    rules_path: Option<PathBuf>,
}

#[derive(Clone, Default)]
pub struct AgentPermissionBroker {
    inner: Arc<Mutex<PermissionBrokerInner>>,
}

impl AgentPermissionBroker {
    pub fn new(rules_path: Option<PathBuf>) -> Self {
        let mut global_allow_rules: HashMap<String, HashSet<String>> = HashMap::new();
        if let Some(ref p) = rules_path {
            if let Ok(raw) = fs::read_to_string(p) {
                if let Ok(parsed) =
                    serde_json::from_str::<HashMap<String, Vec<String>>>(&raw)
                {
                    for (agent, list) in parsed {
                        global_allow_rules.insert(agent, list.into_iter().collect());
                    }
                }
            }
        }
        Self {
            inner: Arc::new(Mutex::new(PermissionBrokerInner {
                pending: HashMap::new(),
                once_allow_rules: HashMap::new(),
                session_allow_rules: HashMap::new(),
                global_allow_rules,
                live_sessions: HashMap::new(),
                rules_path,
            })),
        }
    }

    /// Pre-authorizes a tool rule before taking over a paused Desktop turn (`choice`: 1 = once, 2 = session, 3 = global).
    pub fn preauthorize_rule(
        &self,
        agent_label: &str,
        session_key: &str,
        tool_name: &str,
        scope: &str,
        choice: u8,
    ) {
        let clean_tool = tool_name.trim();
        let clean_scope = scope.trim();
        let rule_key = if clean_scope.is_empty() {
            clean_tool.to_string()
        } else {
            format!("{clean_tool}:{clean_scope}")
        };
        if rule_key.is_empty() {
            return;
        }
        let Ok(mut g) = self.inner.lock() else {
            return;
        };
        match choice {
            1 => {
                g.once_allow_rules
                    .entry(session_key.to_string())
                    .or_default()
                    .insert(rule_key);
                g.once_allow_rules
                    .entry(session_key.to_string())
                    .or_default()
                    .insert(format!("{clean_tool}:*"));
            }
            2 => {
                g.session_allow_rules
                    .entry(session_key.to_string())
                    .or_default()
                    .insert(rule_key);
            }
            3 => {
                let agent_lower = agent_label.trim().to_ascii_lowercase();
                g.global_allow_rules
                    .entry(agent_lower)
                    .or_default()
                    .insert(rule_key);
                Self::persist_global_rules_unlocked(&g);
            }
            _ => {}
        }
    }

    pub fn snapshot_active_sessions(&self) -> Vec<ExternalAgentLiveSession> {
        let Ok(mut g) = self.inner.lock() else {
            return Vec::new();
        };
        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;
        // Auto-expire stuck working state if CLI disappeared > 10 minutes ago without Stop
        for sess in g.live_sessions.values_mut() {
            if sess.working && now_ms.saturating_sub(sess.updated_ms) > 600_000 {
                sess.working = false;
                sess.running_tasks.clear();
                sess.activity.clear();
            }
        }
        let mut list: Vec<ExternalAgentLiveSession> = g.live_sessions.values().cloned().collect();
        list.sort_by(|a, b| b.updated_ms.cmp(&a.updated_ms));
        if list.len() > 16 {
            list.truncate(16);
        }
        list
    }

fn push_ext_chat_msg(msgs: &mut Vec<ExternalChatMsg>, role: &str, raw_text: &str) {
    let text = raw_text.trim();
    if text.is_empty() {
        return;
    }
    if let Some(last) = msgs.last() {
        if last.role == role && last.text == text {
            return;
        }
    }
    msgs.push(ExternalChatMsg {
        role: role.to_string(),
        text: text.to_string(),
    });
    if msgs.len() > 40 {
        let drop_n = msgs.len() - 40;
        msgs.drain(0..drop_n);
    }
}

fn sync_messages_from_cli_transcript(path: &Path, out: &mut Vec<ExternalChatMsg>) {
    let Some(tail) = read_tail_utf8(path, 96 * 1024) else {
        return;
    };
    let mut parsed_msgs: Vec<ExternalChatMsg> = Vec::new();
    for line in tail.lines() {
        let t = line.trim();
        if t.is_empty() {
            continue;
        }
        let Ok(v) = serde_json::from_str::<serde_json::Value>(t) else {
            continue;
        };
        let role = v
            .get("type")
            .and_then(|x| x.as_str())
            .filter(|&r| r == "user" || r == "assistant")
            .or_else(|| {
                v.get("role")
                    .and_then(|x| x.as_str())
                    .filter(|&r| r == "user" || r == "assistant")
            })
            .or_else(|| {
                v.get("payload")
                    .and_then(|p| p.get("role"))
                    .and_then(|x| x.as_str())
                    .filter(|&r| r == "user" || r == "assistant")
            });
        let Some(role_str) = role else {
            continue;
        };
        let content_val = v
            .get("message")
            .and_then(|m| m.get("content"))
            .or_else(|| v.get("content"))
            .or_else(|| v.get("payload").and_then(|p| p.get("content")));
        let mut combined = String::new();
        if let Some(s) = content_val.and_then(|c| c.as_str()) {
            combined.push_str(s.trim());
        } else if let Some(arr) = content_val.and_then(|c| c.as_array()) {
            for blk in arr {
                let btype = blk.get("type").and_then(|x| x.as_str()).unwrap_or("text");
                if matches!(btype, "text" | "input_text" | "output_text") {
                    if let Some(txt) = blk.get("text").and_then(|x| x.as_str()) {
                        let trimmed = txt.trim();
                        if !trimmed.is_empty() {
                            if !combined.is_empty() {
                                combined.push('\n');
                            }
                            combined.push_str(trimmed);
                        }
                    }
                }
            }
        }
        if !combined.is_empty() {
            Self::push_ext_chat_msg(&mut parsed_msgs, role_str, &combined);
        }
    }
    if !parsed_msgs.is_empty() {
        *out = parsed_msgs;
    }
}

    fn update_live_session(&self, parsed: &ParsedExternalHook) {
        let Ok(mut g) = self.inner.lock() else {
            return;
        };
        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;
        let entry = g
            .live_sessions
            .entry(parsed.session_key.clone())
            .or_insert_with(|| ExternalAgentLiveSession {
                session_key: parsed.session_key.clone(),
                agent: parsed.agent.clone(),
                title: parsed.title.clone(),
                ..Default::default()
            });
        entry.agent = parsed.agent.clone();
        if !parsed.title.is_empty() {
            entry.title = parsed.title.clone();
        }
        entry.updated_ms = now_ms;

        if let Some(ref tp) = parsed.transcript_path {
            if tp.is_file() {
                Self::sync_messages_from_cli_transcript(tp, &mut entry.messages);
            }
        }

        match parsed.event.as_str() {
            "UserPromptSubmit" | "BeforeAgent" | "working" => {
                entry.working = true;
                entry.running_tasks.clear();
                if !parsed.user_prompt_full.is_empty() {
                    Self::push_ext_chat_msg(&mut entry.messages, "user", &parsed.user_prompt_full);
                }
                if !parsed.assistant_message_full.is_empty() {
                    Self::push_ext_chat_msg(
                        &mut entry.messages,
                        "assistant",
                        &parsed.assistant_message_full,
                    );
                }
                entry.activity = if !parsed.prompt_preview.is_empty() {
                    format!("Working on: {}", parsed.prompt_preview)
                } else {
                    format!("{} is thinking...", parsed.agent)
                };
            }
            "PreToolUse" => {
                entry.working = true;
                if !parsed.assistant_message_full.is_empty() {
                    Self::push_ext_chat_msg(
                        &mut entry.messages,
                        "assistant",
                        &parsed.assistant_message_full,
                    );
                }
                if let Some(ref task) = parsed.tool_task {
                    entry
                        .running_tasks
                        .retain(|t| t.label != task.label || t.detail != task.detail);
                    entry.running_tasks.insert(0, task.clone());
                    if entry.running_tasks.len() > 4 {
                        entry.running_tasks.truncate(4);
                    }
                    entry.activity = if !task.detail.is_empty() {
                        format!("{}: {}", task.label, task.detail)
                    } else {
                        format!("Running {}...", task.label)
                    };
                } else {
                    entry.activity = format!("{} is running a tool...", parsed.agent);
                }
            }
            "PostToolUse" | "AfterTool" => {
                entry.working = true;
                if !parsed.assistant_message_full.is_empty() {
                    entry.last_message = parsed.assistant_message_full.clone();
                    Self::push_ext_chat_msg(
                        &mut entry.messages,
                        "assistant",
                        &parsed.assistant_message_full,
                    );
                }
                if !parsed.tool_name.is_empty() {
                    entry
                        .running_tasks
                        .retain(|t| !t.label.starts_with(&parsed.tool_name));
                } else {
                    entry.running_tasks.clear();
                }
                entry.activity = format!("{} is thinking...", parsed.agent);
            }
            "PermissionRequest" | "BeforeTool" | "blocked" | "permission" => {
                entry.working = true;
                if let Some(ref task) = parsed.tool_task {
                    entry.running_tasks = vec![task.clone()];
                }
                entry.activity = format!(
                    "Waiting for permission{}",
                    if !parsed.tool_name.is_empty() {
                        format!(": {}", parsed.tool_name)
                    } else {
                        String::new()
                    }
                );
            }
            "Stop" | "AfterAgent" | "SessionEnd" | "done" | "completed" => {
                entry.working = false;
                entry.running_tasks.clear();
                entry.activity.clear();
                if !parsed.assistant_message_full.is_empty() {
                    entry.last_message = parsed.assistant_message_full.clone();
                    Self::push_ext_chat_msg(
                        &mut entry.messages,
                        "assistant",
                        &parsed.assistant_message_full,
                    );
                } else if !parsed.last_message.is_empty() {
                    entry.last_message = parsed.last_message.clone();
                    Self::push_ext_chat_msg(&mut entry.messages, "assistant", &parsed.last_message);
                }
            }
            _ => {
                if !parsed.assistant_message_full.is_empty() {
                    Self::push_ext_chat_msg(
                        &mut entry.messages,
                        "assistant",
                        &parsed.assistant_message_full,
                    );
                }
            }
        }
    }

    pub fn first_pending_request_id(&self) -> Option<String> {
        let g = self.inner.lock().ok()?;
        g.pending.keys().next().cloned()
    }

    fn persist_global_rules_unlocked(inner: &PermissionBrokerInner) {
        let Some(ref path) = inner.rules_path else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let mut serializable: HashMap<String, Vec<String>> = HashMap::new();
        for (agent, set) in &inner.global_allow_rules {
            let mut vec: Vec<String> = set.iter().cloned().collect();
            vec.sort();
            serializable.insert(agent.clone(), vec);
        }
        if let Ok(pretty) = serde_json::to_string_pretty(&serializable) {
            let tmp = path.with_extension("json.tmp");
            if fs::write(&tmp, &pretty).is_ok() && fs::rename(&tmp, path).is_err() {
                let _ = fs::copy(&tmp, path);
                let _ = fs::remove_file(&tmp);
            }
        }
    }

    /// Resolves a waiting interactive permission request (`choice`: 1 = once, 2 = session, 3 = always, 4 = deny + feedback, 0 = defer/skip).
    /// Returns `Some(session_key)` if a live hook waiter was resolved.
    pub fn resolve_decision_with_session(
        &self,
        request_id: &str,
        choice: u8,
        feedback: &str,
    ) -> Option<String> {
        let waiter = {
            let mut g = self.inner.lock().ok()?;
            let w = g.pending.remove(request_id)?;
            if choice == 2 && !w.rule_key.is_empty() {
                g.session_allow_rules
                    .entry(w.session_key.clone())
                    .or_default()
                    .insert(w.rule_key.clone());
            } else if choice == 3 && !w.rule_key.is_empty() {
                g.global_allow_rules
                    .entry(w.agent_lower.clone())
                    .or_default()
                    .insert(w.rule_key.clone());
                Self::persist_global_rules_unlocked(&g);
            }
            w
        };
        let verdict = match choice {
            1..=3 => UserPermVerdict::Allow,
            4 => UserPermVerdict::Deny(feedback.to_string()),
            _ => UserPermVerdict::DeferToApp,
        };
        let session_key = waiter.session_key.clone();
        let _ = waiter.tx.send(verdict);
        Some(session_key)
    }

    pub fn resolve_decision(&self, request_id: &str, choice: u8, feedback: &str) -> bool {
        self.resolve_decision_with_session(request_id, choice, feedback)
            .is_some()
    }

    fn cancel_waiters_for_session(&self, session_key: &str) {
        let Ok(mut g) = self.inner.lock() else {
            return;
        };
        let ids: Vec<String> = g
            .pending
            .iter()
            .filter_map(|(k, w)| (w.session_key == session_key).then(|| k.clone()))
            .collect();
        for id in ids {
            if let Some(w) = g.pending.remove(&id) {
                let _ = w.tx.send(UserPermVerdict::DeferToApp);
            }
        }
    }

    /// Blocks the calling background worker until the user selects Option 1-4 and clicks `Submit`
    /// directly inside Dynamic Island (with ZERO external application window opened!).
    /// Automatically honors previously granted Option 2 (this conversation) and Option 3 (always allow) rules.
    #[allow(clippy::too_many_arguments)]
    pub fn request_in_island_permission<F>(
        &self,
        agent_label: &str,
        session_key: &str,
        session_title: &str,
        tool_name: &str,
        prompt_title: &str,
        command_or_detail: &str,
        target_scope: &str,
        wait_timeout: Duration,
        on_outcome: F,
    ) -> UserPermVerdict
    where
        F: Fn(AgentHookOutcome, Option<PendingPermission>),
    {
        let agent_lower = agent_label.trim().to_ascii_lowercase();
        let scope_clean = if !target_scope.trim().is_empty() {
            target_scope.trim()
        } else if !command_or_detail.trim().is_empty() {
            command_or_detail.trim()
        } else {
            tool_name.trim()
        };
        let rule_key = format!("{}:{scope_clean}", tool_name.trim());

        let wildcard_key = format!("{}:*", tool_name.trim());
        let already_allowed = {
            let mut g = self.inner.lock().unwrap();
            let consumed_once = g.once_allow_rules.get_mut(session_key).is_some_and(|s| {
                s.remove(&rule_key) || s.remove(&wildcard_key)
            });
            let in_sess = !rule_key.is_empty()
                && g.session_allow_rules
                    .get(session_key)
                    .is_some_and(|s| s.contains(&rule_key));
            let in_glob = !rule_key.is_empty()
                && g.global_allow_rules
                    .get(&agent_lower)
                    .is_some_and(|s| s.contains(&rule_key));
            consumed_once || in_sess || in_glob
        };
        if already_allowed {
            return UserPermVerdict::Allow;
        }

        let seq = HOOK_REQ_SEQ.fetch_add(1, Ordering::Relaxed);
        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        let req_id = format!("in-island-perm:{agent_lower}:{seq}:{now_ms}");

        let perm = PendingPermission {
            step_index: seq,
            kind: "permission".to_string(),
            tool_name: tool_name.to_string(),
            title: prompt_title.to_string(),
            command_or_detail: command_or_detail.to_string(),
            options: Vec::new(),
            target_scope: scope_clean.to_string(),
            request_id: req_id.clone(),
            interactive_hook: true,
        };
        let alert = AgentAlert {
            id: req_id.clone(),
            agent: agent_label.to_string(),
            kind: "permission".to_string(),
            title: if session_title.trim().is_empty() {
                agent_label.to_string()
            } else {
                session_title.to_string()
            },
            detail: prompt_title.to_string(),
            conversation_id: session_key.to_string(),
            interactive_hook: true,
            pending_permission: Some(perm.clone()),
        };

        let (tx, rx) = mpsc::sync_channel::<UserPermVerdict>(1);
        {
            let mut g = self.inner.lock().unwrap();
            g.pending.insert(
                req_id.clone(),
                PendingHookWaiter {
                    tx,
                    session_key: session_key.to_string(),
                    agent_lower,
                    rule_key,
                },
            );
        }

        on_outcome(AgentHookOutcome::Show(alert), Some(perm));

        let verdict = match rx.recv_timeout(wait_timeout) {
            Ok(UserPermVerdict::DeferToApp) => {
                UserPermVerdict::Deny("Skipped by user.".to_string())
            }
            Ok(v) => v,
            Err(_) => {
                if let Ok(mut g) = self.inner.lock() {
                    g.pending.remove(&req_id);
                }
                UserPermVerdict::Deny("Permission request timed out.".to_string())
            }
        };

        on_outcome(
            AgentHookOutcome::ClearSession(session_key.to_string()),
            None,
        );
        verdict
    }

    pub fn handle_hook_request_blocking<F>(
        &self,
        path_and_query: &str,
        body: &str,
        wait_timeout: Duration,
        on_outcome: F,
    ) -> String
    where
        F: Fn(AgentHookOutcome),
    {
        let parsed = parse_external_agent_hook_detailed(path_and_query, body);
        self.update_live_session(&parsed);
        match parsed.outcome {
            AgentHookOutcome::ClearSession(ref sk) => {
                self.cancel_waiters_for_session(sk);
                on_outcome(parsed.outcome);
                "{}".to_string()
            }
            AgentHookOutcome::Ignore => {
                on_outcome(AgentHookOutcome::Ignore);
                "{}".to_string()
            }
            AgentHookOutcome::Show(mut alert) => {
                let Some(dialect) = parsed.interactive_dialect else {
                    on_outcome(AgentHookOutcome::Show(alert));
                    return "{}".to_string();
                };

                // Check if user already explicitly granted Option 2 (this session) or Option 3 (always allow)
                let already_allowed = {
                    let g = self.inner.lock().unwrap();
                    let in_sess = !parsed.rule_key.is_empty()
                        && g.session_allow_rules
                            .get(&alert.conversation_id)
                            .is_some_and(|s| s.contains(&parsed.rule_key));
                    let in_glob = !parsed.rule_key.is_empty()
                        && g.global_allow_rules
                            .get(&parsed.agent_lower)
                            .is_some_and(|s| s.contains(&parsed.rule_key));
                    in_sess || in_glob
                };
                if already_allowed {
                    if let Ok(mut g) = self.inner.lock() {
                        if let Some(sess) = g.live_sessions.get_mut(&alert.conversation_id) {
                            sess.working = true;
                            sess.activity = if !parsed.tool_name.is_empty() {
                                format!("Running {}...", parsed.tool_name)
                            } else {
                                format!("{} is working...", parsed.agent)
                            };
                        }
                    }
                    on_outcome(AgentHookOutcome::Ignore);
                    return format_hook_verdict_json(dialect, &UserPermVerdict::Allow);
                }

                let req_id = alert.id.clone();
                alert.interactive_hook = true;
                if let Some(ref mut perm) = alert.pending_permission {
                    perm.interactive_hook = true;
                    perm.request_id = req_id.clone();
                }

                let (tx, rx) = mpsc::sync_channel::<UserPermVerdict>(1);
                {
                    let mut g = self.inner.lock().unwrap();
                    g.pending.insert(
                        req_id.clone(),
                        PendingHookWaiter {
                            tx,
                            session_key: alert.conversation_id.clone(),
                            agent_lower: parsed.agent_lower,
                            rule_key: parsed.rule_key,
                        },
                    );
                }

                on_outcome(AgentHookOutcome::Show(alert.clone()));

                let verdict = match rx.recv_timeout(wait_timeout) {
                    Ok(v) => v,
                    Err(_) => {
                        if let Ok(mut g) = self.inner.lock() {
                            g.pending.remove(&req_id);
                        }
                        UserPermVerdict::DeferToApp
                    }
                };
                // Once permission is resolved, mark session as actively executing the approved tool
                if matches!(verdict, UserPermVerdict::Allow) {
                    if let Ok(mut g) = self.inner.lock() {
                        if let Some(sess) = g.live_sessions.get_mut(&alert.conversation_id) {
                            sess.working = true;
                            sess.activity = if !parsed.tool_name.is_empty() {
                                format!("Running {}...", parsed.tool_name)
                            } else {
                                format!("{} is working...", parsed.agent)
                            };
                        }
                    }
                }
                on_outcome(AgentHookOutcome::ClearSession(alert.conversation_id.clone()));
                format_hook_verdict_json(dialect, &verdict)
            }
        }
    }
}

struct ParsedExternalHook {
    outcome: AgentHookOutcome,
    interactive_dialect: Option<HookReplyDialect>,
    agent: String,
    agent_lower: String,
    session_key: String,
    title: String,
    event: String,
    tool_name: String,
    tool_task: Option<RunningTaskItem>,
    prompt_preview: String,
    user_prompt_full: String,
    assistant_message_full: String,
    transcript_path: Option<PathBuf>,
    last_message: String,
    rule_key: String,
}

pub fn parse_external_agent_hook(path_and_query: &str, body: &str) -> AgentHookOutcome {
    parse_external_agent_hook_detailed(path_and_query, body).outcome
}

fn parse_external_agent_hook_detailed(path_and_query: &str, body: &str) -> ParsedExternalHook {
    let (path, query_str) = match path_and_query.split_once('?') {
        Some((p, q)) => (p, q),
        None => (path_and_query, ""),
    };
    let q = parse_query_params(query_str);
    let json: serde_json::Value =
        serde_json::from_str(body.trim()).unwrap_or(serde_json::Value::Null);

    let agent_raw = q
        .get("agent")
        .or_else(|| q.get("tool"))
        .map(|s| s.as_str())
        .or_else(|| json.get("agent").and_then(|v| v.as_str()))
        .or_else(|| json.get("tool").and_then(|v| v.as_str()))
        .unwrap_or_else(|| {
            let lp = path.to_ascii_lowercase();
            if lp.contains("claude") {
                "claude"
            } else if lp.contains("codex") {
                "codex"
            } else if lp.contains("gemini") {
                "gemini"
            } else if lp.contains("hermes") {
                "hermes"
            } else if lp.contains("cursor") {
                "cursor"
            } else if lp.contains("opencode") {
                "opencode"
            } else if lp.contains("antigravity") {
                "antigravity"
            } else {
                "agent"
            }
        });
    let agent = normalize_agent_name(agent_raw);
    let agent_lower = agent.to_ascii_lowercase();

    let session_id = json
        .get("session_id")
        .or_else(|| json.get("conversationId"))
        .or_else(|| json.get("conversation_id"))
        .and_then(|v| v.as_str())
        .or_else(|| q.get("csid").map(|s| s.as_str()))
        .or_else(|| q.get("sessionId").map(|s| s.as_str()))
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("default");
    let session_key = format!("{agent}:{session_id}");

    let cwd_title = json
        .get("cwd")
        .and_then(|v| v.as_str())
        .and_then(|p| Path::new(p).file_name())
        .map(|f| f.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty());
    let title = json
        .get("title")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .map(|s| s.to_string())
        .or(cwd_title)
        .unwrap_or_else(|| agent.clone());

    let event = json
        .get("hook_event_name")
        .or_else(|| json.get("hookEventName"))
        .or_else(|| json.get("event"))
        .and_then(|v| v.as_str())
        .or_else(|| q.get("event").map(|s| s.as_str()))
        .or_else(|| q.get("type").map(|s| s.as_str()))
        .unwrap_or("");

    let seq = HOOK_REQ_SEQ.fetch_add(1, Ordering::Relaxed);
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();

    let tool_name = json
        .get("tool_name")
        .and_then(|v| v.as_str())
        .or_else(|| {
            json.get("toolCall")
                .and_then(|tc| tc.get("name"))
                .and_then(|v| v.as_str())
        })
        .unwrap_or("");

    let tool_input_val = json
        .get("tool_input")
        .or_else(|| json.get("toolCall").and_then(|tc| tc.get("args")));

    let cmd_full = tool_input_val
        .and_then(|ti| {
            ti.get("command")
                .or_else(|| ti.get("cmd"))
                .or_else(|| ti.get("CommandLine"))
                .or_else(|| ti.get("file_path"))
                .or_else(|| ti.get("path"))
                .or_else(|| ti.get("Path"))
                .or_else(|| ti.get("url"))
                .or_else(|| ti.get("description"))
                .and_then(|v| v.as_str())
                .map(|s| s.to_string())
                .or_else(|| {
                    if ti.is_object() {
                        Some(ti.to_string())
                    } else {
                        None
                    }
                })
        })
        .unwrap_or_default();

    let msg_text = json
        .get("message")
        .or_else(|| json.get("last_assistant_message"))
        .or_else(|| json.get("detail"))
        .and_then(|v| v.as_str())
        .or_else(|| q.get("message").map(|s| s.as_str()))
        .unwrap_or("");

    let user_prompt_full = json
        .get("prompt")
        .or_else(|| json.get("user_prompt"))
        .and_then(|v| v.as_str())
        .map(|p| p.trim().to_string())
        .unwrap_or_default();
    let prompt_preview = if !user_prompt_full.is_empty() {
        clean_snippet(&user_prompt_full, 72)
    } else {
        String::new()
    };
    let assistant_message_full = json
        .get("last_assistant_message")
        .or_else(|| json.get("assistant_message"))
        .or_else(|| json.get("message"))
        .and_then(|v| v.as_str())
        .map(|m| m.trim().to_string())
        .unwrap_or_default();
    let transcript_path = json
        .get("transcript_path")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from);

    let tool_desc = tool_input_val
        .and_then(|ti| ti.get("description").and_then(|v| v.as_str()))
        .unwrap_or("");

    let tool_task = if !tool_name.is_empty() {
        let lower_tool = tool_name.to_ascii_lowercase();
        let kind = if matches!(
            lower_tool.as_str(),
            "bash" | "shell" | "terminal" | "run_command" | "run_shell_command" | "powershell"
        ) {
            "command"
        } else if matches!(
            lower_tool.as_str(),
            "task" | "agent" | "subagent" | "invoke_subagent"
        ) {
            "subagent"
        } else {
            "tool"
        };
        let label = if !tool_desc.is_empty() && tool_desc != cmd_full {
            format!("{tool_name}: {}", clean_snippet(tool_desc, 48))
        } else {
            tool_name.to_string()
        };
        let detail = if !cmd_full.is_empty() {
            clean_snippet(&cmd_full, 92)
        } else {
            clean_snippet(tool_desc, 92)
        };
        Some(RunningTaskItem {
            kind: kind.to_string(),
            label,
            detail,
        })
    } else {
        None
    };

    let last_msg_clean = if !msg_text.is_empty() {
        clean_snippet(msg_text, 220)
    } else {
        String::new()
    };

    let rule_target = if !cmd_full.is_empty() {
        cmd_full.as_str()
    } else {
        tool_name
    };
    let rule_key = format!("{tool_name}:{rule_target}");

    let mk_result = |outcome: AgentHookOutcome,
                     interactive_dialect: Option<HookReplyDialect>|
     -> ParsedExternalHook {
        ParsedExternalHook {
            outcome,
            interactive_dialect,
            agent: agent.clone(),
            agent_lower: agent_lower.clone(),
            session_key: session_key.clone(),
            title: title.clone(),
            event: event.to_string(),
            tool_name: tool_name.to_string(),
            tool_task: tool_task.clone(),
            prompt_preview: prompt_preview.clone(),
            user_prompt_full: user_prompt_full.clone(),
            assistant_message_full: assistant_message_full.clone(),
            transcript_path: transcript_path.clone(),
            last_message: last_msg_clean.clone(),
            rule_key: rule_key.clone(),
        }
    };

    match event {
        "PermissionRequest" | "BeforeTool" | "blocked" | "permission" => {
            let interactive_dialect = if event == "BeforeTool"
                || (agent_lower == "gemini" && event == "PermissionRequest")
            {
                Some(HookReplyDialect::GeminiBeforeTool)
            } else if event == "PermissionRequest" {
                Some(HookReplyDialect::PermissionRequest)
            } else {
                None
            };
            let detail = if !msg_text.is_empty() {
                clean_snippet(msg_text, 104)
            } else if !tool_name.is_empty() && !cmd_full.is_empty() {
                format!("Allow {tool_name}: {}", clean_snippet(&cmd_full, 76))
            } else if !tool_name.is_empty() {
                format!("Allow running {tool_name}?")
            } else {
                format!("{agent} is requesting permission")
            };
            let card_title = if !tool_name.is_empty() {
                format!("Allow {tool_name}?")
            } else {
                format!("Allow {agent} action?")
            };
            let req_id = format!("ext-perm:{session_key}:{tool_name}:{now_ms}:{seq}");
            let perm = PendingPermission {
                step_index: seq,
                kind: "permission".to_string(),
                tool_name: if !tool_name.is_empty() {
                    tool_name.to_string()
                } else {
                    agent.clone()
                },
                title: card_title,
                command_or_detail: if !cmd_full.is_empty() {
                    cmd_full.clone()
                } else {
                    msg_text.to_string()
                },
                options: Vec::new(),
                target_scope: if !cmd_full.is_empty() {
                    cmd_full.clone()
                } else {
                    tool_name.to_string()
                },
                request_id: req_id.clone(),
                interactive_hook: interactive_dialect.is_some(),
            };
            mk_result(
                AgentHookOutcome::Show(AgentAlert {
                    id: req_id,
                    agent: agent.clone(),
                    kind: "permission".to_string(),
                    title: title.clone(),
                    detail,
                    conversation_id: session_key.clone(),
                    interactive_hook: interactive_dialect.is_some(),
                    pending_permission: Some(perm),
                }),
                interactive_dialect,
            )
        }
        "Notification" => {
            let ntype = json
                .get("notification_type")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            if ntype == "permission_prompt" {
                let detail = if !msg_text.is_empty() {
                    clean_snippet(msg_text, 104)
                } else {
                    format!("{agent} is waiting for permission approval")
                };
                let req_id = format!("ext-nperm:{session_key}:{now_ms}:{seq}");
                mk_result(
                    AgentHookOutcome::Show(AgentAlert {
                        id: req_id,
                        agent: agent.clone(),
                        kind: "permission".to_string(),
                        title: title.clone(),
                        detail: detail.clone(),
                        conversation_id: session_key.clone(),
                        interactive_hook: false,
                        pending_permission: Some(PendingPermission {
                            step_index: seq,
                            kind: "permission".to_string(),
                            tool_name: agent.clone(),
                            title: detail,
                            ..Default::default()
                        }),
                    }),
                    None,
                )
            } else if ntype == "elicitation_dialog"
                || ntype == "idle_prompt"
                || !msg_text.is_empty()
            {
                let detail = if !msg_text.is_empty() {
                    clean_snippet(msg_text, 104)
                } else {
                    format!("{agent} is waiting for your response")
                };
                mk_result(
                    AgentHookOutcome::Show(AgentAlert {
                        id: format!("ext-ninput:{session_key}:{now_ms}:{seq}"),
                        agent: agent.clone(),
                        kind: "input".to_string(),
                        title: title.clone(),
                        detail,
                        conversation_id: session_key.clone(),
                        interactive_hook: false,
                        pending_permission: None,
                    }),
                    None,
                )
            } else {
                mk_result(AgentHookOutcome::Ignore, None)
            }
        }
        "AskUserQuestion" | "input" | "question" => {
            let detail = if !msg_text.is_empty() {
                clean_snippet(msg_text, 104)
            } else {
                format!("{agent} is asking for your input")
            };
            mk_result(
                AgentHookOutcome::Show(AgentAlert {
                    id: format!("ext-ask:{session_key}:{now_ms}:{seq}"),
                    agent: agent.clone(),
                    kind: "input".to_string(),
                    title: title.clone(),
                    detail,
                    conversation_id: session_key.clone(),
                    interactive_hook: false,
                    pending_permission: None,
                }),
                None,
            )
        }
        "Stop" | "AfterAgent" | "done" | "completed" => {
            let detail = if !msg_text.is_empty() {
                clean_snippet(msg_text, 104)
            } else {
                "Task completed.".to_string()
            };
            mk_result(
                AgentHookOutcome::Show(AgentAlert {
                    id: format!("ext-done:{session_key}:{now_ms}:{seq}"),
                    agent: agent.clone(),
                    kind: "done".to_string(),
                    title: title.clone(),
                    detail,
                    conversation_id: session_key.clone(),
                    interactive_hook: false,
                    pending_permission: None,
                }),
                None,
            )
        }
        "PreToolUse" if tool_name == "AskUserQuestion" => mk_result(
            AgentHookOutcome::Show(AgentAlert {
                id: format!("ext-preask:{session_key}:{now_ms}:{seq}"),
                agent: agent.clone(),
                kind: "input".to_string(),
                title: title.clone(),
                detail: "Waiting for your answer".to_string(),
                conversation_id: session_key.clone(),
                interactive_hook: false,
                pending_permission: None,
            }),
            None,
        ),
        "UserPromptSubmit" | "BeforeAgent" | "PreToolUse" | "PostToolUse" | "AfterTool"
        | "SessionEnd" | "working" => {
            mk_result(AgentHookOutcome::ClearSession(session_key.clone()), None)
        }
        _ => mk_result(AgentHookOutcome::Ignore, None),
    }
}

pub fn start_agent_hook_server<F>(broker: AgentPermissionBroker, on_outcome: F)
where
    F: Fn(AgentHookOutcome) + Send + Sync + 'static,
{
    let cb = Arc::new(on_outcome);
    std::thread::spawn(move || {
        let Ok(listener) = TcpListener::bind(("127.0.0.1", AGENT_HOOK_PORT)) else {
            return;
        };
        for stream in listener.incoming().flatten() {
            let broker_conn = broker.clone();
            let cb_conn = Arc::clone(&cb);
            std::thread::spawn(move || {
                let _ = stream.set_read_timeout(Some(Duration::from_millis(1500)));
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
                                        if let Some(rest) = line
                                            .to_ascii_lowercase()
                                            .strip_prefix("content-length:")
                                        {
                                            content_len = rest.trim().parse::<usize>().unwrap_or(0);
                                        }
                                    }
                                }
                            }
                            if let Some(hend) = header_end {
                                if buf.len() >= hend + content_len || buf.len() > 128 * 1024 {
                                    break;
                                }
                            }
                        }
                        Err(_) => break,
                    }
                }

                let resp_json = if let Some(hend) = header_end {
                    let head_str = String::from_utf8_lossy(&buf[..hend]);
                    let first_line = head_str.lines().next().unwrap_or("");
                    let path_and_query = first_line.split_whitespace().nth(1).unwrap_or("/");
                    let body_end = (hend + content_len).min(buf.len());
                    let body_str = String::from_utf8_lossy(&buf[hend..body_end]);
                    broker_conn.handle_hook_request_blocking(
                        path_and_query,
                        &body_str,
                        Duration::from_secs(580),
                        |outcome| {
                            cb_conn(outcome);
                        },
                    )
                } else {
                    "{}".to_string()
                };

                let http_resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{}",
                    resp_json.len(),
                    resp_json
                );
                let _ = s.write_all(http_resp.as_bytes());
                let _ = s.flush();
            });
        }
    });
}

/// CLI helper (`metrolist-dynamic-island.exe --agent-hook <agent>`) for command-only agent hooks (Codex CLI, Gemini CLI).
pub fn forward_cli_agent_hook(agent_arg: &str) {
    let mut stdin_buf = String::new();
    let _ = std::io::stdin().read_to_string(&mut stdin_buf);

    // Fast liveness probe so CLI hooks fail open in <250ms if Dynamic Island is closed
    let addr: SocketAddr = ([127, 0, 0, 1], AGENT_HOOK_PORT).into();
    if TcpStream::connect_timeout(&addr, Duration::from_millis(250)).is_err() {
        println!("{{}}");
        return;
    }

    let is_interactive_perm = stdin_buf.contains("\"PermissionRequest\"")
        || stdin_buf.contains("\"BeforeTool\"");
    let timeout_ms = if is_interactive_perm { 590_000 } else { 1_200 };

    let url = format!(
        "http://127.0.0.1:{AGENT_HOOK_PORT}/agent/hook?agent={}",
        agent_arg.trim()
    );
    let headers = [("Content-Type", "application/json")];
    match http_request("POST", &url, &headers, Some(stdin_buf.as_bytes()), timeout_ms) {
        Ok(resp) if (200..300).contains(&resp.status) && !resp.body.trim().is_empty() => {
            println!("{}", resp.body.trim());
        }
        _ => {
            println!("{{}}");
        }
    }
}

/// Non-destructively registers our command hook into `~/.codex/hooks.json` if Codex is installed,
/// ensuring `PermissionRequest` uses `timeout: 600` so the user can choose options 1-4 in Dynamic Island.
pub fn ensure_codex_hooks_registered(island_exe: &Path) {
    let Some(home) = std::env::var_os("USERPROFILE") else {
        return;
    };
    let hooks_path = Path::new(&home).join(".codex").join("hooks.json");
    if !hooks_path.is_file() {
        return;
    }
    let Ok(raw) = fs::read_to_string(&hooks_path) else {
        return;
    };
    let Ok(mut root) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return;
    };
    let Some(hooks_obj) = root.get_mut("hooks").and_then(|v| v.as_object_mut()) else {
        return;
    };

    if raw.contains("--agent-hook codex") {
        // Upgrade existing PermissionRequest timeout from 3s -> 600s and ensure PreToolUse is wired for live task tracking
        let mut upgraded = false;
        if let Some(perm_arr) = hooks_obj
            .get_mut("PermissionRequest")
            .and_then(|v| v.as_array_mut())
        {
            for group in perm_arr {
                if let Some(inner) = group.get_mut("hooks").and_then(|h| h.as_array_mut()) {
                    for h in inner {
                        let is_ours = h
                            .get("command")
                            .and_then(|c| c.as_str())
                            .is_some_and(|c| c.contains("--agent-hook codex"));
                        let cur_to = h.get("timeout").and_then(|t| t.as_u64()).unwrap_or(0);
                        if is_ours && cur_to < 300 {
                            h["timeout"] = serde_json::json!(600);
                            upgraded = true;
                        }
                    }
                }
            }
        }
        let exe_norm = island_exe.to_string_lossy().replace('\\', "/");
        let cmd = format!("\"{exe_norm}\" --agent-hook codex");
        let has_pre_tool = hooks_obj
            .get("PreToolUse")
            .and_then(|v| v.as_array())
            .is_some_and(|arr| arr.iter().any(|g| g.to_string().contains("--agent-hook codex")));
        if !has_pre_tool {
            if let Some(arr) = hooks_obj
                .entry("PreToolUse".to_string())
                .or_insert_with(|| serde_json::json!([]))
                .as_array_mut()
            {
                arr.push(serde_json::json!({
                    "hooks": [{ "type": "command", "command": cmd, "timeout": 3 }]
                }));
                upgraded = true;
            }
        }
        if upgraded {
            if let Ok(pretty) = serde_json::to_string_pretty(&root) {
                let _ = fs::write(&hooks_path, pretty);
            }
        }
        return;
    }

    let bak = hooks_path.with_extension("json.island.bak");
    if !bak.exists() {
        let _ = fs::copy(&hooks_path, &bak);
    }

    let exe_norm = island_exe.to_string_lossy().replace('\\', "/");
    let cmd = format!("\"{exe_norm}\" --agent-hook codex");

    for (ev, timeout_secs) in [
        ("PermissionRequest", 600u64),
        ("PreToolUse", 3u64),
        ("Stop", 3u64),
        ("UserPromptSubmit", 3u64),
        ("PostToolUse", 3u64),
    ] {
        let entry = serde_json::json!({
            "hooks": [
                {
                    "type": "command",
                    "command": cmd,
                    "timeout": timeout_secs
                }
            ]
        });
        let arr = hooks_obj
            .entry(ev.to_string())
            .or_insert_with(|| serde_json::json!([]));
        if let Some(vec) = arr.as_array_mut() {
            vec.push(entry);
        }
    }

    if let Ok(pretty) = serde_json::to_string_pretty(&root) {
        let _ = fs::write(&hooks_path, pretty);
    }
}

/// Non-destructively registers Gemini CLI hooks into `~/.gemini/settings.json` ONLY if Gemini CLI's
/// `settings.json` already exists on disk (never touches `~/.gemini/config/` which belongs to Antigravity).
pub fn ensure_gemini_cli_hooks_registered(island_exe: &Path) {
    let Some(home) = std::env::var_os("USERPROFILE") else {
        return;
    };
    let settings_path = Path::new(&home).join(".gemini").join("settings.json");
    if !settings_path.is_file() {
        return;
    }
    let Ok(raw) = fs::read_to_string(&settings_path) else {
        return;
    };
    if raw.contains("--agent-hook gemini") {
        return;
    }
    let Ok(mut root) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return;
    };
    let Some(root_obj) = root.as_object_mut() else {
        return;
    };

    let bak = settings_path.with_extension("json.island.bak");
    if !bak.exists() {
        let _ = fs::copy(&settings_path, &bak);
    }

    let exe_norm = island_exe.to_string_lossy().replace('\\', "/");
    let cmd = format!("\"{exe_norm}\" --agent-hook gemini");
    let hooks_val = root_obj
        .entry("hooks".to_string())
        .or_insert_with(|| serde_json::json!({}));
    if let Some(hooks_obj) = hooks_val.as_object_mut() {
        let bt_entry = serde_json::json!({
            "matcher": "run_shell_command|write_file|replace|mcp.*",
            "hooks": [
                {
                    "name": "dynamic-island-permission",
                    "type": "command",
                    "command": cmd,
                    "timeout": 600000
                }
            ]
        });
        if let Some(arr) = hooks_obj
            .entry("BeforeTool".to_string())
            .or_insert_with(|| serde_json::json!([]))
            .as_array_mut()
        {
            arr.push(bt_entry);
        }

        let after_entry = serde_json::json!({
            "hooks": [
                {
                    "name": "dynamic-island-done",
                    "type": "command",
                    "command": cmd,
                    "timeout": 3000
                }
            ]
        });
        for ev in ["AfterTool", "AfterAgent"] {
            if let Some(arr) = hooks_obj
                .entry(ev.to_string())
                .or_insert_with(|| serde_json::json!([]))
                .as_array_mut()
            {
                arr.push(after_entry.clone());
            }
        }
    }

    if let Ok(pretty) = serde_json::to_string_pretty(&root) {
        let _ = fs::write(&settings_path, pretty);
    }
}

pub fn focus_external_agent_window(agent: &str) -> bool {
    focus_external_agent_window_with_title(agent, "")
}

pub fn focus_external_agent_window_with_title(agent: &str, session_title: &str) -> bool {
    let lower = agent.to_ascii_lowercase();
    let candidates: &[&str] = if lower.contains("cursor") {
        &["Cursor.exe", "WindowsTerminal.exe", "Code.exe"]
    } else if lower.contains("antigravity") {
        &["Antigravity.exe", "Code.exe"]
    } else {
        &[
            "WindowsTerminal.exe",
            "Code.exe",
            "Cursor.exe",
            "Antigravity.exe",
            "pwsh.exe",
            "powershell.exe",
        ]
    };
    let clean_title = session_title.trim();
    if !clean_title.is_empty() {
        for exe in candidates {
            if let Ok((h, win_title, _)) = focus_window_by_exe_preferring_title(
                &exe.to_ascii_lowercase(),
                clean_title,
                None,
            ) {
                if h != 0 && window_title_matches_session(&win_title, clean_title) {
                    return true;
                }
            }
        }
    }
    for exe in candidates {
        if focus_window_by_exe(&exe.to_ascii_lowercase(), None).is_ok() {
            return true;
        }
    }
    false
}

pub fn inspect_conversation_pending_permission(
    conv_brain_dir: &Path,
    now: SystemTime,
) -> Option<PendingPermission> {
    match inspect_running_last_step(conv_brain_dir) {
        RunningStepCheck::ImmediateInput { perm, .. } => Some(perm),
        RunningStepCheck::MaybePermissionGate {
            perm, created_at, ..
        } => {
            if let Some(ts) = created_at {
                match now.duration_since(ts) {
                    Ok(elapsed) if elapsed < Duration::from_millis(2600) => return None,
                    Ok(_) => {}
                    // If ts is slightly ahead due to subsecond skew (<30s), wait; otherwise (synthetic fixture) allow
                    Err(e) if e.duration() < Duration::from_secs(30) => return None,
                    Err(_) => {}
                }
            }
            Some(perm)
        }
        RunningStepCheck::ActiveOrClear => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn temp_brain(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "island_agent_ev_{tag}_{}_{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let _ = fs::create_dir_all(&dir);
        dir
    }

    #[test]
    fn test_antigravity_completion_and_question_transitions_without_boot_spam() {
        let brain = temp_brain("transitions");
        let conv_done = "conv-done-1";
        let conv_ask = "conv-ask-2";

        let logs_done = brain.join(conv_done).join(".system_generated").join("logs");
        let logs_ask = brain.join(conv_ask).join(".system_generated").join("logs");
        fs::create_dir_all(&logs_done).unwrap();
        fs::create_dir_all(&logs_ask).unwrap();

        fs::write(
            logs_done.join("transcript.jsonl"),
            r#"{"step_index":1,"type":"USER_INPUT","created_at":"2026-12-19T03:50:00Z","content":"Build binary"}
{"step_index":2,"type":"PLANNER_RESPONSE","created_at":"2026-12-19T03:50:10Z","content":"Build selesai dan semua 17 unit test lulus.\n\n*Ponytail check - Dilewati: none.*"}
"#,
        )
        .unwrap();

        fs::write(
            logs_ask.join("transcript.jsonl"),
            r#"{"step_index":1,"type":"USER_INPUT","created_at":"2026-12-19T03:50:00Z","content":"Deploy app"}
{"step_index":2,"type":"PLANNER_RESPONSE","created_at":"2026-12-19T03:50:12Z","content":"Apakah Anda ingin saya langsung mengganti konfigurasi produksi sekarang?\n\n*Ponytail check - Dilewati: menunggu konfirmasi.*"}
"#,
        )
        .unwrap();

        let mut tracker = AgentTracker::new();
        let t0 = SystemTime::now();

        let initial = vec![
            AgSessionSummary {
                id: "old-idle".into(),
                title: "Old Session".into(),
                run_state: "RUN_STATE_IDLE".into(),
                ..Default::default()
            },
            AgSessionSummary {
                id: conv_done.into(),
                title: "Build Release".into(),
                run_state: "RUN_STATE_RUNNING".into(),
                ..Default::default()
            },
            AgSessionSummary {
                id: conv_ask.into(),
                title: "Deploy App".into(),
                run_state: "RUN_STATE_RUNNING".into(),
                ..Default::default()
            },
        ];
        let (alerts0, _) = tracker.evaluate_antigravity_sessions(&initial, &brain, t0);
        assert!(
            alerts0.is_empty(),
            "Initial boot snapshot must not spam alerts"
        );

        let after = vec![
            AgSessionSummary {
                id: conv_done.into(),
                title: "Build Release".into(),
                run_state: "RUN_STATE_IDLE".into(),
                update_time: "2026-12-19T03:50:10Z".into(),
                ..Default::default()
            },
            AgSessionSummary {
                id: conv_ask.into(),
                title: "Deploy App".into(),
                run_state: "RUN_STATE_IDLE".into(),
                update_time: "2026-12-19T03:50:12Z".into(),
                ..Default::default()
            },
        ];
        let (alerts1, _) =
            tracker.evaluate_antigravity_sessions(&after, &brain, t0 + Duration::from_secs(2));
        assert_eq!(alerts1.len(), 2, "Expected 2 transition alerts");

        // When user replies to conv_ask and session resumes running without pending gate, input alert MUST auto-clear!
        fs::write(
            logs_ask.join("transcript.jsonl"),
            r#"{"step_index":1,"type":"USER_INPUT","created_at":"2026-12-19T03:50:00Z","content":"Deploy app"}
{"step_index":2,"type":"PLANNER_RESPONSE","created_at":"2026-12-19T03:50:12Z","content":"Apakah Anda ingin saya langsung mengganti konfigurasi produksi sekarang?"}
{"step_index":3,"type":"USER_INPUT","created_at":"2026-12-19T03:50:25Z","content":"Ya lanjutkan"}
"#,
        )
        .unwrap();
        let resumed = vec![AgSessionSummary {
            id: conv_ask.into(),
            title: "Deploy App".into(),
            run_state: "RUN_STATE_RUNNING".into(),
            update_time: "2026-12-19T03:50:26Z".into(),
            ..Default::default()
        }];
        let (_, cleared_on_resume) =
            tracker.evaluate_antigravity_sessions(&resumed, &brain, t0 + Duration::from_secs(4));
        assert!(
            cleared_on_resume.contains(&conv_ask.to_string()),
            "Resumed session must clear previous turn-end input alert, got cleared={cleared_on_resume:?}"
        );

        let done_alert = alerts1
            .iter()
            .find(|a| a.conversation_id == conv_done)
            .unwrap();
        assert_eq!(done_alert.kind, "done");
        assert_eq!(done_alert.agent, "Antigravity");
        assert!(done_alert.detail.contains("17 unit test"));

        let ask_alert = alerts1
            .iter()
            .find(|a| a.conversation_id == conv_ask)
            .unwrap();
        assert_eq!(ask_alert.kind, "input");
        assert!(ask_alert.detail.contains("konfigurasi produksi"));

        let _ = fs::remove_dir_all(&brain);
    }

    #[test]
    fn test_antigravity_detects_permission_gate_and_ask_question_without_false_positive_on_running_task()
    {
        let brain = temp_brain("perm_gate");
        let conv_perm = "conv-perm-1";
        let conv_running_cmd = "conv-cmd-2";
        let conv_ask_tool = "conv-asktool-3";

        for cid in [conv_perm, conv_running_cmd, conv_ask_tool] {
            fs::create_dir_all(brain.join(cid).join(".system_generated").join("logs")).unwrap();
            fs::create_dir_all(brain.join(cid).join(".system_generated").join("tasks")).unwrap();
        }

        let perm_log = brain
            .join(conv_perm)
            .join(".system_generated")
            .join("logs")
            .join("transcript.jsonl");
        fs::write(
            &perm_log,
            r#"{"step_index":10,"type":"PLANNER_RESPONSE","status":"DONE","created_at":"2026-12-19T03:50:00Z","tool_calls":[{"name":"run_command","args":{"CommandLine":"rm -rf dist","toolSummary":"Clean dist folder"}}]}
"#,
        )
        .unwrap();

        let cmd_log = brain
            .join(conv_running_cmd)
            .join(".system_generated")
            .join("logs")
            .join("transcript.jsonl");
        fs::write(
            &cmd_log,
            r#"{"step_index":20,"type":"PLANNER_RESPONSE","status":"DONE","created_at":"2026-12-19T03:50:00Z","tool_calls":[{"name":"run_command","args":{"CommandLine":"cargo build --release","toolSummary":"Build release"}}]}
"#,
        )
        .unwrap();
        fs::write(
            brain
                .join(conv_running_cmd)
                .join(".system_generated")
                .join("tasks")
                .join("task-21.log"),
            "Compiling...",
        )
        .unwrap();

        let ask_log = brain
            .join(conv_ask_tool)
            .join(".system_generated")
            .join("logs")
            .join("transcript.jsonl");
        fs::write(
            &ask_log,
            r#"{"step_index":5,"type":"PLANNER_RESPONSE","status":"DONE","created_at":"2026-12-19T03:50:00Z","tool_calls":[{"name":"ask_question","args":{"questions":[{"question":"Pilih target deployment?"}]}}]}
"#,
        )
        .unwrap();

        let sessions = vec![
            AgSessionSummary {
                id: conv_perm.into(),
                title: "Clean Dist".into(),
                run_state: "RUN_STATE_RUNNING".into(),
                ..Default::default()
            },
            AgSessionSummary {
                id: conv_running_cmd.into(),
                title: "Cargo Build".into(),
                run_state: "RUN_STATE_RUNNING".into(),
                ..Default::default()
            },
            AgSessionSummary {
                id: conv_ask_tool.into(),
                title: "Deploy Wizard".into(),
                run_state: "RUN_STATE_RUNNING".into(),
                ..Default::default()
            },
        ];

        let mut tracker = AgentTracker::new();
        let t0 = SystemTime::now();
        let (a0, _) = tracker.evaluate_antigravity_sessions(&sessions, &brain, t0);
        assert!(
            a0.iter()
                .any(|a| a.conversation_id == conv_ask_tool && a.kind == "input"),
            "ask_question tool must immediately trigger input alert"
        );
        assert!(
            !a0.iter().any(|a| a.conversation_id == conv_perm),
            "Permission gate waits ~3.2s before alerting to avoid flashing on fast tools"
        );

        let (a1, _) =
            tracker.evaluate_antigravity_sessions(&sessions, &brain, t0 + Duration::from_secs(4));
        assert!(
            a1.iter()
                .any(|a| a.conversation_id == conv_perm && a.kind == "permission"),
            "Stalled permission-gated tool must emit permission alert"
        );
        assert!(
            !a1.iter().any(|a| a.conversation_id == conv_running_cmd),
            "Actively executing command with task log must NOT emit false permission alert"
        );

        fs::write(
            brain
                .join(conv_perm)
                .join(".system_generated")
                .join("tasks")
                .join("task-11.log"),
            "Running...",
        )
        .unwrap();
        let (_, cleared) =
            tracker.evaluate_antigravity_sessions(&sessions, &brain, t0 + Duration::from_secs(5));
        assert!(
            cleared.contains(&conv_perm.to_string()),
            "Approving permission must auto-clear the active permission alert"
        );

        let _ = fs::remove_dir_all(&brain);
    }

    #[test]
    fn test_external_claude_codex_and_generic_agent_hooks_parse_cleanly() {
        let claude_perm = parse_external_agent_hook(
            "/claude/hook",
            r#"{"session_id":"c-123","hook_event_name":"PermissionRequest","tool_name":"Bash","cwd":"C:\\Projects\\Demo","tool_input":{"command":"npm publish"}}"#,
        );
        match claude_perm {
            AgentHookOutcome::Show(a) => {
                assert_eq!(a.agent, "Claude Code");
                assert_eq!(a.kind, "permission");
                assert!(a.detail.contains("Bash") || a.detail.contains("npm publish"));
            }
            other => panic!("Expected Show(permission), got {other:?}"),
        }

        let claude_ask = parse_external_agent_hook(
            "/claude/hook",
            r#"{"session_id":"c-123","hook_event_name":"Notification","notification_type":"elicitation_dialog","message":"Pilih environment deploy"}"#,
        );
        match claude_ask {
            AgentHookOutcome::Show(a) => {
                assert_eq!(a.agent, "Claude Code");
                assert_eq!(a.kind, "input");
                assert!(a.detail.contains("Pilih environment"));
            }
            other => panic!("Expected Show(input), got {other:?}"),
        }

        let claude_done = parse_external_agent_hook(
            "/claude/hook",
            r#"{"session_id":"c-123","hook_event_name":"Stop","cwd":"C:\\Projects\\Demo","last_assistant_message":"Semua perubahan sudah di-commit."}"#,
        );
        match claude_done {
            AgentHookOutcome::Show(a) => {
                assert_eq!(a.agent, "Claude Code");
                assert_eq!(a.kind, "done");
                assert!(a.detail.contains("di-commit"));
            }
            other => panic!("Expected Show(done), got {other:?}"),
        }

        let codex_perm = parse_external_agent_hook(
            "/api/notify?type=blocked&tool=codex&csid=cx-9",
            r#"{"tool_name":"shell","message":"Menunggu izin perintah shell"}"#,
        );
        match codex_perm {
            AgentHookOutcome::Show(a) => {
                assert_eq!(a.agent, "Codex");
                assert_eq!(a.kind, "permission");
            }
            other => panic!("Expected Codex Show(permission), got {other:?}"),
        }

        let cleared = parse_external_agent_hook(
            "/claude/hook",
            r#"{"session_id":"c-123","hook_event_name":"PostToolUse","tool_name":"Bash"}"#,
        );
        assert_eq!(
            cleared,
            AgentHookOutcome::ClearSession("Claude Code:c-123".into())
        );
    }

    #[test]
    fn test_detects_read_file_and_run_command_pending_permission_with_unwrapped_command_for_chat() {
        let brain = temp_brain("chat_perm_card");
        let conv_read = "conv-read-perm";
        let conv_cmd = "conv-cmd-perm";
        let conv_sub = "conv-subagent-bg";

        for cid in [conv_read, conv_cmd, conv_sub] {
            fs::create_dir_all(brain.join(cid).join(".system_generated").join("logs")).unwrap();
        }

        // Exact production shape from 53f504c5: double-encoded Path outside workspace on read_file!
        fs::write(
            brain
                .join(conv_read)
                .join(".system_generated")
                .join("logs")
                .join("transcript.jsonl"),
            r#"{"step_index":69,"source":"MODEL","type":"PLANNER_RESPONSE","status":"DONE","created_at":"2026-12-19T05:29:45Z","tool_calls":[{"name":"read_file","args":{"Path":"\"C:\\\\Users\\\\didi\\\\Documents\\\\Last30Days\\\\raw-v3.md\""}}]}
"#,
        )
        .unwrap();

        // Parallel [update_focus, run_command] where update_focus already created steps/60 while run_command (61) waits on permission
        fs::create_dir_all(
            brain
                .join(conv_cmd)
                .join(".system_generated")
                .join("steps")
                .join("60"),
        )
        .unwrap();
        fs::write(
            brain
                .join(conv_cmd)
                .join(".system_generated")
                .join("logs")
                .join("transcript.jsonl"),
            r#"{"step_index":59,"source":"MODEL","type":"PLANNER_RESPONSE","status":"DONE","created_at":"2026-12-19T05:27:00Z","tool_calls":[{"name":"update_focus","args":{"focus":"\"Running diagnostics\""}},{"name":"run_command","args":{"CommandLine":"\"C:\\\\Users\\\\didi\\\\python.exe C:\\\\Users\\\\didi\\\\last30days.py --diagnose\"","toolSummary":"\"run last30days source diagnostics\""}}]}
"#,
        )
        .unwrap();

        // Non-gated orchestration tool invoke_subagent must NEVER show a false permission card
        fs::write(
            brain
                .join(conv_sub)
                .join(".system_generated")
                .join("logs")
                .join("transcript.jsonl"),
            r#"{"step_index":12,"source":"MODEL","type":"PLANNER_RESPONSE","status":"DONE","created_at":"2026-12-19T05:27:00Z","tool_calls":[{"name":"invoke_subagent","args":{"Role":"\"Researcher\""}}]}
"#,
        )
        .unwrap();

        let later = SystemTime::now() + Duration::from_secs(60);

        let p_read = inspect_conversation_pending_permission(&brain.join(conv_read), later)
            .expect("Stalled read_file must produce PendingPermission for chat");
        assert_eq!(p_read.kind, "permission");
        assert_eq!(p_read.tool_name, "read_file");
        assert_eq!(
            p_read.command_or_detail,
            r"C:\Users\didi\Documents\Last30Days\raw-v3.md"
        );

        let p_cmd = inspect_conversation_pending_permission(&brain.join(conv_cmd), later)
            .expect("Stalled run_command must produce PendingPermission for chat");
        assert_eq!(p_cmd.kind, "permission");
        assert!(p_cmd.title.contains("run last30days source diagnostics"));
        assert_eq!(
            p_cmd.command_or_detail,
            r"C:\Users\didi\python.exe C:\Users\didi\last30days.py --diagnose"
        );

        assert!(
            inspect_conversation_pending_permission(&brain.join(conv_sub), later).is_none(),
            "invoke_subagent must not produce a false permission card"
        );

        // Also verify AgentTracker alerts on read_file after threshold!
        let sessions = vec![AgSessionSummary {
            id: conv_read.into(),
            title: "Ide Konsep Video".into(),
            run_state: "RUN_STATE_RUNNING".into(),
            ..Default::default()
        }];
        let mut tracker = AgentTracker::new();
        let t0 = SystemTime::now();
        let _ = tracker.evaluate_antigravity_sessions(&sessions, &brain, t0);
        let (alerts, _) =
            tracker.evaluate_antigravity_sessions(&sessions, &brain, t0 + Duration::from_secs(4));
        assert_eq!(alerts.len(), 1);
        assert_eq!(alerts[0].kind, "permission");

        let _ = fs::remove_dir_all(&brain);
    }

    fn wait_pending_id(broker: &AgentPermissionBroker, label: &str) -> String {
        for _ in 0..100 {
            if let Some(id) = broker.first_pending_request_id() {
                return id;
            }
            std::thread::sleep(Duration::from_millis(15));
        }
        panic!("{label}");
    }

    #[test]
    fn test_interactive_permission_broker_resolves_1234_for_claude_codex_and_gemini() {
        let dir = temp_brain("perm_broker_1234");
        let rules_path = dir.join("island-permissions.json");
        let broker = AgentPermissionBroker::new(Some(rules_path.clone()));

        // 1. Claude Code Option 1 (Yes, allow this time) -> one-time allow only
        let claude_body = r#"{"session_id":"c-sess-1","hook_event_name":"PermissionRequest","tool_name":"Bash","tool_input":{"command":"npm publish"}}"#;
        let b1 = broker.clone();
        let t_claude = std::thread::spawn(move || {
            b1.handle_hook_request_blocking(
                "/claude/hook",
                claude_body,
                Duration::from_secs(5),
                |_| {},
            )
        });
        let req_id_1 = wait_pending_id(&broker, "Claude request should be pending");
        assert!(broker.resolve_decision(&req_id_1, 1, ""));
        let out_claude = t_claude.join().unwrap();
        let v_claude: serde_json::Value = serde_json::from_str(&out_claude).unwrap();
        assert_eq!(
            v_claude["hookSpecificOutput"]["decision"]["behavior"],
            "allow"
        );

        // Option 1 must NOT cache for next identical call -> Option 4 (No + tell agent what to do) denies with message!
        let b1b = broker.clone();
        let t_claude_deny = std::thread::spawn(move || {
            b1b.handle_hook_request_blocking(
                "/claude/hook",
                claude_body,
                Duration::from_secs(5),
                |_| {},
            )
        });
        let req_id_deny = wait_pending_id(&broker, "Second Claude call after Option 1 must ask again");
        assert!(broker.resolve_decision(&req_id_deny, 4, "Run npm pack --dry-run instead"));
        let out_deny = t_claude_deny.join().unwrap();
        let v_deny: serde_json::Value = serde_json::from_str(&out_deny).unwrap();
        assert_eq!(v_deny["hookSpecificOutput"]["decision"]["behavior"], "deny");
        assert_eq!(
            v_deny["hookSpecificOutput"]["decision"]["message"],
            "Run npm pack --dry-run instead"
        );

        // 2. Codex Option 2 (Yes, and always allow in this conversation) -> caches for same session_id only!
        let codex_s1 = r#"{"session_id":"cx-1","hook_event_name":"PermissionRequest","tool_name":"shell","tool_input":{"command":"cargo test"}}"#;
        let codex_s2 = r#"{"session_id":"cx-2","hook_event_name":"PermissionRequest","tool_name":"shell","tool_input":{"command":"cargo test"}}"#;
        let b2 = broker.clone();
        let t_codex = std::thread::spawn(move || {
            b2.handle_hook_request_blocking(
                "/agent/hook?agent=codex",
                codex_s1,
                Duration::from_secs(5),
                |_| {},
            )
        });
        let req_codex = wait_pending_id(&broker, "Codex cx-1 pending");
        assert!(broker.resolve_decision(&req_codex, 2, ""));
        let out_codex_1 = t_codex.join().unwrap();
        assert!(out_codex_1.contains("\"allow\""));

        // Second call in SAME session cx-1 returns immediately without blocking!
        let out_codex_cached = broker.handle_hook_request_blocking(
            "/agent/hook?agent=codex",
            codex_s1,
            Duration::from_millis(80),
            |_| {},
        );
        assert!(out_codex_cached.contains("\"allow\""));

        // Different session cx-2 is NOT auto-allowed by Option 2 (times out to "{}" after 80ms)
        let out_codex_other = broker.handle_hook_request_blocking(
            "/agent/hook?agent=codex",
            codex_s2,
            Duration::from_millis(80),
            |_| {},
        );
        assert_eq!(out_codex_other, "{}");

        // 3. Gemini CLI Option 3 (Yes, and always allow) -> persists to disk and outputs Gemini BeforeTool schema {"decision":"allow"}
        let gemini_body = r#"{"session_id":"g-1","hook_event_name":"BeforeTool","tool_name":"run_shell_command","tool_input":{"command":"pytest"}}"#;
        let b3 = broker.clone();
        let t_gem = std::thread::spawn(move || {
            b3.handle_hook_request_blocking(
                "/gemini/hook",
                gemini_body,
                Duration::from_secs(5),
                |_| {},
            )
        });
        let req_gem = wait_pending_id(&broker, "Gemini pending");
        assert!(broker.resolve_decision(&req_gem, 3, ""));
        let out_gem = t_gem.join().unwrap();
        let v_gem: serde_json::Value = serde_json::from_str(&out_gem).unwrap();
        assert_eq!(v_gem["decision"], "allow");

        // Reload a fresh broker from disk -> Option 3 persisted across sessions & restarts!
        let broker_reloaded = AgentPermissionBroker::new(Some(rules_path));
        let gemini_s2 = r#"{"session_id":"g-999","hook_event_name":"BeforeTool","tool_name":"run_shell_command","tool_input":{"command":"pytest"}}"#;
        let out_gem_persisted = broker_reloaded.handle_hook_request_blocking(
            "/gemini/hook",
            gemini_s2,
            Duration::from_millis(80),
            |_| {},
        );
        let v_gem2: serde_json::Value = serde_json::from_str(&out_gem_persisted).unwrap();
        assert_eq!(v_gem2["decision"], "allow");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_live_external_agent_activity_tracks_claude_codex_hermes_running_tasks() {
        let broker = AgentPermissionBroker::new(None);

        // 1. Claude Code starts prompt + runs Bash tool
        let _ = broker.handle_hook_request_blocking(
            "/claude/hook",
            r#"{"session_id":"cl-1","hook_event_name":"UserPromptSubmit","cwd":"C:\\Work\\ApiApp","prompt":"Run test suite"}"#,
            Duration::from_millis(50),
            |_| {},
        );
        let snap1 = broker.snapshot_active_sessions();
        let cl1 = snap1.iter().find(|s| s.agent == "Claude Code").expect("Claude session active");
        assert!(cl1.working);

        let _ = broker.handle_hook_request_blocking(
            "/claude/hook",
            r#"{"session_id":"cl-1","hook_event_name":"PreToolUse","cwd":"C:\\Work\\ApiApp","tool_name":"Bash","tool_input":{"command":"pytest -q","description":"Run pytest suite"}}"#,
            Duration::from_millis(50),
            |_| {},
        );
        let snap2 = broker.snapshot_active_sessions();
        let cl2 = snap2.iter().find(|s| s.agent == "Claude Code").unwrap();
        assert!(cl2.working);
        assert!(
            cl2.running_tasks
                .iter()
                .any(|t| t.label.contains("Bash") && t.detail.contains("pytest -q")),
            "Expected Bash pytest task, got {:?}",
            cl2.running_tasks
        );

        // 2. Hermes & Codex simultaneously run tasks
        let _ = broker.handle_hook_request_blocking(
            "/agent/hook?agent=hermes",
            r#"{"session_id":"hm-1","hook_event_name":"PreToolUse","tool_name":"terminal","tool_input":{"command":"python eval.py"}}"#,
            Duration::from_millis(50),
            |_| {},
        );
        let _ = broker.handle_hook_request_blocking(
            "/agent/hook?agent=codex",
            r#"{"session_id":"cx-7","hook_event_name":"PreToolUse","tool_name":"shell","tool_input":{"command":"cargo check"}}"#,
            Duration::from_millis(50),
            |_| {},
        );
        let snap3 = broker.snapshot_active_sessions();
        assert!(snap3.iter().any(|s| s.agent == "Hermes" && s.working && !s.running_tasks.is_empty()));
        assert!(snap3.iter().any(|s| s.agent == "Codex" && s.working && !s.running_tasks.is_empty()));

        // 3. PostToolUse clears the finished tool while keeping session working ("Thinking...") AND records intermediate assistant message
        let _ = broker.handle_hook_request_blocking(
            "/claude/hook",
            r#"{"session_id":"cl-1","hook_event_name":"PostToolUse","tool_name":"Bash","last_assistant_message":"Unit tests passed, checking lints next..."}"#,
            Duration::from_millis(50),
            |_| {},
        );
        let snap4 = broker.snapshot_active_sessions();
        let cl4 = snap4.iter().find(|s| s.agent == "Claude Code").unwrap();
        assert!(cl4.working);
        assert!(cl4.running_tasks.is_empty());
        assert_eq!(cl4.messages.len(), 2, "Expected user prompt + intermediate assistant message, got {:?}", cl4.messages);
        assert_eq!(cl4.messages[0].role, "user");
        assert_eq!(cl4.messages[1].role, "assistant");
        assert!(cl4.messages[1].text.contains("checking lints next"));

        // 4. Stop marks session idle
        let _ = broker.handle_hook_request_blocking(
            "/claude/hook",
            r#"{"session_id":"cl-1","hook_event_name":"Stop","last_assistant_message":"All tests passed."}"#,
            Duration::from_millis(50),
            |_| {},
        );
        let snap5 = broker.snapshot_active_sessions();
        let cl5 = snap5.iter().find(|s| s.agent == "Claude Code").unwrap();
        assert!(!cl5.working);
    }

    #[test]
    fn test_in_island_permission_gate_supports_1234_and_persists_rules_across_all_agents() {
        let dir = temp_brain("in_island_perm_all");
        let rules_path = dir.join("island-permissions.json");
        let broker = AgentPermissionBroker::new(Some(rules_path.clone()));

        // 1. Hermes Option 2 (always allow in this conversation)
        let b_h = broker.clone();
        let t_hermes = std::thread::spawn(move || {
            b_h.request_in_island_permission(
                "Hermes",
                "api:hermes:s-1",
                "Hermes Session",
                "run_command",
                "Allow echo hello?",
                "echo hello",
                "echo hello",
                Duration::from_secs(5),
                |_, _| {},
            )
        });
        let req_h = wait_pending_id(&broker, "Hermes perm waiting");
        assert!(req_h.starts_with("in-island-perm:"));
        assert!(broker.resolve_decision(&req_h, 2, ""));
        assert_eq!(t_hermes.join().unwrap(), UserPermVerdict::Allow);

        // Same session auto-allows immediately without blocking!
        let cached = broker.request_in_island_permission(
            "Hermes",
            "api:hermes:s-1",
            "Hermes Session",
            "run_command",
            "Allow echo hello?",
            "echo hello",
            "echo hello",
            Duration::from_millis(30),
            |_, _| {},
        );
        assert_eq!(cached, UserPermVerdict::Allow);

        // 2. GPT Option 4 (Deny + tell agent what to do instead)
        let b_g = broker.clone();
        let t_gpt = std::thread::spawn(move || {
            b_g.request_in_island_permission(
                "GPT",
                "api:gpt:s-9",
                "GPT Session",
                "write_file",
                "Allow writing notes.md?",
                "C:\\Temp\\notes.md",
                "C:\\Temp\\notes.md",
                Duration::from_secs(5),
                |_, _| {},
            )
        });
        let req_g = wait_pending_id(&broker, "GPT perm waiting");
        assert!(broker.resolve_decision(&req_g, 4, "Write to draft.md instead"));
        assert_eq!(
            t_gpt.join().unwrap(),
            UserPermVerdict::Deny("Write to draft.md instead".to_string())
        );

        let _ = fs::remove_dir_all(&dir);
    }
}
