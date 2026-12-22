use crate::agent_events::{
    AgentAlert, AgentHookOutcome, AgentPermissionBroker, PendingPermission, RunningTaskItem,
    UserPermVerdict,
};
use crate::antigravity::today_utc_date_prefix;
use crate::metrolist_pair::{dpapi_decrypt, dpapi_encrypt, update_state_json_locked};
use crate::winhttp::http_request;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::io::Read;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
pub const ALL_PROVIDER_IDS: &[&str] = &["antigravity", "claude", "codex", "gpt", "hermes"];
const AGENT_API_DPAPI_ENTROPY: &[u8] = b"MetrolistDynamicIslandAgentApiV1";
static CHATS_FILE_LOCK: Mutex<()> = Mutex::new(());

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct AgentProviderStatus {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub logged_in: bool,
    /// "none" | "api_key" | "local_app"
    pub auth_mode: String,
    pub use_api_mode: bool,
    pub base_url: String,
    pub default_base_url: String,
    pub key_placeholder: String,
    pub masked_key: String,
    pub active_model: String,
    pub available_models: Vec<String>,
    pub tokens_today: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct ApiChatMessage {
    pub role: String,
    pub text: String,
    pub timestamp: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct ApiChatSessionSummary {
    pub id: String,
    pub title: String,
    pub model: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct ApiAgentView {
    pub provider: String,
    pub sessions: Vec<ApiChatSessionSummary>,
    pub active_session_id: String,
    pub active_model: String,
    pub messages: Vec<ApiChatMessage>,
    #[serde(default)]
    pub updated_session_id: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct StoredProviderConfig {
    #[serde(default)]
    enabled: Option<bool>,
    #[serde(default)]
    use_api_mode: bool,
    #[serde(default)]
    encrypted_key_hex: String,
    #[serde(default)]
    masked_key: String,
    #[serde(default)]
    base_url: String,
    #[serde(default)]
    active_model: String,
    #[serde(default)]
    available_models: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct StoredChatSession {
    id: String,
    title: String,
    model: String,
    messages: Vec<ApiChatMessage>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct StoredChatsLedger {
    #[serde(default)]
    sessions_by_provider: HashMap<String, Vec<StoredChatSession>>,
    #[serde(default)]
    active_session_by_provider: HashMap<String, String>,
    #[serde(default)]
    tokens_by_day: HashMap<String, u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ApiDialect {
    Anthropic,
    OpenAiCompat,
    Gemini,
}

struct ProviderDefaults {
    name: &'static str,
    default_enabled: bool,
    default_base_url: &'static str,
    key_placeholder: &'static str,
    curated_models: &'static [&'static str],
}

fn provider_defaults(provider: &str) -> Option<ProviderDefaults> {
    match provider {
        "antigravity" => Some(ProviderDefaults {
            name: "Antigravity",
            default_enabled: true,
            default_base_url: "https://generativelanguage.googleapis.com/v1beta",
            key_placeholder: "AIzaSy... (Gemini / Antigravity API Key)",
            curated_models: &["gemini-2.5-pro", "gemini-2.5-flash", "gemini-2.0-flash"],
        }),
        "claude" => Some(ProviderDefaults {
            name: "Claude",
            default_enabled: false,
            default_base_url: "https://api.anthropic.com/v1",
            key_placeholder: "sk-ant-... (Anthropic / OpenRouter API Key)",
            curated_models: &[
                "claude-sonnet-4-5",
                "claude-opus-4-5",
                "claude-3-7-sonnet-latest",
                "claude-3-5-haiku-latest",
            ],
        }),
        "hermes" => Some(ProviderDefaults {
            name: "Hermes",
            default_enabled: false,
            default_base_url: "https://inference-api.nousresearch.com/v1",
            key_placeholder: "Nous Hermes / OpenRouter API Key (sk-or-...)",
            curated_models: &[
                "Hermes-3-Llama-3.1-405B",
                "Hermes-3-Llama-3.1-70B",
                "DeepHermes-3-Llama-3-8B-Preview",
                "nousresearch/hermes-3-llama-3.1-405b",
            ],
        }),
        "codex" => Some(ProviderDefaults {
            name: "Codex",
            default_enabled: false,
            default_base_url: "https://api.openai.com/v1",
            key_placeholder: "sk-proj-... (OpenAI / OpenRouter API Key)",
            curated_models: &[
                "codex-mini-latest",
                "o4-mini",
                "gpt-4.1",
                "gpt-4.1-mini",
                "o3",
            ],
        }),
        "gpt" => Some(ProviderDefaults {
            name: "GPT",
            default_enabled: false,
            default_base_url: "https://api.openai.com/v1",
            key_placeholder: "sk-proj-... (OpenAI / OpenRouter API Key)",
            curated_models: &[
                "gpt-4.1",
                "gpt-4o",
                "o4-mini",
                "o3",
                "gpt-4.1-mini",
            ],
        }),
        _ => None,
    }
}

fn encode_hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut s, "{b:02x}");
    }
    s
}

fn decode_hex(hex: &str) -> Result<Vec<u8>, String> {
    let clean = hex.trim();
    if clean.len() % 2 != 0 {
        return Err("Invalid odd-length hex string".to_string());
    }
    let mut out = Vec::with_capacity(clean.len() / 2);
    let bytes = clean.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let pair = std::str::from_utf8(&bytes[i..i + 2]).map_err(|e| e.to_string())?;
        let val = u8::from_str_radix(pair, 16).map_err(|e| e.to_string())?;
        out.push(val);
        i += 2;
    }
    Ok(out)
}

fn mask_api_key(raw: &str) -> String {
    let chars: Vec<char> = raw.trim().chars().collect();
    if chars.len() <= 8 {
        return "••••••••".to_string();
    }
    let prefix: String = chars[..4].iter().collect();
    let suffix: String = chars[chars.len() - 4..].iter().collect();
    format!("{prefix}••••{suffix}")
}

fn encrypt_key_hex(api_key: &str) -> Result<String, String> {
    let enc = dpapi_encrypt(api_key.as_bytes(), AGENT_API_DPAPI_ENTROPY)?;
    Ok(encode_hex(&enc))
}

fn decrypt_key_hex(hex: &str) -> Result<String, String> {
    if hex.trim().is_empty() {
        return Err("API Key is not configured".to_string());
    }
    let raw_enc = decode_hex(hex)?;
    let dec = dpapi_decrypt(&raw_enc, AGENT_API_DPAPI_ENTROPY)?;
    String::from_utf8(dec).map_err(|e| e.to_string())
}

fn read_all_provider_configs(state_path: &Path) -> HashMap<String, StoredProviderConfig> {
    let Ok(raw) = fs::read_to_string(state_path) else {
        return HashMap::new();
    };
    let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return HashMap::new();
    };
    val.get("apiAgents")
        .cloned()
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default()
}

fn mutate_provider_config<F>(state_path: &Path, provider: &str, mutator: F) -> Result<(), String>
where
    F: FnOnce(&mut StoredProviderConfig),
{
    if provider_defaults(provider).is_none() {
        return Err(format!("Unknown agent provider: {provider}"));
    }
    update_state_json_locked(state_path, |root| {
        let mut map: HashMap<String, StoredProviderConfig> = root
            .get("apiAgents")
            .cloned()
            .and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or_default();
        let entry = map.entry(provider.to_string()).or_default();
        mutator(entry);
        if let Ok(serialized) = serde_json::to_value(&map) {
            root.insert("apiAgents".to_string(), serialized);
        }
    })
}

fn read_chats_ledger_unlocked(chats_path: &Path) -> StoredChatsLedger {
    fs::read_to_string(chats_path)
        .ok()
        .and_then(|r| serde_json::from_str(&r).ok())
        .unwrap_or_default()
}

fn write_chats_ledger_unlocked(chats_path: &Path, ledger: &StoredChatsLedger) -> Result<(), String> {
    if let Some(parent) = chats_path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let json = serde_json::to_string_pretty(ledger).map_err(|e| e.to_string())?;
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let tmp = chats_path.with_extension(format!("json.{nonce}.tmp"));
    fs::write(&tmp, json).map_err(|e| e.to_string())?;
    if fs::rename(&tmp, chats_path).is_err() {
        fs::copy(&tmp, chats_path).map_err(|e| e.to_string())?;
        let _ = fs::remove_file(&tmp);
    }
    Ok(())
}

fn normalize_base_url(provider: &str, api_key: &str, base_url_opt: Option<&str>) -> String {
    let defs = provider_defaults(provider).unwrap();
    let raw = base_url_opt
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(defs.default_base_url);

    // Auto-switch to OpenRouter if user pastes an sk-or-... key while leaving the default URL
    if api_key.trim().starts_with("sk-or-")
        && (raw == defs.default_base_url || raw.contains("nousresearch.com") || raw.contains("anthropic.com"))
    {
        return "https://openrouter.ai/api/v1".to_string();
    }

    let trimmed = raw.trim_end_matches('/');
    if provider == "antigravity" && (trimmed.contains("googleapis.com") || trimmed.ends_with("/v1beta")) {
        if trimmed.ends_with("/v1beta") {
            return trimmed.to_string();
        }
        return format!("{trimmed}/v1beta");
    }
    if trimmed.ends_with("/v1") || trimmed.ends_with("/v1beta") || trimmed.contains("/v1/") {
        trimmed.to_string()
    } else {
        format!("{trimmed}/v1")
    }
}

fn detect_dialect(provider: &str, api_key: &str, base_url: &str) -> ApiDialect {
    let lower_url = base_url.to_ascii_lowercase();
    let key = api_key.trim();
    if provider == "antigravity" && (lower_url.ends_with("/v1beta") || lower_url.contains("googleapis.com") || key.starts_with("AIza")) {
        return ApiDialect::Gemini;
    }
    if provider == "claude"
        && !key.starts_with("sk-or-")
        && (lower_url.contains("anthropic.com") || key.starts_with("sk-ant-"))
    {
        return ApiDialect::Anthropic;
    }
    ApiDialect::OpenAiCompat
}

fn extract_api_error_message(status: u16, body: &str) -> String {
    if let Ok(val) = serde_json::from_str::<serde_json::Value>(body) {
        if let Some(msg) = val
            .get("error")
            .and_then(|e| e.get("message").or(Some(e)))
            .and_then(|m| m.as_str())
        {
            return format!("HTTP {status}: {msg}");
        }
        if let Some(msg) = val.get("message").and_then(|m| m.as_str()) {
            return format!("HTTP {status}: {msg}");
        }
    }
    let snippet: String = body.trim().chars().take(120).collect();
    if snippet.is_empty() {
        format!("Server mengembalikan HTTP {status}")
    } else {
        format!("HTTP {status}: {snippet}")
    }
}

fn verify_and_discover_models(
    provider: &str,
    api_key: &str,
    base_url: &str,
) -> Result<Vec<String>, String> {
    let defs = provider_defaults(provider).ok_or_else(|| "Agent tidak dikenal".to_string())?;
    let dialect = detect_dialect(provider, api_key, base_url);
    let url = format!("{}/models", base_url.trim_end_matches('/'));

    let resp = match dialect {
        ApiDialect::Anthropic => {
            let headers = [
                ("x-api-key", api_key),
                ("anthropic-version", "2023-06-01"),
            ];
            http_request("GET", &url, &headers, None, 9000)?
        }
        ApiDialect::Gemini => {
            let headers = [("x-goog-api-key", api_key)];
            http_request("GET", &url, &headers, None, 9000)?
        }
        ApiDialect::OpenAiCompat => {
            let bearer = format!("Bearer {api_key}");
            let headers = [("Authorization", bearer.as_str())];
            http_request("GET", &url, &headers, None, 9000)?
        }
    };

    if resp.status == 401 || resp.status == 403 {
        return Err(format!(
            "API Key ditolak ({})",
            extract_api_error_message(resp.status, &resp.body)
        ));
    }

    let mut discovered: Vec<String> = Vec::new();
    if (200..300).contains(&resp.status) {
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(&resp.body) {
            if dialect == ApiDialect::Gemini {
                if let Some(arr) = val.get("models").and_then(|v| v.as_array()) {
                    for item in arr {
                        let supports_gen = item
                            .get("supportedGenerationMethods")
                            .and_then(|m| m.as_array())
                            .map(|methods| {
                                methods
                                    .iter()
                                    .any(|x| x.as_str() == Some("generateContent"))
                            })
                            .unwrap_or(true);
                        if !supports_gen {
                            continue;
                        }
                        if let Some(name) = item.get("name").and_then(|v| v.as_str()) {
                            let clean = name.strip_prefix("models/").unwrap_or(name).trim();
                            if !clean.is_empty() && !discovered.contains(&clean.to_string()) {
                                discovered.push(clean.to_string());
                            }
                        }
                    }
                }
            } else if let Some(arr) = val.get("data").and_then(|v| v.as_array()) {
                for item in arr {
                    if let Some(id) = item.get("id").and_then(|v| v.as_str()) {
                        let clean = id.trim();
                        if !clean.is_empty() && !discovered.contains(&clean.to_string()) {
                            discovered.push(clean.to_string());
                        }
                    }
                }
            }
        }
    } else if resp.status != 404 && resp.status != 405 {
        return Err(extract_api_error_message(resp.status, &resp.body));
    }

    // For Hermes on OpenRouter, float Hermes models to the top
    if provider == "hermes" && discovered.len() > 1 {
        discovered.sort_by_key(|m| {
            let l = m.to_ascii_lowercase();
            if l.contains("hermes") {
                0
            } else if l.contains("nous") {
                1
            } else {
                2
            }
        });
    }

    if discovered.len() > 30 {
        discovered.truncate(30);
    }
    for &c in defs.curated_models {
        if !discovered.iter().any(|m| m == c) {
            discovered.push(c.to_string());
        }
    }
    Ok(discovered)
}

pub fn load_provider_statuses(
    state_path: &Path,
    chats_path: &Path,
    local_ag_connected: bool,
) -> Vec<AgentProviderStatus> {
    let configs = read_all_provider_configs(state_path);
    let ledger = {
        let _g = CHATS_FILE_LOCK.lock().unwrap();
        read_chats_ledger_unlocked(chats_path)
    };
    let today = today_utc_date_prefix();

    let mut out = Vec::with_capacity(ALL_PROVIDER_IDS.len());
    for &pid in ALL_PROVIDER_IDS {
        let defs = provider_defaults(pid).unwrap();
        let cfg = configs.get(pid).cloned().unwrap_or_default();
        let enabled = cfg.enabled.unwrap_or(defs.default_enabled);
        let has_api_key = !cfg.encrypted_key_hex.trim().is_empty();

        let (logged_in, auth_mode) = if pid == "antigravity" {
            if cfg.use_api_mode {
                (
                    has_api_key,
                    if has_api_key { "api_key" } else { "none" }.to_string(),
                )
            } else if local_ag_connected {
                (true, "local_app".to_string())
            } else if has_api_key {
                (true, "api_key".to_string())
            } else {
                (false, "none".to_string())
            }
        } else if has_api_key {
            (true, "api_key".to_string())
        } else {
            (false, "none".to_string())
        };

        let base_url = if cfg.base_url.trim().is_empty() {
            defs.default_base_url.to_string()
        } else {
            cfg.base_url.clone()
        };

        let mut models = cfg.available_models.clone();
        if models.is_empty() {
            models = defs.curated_models.iter().map(|s| (*s).to_string()).collect();
        }
        let active_model = if !cfg.active_model.trim().is_empty() {
            cfg.active_model.clone()
        } else {
            models.first().cloned().unwrap_or_default()
        };

        let tok_key = format!("{pid}:{today}");
        let tokens_today = ledger.tokens_by_day.get(&tok_key).copied().unwrap_or(0);

        out.push(AgentProviderStatus {
            id: pid.to_string(),
            name: defs.name.to_string(),
            enabled,
            logged_in,
            auth_mode,
            use_api_mode: cfg.use_api_mode,
            base_url,
            default_base_url: defs.default_base_url.to_string(),
            key_placeholder: defs.key_placeholder.to_string(),
            masked_key: cfg.masked_key,
            active_model,
            available_models: models,
            tokens_today,
        });
    }
    out
}

pub fn set_provider_enabled(
    state_path: &Path,
    provider: &str,
    enabled: bool,
) -> Result<(), String> {
    mutate_provider_config(state_path, provider, |cfg| {
        cfg.enabled = Some(enabled);
    })
}

pub fn set_provider_api_mode(
    state_path: &Path,
    provider: &str,
    use_api_mode: bool,
) -> Result<(), String> {
    mutate_provider_config(state_path, provider, |cfg| {
        cfg.use_api_mode = use_api_mode;
    })
}

pub fn connect_provider_with_api_key(
    state_path: &Path,
    provider: &str,
    api_key: &str,
    base_url_override: Option<&str>,
) -> Result<AgentProviderStatus, String> {
    let clean_key = api_key.trim();
    if clean_key.is_empty() {
        return Err("API Key cannot be empty".to_string());
    }
    let normalized_url = normalize_base_url(provider, clean_key, base_url_override);
    let models = verify_and_discover_models(provider, clean_key, &normalized_url)?;
    let enc_hex = encrypt_key_hex(clean_key)?;
    let masked = mask_api_key(clean_key);
    let chosen_model = models.first().cloned().unwrap_or_default();

    mutate_provider_config(state_path, provider, |cfg| {
        cfg.enabled = Some(true);
        if provider == "antigravity" {
            cfg.use_api_mode = true;
        }
        cfg.encrypted_key_hex = enc_hex;
        cfg.masked_key = masked;
        cfg.base_url = normalized_url;
        if cfg.active_model.is_empty() || !models.contains(&cfg.active_model) {
            cfg.active_model = chosen_model;
        }
        cfg.available_models = models;
    })?;

    let dummy_chats = state_path.with_file_name("api-agent-chats.json");
    load_provider_statuses(state_path, &dummy_chats, false)
        .into_iter()
        .find(|s| s.id == provider)
        .ok_or_else(|| "Failed to load agent status".to_string())
}

pub fn disconnect_provider_api_key(state_path: &Path, provider: &str) -> Result<(), String> {
    mutate_provider_config(state_path, provider, |cfg| {
        cfg.encrypted_key_hex.clear();
        cfg.masked_key.clear();
        if provider == "antigravity" {
            cfg.use_api_mode = false;
        }
    })
}

pub fn get_api_agent_view(
    state_path: &Path,
    chats_path: &Path,
    provider: &str,
    session_id_opt: Option<&str>,
) -> ApiAgentView {
    let configs = read_all_provider_configs(state_path);
    let default_model = configs
        .get(provider)
        .map(|c| c.active_model.clone())
        .filter(|m| !m.is_empty())
        .or_else(|| {
            provider_defaults(provider)
                .and_then(|d| d.curated_models.first().map(|s| (*s).to_string()))
        })
        .unwrap_or_default();

    let mut ledger = {
        let _g = CHATS_FILE_LOCK.lock().unwrap();
        read_chats_ledger_unlocked(chats_path)
    };
    let list = ledger
        .sessions_by_provider
        .entry(provider.to_string())
        .or_default();

    let chosen_id = session_id_opt
        .filter(|s| !s.is_empty() && list.iter().any(|x| x.id == *s))
        .map(str::to_string)
        .or_else(|| {
            ledger
                .active_session_by_provider
                .get(provider)
                .filter(|id| list.iter().any(|x| &x.id == *id))
                .cloned()
        })
        .or_else(|| list.first().map(|s| s.id.clone()))
        .unwrap_or_default();

    if !chosen_id.is_empty() {
        let _g = CHATS_FILE_LOCK.lock().unwrap();
        let mut l2 = read_chats_ledger_unlocked(chats_path);
        l2.active_session_by_provider
            .insert(provider.to_string(), chosen_id.clone());
        let _ = write_chats_ledger_unlocked(chats_path, &l2);
    }

    let active_session = list.iter().find(|s| s.id == chosen_id);
    let active_model = active_session
        .map(|s| s.model.clone())
        .filter(|m| !m.is_empty())
        .unwrap_or(default_model);
    let messages = active_session
        .map(|s| s.messages.clone())
        .unwrap_or_default();
    let summaries = list
        .iter()
        .map(|s| ApiChatSessionSummary {
            id: s.id.clone(),
            title: s.title.clone(),
            model: s.model.clone(),
        })
        .collect();

    ApiAgentView {
        provider: provider.to_string(),
        sessions: summaries,
        active_session_id: chosen_id,
        active_model,
        messages,
        updated_session_id: String::new(),
    }
}

pub fn set_api_agent_model(
    state_path: &Path,
    chats_path: &Path,
    provider: &str,
    session_id_opt: Option<&str>,
    model: &str,
) -> Result<ApiAgentView, String> {
    let clean_model = model.trim();
    if clean_model.is_empty() {
        return Err("Model cannot be empty".to_string());
    }
    mutate_provider_config(state_path, provider, |cfg| {
        cfg.active_model = clean_model.to_string();
    })?;

    if let Some(sid) = session_id_opt.filter(|s| !s.is_empty()) {
        let _g = CHATS_FILE_LOCK.lock().unwrap();
        let mut ledger = read_chats_ledger_unlocked(chats_path);
        if let Some(list) = ledger.sessions_by_provider.get_mut(provider) {
            if let Some(sess) = list.iter_mut().find(|s| s.id == sid) {
                sess.model = clean_model.to_string();
            }
        }
        write_chats_ledger_unlocked(chats_path, &ledger)?;
    }

    Ok(get_api_agent_view(state_path, chats_path, provider, session_id_opt))
}

#[derive(Debug, Clone)]
pub enum ApiAgentProgressEvent {
    ViewUpdated(ApiAgentView),
    LiveState {
        provider: String,
        session_id: String,
        running_tasks: Vec<RunningTaskItem>,
        activity: String,
        pending_permission: Option<PendingPermission>,
    },
    Alert(AgentAlert),
    ClearAlert(String),
}

#[derive(Debug, Clone)]
struct ParsedToolCall {
    id: String,
    name: String,
    args: serde_json::Value,
}

fn anthropic_tool_schemas() -> serde_json::Value {
    serde_json::json!([
        {
            "name": "run_command",
            "description": "Execute a PowerShell command in the background on Windows (only when the user asks to run/check something on their computer).",
            "input_schema": {
                "type": "object",
                "properties": {
                    "command": { "type": "string", "description": "PowerShell command line to run" },
                    "summary": { "type": "string", "description": "Short 2-5 word task description" }
                },
                "required": ["command"]
            }
        },
        {
            "name": "read_file",
            "description": "Read a UTF-8 text file from disk.",
            "input_schema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "Path to file" }
                },
                "required": ["path"]
            }
        },
        {
            "name": "write_file",
            "description": "Create or overwrite a UTF-8 text file on disk.",
            "input_schema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "Path to file" },
                    "content": { "type": "string", "description": "Full text content to write" }
                },
                "required": ["path", "content"]
            }
        },
        {
            "name": "list_dir",
            "description": "List files and folders inside a directory.",
            "input_schema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "Directory path" }
                },
                "required": ["path"]
            }
        }
    ])
}

fn openai_tool_schemas() -> serde_json::Value {
    let raw = anthropic_tool_schemas();
    let arr = raw.as_array().cloned().unwrap_or_default();
    let mapped: Vec<serde_json::Value> = arr
        .into_iter()
        .map(|t| {
            serde_json::json!({
                "type": "function",
                "function": {
                    "name": t["name"],
                    "description": t["description"],
                    "parameters": t["input_schema"]
                }
            })
        })
        .collect();
    serde_json::Value::Array(mapped)
}

fn responses_tool_schemas() -> serde_json::Value {
    let raw = anthropic_tool_schemas();
    let arr = raw.as_array().cloned().unwrap_or_default();
    let mapped: Vec<serde_json::Value> = arr
        .into_iter()
        .map(|t| {
            serde_json::json!({
                "type": "function",
                "name": t["name"],
                "description": t["description"],
                "parameters": t["input_schema"]
            })
        })
        .collect();
    serde_json::Value::Array(mapped)
}

fn gemini_tool_schemas() -> serde_json::Value {
    let raw = anthropic_tool_schemas();
    let arr = raw.as_array().cloned().unwrap_or_default();
    let mapped: Vec<serde_json::Value> = arr
        .into_iter()
        .map(|t| {
            serde_json::json!({
                "name": t["name"],
                "description": t["description"],
                "parameters": t["input_schema"]
            })
        })
        .collect();
    serde_json::json!([{ "functionDeclarations": mapped }])
}

fn default_agent_cwd() -> PathBuf {
    if let Some(home) = std::env::var_os("USERPROFILE") {
        let docs = Path::new(&home).join("Documents");
        if docs.is_dir() {
            return docs;
        }
        return PathBuf::from(home);
    }
    std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

fn is_sensitive_read_path(p: &str) -> bool {
    let l = p.to_ascii_lowercase();
    l.contains(".env")
        || l.contains(".ssh")
        || l.contains("id_rsa")
        || l.contains("island-state.json")
        || l.contains("secret")
        || l.contains("credential")
}

fn describe_api_tool_task(tc: &ParsedToolCall) -> (RunningTaskItem, bool, String, String, String) {
    match tc.name.as_str() {
        "run_command" => {
            let cmd = tc
                .args
                .get("command")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            let sum = tc
                .args
                .get("summary")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            let label = if !sum.is_empty() {
                sum.clone()
            } else {
                "Running command".to_string()
            };
            let perm_title = if !sum.is_empty() {
                format!("Allow {sum}?")
            } else {
                format!("Allow command: {}?", cmd.chars().take(56).collect::<String>())
            };
            (
                RunningTaskItem {
                    kind: "command".to_string(),
                    label,
                    detail: cmd.chars().take(92).collect(),
                },
                true,
                perm_title,
                cmd.clone(),
                cmd,
            )
        }
        "write_file" => {
            let path = tc
                .args
                .get("path")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            let short = Path::new(&path)
                .file_name()
                .map(|f| f.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.clone());
            (
                RunningTaskItem {
                    kind: "file".to_string(),
                    label: format!("Writing {short}"),
                    detail: path.chars().take(84).collect(),
                },
                true,
                format!("Allow writing {short}?"),
                path.clone(),
                path,
            )
        }
        "read_file" => {
            let path = tc
                .args
                .get("path")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            let short = Path::new(&path)
                .file_name()
                .map(|f| f.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.clone());
            let gated = is_sensitive_read_path(&path);
            (
                RunningTaskItem {
                    kind: "file".to_string(),
                    label: format!("Reading {short}"),
                    detail: path.chars().take(84).collect(),
                },
                gated,
                format!("Allow reading {short}?"),
                path.clone(),
                path,
            )
        }
        "list_dir" => {
            let path = tc
                .args
                .get("path")
                .and_then(|v| v.as_str())
                .unwrap_or(".")
                .trim()
                .to_string();
            let short = Path::new(&path)
                .file_name()
                .map(|f| f.to_string_lossy().into_owned())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| path.clone());
            (
                RunningTaskItem {
                    kind: "file".to_string(),
                    label: format!("Listing {short}"),
                    detail: path.chars().take(84).collect(),
                },
                false,
                String::new(),
                path.clone(),
                path,
            )
        }
        other => (
            RunningTaskItem {
                kind: "tool".to_string(),
                label: format!("Tool: {other}"),
                detail: String::new(),
            },
            true,
            format!("Allow {other}?"),
            tc.args.to_string(),
            other.to_string(),
        ),
    }
}

fn execute_headless_tool(tc: &ParsedToolCall) -> String {
    match tc.name.as_str() {
        "run_command" => {
            let cmd = tc
                .args
                .get("command")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            if cmd.is_empty() {
                return "Error: command is empty.".to_string();
            }
            let mut child = match Command::new("powershell.exe")
                .args(["-NoProfile", "-NonInteractive", "-Command", cmd])
                .current_dir(default_agent_cwd())
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .creation_flags(CREATE_NO_WINDOW)
                .spawn()
            {
                Ok(c) => c,
                Err(e) => return format!("Failed to spawn PowerShell: {e}"),
            };

            let out_pipe = child.stdout.take();
            let err_pipe = child.stderr.take();
            let t_out = thread::spawn(move || {
                let mut buf = Vec::new();
                if let Some(p) = out_pipe {
                    let _ = p.take(12 * 1024).read_to_end(&mut buf);
                }
                String::from_utf8_lossy(&buf).into_owned()
            });
            let t_err = thread::spawn(move || {
                let mut buf = Vec::new();
                if let Some(p) = err_pipe {
                    let _ = p.take(8 * 1024).read_to_end(&mut buf);
                }
                String::from_utf8_lossy(&buf).into_owned()
            });

            let deadline = Instant::now() + Duration::from_secs(45);
            let exit_code = loop {
                match child.try_wait() {
                    Ok(Some(st)) => break st.code().unwrap_or(-1),
                    Ok(None) => {
                        if Instant::now() >= deadline {
                            let _ = child.kill();
                            let _ = child.wait();
                            return "Command timed out after 45s.".to_string();
                        }
                        thread::sleep(Duration::from_millis(60));
                    }
                    Err(e) => return format!("Wait error: {e}"),
                }
            };

            let stdout_s = t_out.join().unwrap_or_default();
            let stderr_s = t_err.join().unwrap_or_default();
            let mut combined = format!("Exit code: {exit_code}");
            if !stdout_s.trim().is_empty() {
                combined.push_str("\nSTDOUT:\n");
                combined.push_str(stdout_s.trim());
            }
            if !stderr_s.trim().is_empty() {
                combined.push_str("\nSTDERR:\n");
                combined.push_str(stderr_s.trim());
            }
            combined
        }
        "read_file" => {
            let raw_p = tc.args.get("path").and_then(|v| v.as_str()).unwrap_or("");
            let path = if Path::new(raw_p).is_absolute() {
                PathBuf::from(raw_p)
            } else {
                default_agent_cwd().join(raw_p)
            };
            match fs::File::open(&path) {
                Ok(f) => {
                    let mut buf = Vec::new();
                    let _ = f.take(16 * 1024).read_to_end(&mut buf);
                    String::from_utf8_lossy(&buf).into_owned()
                }
                Err(e) => format!("Failed to read {}: {e}", path.display()),
            }
        }
        "write_file" => {
            let raw_p = tc.args.get("path").and_then(|v| v.as_str()).unwrap_or("");
            let content = tc.args.get("content").and_then(|v| v.as_str()).unwrap_or("");
            if raw_p.trim().is_empty() {
                return "Error: path is empty.".to_string();
            }
            let path = if Path::new(raw_p).is_absolute() {
                PathBuf::from(raw_p)
            } else {
                default_agent_cwd().join(raw_p)
            };
            if let Some(parent) = path.parent() {
                let _ = fs::create_dir_all(parent);
            }
            match fs::write(&path, content) {
                Ok(()) => format!("Wrote {} bytes to {}", content.len(), path.display()),
                Err(e) => format!("Failed to write {}: {e}", path.display()),
            }
        }
        "list_dir" => {
            let raw_p = tc.args.get("path").and_then(|v| v.as_str()).unwrap_or(".");
            let path = if Path::new(raw_p).is_absolute() {
                PathBuf::from(raw_p)
            } else {
                default_agent_cwd().join(raw_p)
            };
            match fs::read_dir(&path) {
                Ok(rd) => {
                    let mut items = Vec::new();
                    for ent in rd.flatten().take(80) {
                        let tag = if ent.file_type().is_ok_and(|t| t.is_dir()) {
                            "[DIR]"
                        } else {
                            "[FILE]"
                        };
                        items.push(format!("{tag} {}", ent.file_name().to_string_lossy()));
                    }
                    if items.is_empty() {
                        "(empty directory)".to_string()
                    } else {
                        items.join("\n")
                    }
                }
                Err(e) => format!("Failed to list {}: {e}", path.display()),
            }
        }
        other => format!("Unsupported tool: {other}"),
    }
}

#[allow(clippy::too_many_arguments)]
fn run_tool_calls_with_island_broker<F>(
    calls: &[ParsedToolCall],
    provider: &str,
    agent_label: &str,
    session_id: &str,
    session_title: &str,
    perm_broker: Option<&AgentPermissionBroker>,
    on_progress: &F,
) -> Vec<(String, String, String)>
where
    F: Fn(ApiAgentProgressEvent),
{
    let perm_session_key = format!("api:{provider}:{session_id}");
    let described: Vec<(RunningTaskItem, bool, String, String, String)> =
        calls.iter().map(describe_api_tool_task).collect();
    let all_tasks: Vec<RunningTaskItem> = described.iter().map(|d| d.0.clone()).collect();

    on_progress(ApiAgentProgressEvent::LiveState {
        provider: provider.to_string(),
        session_id: session_id.to_string(),
        running_tasks: all_tasks.clone(),
        activity: all_tasks
            .first()
            .map(|t| {
                if t.detail.is_empty() {
                    t.label.clone()
                } else {
                    format!("{}: {}", t.label, t.detail)
                }
            })
            .unwrap_or_else(|| format!("{agent_label} is running tools...")),
        pending_permission: None,
    });

    let mut results = Vec::with_capacity(calls.len());
    for (idx, tc) in calls.iter().enumerate() {
        let (ref task_item, gated, ref perm_title, ref full_detail, ref scope) = described[idx];
        if gated {
            if let Some(broker) = perm_broker {
                let tasks_snapshot = all_tasks.clone();
                let prov_s = provider.to_string();
                let sid_s = session_id.to_string();
                let act_s = format!("Waiting for approval: {perm_title}");
                let verdict = broker.request_in_island_permission(
                    agent_label,
                    &perm_session_key,
                    session_title,
                    &tc.name,
                    perm_title,
                    full_detail,
                    scope,
                    Duration::from_secs(600),
                    |outcome, perm_opt| {
                        match outcome {
                            AgentHookOutcome::Show(alert) => {
                                on_progress(ApiAgentProgressEvent::Alert(alert));
                            }
                            AgentHookOutcome::ClearSession(sk) => {
                                on_progress(ApiAgentProgressEvent::ClearAlert(sk));
                            }
                            AgentHookOutcome::Ignore => {}
                        }
                        on_progress(ApiAgentProgressEvent::LiveState {
                            provider: prov_s.clone(),
                            session_id: sid_s.clone(),
                            running_tasks: tasks_snapshot.clone(),
                            activity: act_s.clone(),
                            pending_permission: perm_opt,
                        });
                    },
                );
                match verdict {
                    UserPermVerdict::Allow => {}
                    UserPermVerdict::Deny(reason) => {
                        let msg = if reason.trim().is_empty() {
                            "Permission denied by user.".to_string()
                        } else {
                            format!("Permission denied by user. User instruction: {}", reason.trim())
                        };
                        results.push((tc.id.clone(), tc.name.clone(), msg));
                        continue;
                    }
                    UserPermVerdict::DeferToApp => {
                        results.push((
                            tc.id.clone(),
                            tc.name.clone(),
                            "Skipped by user.".to_string(),
                        ));
                        continue;
                    }
                }
            }
        }

        on_progress(ApiAgentProgressEvent::LiveState {
            provider: provider.to_string(),
            session_id: session_id.to_string(),
            running_tasks: vec![task_item.clone()],
            activity: if task_item.detail.is_empty() {
                task_item.label.clone()
            } else {
                format!("{}: {}", task_item.label, task_item.detail)
            },
            pending_permission: None,
        });

        let output = execute_headless_tool(tc);
        results.push((tc.id.clone(), tc.name.clone(), output));
    }
    results
}

#[allow(clippy::too_many_arguments)]
fn execute_chat_completion_with_tools<F>(
    provider: &str,
    agent_label: &str,
    session_id: &str,
    session_title: &str,
    api_key: &str,
    base_url: &str,
    model: &str,
    history: &[ApiChatMessage],
    perm_broker: Option<&AgentPermissionBroker>,
    on_intermediate_text: &mut dyn FnMut(&str),
    on_progress: &F,
) -> Result<(String, u64), String>
where
    F: Fn(ApiAgentProgressEvent),
{
    let dialect = detect_dialect(provider, api_key, base_url);
    let base = base_url.trim_end_matches('/');
    let mut total_tokens: u64 = 0;

    match dialect {
        ApiDialect::Anthropic => {
            let url = format!("{base}/messages");
            let mut msgs: Vec<serde_json::Value> = history
                .iter()
                .map(|m| {
                    serde_json::json!({
                        "role": if m.role == "user" { "user" } else { "assistant" },
                        "content": m.text
                    })
                })
                .collect();
            let headers = [
                ("Content-Type", "application/json"),
                ("x-api-key", api_key),
                ("anthropic-version", "2023-06-01"),
            ];
            let mut tools_enabled = true;

            for step in 0..6 {
                let mut payload = serde_json::json!({
                    "model": model,
                    "max_tokens": 4096,
                    "messages": msgs
                });
                if tools_enabled {
                    payload["tools"] = anthropic_tool_schemas();
                }
                let body = serde_json::to_vec(&payload).map_err(|e| e.to_string())?;
                let mut resp = http_request("POST", &url, &headers, Some(&body), 45_000)?;
                if step == 0 && tools_enabled && (resp.status == 400 || resp.status == 422) && resp.body.contains("tool") {
                    tools_enabled = false;
                    let fallback_payload = serde_json::json!({
                        "model": model,
                        "max_tokens": 4096,
                        "messages": msgs
                    });
                    let fb_body = serde_json::to_vec(&fallback_payload).map_err(|e| e.to_string())?;
                    resp = http_request("POST", &url, &headers, Some(&fb_body), 45_000)?;
                }
                if !(200..300).contains(&resp.status) {
                    return Err(extract_api_error_message(resp.status, &resp.body));
                }
                let val: serde_json::Value =
                    serde_json::from_str(&resp.body).map_err(|e| e.to_string())?;
                let inp = val.get("usage").and_then(|u| u.get("input_tokens")).and_then(|v| v.as_u64()).unwrap_or(0);
                let out = val.get("usage").and_then(|u| u.get("output_tokens")).and_then(|v| v.as_u64()).unwrap_or(0);
                total_tokens = total_tokens.saturating_add(inp).saturating_add(out);

                let content_arr = val.get("content").and_then(|v| v.as_array()).cloned().unwrap_or_default();
                let mut text_parts = Vec::new();
                let mut tool_calls = Vec::new();
                for block in &content_arr {
                    let btype = block.get("type").and_then(|v| v.as_str()).unwrap_or("");
                    if btype == "tool_use" {
                        let id = block.get("id").and_then(|v| v.as_str()).unwrap_or("call_1").to_string();
                        let name = block.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
                        let args = block.get("input").cloned().unwrap_or_else(|| serde_json::json!({}));
                        if !name.is_empty() {
                            tool_calls.push(ParsedToolCall { id, name, args });
                        }
                    } else if let Some(t) = block.get("text").and_then(|v| v.as_str()) {
                        if !t.trim().is_empty() {
                            text_parts.push(t.trim().to_string());
                        }
                    }
                }
                let step_text = text_parts.join("\n").trim().to_string();
                if tool_calls.is_empty() {
                    if step_text.is_empty() {
                        return Err("Empty response from Claude API".to_string());
                    }
                    return Ok((step_text, total_tokens));
                }

                if !step_text.is_empty() {
                    on_intermediate_text(&step_text);
                }
                msgs.push(serde_json::json!({
                    "role": "assistant",
                    "content": content_arr
                }));
                let results = run_tool_calls_with_island_broker(
                    &tool_calls,
                    provider,
                    agent_label,
                    session_id,
                    session_title,
                    perm_broker,
                    on_progress,
                );
                let result_blocks: Vec<serde_json::Value> = results
                    .into_iter()
                    .map(|(tid, _, out_s)| {
                        serde_json::json!({
                            "type": "tool_result",
                            "tool_use_id": tid,
                            "content": out_s
                        })
                    })
                    .collect();
                msgs.push(serde_json::json!({
                    "role": "user",
                    "content": result_blocks
                }));
            }
            Ok(("Completed maximum tool steps.".to_string(), total_tokens))
        }
        ApiDialect::Gemini => {
            let clean_m = model.strip_prefix("models/").unwrap_or(model);
            let url = format!("{base}/models/{clean_m}:generateContent");
            let mut contents: Vec<serde_json::Value> = history
                .iter()
                .map(|m| {
                    serde_json::json!({
                        "role": if m.role == "user" { "user" } else { "model" },
                        "parts": [{ "text": m.text }]
                    })
                })
                .collect();
            let headers = [
                ("Content-Type", "application/json"),
                ("x-goog-api-key", api_key),
            ];
            let mut tools_enabled = true;

            for step in 0..6 {
                let mut payload = serde_json::json!({ "contents": contents });
                if tools_enabled {
                    payload["tools"] = gemini_tool_schemas();
                }
                let body = serde_json::to_vec(&payload).map_err(|e| e.to_string())?;
                let mut resp = http_request("POST", &url, &headers, Some(&body), 45_000)?;
                if step == 0 && tools_enabled && (resp.status == 400 || resp.status == 422) {
                    tools_enabled = false;
                    let fb_body = serde_json::to_vec(&serde_json::json!({ "contents": contents }))
                        .map_err(|e| e.to_string())?;
                    resp = http_request("POST", &url, &headers, Some(&fb_body), 45_000)?;
                }
                if !(200..300).contains(&resp.status) {
                    return Err(extract_api_error_message(resp.status, &resp.body));
                }
                let val: serde_json::Value =
                    serde_json::from_str(&resp.body).map_err(|e| e.to_string())?;
                let tokens = val
                    .get("usageMetadata")
                    .and_then(|u| u.get("totalTokenCount"))
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0);
                total_tokens = total_tokens.saturating_add(tokens);

                let cand_content = val
                    .get("candidates")
                    .and_then(|c| c.as_array())
                    .and_then(|arr| arr.first())
                    .and_then(|c0| c0.get("content"))
                    .cloned()
                    .unwrap_or_else(|| serde_json::json!({"role":"model","parts":[]}));
                let parts = cand_content
                    .get("parts")
                    .and_then(|p| p.as_array())
                    .cloned()
                    .unwrap_or_default();

                let mut parts_out = Vec::new();
                let mut tool_calls = Vec::new();
                for (i, p) in parts.iter().enumerate() {
                    if let Some(fc) = p.get("functionCall") {
                        let name = fc.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
                        let args = fc.get("args").cloned().unwrap_or_else(|| serde_json::json!({}));
                        if !name.is_empty() {
                            tool_calls.push(ParsedToolCall {
                                id: format!("gem_call_{step}_{i}"),
                                name,
                                args,
                            });
                        }
                    } else if let Some(t) = p.get("text").and_then(|v| v.as_str()) {
                        if !t.trim().is_empty() {
                            parts_out.push(t.trim().to_string());
                        }
                    }
                }
                let reply = parts_out.join("\n").trim().to_string();
                if tool_calls.is_empty() {
                    if reply.is_empty() {
                        return Err("Empty response from Gemini API".to_string());
                    }
                    return Ok((reply, total_tokens));
                }

                if !reply.is_empty() {
                    on_intermediate_text(&reply);
                }
                contents.push(cand_content);
                let results = run_tool_calls_with_island_broker(
                    &tool_calls,
                    provider,
                    agent_label,
                    session_id,
                    session_title,
                    perm_broker,
                    on_progress,
                );
                let resp_parts: Vec<serde_json::Value> = results
                    .into_iter()
                    .map(|(_, tname, out_s)| {
                        serde_json::json!({
                            "functionResponse": {
                                "name": tname,
                                "response": { "result": out_s }
                            }
                        })
                    })
                    .collect();
                contents.push(serde_json::json!({
                    "role": "user",
                    "parts": resp_parts
                }));
            }
            Ok(("Completed maximum tool steps.".to_string(), total_tokens))
        }
        ApiDialect::OpenAiCompat => {
            let chat_url = format!("{base}/chat/completions");
            let mut msgs: Vec<serde_json::Value> = history
                .iter()
                .map(|m| {
                    serde_json::json!({
                        "role": if m.role == "user" { "user" } else { "assistant" },
                        "content": m.text
                    })
                })
                .collect();
            let bearer = format!("Bearer {api_key}");
            let headers = [
                ("Content-Type", "application/json"),
                ("Authorization", bearer.as_str()),
            ];
            let mut tools_enabled = true;
            let mut use_responses_api = false;
            let mut responses_input = msgs.clone();

            for step in 0..6 {
                if !use_responses_api {
                    let mut chat_payload = serde_json::json!({
                        "model": model,
                        "messages": msgs
                    });
                    if tools_enabled {
                        chat_payload["tools"] = openai_tool_schemas();
                    }
                    let chat_body = serde_json::to_vec(&chat_payload).map_err(|e| e.to_string())?;
                    let mut resp = http_request("POST", &chat_url, &headers, Some(&chat_body), 45_000)?;

                    if !(200..300).contains(&resp.status)
                        && (resp.status == 404 || resp.body.contains("v1/responses"))
                    {
                        use_responses_api = true;
                    } else {
                        if step == 0
                            && tools_enabled
                            && (resp.status == 400 || resp.status == 422)
                            && (resp.body.contains("tool") || resp.body.contains("function"))
                        {
                            tools_enabled = false;
                            let fb_body = serde_json::to_vec(&serde_json::json!({
                                "model": model,
                                "messages": msgs
                            }))
                            .map_err(|e| e.to_string())?;
                            resp = http_request("POST", &chat_url, &headers, Some(&fb_body), 45_000)?;
                        }
                        if !(200..300).contains(&resp.status) {
                            return Err(extract_api_error_message(resp.status, &resp.body));
                        }
                        let val: serde_json::Value =
                            serde_json::from_str(&resp.body).map_err(|e| e.to_string())?;
                        let tokens = val
                            .get("usage")
                            .and_then(|u| {
                                u.get("total_tokens").and_then(|v| v.as_u64()).or_else(|| {
                                    let p = u.get("prompt_tokens").and_then(|v| v.as_u64()).unwrap_or(0);
                                    let c = u.get("completion_tokens").and_then(|v| v.as_u64()).unwrap_or(0);
                                    Some(p.saturating_add(c))
                                })
                            })
                            .unwrap_or(0);
                        total_tokens = total_tokens.saturating_add(tokens);

                        let msg_obj = val
                            .get("choices")
                            .and_then(|c| c.as_array())
                            .and_then(|arr| arr.first())
                            .and_then(|c0| c0.get("message"))
                            .cloned()
                            .unwrap_or_else(|| serde_json::json!({}));
                        let reply = msg_obj
                            .get("content")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .trim()
                            .to_string();

                        let mut tool_calls = Vec::new();
                        if let Some(tcs) = msg_obj.get("tool_calls").and_then(|v| v.as_array()) {
                            for (i, tc) in tcs.iter().enumerate() {
                                let id = tc
                                    .get("id")
                                    .and_then(|v| v.as_str())
                                    .map(str::to_string)
                                    .unwrap_or_else(|| format!("call_{step}_{i}"));
                                let fn_obj = tc.get("function");
                                let name = fn_obj
                                    .and_then(|f| f.get("name"))
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("")
                                    .to_string();
                                let raw_args = fn_obj
                                    .and_then(|f| f.get("arguments"))
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("{}");
                                let args = serde_json::from_str::<serde_json::Value>(raw_args)
                                    .unwrap_or_else(|_| serde_json::json!({}));
                                if !name.is_empty() {
                                    tool_calls.push(ParsedToolCall { id, name, args });
                                }
                            }
                        }

                        if tool_calls.is_empty() {
                            if reply.is_empty() {
                                return Err("Empty API response".to_string());
                            }
                            return Ok((reply, total_tokens));
                        }

                        if !reply.is_empty() {
                            on_intermediate_text(&reply);
                        }
                        msgs.push(msg_obj);
                        let results = run_tool_calls_with_island_broker(
                            &tool_calls,
                            provider,
                            agent_label,
                            session_id,
                            session_title,
                            perm_broker,
                            on_progress,
                        );
                        for (tid, _, out_s) in results {
                            msgs.push(serde_json::json!({
                                "role": "tool",
                                "tool_call_id": tid,
                                "content": out_s
                            }));
                        }
                        continue;
                    }
                }

                // OpenAI /v1/responses endpoint (e.g. codex-mini-latest, gpt-5-codex)
                let responses_url = format!("{base}/responses");
                let mut resp_payload = serde_json::json!({
                    "model": model,
                    "input": responses_input
                });
                if tools_enabled {
                    resp_payload["tools"] = responses_tool_schemas();
                }
                let resp_body = serde_json::to_vec(&resp_payload).map_err(|e| e.to_string())?;
                let mut r2 = http_request("POST", &responses_url, &headers, Some(&resp_body), 45_000)?;
                if step == 0 && tools_enabled && (r2.status == 400 || r2.status == 422) {
                    tools_enabled = false;
                    let fb_body = serde_json::to_vec(&serde_json::json!({
                        "model": model,
                        "input": responses_input
                    }))
                    .map_err(|e| e.to_string())?;
                    r2 = http_request("POST", &responses_url, &headers, Some(&fb_body), 45_000)?;
                }
                if !(200..300).contains(&r2.status) {
                    return Err(extract_api_error_message(r2.status, &r2.body));
                }
                let v2: serde_json::Value =
                    serde_json::from_str(&r2.body).map_err(|e| e.to_string())?;
                let tokens = v2
                    .get("usage")
                    .and_then(|u| u.get("total_tokens"))
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0);
                total_tokens = total_tokens.saturating_add(tokens);

                let mut chunks = Vec::new();
                let mut tool_calls = Vec::new();
                let out_items = v2.get("output").and_then(|v| v.as_array()).cloned().unwrap_or_default();
                if let Some(ot) = v2.get("output_text").and_then(|v| v.as_str()) {
                    if !ot.trim().is_empty() {
                        chunks.push(ot.to_string());
                    }
                }
                for (i, item) in out_items.iter().enumerate() {
                    let itype = item.get("type").and_then(|v| v.as_str()).unwrap_or("");
                    if itype == "function_call" {
                        let call_id = item
                            .get("call_id")
                            .or_else(|| item.get("id"))
                            .and_then(|v| v.as_str())
                            .map(str::to_string)
                            .unwrap_or_else(|| format!("resp_call_{step}_{i}"));
                        let name = item.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
                        let raw_args = item.get("arguments").and_then(|v| v.as_str()).unwrap_or("{}");
                        let args = serde_json::from_str::<serde_json::Value>(raw_args)
                            .unwrap_or_else(|_| serde_json::json!({}));
                        if !name.is_empty() {
                            tool_calls.push(ParsedToolCall { id: call_id, name, args });
                        }
                    } else if chunks.is_empty() {
                        if let Some(content_arr) = item.get("content").and_then(|c| c.as_array()) {
                            for c in content_arr {
                                if let Some(t) = c.get("text").and_then(|v| v.as_str()) {
                                    if !t.trim().is_empty() {
                                        chunks.push(t.to_string());
                                    }
                                }
                            }
                        }
                    }
                }
                let reply = chunks.join("\n").trim().to_string();
                if tool_calls.is_empty() {
                    if reply.is_empty() {
                        return Err("Empty response from Codex API".to_string());
                    }
                    return Ok((reply, total_tokens));
                }

                if !reply.is_empty() {
                    on_intermediate_text(&reply);
                }
                for it in out_items {
                    responses_input.push(it);
                }
                let results = run_tool_calls_with_island_broker(
                    &tool_calls,
                    provider,
                    agent_label,
                    session_id,
                    session_title,
                    perm_broker,
                    on_progress,
                );
                for (cid_call, _, out_s) in results {
                    responses_input.push(serde_json::json!({
                        "type": "function_call_output",
                        "call_id": cid_call,
                        "output": out_s
                    }));
                }
            }
            Ok(("Completed maximum tool steps.".to_string(), total_tokens))
        }
    }
}

pub fn send_api_agent_message(
    state_path: &Path,
    chats_path: &Path,
    provider: &str,
    session_id: Option<&str>,
    user_text: &str,
    model_override: Option<&str>,
) -> Result<(ApiAgentView, String), String> {
    send_api_agent_message_with_broker(
        state_path,
        chats_path,
        provider,
        session_id,
        user_text,
        model_override,
        None,
        |_| {},
    )
}

#[allow(clippy::too_many_arguments)]
pub fn send_api_agent_message_with_broker<F>(
    state_path: &Path,
    chats_path: &Path,
    provider: &str,
    session_id: Option<&str>,
    user_text: &str,
    model_override: Option<&str>,
    perm_broker: Option<&AgentPermissionBroker>,
    on_progress: F,
) -> Result<(ApiAgentView, String), String>
where
    F: Fn(ApiAgentProgressEvent),
{
    let clean_text = user_text.trim();
    if clean_text.is_empty() {
        return Err("Message cannot be empty".to_string());
    }
    let defs = provider_defaults(provider).ok_or_else(|| "Unknown agent provider".to_string())?;
    let configs = read_all_provider_configs(state_path);
    let cfg = configs
        .get(provider)
        .ok_or_else(|| format!("{} is not connected with an API Key yet", defs.name))?;
    let api_key = decrypt_key_hex(&cfg.encrypted_key_hex)?;
    let base_url = if cfg.base_url.trim().is_empty() {
        defs.default_base_url.to_string()
    } else {
        cfg.base_url.clone()
    };

    let now_sec = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();

    // Prepare session and append user message before calling network
    let (target_sid, session_title, chosen_model, history_snapshot) = {
        let _g = CHATS_FILE_LOCK.lock().unwrap();
        let mut ledger = read_chats_ledger_unlocked(chats_path);
        let list = ledger
            .sessions_by_provider
            .entry(provider.to_string())
            .or_default();

        let requested_sid = session_id.map(str::trim).filter(|s| !s.is_empty());
        let existing_idx = requested_sid.and_then(|sid| list.iter().position(|s| s.id == sid));

        let idx = match existing_idx {
            Some(i) => i,
            None => {
                let new_id = format!("{provider}-{now_ms}");
                let title_chars: String = clean_text.chars().take(42).collect();
                let title = if clean_text.chars().count() > 42 {
                    format!("{title_chars}…")
                } else {
                    title_chars
                };
                let initial_model = model_override
                    .map(str::trim)
                    .filter(|m| !m.is_empty())
                    .map(str::to_string)
                    .or_else(|| {
                        if !cfg.active_model.is_empty() {
                            Some(cfg.active_model.clone())
                        } else {
                            defs.curated_models.first().map(|s| (*s).to_string())
                        }
                    })
                    .unwrap_or_default();
                list.insert(
                    0,
                    StoredChatSession {
                        id: new_id,
                        title,
                        model: initial_model,
                        messages: Vec::new(),
                    },
                );
                if list.len() > 25 {
                    list.truncate(25);
                }
                0
            }
        };

        if let Some(m_ov) = model_override.map(str::trim).filter(|m| !m.is_empty()) {
            list[idx].model = m_ov.to_string();
        } else if list[idx].model.is_empty() {
            list[idx].model = if !cfg.active_model.is_empty() {
                cfg.active_model.clone()
            } else {
                defs.curated_models
                    .first()
                    .map(|s| (*s).to_string())
                    .unwrap_or_default()
            };
        }

        list[idx].messages.push(ApiChatMessage {
            role: "user".to_string(),
            text: clean_text.to_string(),
            timestamp: now_sec.to_string(),
        });
        if list[idx].messages.len() > 60 {
            let drop_n = list[idx].messages.len() - 60;
            list[idx].messages.drain(0..drop_n);
        }

        let sid = list[idx].id.clone();
        let stitle = list[idx].title.clone();
        let mdl = list[idx].model.clone();
        let snap = list[idx].messages.clone();
        ledger
            .active_session_by_provider
            .insert(provider.to_string(), sid.clone());
        write_chats_ledger_unlocked(chats_path, &ledger)?;
        (sid, stitle, mdl, snap)
    };

    if let Some(m_ov) = model_override.map(str::trim).filter(|m| !m.is_empty()) {
        let _ = mutate_provider_config(state_path, provider, |c| {
            c.active_model = m_ov.to_string();
        });
    }

    let mut persist_intermediate = |mid_text: &str| {
        {
            let _g = CHATS_FILE_LOCK.lock().unwrap();
            let mut ledger = read_chats_ledger_unlocked(chats_path);
            if let Some(list) = ledger.sessions_by_provider.get_mut(provider) {
                if let Some(sess) = list.iter_mut().find(|s| s.id == target_sid) {
                    sess.messages.push(ApiChatMessage {
                        role: "assistant".to_string(),
                        text: mid_text.to_string(),
                        timestamp: now_sec.to_string(),
                    });
                }
            }
            let _ = write_chats_ledger_unlocked(chats_path, &ledger);
        }
        let mut mid_view = get_api_agent_view(state_path, chats_path, provider, None);
        mid_view.updated_session_id = target_sid.clone();
        on_progress(ApiAgentProgressEvent::ViewUpdated(mid_view));
    };

    let turn_res = execute_chat_completion_with_tools(
        provider,
        defs.name,
        &target_sid,
        &session_title,
        &api_key,
        &base_url,
        &chosen_model,
        &history_snapshot,
        perm_broker,
        &mut persist_intermediate,
        &on_progress,
    );

    on_progress(ApiAgentProgressEvent::LiveState {
        provider: provider.to_string(),
        session_id: target_sid.clone(),
        running_tasks: Vec::new(),
        activity: String::new(),
        pending_permission: None,
    });

    let (reply_text, used_tokens) = turn_res?;

    {
        let _g = CHATS_FILE_LOCK.lock().unwrap();
        let mut ledger = read_chats_ledger_unlocked(chats_path);
        if let Some(list) = ledger.sessions_by_provider.get_mut(provider) {
            if let Some(sess) = list.iter_mut().find(|s| s.id == target_sid) {
                sess.messages.push(ApiChatMessage {
                    role: "assistant".to_string(),
                    text: reply_text.clone(),
                    timestamp: now_sec.to_string(),
                });
            }
        }
        let today = today_utc_date_prefix();
        let tok_key = format!("{provider}:{today}");
        let cur = ledger.tokens_by_day.get(&tok_key).copied().unwrap_or(0);
        ledger
            .tokens_by_day
            .insert(tok_key, cur.saturating_add(used_tokens));
        write_chats_ledger_unlocked(chats_path, &ledger)?;
    }

    // Preserve whichever session the user is currently viewing (in case they switched sessions while awaiting HTTP)
    let mut view = get_api_agent_view(state_path, chats_path, provider, None);
    view.updated_session_id = target_sid;
    Ok((view, reply_text))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread;

    fn read_http_req(stream: &mut std::net::TcpStream) -> String {
        let mut buf = Vec::new();
        let mut chunk = [0u8; 2048];
        let mut total_expected = None;
        loop {
            let n = stream.read(&mut chunk).unwrap_or(0);
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&chunk[..n]);
            if total_expected.is_none() {
                if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                    let hend = pos + 4;
                    let hdr = String::from_utf8_lossy(&buf[..hend]).to_ascii_lowercase();
                    let cl = hdr
                        .lines()
                        .find_map(|l| l.strip_prefix("content-length:"))
                        .and_then(|v| v.trim().parse::<usize>().ok())
                        .unwrap_or(0);
                    total_expected = Some(hend + cl);
                }
            }
            if let Some(exp) = total_expected {
                if buf.len() >= exp {
                    break;
                }
            }
        }
        String::from_utf8_lossy(&buf).into_owned()
    }

    fn write_json_resp(stream: &mut std::net::TcpStream, status: u16, body: &str) {
        let reason = if status == 200 {
            "OK"
        } else if status == 401 {
            "Unauthorized"
        } else if status == 404 {
            "Not Found"
        } else {
            "Error"
        };
        let wire = format!(
            "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{}",
            body.len(),
            body
        );
        let _ = stream.write_all(wire.as_bytes());
    }

    #[test]
    fn test_dpapi_agent_config_toggle_login_masking_and_no_plaintext_key_on_disk() {
        let dir = std::env::temp_dir().join(format!(
            "island_api_agents_cfg_{}_{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        let state_path = dir.join("island-state.json");
        let chats_path = dir.join("api-agent-chats.json");

        let initial = load_provider_statuses(&state_path, &chats_path, false);
        assert_eq!(initial.len(), 5);
        assert!(initial.iter().any(|p| p.id == "gpt" && p.name == "GPT"));
        let hermes0 = initial.iter().find(|p| p.id == "hermes").unwrap();
        assert!(!hermes0.enabled);
        assert!(!hermes0.logged_in);

        set_provider_enabled(&state_path, "hermes", true).unwrap();
        let after_toggle = load_provider_statuses(&state_path, &chats_path, false);
        let hermes1 = after_toggle.iter().find(|p| p.id == "hermes").unwrap();
        assert!(hermes1.enabled);
        assert!(
            !hermes1.logged_in,
            "Enabling Hermes must NOT mark logged_in before user enters API key"
        );

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let base_url = format!("http://127.0.0.1:{port}/v1");

        let srv = thread::spawn(move || {
            let (mut s1, _) = listener.accept().unwrap();
            let _ = read_http_req(&mut s1);
            write_json_resp(&mut s1, 401, r#"{"error":{"message":"Invalid API key"}}"#);

            let (mut s2, _) = listener.accept().unwrap();
            let req2 = read_http_req(&mut s2);
            assert!(req2
                .to_ascii_lowercase()
                .contains("authorization: bearer sk-hermes-super-secret-9999"));
            write_json_resp(
                &mut s2,
                200,
                r#"{"data":[{"id":"Hermes-3-Llama-3.1-405B"},{"id":"Hermes-3-Llama-3.1-70B"}]}"#,
            );
        });

        let bad_res =
            connect_provider_with_api_key(&state_path, "hermes", "bad-key", Some(&base_url));
        assert!(bad_res.is_err(), "401 invalid API key must return Err");

        let ok_status = connect_provider_with_api_key(
            &state_path,
            "hermes",
            "sk-hermes-super-secret-9999",
            Some(&base_url),
        )
        .unwrap();
        assert!(ok_status.logged_in);
        assert!(ok_status
            .available_models
            .contains(&"Hermes-3-Llama-3.1-405B".to_string()));
        assert!(!ok_status.masked_key.contains("super-secret"));

        let raw_disk = fs::read_to_string(&state_path).unwrap();
        assert!(
            !raw_disk.contains("sk-hermes-super-secret-9999"),
            "Plaintext API key must never sit on disk!"
        );

        disconnect_provider_api_key(&state_path, "hermes").unwrap();
        let after_logout = load_provider_statuses(&state_path, &chats_path, false);
        assert!(
            !after_logout
                .iter()
                .find(|p| p.id == "hermes")
                .unwrap()
                .logged_in
        );

        srv.join().unwrap();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_claude_hermes_codex_responses_and_antigravity_gemini_chat_roundtrips() {
        let dir = std::env::temp_dir().join(format!(
            "island_api_agents_chat_{}_{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        let state_path = dir.join("island-state.json");
        let chats_path = dir.join("api-agent-chats.json");

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let mock_base = format!("http://127.0.0.1:{port}");

        let srv = thread::spawn(move || {
            for step in 0..9 {
                let (mut s, _) = listener.accept().unwrap();
                let req = read_http_req(&mut s);
                let first_line = req.lines().next().unwrap_or("");
                match step {
                    0 => {
                        assert!(req.to_ascii_lowercase().contains("x-api-key: sk-ant-test1234"));
                        write_json_resp(&mut s, 200, r#"{"data":[{"id":"claude-sonnet-4-5"}]}"#);
                    }
                    1 => {
                        assert!(first_line.contains("POST /v1/messages"));
                        write_json_resp(
                            &mut s,
                            200,
                            r#"{"content":[{"type":"text","text":"Halo dari Claude API!"}],"usage":{"input_tokens":12,"output_tokens":8}}"#,
                        );
                    }
                    2 => {
                        write_json_resp(
                            &mut s,
                            200,
                            r#"{"data":[{"id":"Hermes-3-Llama-3.1-70B"}]}"#,
                        );
                    }
                    3 => {
                        assert!(first_line.contains("POST /v1/chat/completions"));
                        write_json_resp(
                            &mut s,
                            200,
                            r#"{"choices":[{"message":{"content":"Halo dari Hermes Agent!"}}],"usage":{"total_tokens":33}}"#,
                        );
                    }
                    4 => {
                        write_json_resp(&mut s, 200, r#"{"data":[{"id":"codex-mini-latest"}]}"#);
                    }
                    5 => {
                        assert!(first_line.contains("POST /v1/chat/completions"));
                        write_json_resp(
                            &mut s,
                            404,
                            r#"{"error":{"message":"This model is only supported in v1/responses"}}"#,
                        );
                    }
                    6 => {
                        assert!(first_line.contains("POST /v1/responses"));
                        write_json_resp(
                            &mut s,
                            200,
                            r#"{"output":[{"type":"message","content":[{"type":"output_text","text":"Halo dari Codex Responses API!"}]}],"usage":{"total_tokens":45}}"#,
                        );
                    }
                    7 => {
                        assert!(req
                            .to_ascii_lowercase()
                            .contains("x-goog-api-key: aiza-test-key"));
                        write_json_resp(
                            &mut s,
                            200,
                            r#"{"models":[{"name":"models/gemini-2.5-flash","supportedGenerationMethods":["generateContent"]}]}"#,
                        );
                    }
                    8 => {
                        assert!(first_line.contains(":generateContent"));
                        write_json_resp(
                            &mut s,
                            200,
                            r#"{"candidates":[{"content":{"parts":[{"text":"Halo dari Antigravity Gemini API!"}]}}],"usageMetadata":{"totalTokenCount":29}}"#,
                        );
                    }
                    _ => {}
                }
            }
        });

        connect_provider_with_api_key(
            &state_path,
            "claude",
            "sk-ant-test1234",
            Some(&format!("{mock_base}/v1")),
        )
        .unwrap();
        let (claude_view, claude_reply) = send_api_agent_message(
            &state_path,
            &chats_path,
            "claude",
            None,
            "Tes Claude",
            None,
        )
        .unwrap();
        assert_eq!(claude_reply, "Halo dari Claude API!");
        assert_eq!(claude_view.messages.len(), 2);

        connect_provider_with_api_key(
            &state_path,
            "hermes",
            "nous-key-1234",
            Some(&format!("{mock_base}/v1")),
        )
        .unwrap();
        let (_, hermes_reply) = send_api_agent_message(
            &state_path,
            &chats_path,
            "hermes",
            None,
            "Tes Hermes",
            None,
        )
        .unwrap();
        assert_eq!(hermes_reply, "Halo dari Hermes Agent!");

        connect_provider_with_api_key(
            &state_path,
            "codex",
            "sk-proj-1234",
            Some(&format!("{mock_base}/v1")),
        )
        .unwrap();
        let (_, codex_reply) = send_api_agent_message(
            &state_path,
            &chats_path,
            "codex",
            None,
            "Tes Codex",
            Some("codex-mini-latest"),
        )
        .unwrap();
        assert_eq!(codex_reply, "Halo dari Codex Responses API!");

        connect_provider_with_api_key(
            &state_path,
            "antigravity",
            "AIza-test-key",
            Some(&format!("{mock_base}/v1beta")),
        )
        .unwrap();
        let (_, ag_reply) = send_api_agent_message(
            &state_path,
            &chats_path,
            "antigravity",
            None,
            "Tes Gemini",
            None,
        )
        .unwrap();
        assert_eq!(ag_reply, "Halo dari Antigravity Gemini API!");

        let stats = load_provider_statuses(&state_path, &chats_path, false);
        assert_eq!(
            stats.iter().find(|p| p.id == "claude").unwrap().tokens_today,
            20
        );
        assert_eq!(
            stats.iter().find(|p| p.id == "hermes").unwrap().tokens_today,
            33
        );
        assert_eq!(
            stats.iter().find(|p| p.id == "codex").unwrap().tokens_today,
            45
        );
        assert_eq!(
            stats
                .iter()
                .find(|p| p.id == "antigravity")
                .unwrap()
                .tokens_today,
            29
        );

        srv.join().unwrap();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_gpt_claude_codex_hermes_headless_tool_loop_with_in_island_permission_submit() {
        let dir = std::env::temp_dir().join(format!(
            "island_api_tool_loop_{}_{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        let state_path = dir.join("island-state.json");
        let chats_path = dir.join("api-agent-chats.json");
        let target_file = dir.join("gpt_created.txt");
        let target_file_str = target_file.to_string_lossy().into_owned();

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let mock_base = format!("http://127.0.0.1:{port}/v1");

        let srv = thread::spawn(move || {
            // 0: GET /v1/models for GPT connect
            let (mut s0, _) = listener.accept().unwrap();
            let _ = read_http_req(&mut s0);
            write_json_resp(&mut s0, 200, r#"{"data":[{"id":"gpt-4.1"}]}"#);

            // 1: First POST /v1/chat/completions -> intermediate text + write_file tool_call!
            let (mut s1, _) = listener.accept().unwrap();
            let req1 = read_http_req(&mut s1);
            assert!(req1.contains("\"tools\""), "Expected tool schemas in GPT API payload");
            let inner_args = serde_json::json!({
                "path": target_file_str,
                "content": "HELLO_FROM_HEADLESS_GPT"
            })
            .to_string();
            let resp1 = serde_json::json!({
                "choices": [{
                    "message": {
                        "role": "assistant",
                        "content": "Menyiapkan file catatan untuk Anda...",
                        "tool_calls": [{
                            "id": "tc_gpt_1",
                            "type": "function",
                            "function": {
                                "name": "write_file",
                                "arguments": inner_args
                            }
                        }]
                    }
                }],
                "usage": { "total_tokens": 40 }
            })
            .to_string();
            write_json_resp(&mut s1, 200, &resp1);

            // 2: Second POST /v1/chat/completions after user clicks Submit (Option 1) in Dynamic Island!
            let (mut s2, _) = listener.accept().unwrap();
            let req2 = read_http_req(&mut s2);
            assert!(req2.contains("\"role\":\"tool\""), "Expected tool result returned to GPT");
            assert!(req2.contains("Wrote 23 bytes"));
            write_json_resp(
                &mut s2,
                200,
                r#"{"choices":[{"message":{"role":"assistant","content":"File berhasil dibuat tanpa membuka aplikasi luar!"}}],"usage":{"total_tokens":25}}"#,
            );
        });

        connect_provider_with_api_key(&state_path, "gpt", "sk-proj-gpt999", Some(&mock_base))
            .unwrap();

        let broker = AgentPermissionBroker::new(None);
        let broker_worker = broker.clone();
        let sp_w = state_path.clone();
        let cp_w = chats_path.clone();
        let worker = thread::spawn(move || {
            send_api_agent_message_with_broker(
                &sp_w,
                &cp_w,
                "gpt",
                None,
                "Buatkan file gpt_created.txt",
                Some("gpt-4.1"),
                Some(&broker_worker),
                |_| {},
            )
        });

        // Wait until AgentPermissionBroker pauses for write_file approval, then approve via Option 1 (Submit)!
        let mut approved = false;
        for _ in 0..40 {
            if let Some(req_id) = broker.first_pending_request_id() {
                assert!(broker.resolve_decision(&req_id, 1, ""));
                approved = true;
                break;
            }
            thread::sleep(Duration::from_millis(25));
        }
        assert!(approved, "Expected GPT write_file tool call to request permission in Dynamic Island");

        let (final_view, final_reply) = worker.join().unwrap().unwrap();
        assert_eq!(final_reply, "File berhasil dibuat tanpa membuka aplikasi luar!");
        assert_eq!(fs::read_to_string(&target_file).unwrap(), "HELLO_FROM_HEADLESS_GPT");
        // History preserves user message + intermediate assistant message + final assistant message!
        assert_eq!(final_view.messages.len(), 3);
        assert!(final_view.messages[1].text.contains("Menyiapkan file catatan"));

        srv.join().unwrap();
        let _ = fs::remove_dir_all(&dir);
    }
}
