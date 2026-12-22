#![cfg_attr(not(test), windows_subsystem = "windows")]

use metrolist_dynamic_island::smtc_audio::{find_process_pids_by_exe, process_image_path};
use sha2::{Digest, Sha256};
use std::env;
use std::fs::{self, File};
use std::io::{BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::ptr;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::Duration;

use windows::core::{Interface, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, COLORREF, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateFontW, CreateSolidBrush, DeleteObject, SetBkColor, SetBkMode, SetTextColor,
    CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DEFAULT_PITCH, FF_DONTCARE, HBRUSH,
    HDC, HFONT, HGDIOBJ, OUT_DEFAULT_PRECIS, TRANSPARENT,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, IPersistFile,
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{
    CreateEventW, OpenProcess, SetEvent, TerminateProcess, WaitForSingleObject,
    PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
};
use windows::Win32::UI::HiDpi::{
    GetDpiForSystem, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
    GetSystemMetrics, GetWindowTextLengthW, GetWindowTextW, LoadCursorW, LoadIconW, MessageBoxW,
    PostMessageW, PostQuitMessage, RegisterClassW, SendMessageW, SetWindowTextW, ShowWindow,
    TranslateMessage, BM_GETCHECK, BM_SETCHECK, BS_AUTOCHECKBOX, BS_DEFPUSHBUTTON, BS_PUSHBUTTON,
    CS_HREDRAW, CS_VREDRAW, ES_AUTOHSCROLL, HMENU, IDC_ARROW, MB_ICONERROR, MB_ICONINFORMATION,
    MB_OK, MSG, SM_CXSCREEN, SM_CYSCREEN, SW_SHOW, WINDOW_EX_STYLE, WINDOW_STYLE, WM_CLOSE,
    WM_COMMAND, WM_CREATE, WM_CTLCOLORBTN, WM_CTLCOLOREDIT, WM_CTLCOLORSTATIC, WM_DESTROY,
    WM_SETFONT, WNDCLASSW, WS_BORDER, WS_CAPTION, WS_CHILD, WS_MINIMIZEBOX, WS_OVERLAPPED,
    WS_SYSMENU, WS_TABSTOP, WS_VISIBLE,
};

const APP_VERSION: &str = "0.1.0";
const SFX_MAGIC: &[u8; 16] = b"DIDYNAMIC_SFX_V1";
const SFX_TRAILER_LEN: u64 = 64;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const WM_APP_PROGRESS: u32 = 0x8000 + 41;
const WM_APP_DONE: u32 = 0x8000 + 42;
const PBM_SETPOS: u32 = 0x0402;
const PBM_SETRANGE32: u32 = 0x0406;

const ID_EDIT_DIR: usize = 101;
const ID_BTN_BROWSE: usize = 102;
const ID_CHK_SHORTCUTS: usize = 103;
const ID_CHK_AUTOSTART: usize = 104;
const ID_CHK_LAUNCH: usize = 105;
const ID_BTN_INSTALL: usize = 106;
const ID_BTN_CANCEL: usize = 107;

const BST_UNCHECKED_VAL: usize = 0;
const BST_CHECKED_VAL: usize = 1;

const CSIDL_PROGRAMS: i32 = 0x0002;
const CSIDL_DESKTOPDIRECTORY: i32 = 0x0010;

const HKEY_CURRENT_USER_RAW: isize = -2147483647i32 as isize;
const KEY_WRITE_RAW: u32 = 0x20006;
const REG_SZ_RAW: u32 = 1;
const REG_DWORD_RAW: u32 = 4;

// Lock-free brushes so synchronous WM_CTLCOLOR* messages sent inside EnableWindow / SetWindowTextW
// NEVER attempt to acquire GUI_STATE mutex on the Win32 UI thread!
static BG_BRUSH_HANDLE: AtomicIsize = AtomicIsize::new(0);
static EDIT_BRUSH_HANDLE: AtomicIsize = AtomicIsize::new(0);

#[repr(C)]
struct RawBrowseInfoW {
    hwnd_owner: isize,
    pidl_root: *const std::ffi::c_void,
    psz_display_name: *mut u16,
    lpsz_title: *const u16,
    ul_flags: u32,
    lpfn: *const std::ffi::c_void,
    lparam: isize,
    i_image: i32,
}

#[link(name = "comctl32", kind = "raw-dylib")]
extern "system" {
    fn InitCommonControls();
}

#[link(name = "shell32", kind = "raw-dylib")]
extern "system" {
    fn SHBrowseForFolderW(lpbi: *const RawBrowseInfoW) -> *mut std::ffi::c_void;
    fn SHGetPathFromIDListW(pidl: *const std::ffi::c_void, psz_path: *mut u16) -> i32;
    fn SHGetFolderPathW(
        hwnd: isize,
        csidl: i32,
        htoken: isize,
        dwflags: u32,
        pszpath: *mut u16,
    ) -> i32;
    fn SHChangeNotify(
        weventid: i32,
        uflags: u32,
        dwitem1: *const std::ffi::c_void,
        dwitem2: *const std::ffi::c_void,
    );
}

#[link(name = "advapi32", kind = "raw-dylib")]
extern "system" {
    fn RegCreateKeyExW(
        hkey: isize,
        lpsubkey: *const u16,
        reserved: u32,
        lpclass: *const u16,
        dwoptions: u32,
        samdesired: u32,
        lpsecurityattributes: *const std::ffi::c_void,
        phkresult: *mut isize,
        lpdwdisposition: *mut u32,
    ) -> i32;
    fn RegSetValueExW(
        hkey: isize,
        lpvaluename: *const u16,
        reserved: u32,
        dwtype: u32,
        lpdata: *const u8,
        cbdata: u32,
    ) -> i32;
    fn RegDeleteValueW(hkey: isize, lpvaluename: *const u16) -> i32;
    fn RegCloseKey(hkey: isize) -> i32;
}

#[derive(Clone, Debug)]
struct SfxTrailer {
    payload_offset: u64,
    payload_len: u64,
    payload_sha256: [u8; 32],
}

#[derive(Clone, Debug)]
struct InstallOptions {
    install_dir: PathBuf,
    create_shortcuts: bool,
    register_autostart_and_uninstall: bool,
    launch_after_install: bool,
}

struct GuiControls {
    hwnd_edit_dir: isize,
    hwnd_btn_browse: isize,
    hwnd_chk_shortcuts: isize,
    hwnd_chk_autostart: isize,
    hwnd_chk_launch: isize,
    hwnd_progress: isize,
    hwnd_lbl_status: isize,
    hwnd_btn_install: isize,
    hwnd_btn_cancel: isize,
    font_title: isize,
    font_body: isize,
    installing: bool,
    finished: bool,
    auto_test_mode: bool,
    progress_pct: u32,
    progress_msg: String,
    final_result: Option<Result<PathBuf, String>>,
    test_outcome: Option<Result<PathBuf, String>>,
}

static GUI_STATE: OnceLock<Mutex<GuiControls>> = OnceLock::new();

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn hex_encode(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut s, "{b:02x}");
    }
    s
}

fn resolve_shell_folder(csidl: i32) -> Option<PathBuf> {
    let mut buf = [0u16; 260];
    let hr = unsafe { SHGetFolderPathW(0, csidl, 0, 0, buf.as_mut_ptr()) };
    if hr != 0 {
        return None;
    }
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    let s = String::from_utf16_lossy(&buf[..end]).trim().to_string();
    (!s.is_empty()).then(|| PathBuf::from(s))
}

fn default_install_dir() -> PathBuf {
    if let Some(la) = env::var_os("LOCALAPPDATA") {
        return PathBuf::from(la).join("Programs").join("Didynamic");
    }
    if let Some(home) = env::var_os("USERPROFILE") {
        return PathBuf::from(home)
            .join("AppData")
            .join("Local")
            .join("Programs")
            .join("Didynamic");
    }
    PathBuf::from(r"C:\Didynamic")
}

fn system_tar_exe() -> PathBuf {
    if let Some(sys) = env::var_os("SystemRoot") {
        let p = PathBuf::from(sys).join("System32").join("tar.exe");
        if p.is_file() {
            return p;
        }
    }
    PathBuf::from("tar.exe")
}

fn build_ico_from_png(png_bytes: &[u8]) -> Result<Vec<u8>, String> {
    const PNG_SIG: &[u8; 8] = b"\x89PNG\r\n\x1a\n";
    if png_bytes.len() < 24 || &png_bytes[..8] != PNG_SIG {
        return Err("Invalid PNG source for .ico generation".to_string());
    }
    let width = u32::from_be_bytes([png_bytes[16], png_bytes[17], png_bytes[18], png_bytes[19]]);
    let height = u32::from_be_bytes([png_bytes[20], png_bytes[21], png_bytes[22], png_bytes[23]]);
    let w_byte = if width >= 256 { 0u8 } else { width as u8 };
    let h_byte = if height >= 256 { 0u8 } else { height as u8 };

    let mut ico = Vec::with_capacity(22 + png_bytes.len());
    ico.extend_from_slice(&0u16.to_le_bytes());
    ico.extend_from_slice(&1u16.to_le_bytes());
    ico.extend_from_slice(&1u16.to_le_bytes());
    ico.push(w_byte);
    ico.push(h_byte);
    ico.push(0);
    ico.push(0);
    ico.extend_from_slice(&1u16.to_le_bytes());
    ico.extend_from_slice(&32u16.to_le_bytes());
    ico.extend_from_slice(&(png_bytes.len() as u32).to_le_bytes());
    ico.extend_from_slice(&22u32.to_le_bytes());
    ico.extend_from_slice(png_bytes);
    Ok(ico)
}

fn read_sfx_trailer(exe_path: &Path) -> Result<SfxTrailer, String> {
    let mut f = File::open(exe_path).map_err(|e| format!("Cannot open installer binary: {e}"))?;
    let total_len = f
        .metadata()
        .map_err(|e| format!("Cannot stat installer binary: {e}"))?
        .len();
    if total_len <= SFX_TRAILER_LEN {
        return Err("Installer payload trailer is missing.".to_string());
    }
    f.seek(SeekFrom::End(-(SFX_TRAILER_LEN as i64)))
        .map_err(|e| format!("Seek trailer failed: {e}"))?;
    let mut buf = [0u8; 64];
    f.read_exact(&mut buf)
        .map_err(|e| format!("Read trailer failed: {e}"))?;
    if &buf[48..64] != SFX_MAGIC {
        return Err("This installer executable has no embedded Didynamic payload.".to_string());
    }
    let payload_offset = u64::from_le_bytes(buf[0..8].try_into().unwrap());
    let payload_len = u64::from_le_bytes(buf[8..16].try_into().unwrap());
    let mut payload_sha256 = [0u8; 32];
    payload_sha256.copy_from_slice(&buf[16..48]);
    if payload_len == 0
        || payload_offset
            .checked_add(payload_len)
            .and_then(|end| end.checked_add(SFX_TRAILER_LEN))
            != Some(total_len)
    {
        return Err("Corrupt installer payload bounds.".to_string());
    }
    Ok(SfxTrailer {
        payload_offset,
        payload_len,
        payload_sha256,
    })
}

fn verify_or_extract_payload(
    exe_path: &Path,
    out_archive: Option<&Path>,
) -> Result<(u64, String), String> {
    let trailer = read_sfx_trailer(exe_path)?;
    let mut f = BufReader::with_capacity(
        1024 * 1024,
        File::open(exe_path).map_err(|e| e.to_string())?,
    );
    f.seek(SeekFrom::Start(trailer.payload_offset))
        .map_err(|e| e.to_string())?;

    let mut out_writer = match out_archive {
        Some(p) => Some(BufWriter::with_capacity(
            1024 * 1024,
            File::create(p)
                .map_err(|e| format!("Failed creating temp archive {}: {e}", p.display()))?,
        )),
        None => None,
    };

    let mut hasher = Sha256::new();
    let mut remaining = trailer.payload_len;
    let mut chunk = vec![0u8; 512 * 1024];
    while remaining > 0 {
        let to_read = (remaining as usize).min(chunk.len());
        let n = f.read(&mut chunk[..to_read]).map_err(|e| e.to_string())?;
        if n == 0 {
            return Err("Unexpected EOF while reading embedded payload".to_string());
        }
        hasher.update(&chunk[..n]);
        if let Some(ref mut w) = out_writer {
            w.write_all(&chunk[..n]).map_err(|e| e.to_string())?;
        }
        remaining -= n as u64;
    }
    if let Some(mut w) = out_writer {
        w.flush().map_err(|e| e.to_string())?;
    }

    let actual_digest = hasher.finalize();
    if actual_digest.as_slice() != trailer.payload_sha256 {
        if let Some(p) = out_archive {
            let _ = fs::remove_file(p);
        }
        return Err(format!(
            "SHA-256 mismatch: expected {}, got {}",
            hex_encode(&trailer.payload_sha256),
            hex_encode(actual_digest.as_slice())
        ));
    }
    Ok((trailer.payload_len, hex_encode(&trailer.payload_sha256)))
}

fn pack_installer_bundle(stage_dir: &Path, output_exe: &Path) -> Result<String, String> {
    if !stage_dir.is_dir() {
        return Err(format!("Stage directory not found: {}", stage_dir.display()));
    }
    let target_ico = stage_dir.join("didynamic.ico");
    let logo_png = stage_dir
        .join("app")
        .join("resources")
        .join("windows")
        .join("logo.png");
    if !target_ico.is_file() && logo_png.is_file() {
        let png_bytes = fs::read(&logo_png).map_err(|e| format!("Read logo.png: {e}"))?;
        let ico_bytes = build_ico_from_png(&png_bytes)?;
        fs::write(&target_ico, ico_bytes)
            .map_err(|e| format!("Write didynamic.ico: {e}"))?;
    }

    let cur_exe = env::current_exe().map_err(|e| e.to_string())?;
    let stub_len = match read_sfx_trailer(&cur_exe) {
        Ok(t) => t.payload_offset,
        Err(_) => fs::metadata(&cur_exe).map_err(|e| e.to_string())?.len(),
    };

    let tmp_archive =
        env::temp_dir().join(format!("didynamic_pack_{}.tar.zst", std::process::id()));
    let _ = fs::remove_file(&tmp_archive);

    let status = Command::new(system_tar_exe())
        .arg("--zstd")
        .arg("-cf")
        .arg(&tmp_archive)
        .arg("-C")
        .arg(stage_dir)
        .arg(".")
        .creation_flags(CREATE_NO_WINDOW)
        .status()
        .map_err(|e| format!("Failed invoking tar.exe --zstd: {e}"))?;
    if !status.success() || !tmp_archive.is_file() {
        let _ = fs::remove_file(&tmp_archive);
        return Err("tar.exe failed to compress stage directory".to_string());
    }

    if let Some(parent) = output_exe.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }

    let mut stub_in =
        BufReader::with_capacity(512 * 1024, File::open(&cur_exe).map_err(|e| e.to_string())?);
    let mut out = BufWriter::with_capacity(
        1024 * 1024,
        File::create(output_exe).map_err(|e| e.to_string())?,
    );

    let mut rem_stub = stub_len;
    let mut buf = vec![0u8; 512 * 1024];
    while rem_stub > 0 {
        let chunk_sz = (rem_stub as usize).min(buf.len());
        let n = stub_in.read(&mut buf[..chunk_sz]).map_err(|e| e.to_string())?;
        if n == 0 {
            return Err("Unexpected EOF reading installer stub".to_string());
        }
        out.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        rem_stub -= n as u64;
    }

    let mut archive_in = BufReader::with_capacity(
        1024 * 1024,
        File::open(&tmp_archive).map_err(|e| e.to_string())?,
    );
    let mut hasher = Sha256::new();
    let mut payload_len: u64 = 0;
    loop {
        let n = archive_in.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        out.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        payload_len += n as u64;
    }
    drop(archive_in);
    let _ = fs::remove_file(&tmp_archive);

    let digest = hasher.finalize();
    let mut trailer = [0u8; 64];
    trailer[0..8].copy_from_slice(&stub_len.to_le_bytes());
    trailer[8..16].copy_from_slice(&payload_len.to_le_bytes());
    trailer[16..48].copy_from_slice(digest.as_slice());
    trailer[48..64].copy_from_slice(SFX_MAGIC);
    out.write_all(&trailer).map_err(|e| e.to_string())?;
    out.flush().map_err(|e| e.to_string())?;
    drop(out);

    let total_bytes = stub_len + payload_len + SFX_TRAILER_LEN;
    Ok(format!(
        "PACK_OK out={} total_bytes={} payload_bytes={} sha256={}",
        output_exe.display(),
        total_bytes,
        payload_len,
        hex_encode(digest.as_slice())
    ))
}

fn signal_island_stop_event() {
    let stop_name = to_wide("Local\\MetrolistDynamicIslandV2Stop");
    unsafe {
        if let Ok(h) = CreateEventW(None, true, false, PCWSTR(stop_name.as_ptr())) {
            let _ = SetEvent(h);
            let _ = CloseHandle(h);
        }
    }
}

fn terminate_and_wait_pid(pid: u32) {
    unsafe {
        if let Ok(h) = OpenProcess(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE, false, pid) {
            let _ = TerminateProcess(h, 0);
            let _ = WaitForSingleObject(h, 5000);
            let _ = CloseHandle(h);
        } else if let Ok(h) = OpenProcess(PROCESS_TERMINATE, false, pid) {
            let _ = TerminateProcess(h, 0);
            let _ = CloseHandle(h);
        }
    }
}

fn stop_all_running_metrolist_and_island_instances() {
    signal_island_stop_event();
    let self_pid = std::process::id();
    for exe_name in [
        "metrolist-island-sync.exe",
        "metrolist-island-sidecar.exe",
        "metrolist-dynamic-island.exe",
        "dynamic-island.exe",
        "metro-wv2-helper.exe",
        "metrolist.exe",
        "didynamic.exe",
        "uninstall-didynamic.exe",
    ] {
        for pid in find_process_pids_by_exe(exe_name) {
            if pid == 0 || pid == self_pid {
                continue;
            }
            terminate_and_wait_pid(pid);
        }
    }
}

fn migrate_local_island_settings_if_present(install_dir: &Path) {
    let mut candidates = Vec::new();
    if let Some(la) = env::var_os("LOCALAPPDATA") {
        candidates.push(PathBuf::from(la).join("Programs").join("Metrolist").join("island"));
    }
    if let Some(home) = env::var_os("USERPROFILE") {
        candidates.push(PathBuf::from(home).join("Documents").join("didynamic").join("island"));
    }
    let new_island = install_dir.join("island");
    for legacy_island in candidates {
        if !legacy_island.is_dir() || legacy_island == new_island {
            continue;
        }
        for fname in [
            "island-state.json",
            "api-agent-chats.json",
            "island-permissions.json",
            "acp-sessions.json",
        ] {
            let src = legacy_island.join(fname);
            let dst = new_island.join(fname);
            if src.is_file() && !dst.exists() {
                let _ = fs::copy(&src, &dst);
            }
        }
    }
}

fn stop_target_dir_processes(install_dir: &Path) {
    let mut prefix = install_dir
        .to_string_lossy()
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_ascii_lowercase();
    prefix.push('\\');
    let self_pid = std::process::id();

    for exe_name in [
        "metrolist-island-sync.exe",
        "metrolist-island-sidecar.exe",
        "metrolist-dynamic-island.exe",
        "metro-wv2-helper.exe",
        "metrolist.exe",
        "didynamic.exe",
        "uninstall-didynamic.exe",
    ] {
        for pid in find_process_pids_by_exe(exe_name) {
            if pid == 0 || pid == self_pid {
                continue;
            }
            if let Some(img) = process_image_path(pid) {
                if img.replace('/', "\\").to_ascii_lowercase().starts_with(&prefix) {
                    terminate_and_wait_pid(pid);
                }
            }
        }
    }
}

fn create_shell_shortcut(
    lnk_path: &Path,
    target_exe: &Path,
    working_dir: &Path,
    icon_path: &Path,
    desc: &str,
) -> Result<(), String> {
    if let Some(parent) = lnk_path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let res = (|| -> Result<(), String> {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)
                .map_err(|e| format!("CoCreateInstance ShellLink: {e}"))?;
            let t_w = to_wide(&target_exe.to_string_lossy());
            let wd_w = to_wide(&working_dir.to_string_lossy());
            let ic_w = to_wide(&icon_path.to_string_lossy());
            let ds_w = to_wide(desc);
            let lnk_w = to_wide(&lnk_path.to_string_lossy());

            link.SetPath(PCWSTR(t_w.as_ptr())).map_err(|e| e.to_string())?;
            link.SetWorkingDirectory(PCWSTR(wd_w.as_ptr()))
                .map_err(|e| e.to_string())?;
            link.SetDescription(PCWSTR(ds_w.as_ptr()))
                .map_err(|e| e.to_string())?;
            if icon_path.is_file() {
                let _ = link.SetIconLocation(PCWSTR(ic_w.as_ptr()), 0);
            }
            let persist: IPersistFile = link.cast().map_err(|e| e.to_string())?;
            persist
                .Save(PCWSTR(lnk_w.as_ptr()), true)
                .map_err(|e| format!("Save .lnk: {e}"))?;
            Ok(())
        })();
        CoUninitialize();
        res
    }
}

fn reg_set_sz(hk: isize, name: &str, value: &str) {
    let n_w = to_wide(name);
    let v_w = to_wide(value);
    unsafe {
        let _ = RegSetValueExW(
            hk,
            n_w.as_ptr(),
            0,
            REG_SZ_RAW,
            v_w.as_ptr() as *const u8,
            (v_w.len() * 2) as u32,
        );
    }
}

fn reg_set_dword(hk: isize, name: &str, value: u32) {
    let n_w = to_wide(name);
    let bytes = value.to_le_bytes();
    unsafe {
        let _ = RegSetValueExW(hk, n_w.as_ptr(), 0, REG_DWORD_RAW, bytes.as_ptr(), 4);
    }
}

fn register_uninstall_and_autostart(install_dir: &Path, enable_autostart: bool) {
    let install_str = install_dir.to_string_lossy().into_owned();
    let icon_str = install_dir.join("didynamic.ico").to_string_lossy().into_owned();
    let uninst_cmd = format!(
        "\"{}\"",
        install_dir.join("Uninstall-Didynamic.exe").display()
    );
    let sync_cmd = format!(
        "\"{}\"",
        install_dir
            .join("island-sync")
            .join("metrolist-island-sync.exe")
            .display()
    );

    unsafe {
        let sub = to_wide("Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\Didynamic");
        let mut hk: isize = 0;
        let mut disp: u32 = 0;
        if RegCreateKeyExW(
            HKEY_CURRENT_USER_RAW,
            sub.as_ptr(),
            0,
            ptr::null(),
            0,
            KEY_WRITE_RAW,
            ptr::null(),
            &mut hk,
            &mut disp,
        ) == 0
        {
            reg_set_sz(hk, "DisplayName", "Didynamic");
            reg_set_sz(hk, "DisplayVersion", APP_VERSION);
            reg_set_sz(hk, "Publisher", "Didynamic");
            reg_set_sz(hk, "DisplayIcon", &icon_str);
            reg_set_sz(hk, "InstallLocation", &install_str);
            reg_set_sz(hk, "UninstallString", &uninst_cmd);
            reg_set_dword(hk, "NoModify", 1);
            reg_set_dword(hk, "NoRepair", 1);
            reg_set_dword(hk, "EstimatedSize", 402_400);
            let _ = RegCloseKey(hk);
        }

        if enable_autostart {
            let run_sub = to_wide("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
            let mut hk_run: isize = 0;
            if RegCreateKeyExW(
                HKEY_CURRENT_USER_RAW,
                run_sub.as_ptr(),
                0,
                ptr::null(),
                0,
                KEY_WRITE_RAW,
                ptr::null(),
                &mut hk_run,
                &mut disp,
            ) == 0
            {
                let old_val = to_wide("MetrolistDynamicIslandSync");
                let _ = RegDeleteValueW(hk_run, old_val.as_ptr());
                reg_set_sz(hk_run, "Didynamic", &sync_cmd);
                let _ = RegCloseKey(hk_run);
            }
        }
    }
}

fn execute_installation<F>(opts: &InstallOptions, mut on_status: F) -> Result<PathBuf, String>
where
    F: FnMut(u32, &str),
{
    let cur_exe = env::current_exe().map_err(|e| e.to_string())?;
    on_status(
        10,
        "Verifying SHA-256 integrity of embedded Didynamic & Metrolist package...",
    );

    let tmp_archive = env::temp_dir().join(format!(
        "didynamic_install_{}.tar.zst",
        std::process::id()
    ));
    let _ = fs::remove_file(&tmp_archive);
    verify_or_extract_payload(&cur_exe, Some(&tmp_archive))?;

    on_status(35, "Closing previous instances & preparing folder...");
    if opts.register_autostart_and_uninstall || opts.launch_after_install {
        stop_all_running_metrolist_and_island_instances();
        thread::sleep(Duration::from_millis(450));
    } else if opts.install_dir.exists() {
        stop_target_dir_processes(&opts.install_dir);
        thread::sleep(Duration::from_millis(300));
    }
    fs::create_dir_all(&opts.install_dir).map_err(|e| {
        format!(
            "Cannot create install folder {}: {e}",
            opts.install_dir.display()
        )
    })?;

    on_status(
        55,
        "Extracting Didynamic Desktop (Metrolist + Dynamic Island + AI Hub)...",
    );
    let mut last_tar_err = String::new();
    let mut extracted_ok = false;
    for attempt in 0..3 {
        if attempt > 0 {
            stop_target_dir_processes(&opts.install_dir);
            thread::sleep(Duration::from_millis(600));
        }
        match Command::new(system_tar_exe())
            .arg("-xf")
            .arg(&tmp_archive)
            .arg("-C")
            .arg(&opts.install_dir)
            .stdin(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .output()
        {
            Ok(out) if out.status.success() => {
                extracted_ok = true;
                break;
            }
            Ok(out) => {
                let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
                last_tar_err = format!(
                    "Archive extraction failed (code {:?}): {}",
                    out.status.code(),
                    stderr
                );
            }
            Err(e) => {
                last_tar_err = format!("Failed running system tar.exe: {e}");
                break;
            }
        }
    }
    let _ = fs::remove_file(&tmp_archive);
    if !extracted_ok {
        return Err(last_tar_err);
    }

    let launcher_exe = opts.install_dir.join("Didynamic.exe");
    let island_exe = opts
        .install_dir
        .join("island")
        .join("metrolist-dynamic-island.exe");
    let metrolist_exe = opts.install_dir.join("app").join("Metrolist.exe");
    if !launcher_exe.is_file() || !island_exe.is_file() || !metrolist_exe.is_file() {
        return Err(
            "Extracted package is incomplete (missing Didynamic.exe or Metrolist.exe).".to_string(),
        );
    }

    if opts.register_autostart_and_uninstall {
        on_status(
            80,
            "Configuring zero-login Metrolist DPAPI pairing & Windows Installed Apps...",
        );
        migrate_local_island_settings_if_present(&opts.install_dir);
        let _ = Command::new(&island_exe)
            .arg("--preseed-pairing")
            .current_dir(opts.install_dir.join("island"))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .status();
        register_uninstall_and_autostart(&opts.install_dir, true);
    }

    if opts.create_shortcuts {
        on_status(90, "Creating Desktop & Start Menu shortcuts...");
        let ico = opts.install_dir.join("didynamic.ico");
        let desc = "Didynamic - Windows Dynamic Island & Metrolist Desktop";
        if let Some(desk) = resolve_shell_folder(CSIDL_DESKTOPDIRECTORY)
            .or_else(|| env::var_os("USERPROFILE").map(|h| PathBuf::from(h).join("Desktop")))
        {
            let desk_lnk = desk.join("Didynamic.lnk");
            let _ = create_shell_shortcut(&desk_lnk, &launcher_exe, &opts.install_dir, &ico, desc);
        }
        if let Some(progs) = resolve_shell_folder(CSIDL_PROGRAMS).or_else(|| {
            env::var_os("APPDATA").map(|a| {
                PathBuf::from(a)
                    .join("Microsoft")
                    .join("Windows")
                    .join("Start Menu")
                    .join("Programs")
            })
        }) {
            let start_lnk = progs.join("Didynamic.lnk");
            let _ = create_shell_shortcut(&start_lnk, &launcher_exe, &opts.install_dir, &ico, desc);
        }
        unsafe {
            // SHCNE_ASSOCCHANGED = 0x0800_0000, SHCNF_IDLIST = 0
            SHChangeNotify(0x0800_0000, 0, ptr::null(), ptr::null());
        }
    }

    if opts.launch_after_install {
        on_status(96, "Launching Didynamic Desktop...");
        let _ = Command::new(&launcher_exe)
            .current_dir(&opts.install_dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    }

    on_status(100, "Didynamic installed successfully!");
    Ok(opts.install_dir.clone())
}

fn read_control_text(hwnd_raw: isize) -> String {
    unsafe {
        let h = HWND(hwnd_raw as *mut _);
        let len = GetWindowTextLengthW(h);
        if len <= 0 {
            return String::new();
        }
        let mut buf = vec![0u16; (len as usize) + 2];
        let n = GetWindowTextW(h, &mut buf);
        if n <= 0 {
            String::new()
        } else {
            String::from_utf16_lossy(&buf[..n as usize])
                .trim()
                .to_string()
        }
    }
}

fn is_checkbox_checked(hwnd_raw: isize) -> bool {
    unsafe {
        SendMessageW(
            HWND(hwnd_raw as *mut _),
            BM_GETCHECK,
            Some(WPARAM(0)),
            Some(LPARAM(0)),
        )
        .0 == (BST_CHECKED_VAL as isize)
    }
}

fn browse_for_folder(owner: HWND) -> Option<PathBuf> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let title = to_wide("Select Didynamic installation folder");
        let mut display_buf = [0u16; 260];
        let bi = RawBrowseInfoW {
            hwnd_owner: owner.0 as isize,
            pidl_root: ptr::null(),
            psz_display_name: display_buf.as_mut_ptr(),
            lpsz_title: title.as_ptr(),
            ul_flags: 0x0000_0001 | 0x0000_0040,
            lpfn: ptr::null(),
            lparam: 0,
            i_image: 0,
        };
        let pidl = SHBrowseForFolderW(&bi);
        let mut out = None;
        if !pidl.is_null() {
            let mut path_buf = [0u16; 520];
            if SHGetPathFromIDListW(pidl, path_buf.as_mut_ptr()) != 0 {
                let end = path_buf.iter().position(|&c| c == 0).unwrap_or(path_buf.len());
                let chosen = String::from_utf16_lossy(&path_buf[..end]);
                if !chosen.trim().is_empty() {
                    let p = PathBuf::from(chosen.trim());
                    out = Some(if p.ends_with("Didynamic") {
                        p
                    } else {
                        p.join("Didynamic")
                    });
                }
            }
            CoTaskMemFree(Some(pidl as *const _));
        }
        CoUninitialize();
        out
    }
}

unsafe extern "system" fn installer_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_CREATE => LRESULT(0),
        WM_CTLCOLORSTATIC | WM_CTLCOLORBTN => {
            let hdc = HDC(wparam.0 as *mut _);
            SetBkMode(hdc, TRANSPARENT);
            SetTextColor(hdc, COLORREF(0x00FA_F6F5));
            let brush = BG_BRUSH_HANDLE.load(Ordering::Relaxed);
            if brush != 0 {
                return LRESULT(brush);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_CTLCOLOREDIT => {
            let hdc = HDC(wparam.0 as *mut _);
            SetBkColor(hdc, COLORREF(0x002E_201A));
            SetTextColor(hdc, COLORREF(0x00FA_F6F5));
            let brush = EDIT_BRUSH_HANDLE.load(Ordering::Relaxed);
            if brush != 0 {
                return LRESULT(brush);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_COMMAND => {
            let id = wparam.0 & 0xFFFF;
            match id {
                ID_BTN_BROWSE => {
                    if let Some(chosen) = browse_for_folder(hwnd) {
                        let edit_hwnd = GUI_STATE
                            .get()
                            .and_then(|m| m.lock().ok().map(|g| g.hwnd_edit_dir))
                            .unwrap_or(0);
                        if edit_hwnd != 0 {
                            let w = to_wide(&chosen.to_string_lossy());
                            let _ = SetWindowTextW(HWND(edit_hwnd as *mut _), PCWSTR(w.as_ptr()));
                        }
                    }
                    LRESULT(0)
                }
                ID_BTN_CANCEL => {
                    let busy = GUI_STATE
                        .get()
                        .and_then(|m| m.lock().ok().map(|g| g.installing))
                        .unwrap_or(false);
                    if !busy {
                        let _ = DestroyWindow(hwnd);
                    }
                    LRESULT(0)
                }
                ID_BTN_INSTALL => {
                    // Snapshot control handles WITHOUT holding GUI_STATE across ANY Win32 calls!
                    let snap = GUI_STATE.get().and_then(|m| {
                        let mut g = m.lock().ok()?;
                        if g.finished {
                            return Some((true, None));
                        }
                        if g.installing {
                            return Some((false, None));
                        }
                        g.installing = true;
                        Some((
                            false,
                            Some((
                                g.hwnd_edit_dir,
                                g.hwnd_btn_browse,
                                g.hwnd_chk_shortcuts,
                                g.hwnd_chk_autostart,
                                g.hwnd_chk_launch,
                                g.hwnd_btn_install,
                                g.hwnd_btn_cancel,
                            )),
                        ))
                    });

                    match snap {
                        Some((true, _)) => {
                            let _ = DestroyWindow(hwnd);
                        }
                        Some((
                            false,
                            Some((
                                h_edit,
                                h_browse,
                                h_short,
                                h_auto,
                                h_launch,
                                h_inst,
                                h_cancel,
                            )),
                        )) => {
                            let dir_txt = read_control_text(h_edit);
                            let target = if dir_txt.is_empty() {
                                default_install_dir()
                            } else {
                                PathBuf::from(dir_txt)
                            };
                            let opts = InstallOptions {
                                install_dir: target,
                                create_shortcuts: is_checkbox_checked(h_short),
                                register_autostart_and_uninstall: is_checkbox_checked(h_auto),
                                launch_after_install: is_checkbox_checked(h_launch),
                            };

                            let _ = EnableWindow(HWND(h_inst as *mut _), false);
                            let _ = EnableWindow(HWND(h_cancel as *mut _), false);
                            let _ = EnableWindow(HWND(h_browse as *mut _), false);
                            let _ = EnableWindow(HWND(h_edit as *mut _), false);

                            let hwnd_val = hwnd.0 as isize;
                            thread::spawn(move || {
                                let res = execute_installation(&opts, |pct, status| {
                                    if let Some(lock) = GUI_STATE.get() {
                                        if let Ok(mut g) = lock.lock() {
                                            g.progress_pct = pct;
                                            g.progress_msg = status.to_string();
                                        }
                                    }
                                    let _ = PostMessageW(
                                        Some(HWND(hwnd_val as *mut _)),
                                        WM_APP_PROGRESS,
                                        WPARAM(0),
                                        LPARAM(0),
                                    );
                                });
                                if let Some(lock) = GUI_STATE.get() {
                                    if let Ok(mut g) = lock.lock() {
                                        g.final_result = Some(res);
                                    }
                                }
                                let _ = PostMessageW(
                                    Some(HWND(hwnd_val as *mut _)),
                                    WM_APP_DONE,
                                    WPARAM(0),
                                    LPARAM(0),
                                );
                            });
                        }
                        _ => {}
                    }
                    LRESULT(0)
                }
                _ => DefWindowProcW(hwnd, msg, wparam, lparam),
            }
        }
        WM_APP_PROGRESS => {
            let snap = GUI_STATE.get().and_then(|m| {
                let g = m.lock().ok()?;
                Some((
                    g.hwnd_lbl_status,
                    g.hwnd_progress,
                    g.progress_pct,
                    g.progress_msg.clone(),
                ))
            });
            if let Some((h_lbl, h_prog, pct, txt)) = snap {
                let w = to_wide(&txt);
                let _ = SetWindowTextW(HWND(h_lbl as *mut _), PCWSTR(w.as_ptr()));
                if h_prog != 0 {
                    let _ = SendMessageW(
                        HWND(h_prog as *mut _),
                        PBM_SETPOS,
                        Some(WPARAM(pct as usize)),
                        Some(LPARAM(0)),
                    );
                }
            }
            LRESULT(0)
        }
        WM_APP_DONE => {
            let snap = GUI_STATE.get().and_then(|m| {
                let mut g = m.lock().ok()?;
                g.installing = false;
                let outcome = g.final_result.take();
                if matches!(outcome, Some(Ok(_))) {
                    g.finished = true;
                }
                if g.auto_test_mode {
                    g.test_outcome = outcome.clone();
                }
                Some((
                    outcome,
                    g.auto_test_mode,
                    g.hwnd_lbl_status,
                    g.hwnd_progress,
                    g.hwnd_btn_install,
                    g.hwnd_btn_cancel,
                    g.hwnd_btn_browse,
                    g.hwnd_edit_dir,
                ))
            });

            if let Some((
                outcome,
                auto_test,
                h_lbl,
                h_prog,
                h_inst,
                h_cancel,
                h_browse,
                h_edit,
            )) = snap
            {
                match outcome {
                    Some(Ok(path)) => {
                        if h_prog != 0 {
                            let _ = SendMessageW(
                                HWND(h_prog as *mut _),
                                PBM_SETPOS,
                                Some(WPARAM(100)),
                                Some(LPARAM(0)),
                            );
                        }
                        let done_txt =
                            to_wide(&format!("Installed successfully to {}", path.display()));
                        let _ = SetWindowTextW(HWND(h_lbl as *mut _), PCWSTR(done_txt.as_ptr()));
                        let finish_lbl = to_wide("Finish");
                        let _ = SetWindowTextW(HWND(h_inst as *mut _), PCWSTR(finish_lbl.as_ptr()));
                        let _ = EnableWindow(HWND(h_inst as *mut _), true);

                        if auto_test {
                            let _ = DestroyWindow(hwnd);
                        } else {
                            let title = to_wide("Didynamic Installed");
                            let body = to_wide(&format!(
                                "Didynamic Desktop (Metrolist + Dynamic Island + AI Hub) is now installed and ready!\n\nLocation: {}\nShortcut created on your Desktop: Didynamic",
                                path.display()
                            ));
                            let _ = MessageBoxW(
                                Some(hwnd),
                                PCWSTR(body.as_ptr()),
                                PCWSTR(title.as_ptr()),
                                MB_ICONINFORMATION | MB_OK,
                            );
                            let _ = DestroyWindow(hwnd);
                        }
                    }
                    Some(Err(err)) => {
                        let err_lbl = to_wide(&format!("Error: {err}"));
                        let _ = SetWindowTextW(HWND(h_lbl as *mut _), PCWSTR(err_lbl.as_ptr()));
                        let _ = EnableWindow(HWND(h_inst as *mut _), true);
                        let _ = EnableWindow(HWND(h_cancel as *mut _), true);
                        let _ = EnableWindow(HWND(h_browse as *mut _), true);
                        let _ = EnableWindow(HWND(h_edit as *mut _), true);

                        if auto_test {
                            let _ = DestroyWindow(hwnd);
                        } else {
                            let title = to_wide("Didynamic Setup Error");
                            let body = to_wide(&err);
                            let _ = MessageBoxW(
                                Some(hwnd),
                                PCWSTR(body.as_ptr()),
                                PCWSTR(title.as_ptr()),
                                MB_ICONERROR | MB_OK,
                            );
                        }
                    }
                    None => {}
                }
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            let busy = GUI_STATE
                .get()
                .and_then(|m| m.lock().ok().map(|g| g.installing))
                .unwrap_or(false);
            if !busy {
                let _ = DestroyWindow(hwnd);
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            let fonts = GUI_STATE
                .get()
                .and_then(|m| m.lock().ok().map(|g| (g.font_title, g.font_body)));
            let bg = BG_BRUSH_HANDLE.swap(0, Ordering::Relaxed);
            let eb = EDIT_BRUSH_HANDLE.swap(0, Ordering::Relaxed);
            if bg != 0 {
                let _ = DeleteObject(HGDIOBJ(bg as *mut _));
            }
            if eb != 0 {
                let _ = DeleteObject(HGDIOBJ(eb as *mut _));
            }
            if let Some((ft, fb)) = fonts {
                if ft != 0 {
                    let _ = DeleteObject(HGDIOBJ(ft as *mut _));
                }
                if fb != 0 {
                    let _ = DeleteObject(HGDIOBJ(fb as *mut _));
                }
            }
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn run_gui_installer(auto_test_sandbox: Option<PathBuf>) -> Result<(), String> {
    if let Err(e) = read_sfx_trailer(&env::current_exe().map_err(|e| e.to_string())?) {
        if auto_test_sandbox.is_none() {
            unsafe {
                let t = to_wide("Didynamic Setup");
                let b = to_wide(&e);
                let _ = MessageBoxW(
                    Some(HWND(ptr::null_mut())),
                    PCWSTR(b.as_ptr()),
                    PCWSTR(t.as_ptr()),
                    MB_ICONERROR | MB_OK,
                );
            }
        }
        return Err(e);
    }

    unsafe {
        InitCommonControls();
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let dpi = GetDpiForSystem().max(96) as i32;
        let sc = |v: i32| -> i32 { (v * dpi) / 96 };

        let hinst = GetModuleHandleW(None).map_err(|e| e.to_string())?;
        let cls_name = to_wide("DidynamicSetupWindowClass");
        let bg_brush: HBRUSH = CreateSolidBrush(COLORREF(0x0018_110E));
        let edit_brush: HBRUSH = CreateSolidBrush(COLORREF(0x002E_201A));
        BG_BRUSH_HANDLE.store(bg_brush.0 as isize, Ordering::Relaxed);
        EDIT_BRUSH_HANDLE.store(edit_brush.0 as isize, Ordering::Relaxed);

        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(installer_wndproc),
            hInstance: hinst.into(),
            hIcon: LoadIconW(Some(hinst.into()), PCWSTR(1 as *const u16)).unwrap_or_default(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hbrBackground: bg_brush,
            lpszClassName: PCWSTR(cls_name.as_ptr()),
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);

        let win_w = sc(530);
        let win_h = sc(385);
        let screen_w = GetSystemMetrics(SM_CXSCREEN);
        let screen_h = GetSystemMetrics(SM_CYSCREEN);
        let pos_x = ((screen_w - win_w) / 2).max(20);
        let pos_y = ((screen_h - win_h) / 2).max(20);

        let win_title = to_wide("Didynamic Setup (v0.1.0 - Windows x64)");
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            PCWSTR(cls_name.as_ptr()),
            PCWSTR(win_title.as_ptr()),
            WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX,
            pos_x,
            pos_y,
            win_w,
            win_h,
            None,
            None,
            Some(hinst.into()),
            None,
        )
        .map_err(|e| e.to_string())?;

        let face = to_wide("Segoe UI");
        let font_title: HFONT = CreateFontW(
            -sc(20),
            0,
            0,
            0,
            700,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            (DEFAULT_PITCH.0 | FF_DONTCARE.0) as u32,
            PCWSTR(face.as_ptr()),
        );
        let font_body: HFONT = CreateFontW(
            -sc(13),
            0,
            0,
            0,
            400,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            (DEFAULT_PITCH.0 | FF_DONTCARE.0) as u32,
            PCWSTR(face.as_ptr()),
        );

        let mk_ctrl = |cls: &str,
                       txt: &str,
                       style: WINDOW_STYLE,
                       x: i32,
                       y: i32,
                       w: i32,
                       h: i32,
                       id: usize,
                       fnt: HFONT|
         -> HWND {
            let c_w = to_wide(cls);
            let t_w = to_wide(txt);
            let ch = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                PCWSTR(c_w.as_ptr()),
                PCWSTR(t_w.as_ptr()),
                WS_CHILD | WS_VISIBLE | style,
                sc(x),
                sc(y),
                sc(w),
                sc(h),
                Some(hwnd),
                Some(HMENU(id as *mut _)),
                Some(hinst.into()),
                None,
            )
            .unwrap_or_default();
            let _ = SendMessageW(ch, WM_SETFONT, Some(WPARAM(fnt.0 as usize)), Some(LPARAM(1)));
            ch
        };

        let _ = mk_ctrl(
            "STATIC",
            "Didynamic Desktop & Dynamic Island",
            WINDOW_STYLE(0),
            24,
            16,
            468,
            28,
            0,
            font_title,
        );
        let _ = mk_ctrl(
            "STATIC",
            "All-in-one Liquid Glass Desktop App: Didynamic Music Player + Dynamic Island + Multi-Agent AI Hub (Antigravity, Claude, Codex, GPT, Hermes).",
            WINDOW_STYLE(0),
            24,
            48,
            468,
            38,
            0,
            font_body,
        );
        let _ = mk_ctrl(
            "STATIC",
            "Installation Folder:",
            WINDOW_STYLE(0),
            24,
            92,
            240,
            18,
            0,
            font_body,
        );

        let initial_dir = auto_test_sandbox
            .as_ref()
            .cloned()
            .unwrap_or_else(default_install_dir)
            .to_string_lossy()
            .into_owned();
        let hwnd_edit = mk_ctrl(
            "EDIT",
            &initial_dir,
            WS_BORDER | WS_TABSTOP | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
            24,
            114,
            382,
            26,
            ID_EDIT_DIR,
            font_body,
        );
        let hwnd_browse = mk_ctrl(
            "BUTTON",
            "Browse...",
            WS_TABSTOP | WINDOW_STYLE(BS_PUSHBUTTON as u32),
            414,
            113,
            78,
            28,
            ID_BTN_BROWSE,
            font_body,
        );

        let hwnd_chk_short = mk_ctrl(
            "BUTTON",
            "Create Desktop and Start Menu shortcuts (Didynamic)",
            WS_TABSTOP | WINDOW_STYLE(BS_AUTOCHECKBOX as u32),
            24,
            150,
            456,
            22,
            ID_CHK_SHORTCUTS,
            font_body,
        );
        let hwnd_chk_auto = mk_ctrl(
            "BUTTON",
            "Start Didynamic automatically when Windows starts",
            WS_TABSTOP | WINDOW_STYLE(BS_AUTOCHECKBOX as u32),
            24,
            175,
            456,
            22,
            ID_CHK_AUTOSTART,
            font_body,
        );
        let hwnd_chk_launch = mk_ctrl(
            "BUTTON",
            "Launch Didynamic Desktop + Dynamic Island when finished",
            WS_TABSTOP | WINDOW_STYLE(BS_AUTOCHECKBOX as u32),
            24,
            200,
            456,
            22,
            ID_CHK_LAUNCH,
            font_body,
        );

        let default_check = if auto_test_sandbox.is_some() {
            BST_UNCHECKED_VAL
        } else {
            BST_CHECKED_VAL
        };
        for chk in [hwnd_chk_short, hwnd_chk_auto, hwnd_chk_launch] {
            let _ = SendMessageW(chk, BM_SETCHECK, Some(WPARAM(default_check)), Some(LPARAM(0)));
        }

        let hwnd_progress = mk_ctrl(
            "msctls_progress32",
            "",
            WINDOW_STYLE(0),
            24,
            234,
            468,
            16,
            0,
            font_body,
        );
        let _ = SendMessageW(
            hwnd_progress,
            PBM_SETRANGE32,
            Some(WPARAM(0)),
            Some(LPARAM(100)),
        );

        let hwnd_status = mk_ctrl(
            "STATIC",
            "Ready to install Didynamic v0.1.0 (includes Metrolist Desktop v14.2.0).",
            WINDOW_STYLE(0),
            24,
            256,
            468,
            22,
            0,
            font_body,
        );

        let hwnd_install = mk_ctrl(
            "BUTTON",
            "Install Didynamic",
            WS_TABSTOP | WINDOW_STYLE(BS_DEFPUSHBUTTON as u32),
            262,
            292,
            142,
            32,
            ID_BTN_INSTALL,
            font_body,
        );
        let hwnd_cancel = mk_ctrl(
            "BUTTON",
            "Cancel",
            WS_TABSTOP | WINDOW_STYLE(BS_PUSHBUTTON as u32),
            412,
            292,
            80,
            32,
            ID_BTN_CANCEL,
            font_body,
        );

        let is_auto = auto_test_sandbox.is_some();
        let _ = GUI_STATE.set(Mutex::new(GuiControls {
            hwnd_edit_dir: hwnd_edit.0 as isize,
            hwnd_btn_browse: hwnd_browse.0 as isize,
            hwnd_chk_shortcuts: hwnd_chk_short.0 as isize,
            hwnd_chk_autostart: hwnd_chk_auto.0 as isize,
            hwnd_chk_launch: hwnd_chk_launch.0 as isize,
            hwnd_progress: hwnd_progress.0 as isize,
            hwnd_lbl_status: hwnd_status.0 as isize,
            hwnd_btn_install: hwnd_install.0 as isize,
            hwnd_btn_cancel: hwnd_cancel.0 as isize,
            font_title: font_title.0 as isize,
            font_body: font_body.0 as isize,
            installing: false,
            finished: false,
            auto_test_mode: is_auto,
            progress_pct: 0,
            progress_msg: String::new(),
            final_result: None,
            test_outcome: None,
        }));

        if !is_auto {
            let _ = ShowWindow(hwnd, SW_SHOW);
        } else {
            let hwnd_val = hwnd.0 as isize;
            thread::spawn(move || {
                thread::sleep(Duration::from_millis(120));
                let _ = PostMessageW(
                    Some(HWND(hwnd_val as *mut _)),
                    WM_COMMAND,
                    WPARAM(ID_BTN_INSTALL),
                    LPARAM(0),
                );
            });
        }

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    if auto_test_sandbox.is_some() {
        let outcome = GUI_STATE
            .get()
            .and_then(|m| m.lock().ok().and_then(|mut g| g.test_outcome.take()));
        match outcome {
            Some(Ok(_)) => Ok(()),
            Some(Err(e)) => Err(e),
            None => Err("GUI install test exited without outcome".to_string()),
        }
    } else {
        Ok(())
    }
}

fn main() {
    let args: Vec<String> = env::args().collect();

    if let Some(idx) = args.iter().position(|a| a == "--pack") {
        let Some(stage) = args.get(idx + 1) else {
            let _ = writeln!(std::io::stderr(), "Usage: --pack <stage_dir> <output_exe>");
            std::process::exit(2);
        };
        let Some(out) = args.get(idx + 2) else {
            let _ = writeln!(std::io::stderr(), "Usage: --pack <stage_dir> <output_exe>");
            std::process::exit(2);
        };
        match pack_installer_bundle(Path::new(stage), Path::new(out)) {
            Ok(msg) => {
                let _ = writeln!(std::io::stdout(), "{msg}");
                std::process::exit(0);
            }
            Err(e) => {
                let _ = writeln!(std::io::stderr(), "PACK_ERR: {e}");
                std::process::exit(1);
            }
        }
    }

    if args.iter().any(|a| a == "--verify") {
        let cur = env::current_exe().unwrap_or_default();
        match verify_or_extract_payload(&cur, None) {
            Ok((len, sha)) => {
                let _ = writeln!(
                    std::io::stdout(),
                    "VERIFY_OK payload_bytes={len} sha256={sha}"
                );
                std::process::exit(0);
            }
            Err(e) => {
                let _ = writeln!(std::io::stderr(), "VERIFY_ERR: {e}");
                std::process::exit(1);
            }
        }
    }

    if let Some(idx) = args.iter().position(|a| a == "--test-gui-install") {
        let Some(sandbox) = args.get(idx + 1) else {
            let _ = writeln!(std::io::stderr(), "Usage: --test-gui-install <sandbox_dir>");
            std::process::exit(2);
        };
        match run_gui_installer(Some(PathBuf::from(sandbox))) {
            Ok(()) => {
                let _ = writeln!(std::io::stdout(), "GUI_INSTALL_TEST_OK dir={sandbox}");
                std::process::exit(0);
            }
            Err(e) => {
                let _ = writeln!(std::io::stderr(), "GUI_INSTALL_TEST_ERR: {e}");
                std::process::exit(1);
            }
        }
    }

    if args.iter().any(|a| a == "--silent") {
        let install_dir = args
            .iter()
            .position(|a| a == "--install-dir")
            .and_then(|i| args.get(i + 1))
            .map(PathBuf::from)
            .unwrap_or_else(default_install_dir);
        let no_shortcuts = args.iter().any(|a| a == "--no-shortcuts");
        let no_registry = args.iter().any(|a| a == "--no-registry");
        let no_launch = args.iter().any(|a| a == "--no-launch");

        let opts = InstallOptions {
            install_dir,
            create_shortcuts: !no_shortcuts,
            register_autostart_and_uninstall: !no_registry,
            launch_after_install: !no_launch,
        };
        match execute_installation(&opts, |_, _| {}) {
            Ok(dir) => {
                let _ = writeln!(std::io::stdout(), "INSTALL_OK dir={}", dir.display());
                std::process::exit(0);
            }
            Err(e) => {
                let _ = writeln!(std::io::stderr(), "INSTALL_ERR: {e}");
                std::process::exit(1);
            }
        }
    }

    if run_gui_installer(None).is_err() {
        std::process::exit(1);
    }
}
