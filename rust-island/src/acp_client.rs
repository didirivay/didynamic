use crate::agent_events::{
    AgentAlert, AgentHookOutcome, AgentPermissionBroker, PendingPermission, RunningTaskItem,
    UserPermVerdict,
};
use crate::antigravity::{
    default_ag_root, today_utc_date_prefix, AgMessage, AgOverview, AgSessionSummary, AgThread,
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, SyncSender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
pub const ACP_SESSION_PREFIX: &str = "acp:";

const DEFAULT_ACP_MODELS: &[&str] = &[
    "gemini-4-neon-high",
    "gemini-4-neon-xhigh",
    "gemini-4-carbon-high",
    "gemini-4-carbon-medium",
    "gemini-helium-xhigh",
    "gemini-4-hydrogen-xhigh",
    "gemini-pro-orchestrator-neon",
    "claude-opus-5-5-high",
    "claude-sonnet-5-5-high",
];

#[derive(Debug, Clone)]
struct AcpToolTrack {
    id: String,
    item: RunningTaskItem,
}

#[derive(Debug, Clone, Default)]
struct AcpSessionRecord {
    raw_id: String,
    cid: String,
    title: String,
    model: String,
    run_state: String,
    update_time: String,
    project_dir: String,
    loaded_in_proc: bool,
    takeover_transcript_len: u64,
    takeover_settle_until: Option<Instant>,
    messages: Vec<AgMessage>,
    streaming_msg_id: String,
    active_tools: Vec<AcpToolTrack>,
    plan_steps: Vec<RunningTaskItem>,
    active_activity: String,
    pending_permission: Option<PendingPermission>,
    pending_question: Option<PendingPermission>,
    queued_followup: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct StoredAcpSession {
    raw_id: String,
    cid: String,
    title: String,
    model: String,
    update_time: String,
    project_dir: String,
    messages: Vec<AgMessage>,
    #[serde(default)]
    pending_permission: Option<PendingPermission>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct StoredAcpLedger {
    #[serde(default)]
    sessions: Vec<StoredAcpSession>,
    #[serde(default)]
    tokens_by_day: HashMap<String, u64>,
    #[serde(default)]
    available_models: Vec<String>,
    #[serde(default)]
    active_default_model: String,
}

#[derive(Default)]
struct AcpStateInner {
    initialized: bool,
    available_models: Vec<String>,
    active_default_model: String,
    tokens_today: u64,
    sessions: Vec<AcpSessionRecord>,
    pending_rpcs: HashMap<u64, SyncSender<Result<serde_json::Value, String>>>,
    prompt_rpc_to_raw_sid: HashMap<u64, String>,
}

struct AcpProcessHandle {
    child: Child,
    stdin: Arc<Mutex<ChildStdin>>,
}

type UiEventCallback = Arc<dyn Fn(AcpUiEvent) + Send + Sync + 'static>;

#[derive(Debug, Clone)]
pub enum AcpUiEvent {
    ThreadChanged(String),
    Alert(AgentAlert),
    ClearAlert(String),
}

#[derive(Clone)]
pub struct AcpManager {
    state: Arc<Mutex<AcpStateInner>>,
    proc_slot: Arc<Mutex<Option<AcpProcessHandle>>>,
    rpc_seq: Arc<AtomicU64>,
    perm_broker: AgentPermissionBroker,
    storage_path: Option<PathBuf>,
    ag_root: Option<PathBuf>,
    ui_cb: Arc<Mutex<Option<UiEventCallback>>>,
}

pub fn resolve_agy_cli_exe() -> Option<PathBuf> {
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        let candidate = Path::new(&local).join("agy").join("bin").join("agy.exe");
        if candidate.is_file() {
            return Some(candidate);
        }
        let candidate_upper = Path::new(&local).join("agy").join("bin").join("agy.EXE");
        if candidate_upper.is_file() {
            return Some(candidate_upper);
        }
    }
    if let Some(home) = std::env::var_os("USERPROFILE") {
        let local_bin = Path::new(&home).join(".local").join("bin").join("agy.exe");
        if local_bin.is_file() {
            return Some(local_bin);
        }
    }
    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            for name in ["agy.exe", "agy.EXE", "agy.cmd"] {
                let p = dir.join(name);
                if p.is_file() {
                    return Some(p);
                }
            }
        }
    }
    None
}

pub fn is_agy_acp_available() -> bool {
    resolve_agy_cli_exe().is_some()
}

pub fn is_acp_conversation_id(cid: &str) -> bool {
    cid.starts_with(ACP_SESSION_PREFIX) && cid.len() > ACP_SESSION_PREFIX.len()
}

fn now_iso_approx() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    format!("{secs}")
}

fn default_workspace_cwd() -> String {
    if let Some(home) = std::env::var_os("USERPROFILE") {
        let docs = Path::new(&home).join("Documents");
        if docs.is_dir() {
            return docs.to_string_lossy().into_owned();
        }
        return PathBuf::from(home).to_string_lossy().into_owned();
    }
    std::env::current_dir()
        .unwrap_or_else(|_| PathBuf::from("."))
        .to_string_lossy()
        .into_owned()
}

fn summarize_acp_tool_item(
    name: &str,
    title: &str,
    args: Option<&serde_json::Value>,
) -> (RunningTaskItem, String, String, String) {
    let lower = name.to_ascii_lowercase();
    let kind = if lower.contains("command") || lower.contains("bash") || lower.contains("shell") {
        "command"
    } else if lower.contains("subagent") || lower.contains("workflow") {
        "subagent"
    } else if lower.contains("mcp") {
        "mcp"
    } else {
        "tool"
    };

    let cmd = args
        .and_then(|a| {
            a.get("CommandLine")
                .or_else(|| a.get("command"))
                .or_else(|| a.get("Path"))
                .or_else(|| a.get("DirectoryPath"))
                .or_else(|| a.get("query"))
                .and_then(|v| v.as_str())
        })
        .unwrap_or("");
    let summary = args
        .and_then(|a| a.get("toolSummary").and_then(|v| v.as_str()))
        .unwrap_or("");

    let label = if !summary.is_empty() {
        summary.to_string()
    } else if !title.trim().is_empty() && title.trim() != cmd.trim() {
        title.trim().to_string()
    } else if name.contains("read") && !cmd.is_empty() {
        let base = Path::new(cmd)
            .file_name()
            .map(|f| f.to_string_lossy().into_owned())
            .unwrap_or_else(|| cmd.to_string());
        format!("Reading {base}")
    } else if (name.contains("write") || name.contains("edit")) && !cmd.is_empty() {
        let base = Path::new(cmd)
            .file_name()
            .map(|f| f.to_string_lossy().into_owned())
            .unwrap_or_else(|| cmd.to_string());
        format!("Editing {base}")
    } else {
        name.to_string()
    };

    let detail: String = if !cmd.is_empty() {
        cmd.chars().take(92).collect()
    } else {
        title.trim().chars().take(92).collect()
    };

    let perm_title = if !summary.is_empty() {
        format!("Allow {summary}?")
    } else if !title.trim().is_empty() {
        format!("Allow {}?", title.trim().chars().take(72).collect::<String>())
    } else {
        format!("Allow running {name}?")
    };
    let full_detail = if !cmd.is_empty() {
        cmd.to_string()
    } else if let Some(a) = args {
        a.to_string()
    } else {
        title.to_string()
    };

    (
        RunningTaskItem {
            kind: kind.to_string(),
            label,
            detail,
        },
        perm_title,
        full_detail.clone(),
        full_detail,
    )
}

fn text_ends_with_question(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return false;
    }
    let last_line = trimmed
        .lines()
        .rev()
        .map(str::trim)
        .find(|l| !l.is_empty() && !l.starts_with("*Ponytail check"))
        .unwrap_or("");
    last_line.ends_with('?')
}

fn extract_acp_ask_question(args: Option<&serde_json::Value>, step_seq: u64) -> Option<PendingPermission> {
    let qs = args?.get("questions")?.as_array()?;
    let first = qs.first()?;
    let question = first
        .get("question")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or("")
        .to_string();
    let options: Vec<String> = first
        .get("options")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|o| o.as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    if question.is_empty() && options.is_empty() {
        return None;
    }
    let detail = options
        .iter()
        .enumerate()
        .map(|(i, o)| format!("{}. {o}", i + 1))
        .collect::<Vec<_>>()
        .join("\n");
    Some(PendingPermission {
        step_index: step_seq,
        kind: "input".to_string(),
        tool_name: "ask_question".to_string(),
        title: if question.is_empty() {
            "Choose an option:".to_string()
        } else {
            question
        },
        command_or_detail: detail,
        options,
        ..Default::default()
    })
}

impl AcpManager {
    pub fn new(perm_broker: AgentPermissionBroker) -> Self {
        Self::new_with_storage(perm_broker, None)
    }

    pub fn new_with_storage(perm_broker: AgentPermissionBroker, storage_path: Option<PathBuf>) -> Self {
        let today = today_utc_date_prefix();
        let mut inner = AcpStateInner {
            available_models: DEFAULT_ACP_MODELS.iter().map(|s| (*s).to_string()).collect(),
            active_default_model: "gemini-4-neon-high".to_string(),
            ..Default::default()
        };

        if let Some(ref sp) = storage_path {
            if let Ok(raw) = fs::read_to_string(sp) {
                if let Ok(ledger) = serde_json::from_str::<StoredAcpLedger>(&raw) {
                    if !ledger.available_models.is_empty() {
                        inner.available_models = ledger.available_models;
                    }
                    if !ledger.active_default_model.is_empty() {
                        inner.active_default_model = ledger.active_default_model;
                    }
                    inner.tokens_today = ledger.tokens_by_day.get(&today).copied().unwrap_or(0);
                    inner.sessions = ledger
                        .sessions
                        .into_iter()
                        .map(|s| AcpSessionRecord {
                            raw_id: s.raw_id,
                            cid: s.cid,
                            title: s.title,
                            model: s.model,
                            run_state: "RUN_STATE_IDLE".to_string(),
                            update_time: s.update_time,
                            project_dir: s.project_dir,
                            loaded_in_proc: false,
                            messages: s.messages,
                            pending_permission: s
                                .pending_permission
                                .filter(|p| p.kind == "input"),
                            ..Default::default()
                        })
                        .collect();
                }
            }
        }

        Self {
            state: Arc::new(Mutex::new(inner)),
            proc_slot: Arc::new(Mutex::new(None)),
            rpc_seq: Arc::new(AtomicU64::new(10)),
            perm_broker,
            storage_path,
            ag_root: default_ag_root(),
            ui_cb: Arc::new(Mutex::new(None)),
        }
    }

    #[cfg(test)]
    fn with_ag_root(mut self, ag_root: Option<PathBuf>) -> Self {
        self.ag_root = ag_root;
        self
    }

    fn transcript_len_for_raw_sid(&self, raw_sid: &str) -> u64 {
        self.ag_root
            .as_ref()
            .map(|r| {
                r.join("brain")
                    .join(raw_sid)
                    .join(".system_generated")
                    .join("logs")
                    .join("transcript.jsonl")
            })
            .and_then(|p| fs::metadata(p).ok())
            .map(|m| m.len())
            .unwrap_or(0)
    }

    fn disk_has_pending_permission(&self, raw_sid: &str) -> bool {
        self.ag_root
            .as_ref()
            .map(|r| r.join("brain").join(raw_sid))
            .and_then(|d| {
                crate::agent_events::inspect_conversation_pending_permission(&d, SystemTime::now())
            })
            .is_some()
    }

    fn rec_owns_live_state(rec: &AcpSessionRecord, cur_t_len: u64) -> bool {
        is_acp_conversation_id(&rec.cid)
            || rec.run_state == "RUN_STATE_RUNNING"
            || rec.pending_permission.is_some()
            || (rec.takeover_transcript_len > 0 && cur_t_len <= rec.takeover_transcript_len)
    }

    /// Re-syncs shared `~/.gemini/antigravity` sessions whenever Desktop writes newer steps to
    /// `transcript.jsonl`, so new Desktop permissions/questions surface immediately in Dynamic Island
    /// and the next Dynamic Island `Submit` reloads fresh disk state.
    fn reconcile_sessions_with_disk(&self) {
        let candidates: Vec<(String, bool, u64, Option<Instant>, bool)> = {
            let Ok(g) = self.state.lock() else {
                return;
            };
            g.sessions
                .iter()
                .filter(|s| {
                    !is_acp_conversation_id(&s.cid)
                        && s.run_state != "RUN_STATE_RUNNING"
                        && s.pending_permission.is_none()
                        && (s.takeover_transcript_len > 0 || !s.messages.is_empty() || s.loaded_in_proc)
                })
                .map(|s| {
                    (
                        s.raw_id.clone(),
                        s.loaded_in_proc,
                        s.takeover_transcript_len,
                        s.takeover_settle_until,
                        !s.messages.is_empty(),
                    )
                })
                .collect()
        };
        if candidates.is_empty() {
            return;
        }

        let now = Instant::now();
        let mut absorb_lens: Vec<(String, u64)> = Vec::new();
        let mut reset_ids: Vec<String> = Vec::new();
        let mut recycle_proc = false;

        for (raw_id, loaded, takeover_len, settle_until, has_msgs) in candidates {
            let cur_len = self.transcript_len_for_raw_sid(&raw_id);
            if takeover_len > 0 {
                if cur_len > takeover_len {
                    if settle_until.is_some_and(|dl| now < dl)
                        && !self.disk_has_pending_permission(&raw_id)
                    {
                        absorb_lens.push((raw_id, cur_len));
                    } else {
                        if loaded {
                            recycle_proc = true;
                        }
                        reset_ids.push(raw_id);
                    }
                }
            } else if cur_len > 0 && (has_msgs || loaded) {
                if loaded {
                    recycle_proc = true;
                }
                reset_ids.push(raw_id);
            }
        }

        if absorb_lens.is_empty() && reset_ids.is_empty() {
            return;
        }

        let mut do_kill_proc = false;
        let mut did_reset = false;
        if let Ok(mut st) = self.state.lock() {
            for (raw_id, new_len) in absorb_lens {
                if let Some(rec) = st.sessions.iter_mut().find(|s| s.raw_id == raw_id) {
                    if rec.run_state != "RUN_STATE_RUNNING" && new_len > rec.takeover_transcript_len {
                        rec.takeover_transcript_len = new_len;
                    }
                }
            }
            for raw_id in &reset_ids {
                if let Some(rec) = st.sessions.iter_mut().find(|s| &s.raw_id == raw_id) {
                    if rec.run_state != "RUN_STATE_RUNNING" && rec.pending_permission.is_none() {
                        rec.loaded_in_proc = false;
                        rec.takeover_transcript_len = 0;
                        rec.takeover_settle_until = None;
                        rec.messages.clear();
                        did_reset = true;
                    }
                }
            }
            let any_running = st.sessions.iter().any(|s| s.run_state == "RUN_STATE_RUNNING");
            if recycle_proc && !any_running {
                st.initialized = false;
                for s in &mut st.sessions {
                    s.loaded_in_proc = false;
                }
                do_kill_proc = true;
            }
        }

        if did_reset {
            self.persist_state_snapshot();
        }
        if do_kill_proc {
            let old_proc = self.proc_slot.lock().ok().and_then(|mut slot| slot.take());
            if let Some(mut h) = old_proc {
                let _ = h.child.kill();
                let _ = h.child.wait();
            }
        }
    }

    fn persist_state_snapshot(&self) {
        let Some(ref sp) = self.storage_path else {
            return;
        };
        let ledger = {
            let Ok(st) = self.state.lock() else {
                return;
            };
            let today = today_utc_date_prefix();
            let mut tokens_by_day = HashMap::new();
            tokens_by_day.insert(today, st.tokens_today);
            let sessions = st
                .sessions
                .iter()
                .take(30)
                .map(|s| {
                    let msg_len = s.messages.len();
                    let keep_from = msg_len.saturating_sub(60);
                    StoredAcpSession {
                        raw_id: s.raw_id.clone(),
                        cid: s.cid.clone(),
                        title: s.title.clone(),
                        model: s.model.clone(),
                        update_time: s.update_time.clone(),
                        project_dir: s.project_dir.clone(),
                        messages: s.messages[keep_from..].to_vec(),
                        pending_permission: s
                            .pending_permission
                            .clone()
                            .filter(|p| p.kind == "input"),
                    }
                })
                .collect();
            StoredAcpLedger {
                sessions,
                tokens_by_day,
                available_models: st.available_models.clone(),
                active_default_model: st.active_default_model.clone(),
            }
        };
        if let Some(parent) = sp.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string_pretty(&ledger) {
            let tmp = sp.with_extension("json.tmp");
            if fs::write(&tmp, &json).is_ok() && fs::rename(&tmp, sp).is_err() {
                let _ = fs::copy(&tmp, sp);
                let _ = fs::remove_file(&tmp);
            }
        }
    }

    pub fn set_ui_callback<F>(&self, cb: F)
    where
        F: Fn(AcpUiEvent) + Send + Sync + 'static,
    {
        if let Ok(mut g) = self.ui_cb.lock() {
            *g = Some(Arc::new(cb));
        }
    }

    fn emit_ui(&self, ev: AcpUiEvent) {
        let cb_opt = self.ui_cb.lock().ok().and_then(|g| g.clone());
        if let Some(cb) = cb_opt {
            cb(ev);
        }
    }

    pub fn snapshot_sessions_and_stats(&self) -> (Vec<AgSessionSummary>, u64, String, Vec<String>) {
        let Ok(g) = self.state.lock() else {
            return (Vec::new(), 0, String::new(), Vec::new());
        };
        let summaries = g
            .sessions
            .iter()
            .map(|s| AgSessionSummary {
                id: s.cid.clone(),
                title: s.title.clone(),
                run_state: s.run_state.clone(),
                update_time: s.update_time.clone(),
                project_id: s.project_dir.clone(),
                has_pending_permission: s.pending_permission.is_some(),
            })
            .collect();
        (
            summaries,
            g.tokens_today,
            g.active_default_model.clone(),
            g.available_models.clone(),
        )
    }

    pub fn read_thread(&self, cid: &str) -> Option<AgThread> {
        let raw_sid = cid.strip_prefix(ACP_SESSION_PREFIX).unwrap_or(cid);
        let g = self.state.lock().ok()?;
        let rec = g
            .sessions
            .iter()
            .find(|s| s.cid == cid || s.raw_id == raw_sid)?;
        let mut running_tasks: Vec<RunningTaskItem> =
            rec.active_tools.iter().map(|t| t.item.clone()).collect();
        for st in &rec.plan_steps {
            if running_tasks.len() < 5 {
                running_tasks.push(st.clone());
            }
        }
        let activity = if rec.run_state == "RUN_STATE_RUNNING" {
            if !rec.active_activity.is_empty() {
                rec.active_activity.clone()
            } else {
                "Antigravity is thinking...".to_string()
            }
        } else {
            String::new()
        };
        Some(AgThread {
            conversation_id: rec.cid.clone(),
            run_state: rec.run_state.clone(),
            active_activity: activity,
            model: rec.model.clone(),
            messages: rec.messages.clone(),
            pending_permission: rec.pending_permission.clone(),
            running_tasks,
            has_active_bg_task: false,
        })
    }

    pub fn is_session_running_in_acp(&self, cid: &str) -> bool {
        self.reconcile_sessions_with_disk();
        let raw_sid = cid.strip_prefix(ACP_SESSION_PREFIX).unwrap_or(cid);
        let cur_len = self.transcript_len_for_raw_sid(raw_sid);
        self.state
            .lock()
            .ok()
            .and_then(|g| {
                g.sessions
                    .iter()
                    .find(|s| s.cid == cid || s.raw_id == raw_sid)
                    .map(|s| Self::rec_owns_live_state(s, cur_len))
            })
            .unwrap_or(false)
    }

    pub fn overlay_overview(&self, ov: &mut AgOverview) {
        self.reconcile_sessions_with_disk();
        let Ok(g) = self.state.lock() else {
            return;
        };
        if ov.available_models.is_empty() && !g.available_models.is_empty() {
            ov.available_models = g.available_models.clone();
        }
        for model in &g.available_models {
            if !ov.available_models.contains(model) {
                ov.available_models.push(model.clone());
            }
        }
        if ov.active_model.is_empty() && !g.active_default_model.is_empty() {
            ov.active_model = g.active_default_model.clone();
        }

        for rec in g.sessions.iter().rev() {
            let cur_len = self.transcript_len_for_raw_sid(&rec.raw_id);
            let owns_live = Self::rec_owns_live_state(rec, cur_len);
            if let Some(existing) = ov
                .sessions
                .iter_mut()
                .find(|s| s.id == rec.cid || s.id == rec.raw_id)
            {
                if owns_live {
                    existing.run_state = rec.run_state.clone();
                    existing.has_pending_permission = rec.pending_permission.is_some();
                } else {
                    if rec.run_state == "RUN_STATE_RUNNING" {
                        existing.run_state = "RUN_STATE_RUNNING".to_string();
                    }
                    if rec.pending_permission.is_some() {
                        existing.has_pending_permission = true;
                    }
                }
                if existing.title.starts_with("Session ") && !rec.title.trim().is_empty() {
                    existing.title = rec.title.clone();
                }
            } else if !rec.cid.starts_with(ACP_SESSION_PREFIX) {
                ov.sessions.insert(
                    0,
                    AgSessionSummary {
                        id: rec.cid.clone(),
                        title: if rec.title.trim().is_empty() {
                            "New Chat".to_string()
                        } else {
                            rec.title.clone()
                        },
                        run_state: rec.run_state.clone(),
                        update_time: rec.update_time.clone(),
                        project_id: rec.project_dir.clone(),
                        has_pending_permission: rec.pending_permission.is_some(),
                    },
                );
            }
        }
    }

    pub fn overlay_thread(&self, cid: &str, base: &mut AgThread) {
        self.reconcile_sessions_with_disk();
        let raw_sid = cid.strip_prefix(ACP_SESSION_PREFIX).unwrap_or(cid);
        let cur_len = self.transcript_len_for_raw_sid(raw_sid);
        let owns_turn = self
            .state
            .lock()
            .ok()
            .and_then(|g| {
                g.sessions
                    .iter()
                    .find(|s| s.cid == cid || s.raw_id == raw_sid)
                    .map(|s| Self::rec_owns_live_state(s, cur_len))
            })
            .unwrap_or(false);
        let Some(acp_th) = self.read_thread(cid) else {
            return;
        };
        if base.conversation_id.is_empty() {
            base.conversation_id = cid.to_string();
        }
        if !acp_th.model.is_empty() && (owns_turn || base.model.is_empty()) {
            base.model = acp_th.model.clone();
        }
        if base.messages.is_empty() {
            base.messages = acp_th.messages;
        } else if owns_turn {
            for m in acp_th.messages {
                let already_tail = base.messages.iter().rev().take(20).any(|bm| {
                    bm.role == m.role
                        && (bm.text.trim() == m.text.trim()
                            || (m.role == "assistant" && bm.text.starts_with(m.text.trim())))
                });
                if !already_tail {
                    base.messages.push(m);
                }
            }
        }
        if owns_turn {
            base.run_state = acp_th.run_state;
            base.active_activity = acp_th.active_activity;
            base.running_tasks = acp_th.running_tasks;
            base.pending_permission = acp_th.pending_permission;
        } else {
            if acp_th.run_state == "RUN_STATE_RUNNING" {
                base.run_state = "RUN_STATE_RUNNING".to_string();
                base.active_activity = acp_th.active_activity;
                if !acp_th.running_tasks.is_empty() {
                    base.running_tasks = acp_th.running_tasks;
                }
            }
            if acp_th.pending_permission.is_some() {
                base.pending_permission = acp_th.pending_permission;
            }
        }
    }

    fn write_jsonrpc_line(stdin: &Arc<Mutex<ChildStdin>>, val: &serde_json::Value) -> Result<(), String> {
        let mut line = serde_json::to_string(val).map_err(|e| e.to_string())?;
        line.push('\n');
        let mut guard = stdin.lock().map_err(|_| "ACP stdin lock poisoned".to_string())?;
        guard
            .write_all(line.as_bytes())
            .and_then(|_| guard.flush())
            .map_err(|e| format!("Failed writing to agy acp: {e}"))
    }

    fn ensure_started(&self) -> Result<Arc<Mutex<ChildStdin>>, String> {
        {
            let slot = self.proc_slot.lock().unwrap();
            if let Some(ref h) = *slot {
                return Ok(Arc::clone(&h.stdin));
            }
        }

        let agy_exe = resolve_agy_cli_exe()
            .ok_or_else(|| "Antigravity CLI (agy.exe) is not installed.".to_string())?;

        let mut child = Command::new(&agy_exe)
            .args(["acp", "--app-data-dir", "antigravity"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|e| format!("Failed to start agy acp: {e}"))?;

        let stdin = Arc::new(Mutex::new(
            child.stdin.take().ok_or_else(|| "Missing ACP stdin".to_string())?,
        ));
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| "Missing ACP stdout".to_string())?;

        {
            let mut slot = self.proc_slot.lock().unwrap();
            *slot = Some(AcpProcessHandle {
                child,
                stdin: Arc::clone(&stdin),
            });
        }

        let mgr = self.clone();
        let stdin_reader_clone = Arc::clone(&stdin);
        thread::spawn(move || {
            let reader = BufReader::new(stdout);
            for line_res in reader.lines() {
                let Ok(line) = line_res else {
                    break;
                };
                mgr.handle_incoming_jsonrpc_line(&line, &stdin_reader_clone);
            }
            // Subprocess exited: drop handle and wake any pending RPCs cleanly
            if let Ok(mut slot) = mgr.proc_slot.lock() {
                *slot = None;
            }
            if let Ok(mut st) = mgr.state.lock() {
                st.initialized = false;
                for s in &mut st.sessions {
                    s.loaded_in_proc = false;
                }
                for (_, tx) in st.pending_rpcs.drain() {
                    let _ = tx.send(Err("agy acp process exited".to_string()));
                }
            }
        });

        // Perform JSON-RPC `initialize`
        let _ = self.call_rpc(
            &stdin,
            "initialize",
            serde_json::json!({
                "protocolVersion": 1,
                "clientCapabilities": {
                    "fs": { "readTextFile": false, "writeTextFile": false },
                    "terminal": false
                },
                "clientInfo": {
                    "name": "metrolist-dynamic-island",
                    "version": "3.0.0"
                }
            }),
            Duration::from_secs(12),
        )?;

        if let Ok(mut st) = self.state.lock() {
            st.initialized = true;
        }
        Ok(stdin)
    }

    fn call_rpc(
        &self,
        stdin: &Arc<Mutex<ChildStdin>>,
        method: &str,
        params: serde_json::Value,
        timeout: Duration,
    ) -> Result<serde_json::Value, String> {
        let id = self.rpc_seq.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = mpsc::sync_channel(1);
        {
            let mut st = self.state.lock().unwrap();
            st.pending_rpcs.insert(id, tx);
        }
        let req = serde_json::json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params
        });
        if let Err(e) = Self::write_jsonrpc_line(stdin, &req) {
            if let Ok(mut st) = self.state.lock() {
                st.pending_rpcs.remove(&id);
            }
            return Err(e);
        }
        match rx.recv_timeout(timeout) {
            Ok(res) => res,
            Err(_) => {
                if let Ok(mut st) = self.state.lock() {
                    st.pending_rpcs.remove(&id);
                }
                Err(format!("ACP {method} timed out"))
            }
        }
    }

    pub fn handle_incoming_jsonrpc_line(
        &self,
        raw_line: &str,
        stdin: &Arc<Mutex<ChildStdin>>,
    ) {
        let stdin_owned = Arc::clone(stdin);
        self.handle_incoming_jsonrpc_with_writer(raw_line, move |reply_val| {
            let _ = Self::write_jsonrpc_line(&stdin_owned, &reply_val);
        });
    }

    pub fn handle_incoming_jsonrpc_with_writer<W>(&self, raw_line: &str, write_reply: W)
    where
        W: Fn(serde_json::Value) + Send + Sync + 'static,
    {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            return;
        }
        let Ok(msg) = serde_json::from_str::<serde_json::Value>(trimmed) else {
            return;
        };

        let method = msg.get("method").and_then(|v| v.as_str()).unwrap_or("");
        if method == "session/update" {
            if let Some(params) = msg.get("params") {
                self.apply_session_update(params);
            }
            return;
        }

        if method == "session/request_permission" {
            let rpc_id = msg.get("id").cloned().unwrap_or(serde_json::Value::Null);
            let params = msg.get("params").cloned().unwrap_or(serde_json::Value::Null);
            let mgr = self.clone();
            let writer = Arc::new(write_reply);
            thread::spawn(move || {
                mgr.process_permission_request(rpc_id, params, writer);
            });
            return;
        }

        // Standard RPC response
        if method.is_empty() {
            let Some(num_id) = msg.get("id").and_then(|v| v.as_u64()) else {
                return;
            };
            let result_or_err = if let Some(err) = msg.get("error") {
                let em = err
                    .get("message")
                    .and_then(|m| m.as_str())
                    .unwrap_or("ACP error");
                Err(em.to_string())
            } else {
                Ok(msg
                    .get("result")
                    .cloned()
                    .unwrap_or(serde_json::Value::Null))
            };

            let mut finished_prompt_cid: Option<(
                String,
                String,
                String,
                Option<String>,
                Option<PendingPermission>,
            )> = None;
            let waiter = {
                let mut st = self.state.lock().unwrap();
                if let Some(raw_sid) = st.prompt_rpc_to_raw_sid.remove(&num_id) {
                    let post_len = self.transcript_len_for_raw_sid(&raw_sid);
                    if let Some(rec) = st.sessions.iter_mut().find(|s| s.raw_id == raw_sid) {
                        rec.run_state = "RUN_STATE_IDLE".to_string();
                        rec.takeover_transcript_len =
                            post_len.max(rec.takeover_transcript_len).max(1);
                        rec.takeover_settle_until =
                            Some(Instant::now() + Duration::from_millis(1200));
                        rec.streaming_msg_id.clear();
                        rec.active_tools.clear();
                        rec.plan_steps.clear();
                        rec.active_activity.clear();
                        let q_perm = rec.pending_question.take();
                        rec.pending_permission = q_perm.clone();
                        let last_text = rec
                            .messages
                            .iter()
                            .rev()
                            .find(|m| m.role == "assistant")
                            .map(|m| m.text.clone())
                            .unwrap_or_default();
                        let followup = rec.queued_followup.take();
                        finished_prompt_cid = Some((
                            rec.cid.clone(),
                            rec.title.clone(),
                            last_text,
                            followup,
                            q_perm,
                        ));
                    }
                }
                st.pending_rpcs.remove(&num_id)
            };

            if let Some(tx) = waiter {
                let _ = tx.send(result_or_err);
            }

            if let Some((cid, title, last_text, followup_opt, q_perm_opt)) = finished_prompt_cid {
                self.persist_state_snapshot();
                self.emit_ui(AcpUiEvent::ThreadChanged(cid.clone()));
                if let Some(followup) = followup_opt {
                    let mgr2 = self.clone();
                    let cid2 = cid.clone();
                    thread::spawn(move || {
                        let _ = mgr2.send_message(&cid2, &followup, None);
                    });
                } else if let Some(q_perm) = q_perm_opt {
                    let now_ns = SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_nanos();
                    self.emit_ui(AcpUiEvent::Alert(AgentAlert {
                        id: format!("acp-question:{cid}:{now_ns}"),
                        agent: "Antigravity".to_string(),
                        kind: "input".to_string(),
                        title,
                        detail: q_perm.title.clone(),
                        conversation_id: cid,
                        interactive_hook: true,
                        pending_permission: Some(q_perm),
                    }));
                } else {
                    let is_input = text_ends_with_question(&last_text);
                    let snippet: String = last_text
                        .lines()
                        .find(|l| !l.trim().is_empty())
                        .unwrap_or("Task completed.")
                        .chars()
                        .take(104)
                        .collect();
                    let now_ns = SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_nanos();
                    self.emit_ui(AcpUiEvent::Alert(AgentAlert {
                        id: format!("acp-done:{cid}:{now_ns}"),
                        agent: "Antigravity".to_string(),
                        kind: if is_input {
                            "input".to_string()
                        } else {
                            "done".to_string()
                        },
                        title,
                        detail: if snippet.is_empty() {
                            "Task completed.".to_string()
                        } else {
                            snippet
                        },
                        conversation_id: cid,
                        interactive_hook: false,
                        pending_permission: None,
                    }));
                }
            }
        }
    }

    fn apply_session_update(&self, params: &serde_json::Value) {
        let raw_sid = params
            .get("sessionId")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        if raw_sid.is_empty() {
            return;
        }
        let Some(upd) = params.get("update") else {
            return;
        };
        let kind = upd
            .get("sessionUpdate")
            .and_then(|v| v.as_str())
            .unwrap_or("");

        let mut notify_cid = None;
        if let Ok(mut st) = self.state.lock() {
            if kind == "usage_update" {
                let turn_total = upd
                    .get("_meta")
                    .and_then(|m| m.get("antigravity"))
                    .and_then(|a| a.get("turnUsage"))
                    .and_then(|u| u.get("totalTokens"))
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0);
                if turn_total > 0 {
                    st.tokens_today = st.tokens_today.saturating_add(turn_total);
                }
            }

            if let Some(rec) = st.sessions.iter_mut().find(|s| s.raw_id == raw_sid) {
                rec.update_time = now_iso_approx();
                match kind {
                    "session_info_update" => {
                        if let Some(t) = upd.get("title").and_then(|v| v.as_str()) {
                            let clean = t.trim();
                            if !clean.is_empty() {
                                rec.title = clean.to_string();
                                notify_cid = Some(rec.cid.clone());
                            }
                        }
                    }
                    "agent_message_chunk" => {
                        let chunk_txt = upd
                            .get("content")
                            .and_then(|c| c.get("text"))
                            .and_then(|v| v.as_str())
                            .unwrap_or("");
                        let msg_id = upd
                            .get("messageId")
                            .and_then(|v| v.as_str())
                            .unwrap_or("stream");
                        let suppress_dup_question = rec.pending_question.is_some()
                            && chunk_txt.contains("- [1]");
                        if !chunk_txt.is_empty() && !suppress_dup_question {
                            if rec.streaming_msg_id == msg_id {
                                if let Some(last) = rec.messages.last_mut() {
                                    if last.role == "assistant" {
                                        last.text.push_str(chunk_txt);
                                    } else {
                                        rec.messages.push(AgMessage {
                                            role: "assistant".to_string(),
                                            text: chunk_txt.to_string(),
                                            timestamp: String::new(),
                                            via_island: false,
                                        });
                                    }
                                }
                            } else {
                                rec.streaming_msg_id = msg_id.to_string();
                                rec.messages.push(AgMessage {
                                    role: "assistant".to_string(),
                                    text: chunk_txt.to_string(),
                                    timestamp: String::new(),
                                    via_island: false,
                                });
                            }
                            notify_cid = Some(rec.cid.clone());
                        }
                    }
                    "tool_call" | "tool_call_update" => {
                        let tc_id = upd
                            .get("toolCallId")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string();
                        let status = upd
                            .get("status")
                            .and_then(|v| v.as_str())
                            .unwrap_or("in_progress");
                        let name = upd.get("name").and_then(|v| v.as_str()).unwrap_or("tool");
                        let title = upd.get("title").and_then(|v| v.as_str()).unwrap_or("");
                        let args = upd.get("args").or_else(|| upd.get("rawInput"));

                        // Start a fresh message bubble after tool calls so intermediate messages stay distinct
                        rec.streaming_msg_id.clear();

                        if name == "ask_question" {
                            if let Some(q_perm) = extract_acp_ask_question(args, rec.messages.len() as u64 + 1) {
                                rec.pending_question = Some(q_perm);
                            }
                        }

                        if matches!(status, "completed" | "failed" | "cancelled") {
                            rec.active_tools.retain(|t| t.id != tc_id);
                            if rec.active_tools.is_empty() {
                                rec.active_activity = "Antigravity is thinking...".to_string();
                            }
                        } else {
                            let (item, _, _, _) = summarize_acp_tool_item(name, title, args);
                            rec.active_activity = if !item.detail.is_empty() {
                                format!("{}: {}", item.label, item.detail)
                            } else {
                                item.label.clone()
                            };
                            if let Some(existing) =
                                rec.active_tools.iter_mut().find(|t| t.id == tc_id)
                            {
                                existing.item = item;
                            } else {
                                rec.active_tools.insert(0, AcpToolTrack { id: tc_id, item });
                                if rec.active_tools.len() > 5 {
                                    rec.active_tools.truncate(5);
                                }
                            }
                        }
                        notify_cid = Some(rec.cid.clone());
                    }
                    "plan" => {
                        rec.plan_steps.clear();
                        if let Some(entries) = upd.get("entries").and_then(|v| v.as_array()) {
                            let total = entries.len();
                            for (idx, ent) in entries.iter().enumerate() {
                                let st_val =
                                    ent.get("status").and_then(|v| v.as_str()).unwrap_or("");
                                let content =
                                    ent.get("content").and_then(|v| v.as_str()).unwrap_or("");
                                if st_val == "in_progress" && !content.trim().is_empty() {
                                    rec.plan_steps.push(RunningTaskItem {
                                        kind: "step".to_string(),
                                        label: content.trim().to_string(),
                                        detail: format!("Step {}/{total}", idx + 1),
                                    });
                                }
                            }
                        }
                        notify_cid = Some(rec.cid.clone());
                    }
                    _ => {}
                }
            }
        }

        if let Some(cid) = notify_cid {
            self.emit_ui(AcpUiEvent::ThreadChanged(cid));
        }
    }

    fn process_permission_request<W>(
        &self,
        rpc_id: serde_json::Value,
        params: serde_json::Value,
        writer: Arc<W>,
    ) where
        W: Fn(serde_json::Value) + Send + Sync + 'static,
    {
        let raw_sid = params
            .get("sessionId")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let (cid, session_title) = self
            .state
            .lock()
            .ok()
            .and_then(|g| {
                g.sessions
                    .iter()
                    .find(|s| s.raw_id == raw_sid)
                    .map(|s| (s.cid.clone(), s.title.clone()))
            })
            .unwrap_or_else(|| (raw_sid.to_string(), "Antigravity".to_string()));
        let tc = params.get("toolCall");
        let tool_name = tc
            .and_then(|t| t.get("name"))
            .and_then(|v| v.as_str())
            .unwrap_or("tool");
        let title = tc
            .and_then(|t| t.get("title"))
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let args = tc.and_then(|t| t.get("args").or_else(|| t.get("rawInput")));
        let (_, perm_title, full_detail, scope) = summarize_acp_tool_item(tool_name, title, args);

        let mgr_cb = self.clone();
        let cid_cb = cid.clone();
        let raw_sid_cb = raw_sid.to_string();
        let verdict = self.perm_broker.request_in_island_permission(
            "Antigravity",
            &cid,
            &session_title,
            tool_name,
            &perm_title,
            &full_detail,
            &scope,
            Duration::from_secs(600),
            move |outcome, perm_opt| {
                if let Ok(mut st) = mgr_cb.state.lock() {
                    if let Some(rec) = st.sessions.iter_mut().find(|s| s.raw_id == raw_sid_cb) {
                        rec.pending_permission = perm_opt;
                    }
                }
                match outcome {
                    AgentHookOutcome::Show(alert) => {
                        mgr_cb.emit_ui(AcpUiEvent::Alert(alert));
                        mgr_cb.emit_ui(AcpUiEvent::ThreadChanged(cid_cb.clone()));
                    }
                    AgentHookOutcome::ClearSession(sk) => {
                        mgr_cb.emit_ui(AcpUiEvent::ClearAlert(sk));
                        mgr_cb.emit_ui(AcpUiEvent::ThreadChanged(cid_cb.clone()));
                    }
                    AgentHookOutcome::Ignore => {}
                }
            },
        );

        let options = params
            .get("options")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        let allow_opt_id = options
            .iter()
            .find(|o| {
                o.get("kind")
                    .and_then(|k| k.as_str())
                    .is_some_and(|k| k.starts_with("allow"))
            })
            .or_else(|| options.first())
            .and_then(|o| o.get("optionId").and_then(|v| v.as_str()))
            .unwrap_or("allow")
            .to_string();
        let deny_opt_id = options
            .iter()
            .find(|o| {
                o.get("kind")
                    .and_then(|k| k.as_str())
                    .is_some_and(|k| k.starts_with("reject"))
            })
            .or_else(|| options.last())
            .and_then(|o| o.get("optionId").and_then(|v| v.as_str()))
            .unwrap_or("deny")
            .to_string();

        let chosen_option_id = match verdict {
            UserPermVerdict::Allow => allow_opt_id,
            UserPermVerdict::Deny(ref feedback) => {
                let fb = feedback.trim();
                if !fb.is_empty()
                    && fb != "Skipped by user."
                    && fb != "Permission request timed out."
                {
                    if let Ok(mut st) = self.state.lock() {
                        if let Some(rec) = st.sessions.iter_mut().find(|s| s.raw_id == raw_sid) {
                            rec.queued_followup = Some(fb.to_string());
                        }
                    }
                }
                deny_opt_id
            }
            UserPermVerdict::DeferToApp => deny_opt_id,
        };

        let reply = serde_json::json!({
            "jsonrpc": "2.0",
            "id": rpc_id,
            "result": {
                "outcome": {
                    "outcome": "selected",
                    "optionId": chosen_option_id
                }
            }
        });
        writer(reply);
    }

    pub fn create_session_and_prompt(
        &self,
        initial_prompt: &str,
        model: Option<&str>,
        project_dir: Option<&str>,
    ) -> Result<String, String> {
        let clean_prompt = initial_prompt.trim();
        if clean_prompt.is_empty() {
            return Err("Initial prompt cannot be empty".to_string());
        }
        let stdin = self.ensure_started()?;
        let cwd = project_dir
            .map(str::trim)
            .filter(|s| !s.is_empty() && Path::new(s).is_dir())
            .map(str::to_string)
            .unwrap_or_else(default_workspace_cwd);

        let new_res = self.call_rpc(
            &stdin,
            "session/new",
            serde_json::json!({
                "cwd": cwd,
                "mcpServers": []
            }),
            Duration::from_secs(15),
        )?;

        let raw_sid = new_res
            .get("sessionId")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| "agy acp did not return sessionId".to_string())?
            .to_string();
        let cid = raw_sid.clone();

        let mut discovered_models = Vec::new();
        if let Some(arr) = new_res
            .get("models")
            .and_then(|m| m.get("availableModels"))
            .and_then(|v| v.as_array())
        {
            for item in arr {
                if let Some(mid) = item.get("modelId").and_then(|v| v.as_str()) {
                    if !mid.is_empty() {
                        discovered_models.push(mid.to_string());
                    }
                }
            }
        }
        let default_mid = new_res
            .get("models")
            .and_then(|m| m.get("currentModelId"))
            .and_then(|v| v.as_str())
            .unwrap_or("gemini-4-neon-high")
            .to_string();

        let requested_model = model
            .map(str::trim)
            .filter(|m| !m.is_empty())
            .unwrap_or(&default_mid)
            .to_string();

        let title_preview: String = clean_prompt.chars().take(42).collect();
        {
            let mut st = self.state.lock().unwrap();
            if !discovered_models.is_empty() {
                st.available_models = discovered_models;
            }
            if st.active_default_model.is_empty() {
                st.active_default_model = default_mid.clone();
            }
            st.sessions.insert(
                0,
                AcpSessionRecord {
                    raw_id: raw_sid.clone(),
                    cid: cid.clone(),
                    title: title_preview,
                    model: requested_model.clone(),
                    run_state: "RUN_STATE_IDLE".to_string(),
                    update_time: now_iso_approx(),
                    project_dir: cwd,
                    loaded_in_proc: true,
                    ..Default::default()
                },
            );
        }
        self.persist_state_snapshot();

        self.send_message(&cid, clean_prompt, Some(&requested_model))?;
        Ok(cid)
    }

    pub fn send_message(
        &self,
        cid: &str,
        text: &str,
        model: Option<&str>,
    ) -> Result<(), String> {
        let clean = text.trim();
        if clean.is_empty() {
            return Err("Message cannot be empty".to_string());
        }
        let raw_sid = cid
            .strip_prefix(ACP_SESSION_PREFIX)
            .unwrap_or(cid)
            .trim()
            .to_string();
        if raw_sid.is_empty() {
            return Err("Invalid session ID".to_string());
        }

        self.reconcile_sessions_with_disk();
        let stdin = self.ensure_started()?;

        let needs_resume_cwd = {
            let mut st = self.state.lock().unwrap();
            if !st.sessions.iter().any(|s| s.raw_id == raw_sid) {
                st.sessions.insert(
                    0,
                    AcpSessionRecord {
                        raw_id: raw_sid.clone(),
                        cid: raw_sid.clone(),
                        title: String::new(),
                        model: model.unwrap_or("gemini-4-neon-high").to_string(),
                        run_state: "RUN_STATE_IDLE".to_string(),
                        update_time: now_iso_approx(),
                        project_dir: default_workspace_cwd(),
                        loaded_in_proc: false,
                        ..Default::default()
                    },
                );
            }
            st.sessions
                .iter()
                .find(|s| s.raw_id == raw_sid)
                .and_then(|s| (!s.loaded_in_proc).then(|| s.project_dir.clone()))
        };
        if let Some(saved_cwd) = needs_resume_cwd {
            let cwd = if !saved_cwd.is_empty() && Path::new(&saved_cwd).is_dir() {
                saved_cwd
            } else {
                default_workspace_cwd()
            };
            let resume_res = self.call_rpc(
                &stdin,
                "session/resume",
                serde_json::json!({
                    "sessionId": raw_sid,
                    "cwd": cwd,
                    "mcpServers": []
                }),
                Duration::from_secs(12),
            );
            if resume_res.is_err() {
                self.call_rpc(
                    &stdin,
                    "session/load",
                    serde_json::json!({
                        "sessionId": raw_sid,
                        "cwd": cwd,
                        "mcpServers": []
                    }),
                    Duration::from_secs(12),
                )?;
            }
            if let Ok(mut st) = self.state.lock() {
                if let Some(rec) = st.sessions.iter_mut().find(|s| s.raw_id == raw_sid) {
                    rec.loaded_in_proc = true;
                }
            }
        }

        if let Some(m) = model.map(str::trim).filter(|m| !m.is_empty()) {
            // Best-effort model switch via ACP `session/set_model`
            let normalized = m.replace("-tiered-", "-");
            let _ = self.call_rpc(
                &stdin,
                "session/set_model",
                serde_json::json!({
                    "sessionId": raw_sid,
                    "modelId": normalized
                }),
                Duration::from_secs(6),
            );
        }

        let pre_len = self.transcript_len_for_raw_sid(&raw_sid);
        let prompt_rpc_id = self.rpc_seq.fetch_add(1, Ordering::Relaxed);
        {
            let mut st = self.state.lock().unwrap();
            let Some(rec) = st.sessions.iter_mut().find(|s| s.raw_id == raw_sid) else {
                return Err("ACP session not found".to_string());
            };
            if let Some(m) = model.map(str::trim).filter(|m| !m.is_empty()) {
                rec.model = m.to_string();
            }
            rec.messages.push(AgMessage {
                role: "user".to_string(),
                text: clean.to_string(),
                timestamp: now_iso_approx(),
                via_island: true,
            });
            rec.streaming_msg_id.clear();
            rec.pending_permission = None;
            rec.pending_question = None;
            rec.takeover_transcript_len = pre_len.max(1);
            rec.takeover_settle_until = None;
            rec.run_state = "RUN_STATE_RUNNING".to_string();
            rec.active_activity = "Antigravity is thinking...".to_string();
            st.prompt_rpc_to_raw_sid.insert(prompt_rpc_id, raw_sid.clone());
        }
        self.persist_state_snapshot();
        self.emit_ui(AcpUiEvent::ClearAlert(cid.to_string()));

        self.emit_ui(AcpUiEvent::ThreadChanged(cid.to_string()));

        let req = serde_json::json!({
            "jsonrpc": "2.0",
            "id": prompt_rpc_id,
            "method": "session/prompt",
            "params": {
                "sessionId": raw_sid,
                "prompt": [{ "type": "text", "text": clean }]
            }
        });
        Self::write_jsonrpc_line(&stdin, &req)?;
        Ok(())
    }

    /// Takes over a Desktop-paused tool permission directly via headless `agy.exe acp --app-data-dir antigravity`
    /// so clicking `Submit` in Dynamic Island executes or denies the pending action without opening Desktop.
    pub fn takeover_desktop_permission(
        &self,
        cid: &str,
        choice: u8,
        tool_name: &str,
        scope: &str,
        feedback: &str,
        model: Option<&str>,
    ) -> Result<(), String> {
        let raw_sid = cid.strip_prefix(ACP_SESSION_PREFIX).unwrap_or(cid).trim();
        if raw_sid.is_empty() {
            return Err("Missing conversation ID".to_string());
        }
        if (1..=3).contains(&choice) {
            self.perm_broker
                .preauthorize_rule("Antigravity", raw_sid, tool_name, scope, choice);
            let prompt = if !scope.trim().is_empty() {
                format!("Approved: proceed with `{tool_name}` (`{}`).", scope.trim())
            } else {
                format!("Approved: proceed with `{tool_name}`.")
            };
            self.send_message(raw_sid, &prompt, model)
        } else {
            let fb = feedback.trim();
            let prompt = if fb.is_empty() {
                format!("Do not run `{tool_name}`. Suggest a safe alternative instead.")
            } else {
                fb.to_string()
            };
            self.send_message(raw_sid, &prompt, model)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_acp_jsonrpc_stream_parses_chunks_tasks_and_approves_permission_headless() {
        let broker = AgentPermissionBroker::new(None);
        let mgr = AcpManager::new(broker.clone());
        {
            let mut st = mgr.state.lock().unwrap();
            st.sessions.push(AcpSessionRecord {
                raw_id: "s-100".to_string(),
                cid: "acp:s-100".to_string(),
                title: "Initial".to_string(),
                model: "gemini-4-neon-high".to_string(),
                run_state: "RUN_STATE_RUNNING".to_string(),
                messages: vec![AgMessage {
                    role: "user".to_string(),
                    text: "Run echo test".to_string(),
                    timestamp: String::new(),
                    via_island: true,
                }],
                ..Default::default()
            });
            st.prompt_rpc_to_raw_sid.insert(77, "s-100".to_string());
        }

        // 1. Session title + tool_call in_progress
        mgr.handle_incoming_jsonrpc_with_writer(
            r#"{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s-100","update":{"sessionUpdate":"session_info_update","title":"Echo Test"}}}"#,
            |_| {},
        );
        mgr.handle_incoming_jsonrpc_with_writer(
            r#"{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s-100","update":{"sessionUpdate":"tool_call","toolCallId":"tc-1","name":"run_command","status":"in_progress","title":"echo HI","args":{"CommandLine":"echo HI","toolSummary":"Echo greeting"}}}}"#,
            |_| {},
        );

        let th1 = mgr.read_thread("acp:s-100").unwrap();
        assert_eq!(th1.running_tasks.len(), 1);
        assert_eq!(th1.running_tasks[0].label, "Echo greeting");

        // 2. Permission request over JSON-RPC -> approved directly via Dynamic Island Option 1 (`Submit`)!
        let replies: Arc<Mutex<Vec<serde_json::Value>>> = Arc::new(Mutex::new(Vec::new()));
        let rep_clone = Arc::clone(&replies);
        mgr.handle_incoming_jsonrpc_with_writer(
            r#"{"jsonrpc":"2.0","id":"perm-1","method":"session/request_permission","params":{"sessionId":"s-100","toolCall":{"name":"run_command","title":"echo HI","args":{"CommandLine":"echo HI","toolSummary":"Echo greeting"}},"options":[{"optionId":"allow","name":"Allow","kind":"allow_once"},{"optionId":"deny","name":"Deny","kind":"reject_once"}]}}"#,
            move |val| {
                rep_clone.lock().unwrap().push(val);
            },
        );

        std::thread::sleep(Duration::from_millis(60));
        let th_perm = mgr.read_thread("acp:s-100").unwrap();
        let perm = th_perm.pending_permission.expect("ACP permission must surface in thread");
        assert!(perm.interactive_hook);
        assert!(broker.resolve_decision(&perm.request_id, 1, ""));

        std::thread::sleep(Duration::from_millis(60));
        let sent_replies = replies.lock().unwrap().clone();
        assert_eq!(sent_replies.len(), 1);
        assert_eq!(sent_replies[0]["id"], "perm-1");
        assert_eq!(
            sent_replies[0]["result"]["outcome"]["optionId"],
            "allow"
        );

        // 3. Tool finishes + streaming message chunks + end_turn response
        mgr.handle_incoming_jsonrpc_with_writer(
            r#"{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s-100","update":{"sessionUpdate":"tool_call_update","toolCallId":"tc-1","name":"run_command","status":"completed"}}}"#,
            |_| {},
        );
        mgr.handle_incoming_jsonrpc_with_writer(
            r#"{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s-100","update":{"sessionUpdate":"agent_message_chunk","messageId":"m-1","content":{"type":"text","text":"Hello "}}}}"#,
            |_| {},
        );
        mgr.handle_incoming_jsonrpc_with_writer(
            r#"{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s-100","update":{"sessionUpdate":"agent_message_chunk","messageId":"m-1","content":{"type":"text","text":"from headless ACP!"}}}}"#,
            |_| {},
        );
        mgr.handle_incoming_jsonrpc_with_writer(
            r#"{"jsonrpc":"2.0","id":77,"result":{"stopReason":"end_turn"}}"#,
            |_| {},
        );

        let th_final = mgr.read_thread("acp:s-100").unwrap();
        assert_eq!(th_final.run_state, "RUN_STATE_IDLE");
        assert!(th_final.running_tasks.is_empty());
        assert_eq!(th_final.messages.len(), 2);
        assert_eq!(th_final.messages[1].text, "Hello from headless ACP!");
    }

    #[test]
    fn test_acp_persists_sessions_and_surfaces_ask_question_options_headless() {
        let dir = std::env::temp_dir().join(format!(
            "island_acp_persist_{}_{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        let store_path = dir.join("acp-sessions.json");

        let broker = AgentPermissionBroker::new(None);
        let mgr = AcpManager::new_with_storage(broker.clone(), Some(store_path.clone()));
        {
            let mut st = mgr.state.lock().unwrap();
            st.sessions.push(AcpSessionRecord {
                raw_id: "s-ask-1".to_string(),
                cid: "acp:s-ask-1".to_string(),
                title: "Permission Choice Test".to_string(),
                model: "gemini-4-neon-high".to_string(),
                run_state: "RUN_STATE_RUNNING".to_string(),
                loaded_in_proc: true,
                messages: vec![AgMessage {
                    role: "user".to_string(),
                    text: "Berikan pilihan 1-4".to_string(),
                    timestamp: String::new(),
                    via_island: true,
                }],
                ..Default::default()
            });
            st.prompt_rpc_to_raw_sid.insert(99, "s-ask-1".to_string());
        }

        mgr.handle_incoming_jsonrpc_with_writer(
            r#"{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s-ask-1","update":{"sessionUpdate":"tool_call","toolCallId":"tc-q1","name":"ask_question","status":"pending","args":{"questions":[{"is_multi_select":false,"question":"Pilih tingkat izin:","options":["(Recommended) Read-only","Workspace edit & command","Full access","Ask every time"]}]}}}}"#,
            |_| {},
        );
        mgr.handle_incoming_jsonrpc_with_writer(
            r#"{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s-ask-1","update":{"sessionUpdate":"agent_message_chunk","messageId":"m-q1","content":{"type":"text","text":"\nPilih tingkat izin:\n- [1] (Recommended) Read-only\n- [2] Workspace edit & command\n"}}}}"#,
            |_| {},
        );
        mgr.handle_incoming_jsonrpc_with_writer(
            r#"{"jsonrpc":"2.0","id":99,"result":{"stopReason":"end_turn"}}"#,
            |_| {},
        );

        let th = mgr.read_thread("acp:s-ask-1").unwrap();
        let q = th.pending_permission.expect("ask_question must attach interactive options");
        assert_eq!(q.kind, "input");
        assert_eq!(q.options.len(), 4);
        assert_eq!(q.options[0], "(Recommended) Read-only");
        // Duplicate markdown bullet list chunk was suppressed so only the interactive card shows
        assert_eq!(th.messages.len(), 1);

        // Reload from disk -> session & pending ask_question options survive restarts!
        let mgr_reloaded = AcpManager::new_with_storage(broker, Some(store_path));
        let (summaries, _, _, models) = mgr_reloaded.snapshot_sessions_and_stats();
        assert_eq!(summaries.len(), 1);
        assert_eq!(summaries[0].id, "acp:s-ask-1");
        assert!(!models.is_empty());
        let th2 = mgr_reloaded.read_thread("acp:s-ask-1").unwrap();
        assert_eq!(th2.pending_permission.unwrap().options.len(), 4);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_new_desktop_permission_surfaces_after_prior_acp_takeover() {
        use crate::agent_events::AgentTracker;
        use std::io::Write as _;

        let root = std::env::temp_dir().join(format!(
            "island_acp_desktop_resync_{}_{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let sid = "5af92b0a-resync-test";
        let logs_dir = root
            .join("brain")
            .join(sid)
            .join(".system_generated")
            .join("logs");
        fs::create_dir_all(&logs_dir).unwrap();
        let transcript_path = logs_dir.join("transcript.jsonl");

        // 1. Initial Desktop ask_question at step_index 280 -> Tracker emits initial alert
        fs::write(
            &transcript_path,
            r#"{"step_index":280,"type":"PLANNER_RESPONSE","status":"DONE","created_at":"2026-12-19T11:20:00Z","tool_calls":[{"name":"ask_question","args":{"questions":[{"question":"Pilih tingkat izin pertama:","options":["Read-only","Edit","Full","Ask"]}]}}]}
"#,
        )
        .unwrap();

        let mut tracker = AgentTracker::new();
        let t0 = SystemTime::now();
        let (initial_alerts, _) = tracker.evaluate_antigravity_sessions(
            &[AgSessionSummary {
                id: sid.to_string(),
                title: "Casual Greeting".to_string(),
                run_state: "RUN_STATE_RUNNING".to_string(),
                has_pending_permission: true,
                ..Default::default()
            }],
            &root.join("brain"),
            t0,
        );
        assert_eq!(initial_alerts.len(), 1);

        // 2. Dynamic Island takes over via ACP, writes ACP answer to transcript.jsonl, and finishes end_turn
        {
            let mut f = fs::OpenOptions::new()
                .append(true)
                .open(&transcript_path)
                .unwrap();
            writeln!(
                f,
                r#"{{"step_index":281,"type":"PLANNER_RESPONSE","status":"DONE","created_at":"2026-12-19T11:29:37Z","content":"Siap, pilihan kamu sudah diterima."}}"#
            )
            .unwrap();
        }
        let len_after_acp = fs::metadata(&transcript_path).unwrap().len();

        let broker = AgentPermissionBroker::new(None);
        let mgr = AcpManager::new_with_storage(broker, Some(root.join("acp-sessions.json")))
            .with_ag_root(Some(root.clone()));
        {
            let mut st = mgr.state.lock().unwrap();
            st.sessions.push(AcpSessionRecord {
                raw_id: sid.to_string(),
                cid: sid.to_string(),
                title: "Casual Greeting".to_string(),
                model: "gemini-4-neon-high".to_string(),
                run_state: "RUN_STATE_RUNNING".to_string(),
                loaded_in_proc: true,
                takeover_transcript_len: len_after_acp,
                messages: vec![AgMessage {
                    role: "user".to_string(),
                    text: "1. Read-only".to_string(),
                    timestamp: String::new(),
                    via_island: true,
                }],
                ..Default::default()
            });
            st.prompt_rpc_to_raw_sid.insert(55, sid.to_string());
        }
        mgr.handle_incoming_jsonrpc_with_writer(
            r#"{"jsonrpc":"2.0","id":55,"result":{"stopReason":"end_turn"}}"#,
            |_| {},
        );

        // Right after ACP completes (before any new Desktop steps), stale Desktop RAM RUN_STATE_RUNNING stays suppressed
        assert!(mgr.is_session_running_in_acp(sid));
        let mut stale_thread = AgThread {
            conversation_id: sid.to_string(),
            run_state: "RUN_STATE_RUNNING".to_string(),
            pending_permission: Some(PendingPermission {
                step_index: 280,
                kind: "input".to_string(),
                tool_name: "ask_question".to_string(),
                title: "Old modal".to_string(),
                ..Default::default()
            }),
            ..Default::default()
        };
        mgr.overlay_thread(sid, &mut stale_thread);
        assert_eq!(stale_thread.run_state, "RUN_STATE_IDLE");
        assert!(stale_thread.pending_permission.is_none());

        // 3. Now user sends a brand-new prompt inside Desktop Antigravity.exe which emits a new ask_question
        // (even reusing step_index 280 just like Desktop's independent in-memory step counter did!)
        {
            let mut f = fs::OpenOptions::new()
                .append(true)
                .open(&transcript_path)
                .unwrap();
            writeln!(
                f,
                r#"{{"step_index":279,"type":"USER_INPUT","status":"DONE","created_at":"2026-12-19T11:30:23Z","content":"halo coba kamu berikan premission apa saja 1 - 4 biar saya pilih lalu saya submit"}}"#
            )
            .unwrap();
            writeln!(
                f,
                r#"{{"step_index":280,"type":"PLANNER_RESPONSE","status":"DONE","created_at":"2026-12-19T11:30:24Z","tool_calls":[{{"name":"ask_question","args":{{"questions":[{{"question":"Pilih tingkat izin (permission) yang ingin kamu berikan:","options":["(Recommended) Baca & analisis saja","Baca & edit","Akses penuh","Tanya setiap kali"]}}]}}}}]}}"#
            )
            .unwrap();
        }

        // AcpManager MUST immediately yield ownership back to Desktop, reset loaded_in_proc, and preserve the new 1-4 card!
        assert!(
            !mgr.is_session_running_in_acp(sid),
            "ACP must stop suppressing Desktop session as soon as Desktop appends new steps"
        );

        let mut ov = AgOverview {
            connected: true,
            sessions: vec![AgSessionSummary {
                id: sid.to_string(),
                title: "Casual Greeting".to_string(),
                run_state: "RUN_STATE_RUNNING".to_string(),
                has_pending_permission: true,
                ..Default::default()
            }],
            ..Default::default()
        };
        mgr.overlay_overview(&mut ov);
        assert_eq!(ov.sessions[0].run_state, "RUN_STATE_RUNNING");
        assert!(ov.sessions[0].has_pending_permission);

        let new_perm = crate::agent_events::inspect_conversation_pending_permission(
            &root.join("brain").join(sid),
            t0 + Duration::from_secs(10),
        )
        .expect("New Desktop ask_question must parse");
        assert_eq!(new_perm.options.len(), 4);

        let mut new_thread = AgThread {
            conversation_id: sid.to_string(),
            run_state: "RUN_STATE_RUNNING".to_string(),
            pending_permission: Some(new_perm),
            messages: vec![AgMessage {
                role: "user".to_string(),
                text: "halo coba kamu berikan premission apa saja 1 - 4 biar saya pilih lalu saya submit"
                    .to_string(),
                timestamp: String::new(),
                via_island: false,
            }],
            ..Default::default()
        };
        mgr.overlay_thread(sid, &mut new_thread);
        assert_eq!(new_thread.run_state, "RUN_STATE_RUNNING");
        let surfaced = new_thread
            .pending_permission
            .expect("overlay_thread must NOT wipe new Desktop ask_question");
        assert_eq!(surfaced.options.len(), 4);

        // Worker 3 tracker MUST also emit a fresh permanent toast even though step_index 280 was used earlier!
        let (resurfaced_alerts, _) = tracker.evaluate_antigravity_sessions(
            &ov.sessions,
            &root.join("brain"),
            t0 + Duration::from_secs(10),
        );
        assert_eq!(
            resurfaced_alerts.len(),
            1,
            "Tracker must emit new notification toast for Desktop's new ask_question"
        );
        assert_eq!(resurfaced_alerts[0].kind, "input");

        // And loaded_in_proc MUST be reset to false so the next Submit in Dynamic Island calls session/resume fresh!
        let loaded_flag = mgr
            .state
            .lock()
            .unwrap()
            .sessions
            .iter()
            .find(|s| s.raw_id == sid)
            .unwrap()
            .loaded_in_proc;
        assert!(!loaded_flag);

        let _ = fs::remove_dir_all(&root);
    }
}
