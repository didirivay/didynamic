use crate::java_props::JavaProps;
use crate::metrolist_api::{is_unauthorized_error, MetrolistClient};
use crate::smtc_audio::{gracefully_stop_metrolist, is_metrolist_running};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::ffi::c_void;
use std::fs;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::ptr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::Threading::{CreateEventW, ResetEvent, SetEvent};

pub const METROLIST_DPAPI_ENTROPY: &[u8] = b"MetrolistDesktopSecretsV1";
pub const PAIRING_ACTIVE_EVENT_NAME: &str = "Local\\MetrolistDynamicIslandV2Pairing";
const CRYPTPROTECT_UI_FORBIDDEN: u32 = 0x1;
const MOVEFILE_REPLACE_EXISTING: u32 = 0x1;
const MOVEFILE_WRITE_THROUGH: u32 = 0x8;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

static STATE_FILE_LOCK: OnceLock<Mutex<()>> = OnceLock::new();
static TMP_NONCE: AtomicU64 = AtomicU64::new(1);

#[repr(C)]
struct DataBlob {
    cb_data: u32,
    pb_data: *mut u8,
}

#[link(name = "crypt32", kind = "raw-dylib")]
extern "system" {
    fn CryptProtectData(
        p_data_in: *const DataBlob,
        sz_data_descr: *const u16,
        p_optional_entropy: *const DataBlob,
        pv_reserved: *mut c_void,
        p_prompt_struct: *mut c_void,
        dw_flags: u32,
        p_data_out: *mut DataBlob,
    ) -> i32;

    fn CryptUnprotectData(
        p_data_in: *const DataBlob,
        ppsz_data_descr: *mut *mut u16,
        p_optional_entropy: *const DataBlob,
        pv_reserved: *mut c_void,
        p_prompt_struct: *mut c_void,
        dw_flags: u32,
        p_data_out: *mut DataBlob,
    ) -> i32;
}

#[link(name = "kernel32", kind = "raw-dylib")]
extern "system" {
    fn LocalFree(h_mem: *mut c_void) -> *mut c_void;
    fn MoveFileExW(
        lp_existing_file_name: *const u16,
        lp_new_file_name: *const u16,
        dw_flags: u32,
    ) -> i32;
}

#[link(name = "bcrypt", kind = "raw-dylib")]
extern "system" {
    fn BCryptGenRandom(
        h_algorithm: *mut c_void,
        pb_buffer: *mut u8,
        cb_buffer: u32,
        dw_flags: u32,
    ) -> i32;
}

struct PairingEventGuard(Option<HANDLE>);
impl PairingEventGuard {
    fn acquire() -> Self {
        let name_w: Vec<u16> = format!("{PAIRING_ACTIVE_EVENT_NAME}\0")
            .encode_utf16()
            .collect();
        unsafe {
            match CreateEventW(None, true, false, PCWSTR(name_w.as_ptr())) {
                Ok(h) => {
                    let _ = SetEvent(h);
                    Self(Some(h))
                }
                Err(_) => Self(None),
            }
        }
    }
}
impl Drop for PairingEventGuard {
    fn drop(&mut self) {
        if let Some(h) = self.0.take() {
            unsafe {
                let _ = ResetEvent(h);
                let _ = CloseHandle(h);
            }
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PairingState {
    pub port: u16,
    pub token: String,
    pub paired: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApiClientEntry {
    pub id: String,
    pub name: String,
    #[serde(rename = "tokenHash")]
    pub token_hash: String,
    #[serde(rename = "createdAt")]
    pub created_at: u64,
}

pub fn sha256_hex(input: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(input.as_bytes());
    let digest = hasher.finalize();
    let mut s = String::with_capacity(64);
    for b in digest {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

fn random_hex(num_bytes: usize) -> Result<String, String> {
    let mut buf = vec![0u8; num_bytes];
    let status = unsafe { BCryptGenRandom(ptr::null_mut(), buf.as_mut_ptr(), num_bytes as u32, 2) };
    if status != 0 {
        return Err(format!("BCryptGenRandom failed: {status}"));
    }
    let mut out = String::with_capacity(num_bytes * 2);
    for b in buf {
        out.push_str(&format!("{b:02x}"));
    }
    Ok(out)
}

pub fn atomic_write_bytes(target: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("mkdir {}: {e}", parent.display()))?;
    }
    let nonce = TMP_NONCE.fetch_add(1, Ordering::Relaxed);
    let tmp = target.with_extension(format!("island.{}.{}.tmp", std::process::id(), nonce));
    fs::write(&tmp, bytes).map_err(|e| format!("write {}: {e}", tmp.display()))?;

    let tmp_w: Vec<u16> = tmp
        .as_os_str()
        .to_string_lossy()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let dst_w: Vec<u16> = target
        .as_os_str()
        .to_string_lossy()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();

    let ok = unsafe {
        MoveFileExW(
            tmp_w.as_ptr(),
            dst_w.as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    };
    if ok == 0 {
        let _ = fs::remove_file(&tmp);
        return Err(format!("MoveFileExW failed for {}", target.display()));
    }
    Ok(())
}

pub fn dpapi_encrypt(plaintext: &[u8], entropy: &[u8]) -> Result<Vec<u8>, String> {
    let mut dummy_in = 0u8;
    let mut in_buf = plaintext.to_vec();
    let mut ent_buf = entropy.to_vec();
    let in_blob = DataBlob {
        cb_data: in_buf.len() as u32,
        pb_data: if in_buf.is_empty() {
            &mut dummy_in as *mut u8
        } else {
            in_buf.as_mut_ptr()
        },
    };
    let ent_blob = DataBlob {
        cb_data: ent_buf.len() as u32,
        pb_data: if ent_buf.is_empty() {
            ptr::null_mut()
        } else {
            ent_buf.as_mut_ptr()
        },
    };
    let mut out_blob = DataBlob {
        cb_data: 0,
        pb_data: ptr::null_mut(),
    };

    let ok = unsafe {
        CryptProtectData(
            &in_blob,
            ptr::null(),
            if entropy.is_empty() {
                ptr::null()
            } else {
                &ent_blob
            },
            ptr::null_mut(),
            ptr::null_mut(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out_blob,
        )
    };
    if ok == 0 {
        return Err("CryptProtectData failed".to_string());
    }
    let result = unsafe {
        let v = if out_blob.pb_data.is_null() || out_blob.cb_data == 0 {
            Vec::new()
        } else {
            std::slice::from_raw_parts(out_blob.pb_data, out_blob.cb_data as usize).to_vec()
        };
        if !out_blob.pb_data.is_null() {
            LocalFree(out_blob.pb_data as *mut c_void);
        }
        v
    };
    Ok(result)
}

pub fn dpapi_decrypt(ciphertext: &[u8], entropy: &[u8]) -> Result<Vec<u8>, String> {
    if ciphertext.is_empty() {
        return Ok(Vec::new());
    }
    let mut in_buf = ciphertext.to_vec();
    let mut ent_buf = entropy.to_vec();
    let in_blob = DataBlob {
        cb_data: in_buf.len() as u32,
        pb_data: in_buf.as_mut_ptr(),
    };
    let ent_blob = DataBlob {
        cb_data: ent_buf.len() as u32,
        pb_data: if ent_buf.is_empty() {
            ptr::null_mut()
        } else {
            ent_buf.as_mut_ptr()
        },
    };
    let mut out_blob = DataBlob {
        cb_data: 0,
        pb_data: ptr::null_mut(),
    };

    let ok = unsafe {
        CryptUnprotectData(
            &in_blob,
            ptr::null_mut(),
            if entropy.is_empty() {
                ptr::null()
            } else {
                &ent_blob
            },
            ptr::null_mut(),
            ptr::null_mut(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out_blob,
        )
    };
    if ok == 0 {
        return Err("CryptUnprotectData failed".to_string());
    }
    let result = unsafe {
        let v = if out_blob.pb_data.is_null() || out_blob.cb_data == 0 {
            Vec::new()
        } else {
            std::slice::from_raw_parts(out_blob.pb_data, out_blob.cb_data as usize).to_vec()
        };
        if !out_blob.pb_data.is_null() {
            LocalFree(out_blob.pb_data as *mut c_void);
        }
        v
    };
    Ok(result)
}

pub fn default_metrolist_settings_path() -> Option<PathBuf> {
    let home = std::env::var_os("USERPROFILE")?;
    Some(
        PathBuf::from(home)
            .join(".config")
            .join("metrolist")
            .join("settings.properties"),
    )
}

pub fn default_metrolist_secrets_path() -> Option<PathBuf> {
    let home = std::env::var_os("USERPROFILE")?;
    Some(
        PathBuf::from(home)
            .join(".local")
            .join("state")
            .join("metrolist")
            .join("secrets.properties"),
    )
}

fn backup_once(path: &Path) -> Result<(), String> {
    if !path.is_file() {
        return Ok(());
    }
    let file_name = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let bak = path.with_file_name(format!("{file_name}.island.bak"));
    if !bak.exists() {
        fs::copy(path, &bak).map_err(|e| format!("backup {}: {e}", bak.display()))?;
    }
    Ok(())
}

pub fn check_files_already_paired(
    settings_path: &Path,
    secrets_path: &Path,
    token: &str,
) -> Option<u16> {
    if token.trim().is_empty() || !settings_path.is_file() || !secrets_path.is_file() {
        return None;
    }
    let settings_txt = fs::read_to_string(settings_path).ok()?;
    let sp = JavaProps::parse(&settings_txt);
    if sp.get("remoteApiEnabled") != Some("true") {
        return None;
    }
    let port: u16 = sp
        .get("remoteApiPort")
        .and_then(|s| s.trim().parse::<u16>().ok())
        .filter(|&p| p > 0)
        .unwrap_or(8765);

    let enc = fs::read(secrets_path).ok()?;
    let dec = dpapi_decrypt(&enc, METROLIST_DPAPI_ENTROPY).ok()?;
    let sec_txt = String::from_utf8(dec).ok()?;
    let sec_p = JavaProps::parse(&sec_txt);
    let raw_clients = sec_p.get("remoteApiClients")?;
    let clients: Vec<serde_json::Value> = serde_json::from_str(raw_clients).ok()?;
    let expected_hash = sha256_hex(token);
    let matched = clients.iter().any(|item| {
        item.get("name").and_then(|v| v.as_str()) == Some("Dynamic Island")
            && item
                .get("tokenHash")
                .and_then(|v| v.as_str())
                .map(|h| h.eq_ignore_ascii_case(&expected_hash))
                .unwrap_or(false)
    });
    matched.then_some(port)
}

pub fn patch_pairing_files(
    settings_path: &Path,
    secrets_path: &Path,
    token: &str,
) -> Result<u16, String> {
    backup_once(settings_path)?;
    backup_once(secrets_path)?;

    let settings_raw = if settings_path.is_file() {
        fs::read_to_string(settings_path).map_err(|e| format!("read settings: {e}"))?
    } else {
        "#Metrolist desktop settings\r\n".to_string()
    };
    let mut settings_props = JavaProps::parse(&settings_raw);
    let port: u16 = settings_props
        .get("remoteApiPort")
        .and_then(|s| s.trim().parse::<u16>().ok())
        .filter(|&p| p > 0)
        .unwrap_or(8765);
    settings_props.set("remoteApiEnabled", "true");
    settings_props.set("remoteApiPort", &port.to_string());

    let mut secrets_props = if secrets_path.is_file() {
        let enc = fs::read(secrets_path).map_err(|e| format!("read secrets: {e}"))?;
        let dec = dpapi_decrypt(&enc, METROLIST_DPAPI_ENTROPY)?;
        let text = String::from_utf8(dec)
            .map_err(|e| format!("secrets UTF-8 decode failed (aborting safely): {e}"))?;
        JavaProps::parse(&text)
    } else {
        JavaProps::parse("#Metrolist desktop secrets\r\n")
    };

    let mut clients: Vec<serde_json::Value> = match secrets_props.get("remoteApiClients") {
        Some(raw) if !raw.trim().is_empty() => serde_json::from_str::<Vec<serde_json::Value>>(raw)
            .map_err(|e| format!("Existing remoteApiClients JSON invalid (aborting safely): {e}"))?,
        _ => Vec::new(),
    };
    clients.retain(|c| c.get("name").and_then(|v| v.as_str()) != Some("Dynamic Island"));

    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64;
    let id = random_hex(8).unwrap_or_else(|_| format!("{now_ms:016x}"));
    clients.push(serde_json::json!({
        "id": id,
        "name": "Dynamic Island",
        "tokenHash": sha256_hex(token),
        "createdAt": now_ms,
    }));

    let clients_json =
        serde_json::to_string(&clients).map_err(|e| format!("serialize clients: {e}"))?;
    secrets_props.set("remoteApiClients", &clients_json);

    let encrypted_secrets = dpapi_encrypt(
        secrets_props.to_properties_string().as_bytes(),
        METROLIST_DPAPI_ENTROPY,
    )?;

    atomic_write_bytes(
        settings_path,
        settings_props.to_properties_string().as_bytes(),
    )?;
    atomic_write_bytes(secrets_path, &encrypted_secrets)?;
    Ok(port)
}

pub fn update_state_json_locked<F>(state_json_path: &Path, mutator: F) -> Result<(), String>
where
    F: FnOnce(&mut serde_json::Map<String, serde_json::Value>),
{
    let lock = STATE_FILE_LOCK.get_or_init(|| Mutex::new(()));
    let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    let mut obj = fs::read_to_string(state_json_path)
        .ok()
        .and_then(|r| serde_json::from_str::<serde_json::Value>(&r).ok())
        .filter(|v| v.is_object())
        .unwrap_or_else(|| serde_json::json!({}));
    if let Some(map) = obj.as_object_mut() {
        mutator(map);
    }
    let bytes = serde_json::to_vec_pretty(&obj).map_err(|e| e.to_string())?;
    atomic_write_bytes(state_json_path, &bytes)
}

fn load_saved_token(state_json_path: &Path) -> Option<(u16, String)> {
    let lock = STATE_FILE_LOCK.get_or_init(|| Mutex::new(()));
    let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    let raw = fs::read_to_string(state_json_path).ok()?;
    let val: serde_json::Value = serde_json::from_str(&raw).ok()?;
    let port = val.get("metrolistPort")?.as_u64()? as u16;
    let tok = val.get("metrolistToken")?.as_str()?.trim().to_string();
    if port == 0 || tok.is_empty() {
        None
    } else {
        Some((port, tok))
    }
}

fn save_token_into_state(state_json_path: &Path, port: u16, token: &str) -> Result<(), String> {
    update_state_json_locked(state_json_path, |map| {
        map.insert("metrolistPort".to_string(), serde_json::json!(port));
        map.insert("metrolistToken".to_string(), serde_json::json!(token));
    })
}

pub fn ensure_paired(state_json_path: &Path, metrolist_exe: &Path) -> Result<PairingState, String> {
    let settings_path =
        default_metrolist_settings_path().ok_or_else(|| "Missing USERPROFILE".to_string())?;
    let secrets_path =
        default_metrolist_secrets_path().ok_or_else(|| "Missing USERPROFILE".to_string())?;

    if let Some((saved_port, saved_token)) = load_saved_token(state_json_path) {
        let client = MetrolistClient::new(saved_port, saved_token.clone());
        match client.now_playing() {
            Ok(_) => {
                return Ok(PairingState {
                    port: saved_port,
                    token: saved_token,
                    paired: true,
                });
            }
            Err(err) => {
                // Only force re-pair if Metrolist actively rejected our token (401/403).
                // If Metrolist is merely closed or still booting its HTTP port, and our tokenHash
                // is ALREADY in secrets.properties, return without killing/restarting Metrolist!
                if !is_unauthorized_error(&err) {
                    if let Some(file_port) =
                        check_files_already_paired(&settings_path, &secrets_path, &saved_token)
                    {
                        return Ok(PairingState {
                            port: file_port,
                            token: saved_token,
                            paired: false,
                        });
                    }
                }
            }
        }
    }

    // Hold named pairing event so metrolist-island-sync.exe pauses its 2.5s shutdown debounce
    let _pairing_guard = PairingEventGuard::acquire();

    let was_running = is_metrolist_running();
    if was_running {
        gracefully_stop_metrolist(Duration::from_millis(4500));
    }

    let token = random_hex(24)?;
    let port = patch_pairing_files(&settings_path, &secrets_path, &token)?;
    save_token_into_state(state_json_path, port, &token)?;

    let mut paired_live = false;
    if was_running && metrolist_exe.is_file() {
        let mut cmd = Command::new(metrolist_exe);
        if let Some(app_dir) = metrolist_exe.parent() {
            cmd.current_dir(app_dir);
        }
        cmd.creation_flags(CREATE_NO_WINDOW);
        let _ = cmd.spawn();

        let client = MetrolistClient::new(port, token.clone());
        let deadline = Instant::now() + Duration::from_secs(9);
        while Instant::now() < deadline {
            thread::sleep(Duration::from_millis(350));
            if client.now_playing().is_ok() {
                paired_live = true;
                break;
            }
        }
    }

    Ok(PairingState {
        port,
        token,
        paired: paired_live,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::Arc;

    #[test]
    fn test_dpapi_metrolist_entropy_roundtrip_and_client_injection() {
        let dir =
            std::env::temp_dir().join(format!("metrolist_pair_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let settings_path = dir.join("settings.properties");
        let secrets_path = dir.join("secrets.properties");

        fs::write(
            &settings_path,
            "#Metrolist desktop settings\r\nremoteApiPort=8799\r\nvolume=0.25\r\n",
        )
        .unwrap();

        let mut initial_secrets = JavaProps::parse("");
        initial_secrets.set("innerTubeCookie", "SID=secret_cookie_123; HSID=xyz=1");
        initial_secrets.set(
            "remoteApiClients",
            r#"[{"id":"keepme1122334455","name":"User CLI","tokenHash":"1111","createdAt":100},{"id":"oldisland0000000","name":"Dynamic Island","tokenHash":"0000","createdAt":90}]"#,
        );
        let enc = dpapi_encrypt(
            initial_secrets.to_properties_string().as_bytes(),
            METROLIST_DPAPI_ENTROPY,
        )
        .expect("dpapi_encrypt should succeed");
        fs::write(&secrets_path, &enc).unwrap();

        let token = "island-test-secret-token-v2";
        let port = patch_pairing_files(&settings_path, &secrets_path, token)
            .expect("patch_pairing_files should succeed");
        assert_eq!(port, 8799);

        assert!(dir.join("settings.properties.island.bak").is_file());
        assert!(dir.join("secrets.properties.island.bak").is_file());

        let patched_settings = JavaProps::parse(&fs::read_to_string(&settings_path).unwrap());
        assert_eq!(patched_settings.get("remoteApiEnabled"), Some("true"));
        assert_eq!(patched_settings.get("volume"), Some("0.25"));

        let dec_bytes = dpapi_decrypt(&fs::read(&secrets_path).unwrap(), METROLIST_DPAPI_ENTROPY)
            .expect("dpapi_decrypt should succeed");
        let patched_secrets = JavaProps::parse(&String::from_utf8(dec_bytes).unwrap());
        assert_eq!(
            patched_secrets.get("innerTubeCookie"),
            Some("SID=secret_cookie_123; HSID=xyz=1")
        );
        let clients: Vec<ApiClientEntry> =
            serde_json::from_str(patched_secrets.get("remoteApiClients").unwrap()).unwrap();
        assert_eq!(clients.len(), 2);
        assert!(clients
            .iter()
            .any(|c| c.name == "User CLI" && c.token_hash == "1111"));
        let island_client = clients.iter().find(|c| c.name == "Dynamic Island").unwrap();
        assert_eq!(island_client.token_hash, sha256_hex(token));
        assert_eq!(island_client.token_hash.len(), 64);

        assert_eq!(
            check_files_already_paired(&settings_path, &secrets_path, token),
            Some(8799)
        );
        assert_eq!(
            check_files_already_paired(&settings_path, &secrets_path, "wrong-token"),
            None
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_preserve_unknown_client_fields_abort_on_corrupt_json_and_concurrent_state() {
        let dir = std::env::temp_dir().join(format!(
            "metrolist_pair_crit_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let enc_empty = dpapi_encrypt(b"", METROLIST_DPAPI_ENTROPY).unwrap();
        let dec_empty = dpapi_decrypt(&enc_empty, METROLIST_DPAPI_ENTROPY).unwrap();
        assert!(dec_empty.is_empty());

        let settings_path = dir.join("settings.properties");
        let secrets_path = dir.join("secrets.properties");

        let mut corrupt_secrets = JavaProps::parse("");
        corrupt_secrets.set("remoteApiClients", "[{\"id\":\"1\",\"broken\":");
        fs::write(
            &secrets_path,
            dpapi_encrypt(
                corrupt_secrets.to_properties_string().as_bytes(),
                METROLIST_DPAPI_ENTROPY,
            )
            .unwrap(),
        )
        .unwrap();
        assert!(
            patch_pairing_files(&settings_path, &secrets_path, "tok1").is_err(),
            "Must abort safely when existing remoteApiClients is malformed JSON"
        );

        let mut rich_secrets = JavaProps::parse("");
        rich_secrets.set(
            "remoteApiClients",
            r#"[{"id":"keep1","name":"Custom","tokenHash":"1111","createdAt":50,"permissions":["read","play"],"extraFlag":true}]"#,
        );
        fs::write(
            &secrets_path,
            dpapi_encrypt(
                rich_secrets.to_properties_string().as_bytes(),
                METROLIST_DPAPI_ENTROPY,
            )
            .unwrap(),
        )
        .unwrap();

        patch_pairing_files(&settings_path, &secrets_path, "tok-good").unwrap();
        let dec = dpapi_decrypt(&fs::read(&secrets_path).unwrap(), METROLIST_DPAPI_ENTROPY).unwrap();
        let sp = JavaProps::parse(&String::from_utf8(dec).unwrap());
        let raw_clients: Vec<serde_json::Value> =
            serde_json::from_str(sp.get("remoteApiClients").unwrap()).unwrap();
        let custom = raw_clients
            .iter()
            .find(|c| c.get("name").and_then(|v| v.as_str()) == Some("Custom"))
            .unwrap();
        assert_eq!(custom.get("extraFlag").and_then(|v| v.as_bool()), Some(true));
        assert!(custom.get("permissions").and_then(|v| v.as_array()).is_some());

        // Concurrent state-file RMW test (Important #3)
        let state_file = Arc::new(dir.join("island-state.json"));
        let mut handles = Vec::new();
        for t_idx in 0..6 {
            let sf = Arc::clone(&state_file);
            handles.push(thread::spawn(move || {
                if t_idx % 2 == 0 {
                    update_state_json_locked(&sf, |m| {
                        m.insert("edge".into(), serde_json::json!("left"));
                    })
                    .unwrap();
                } else {
                    save_token_into_state(&sf, 8765, "tok-concurrent").unwrap();
                }
            }));
        }
        for h in handles {
            h.join().unwrap();
        }
        let final_state: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&*state_file).unwrap()).unwrap();
        assert_eq!(final_state.get("edge").and_then(|v| v.as_str()), Some("left"));
        assert_eq!(
            final_state.get("metrolistToken").and_then(|v| v.as_str()),
            Some("tok-concurrent")
        );

        let _ = fs::remove_dir_all(&dir);
    }
}
