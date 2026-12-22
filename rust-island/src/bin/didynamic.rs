#![cfg_attr(not(test), windows_subsystem = "windows")]

use metrolist_dynamic_island::metrolist_pair::ensure_paired;
use metrolist_dynamic_island::smtc_audio::{
    find_process_pids_by_exe, focus_metrolist, gracefully_stop_metrolist, is_metrolist_running,
    process_image_path,
};
use std::env;
use std::fs;
use std::io::Write;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::ptr;
use std::thread;
use std::time::Duration;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, HWND};
use windows::Win32::System::Threading::{
    CreateEventW, OpenProcess, ResetEvent, TerminateProcess, WaitForSingleObject,
    PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    MessageBoxW, IDYES, MB_ICONINFORMATION, MB_ICONQUESTION, MB_YESNO,
};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const HKEY_CURRENT_USER_RAW: isize = -2147483647i32 as isize;
const KEY_READ_RAW: u32 = 0x20019;
const KEY_SET_VALUE_RAW: u32 = 0x0002;
const REG_SZ_RAW: u32 = 1;
const CSIDL_PROGRAMS: i32 = 0x0002;
const CSIDL_DESKTOPDIRECTORY: i32 = 0x0010;

#[link(name = "shell32", kind = "raw-dylib")]
extern "system" {
    fn SHGetFolderPathW(
        hwnd: isize,
        csidl: i32,
        htoken: isize,
        dwflags: u32,
        pszpath: *mut u16,
    ) -> i32;
}

#[link(name = "advapi32", kind = "raw-dylib")]
extern "system" {
    fn RegOpenKeyExW(
        hkey: isize,
        lpsubkey: *const u16,
        uloptions: u32,
        samdesired: u32,
        phkresult: *mut isize,
    ) -> i32;
    fn RegQueryValueExW(
        hkey: isize,
        lpvaluename: *const u16,
        lpreserved: *const u32,
        lptype: *mut u32,
        lpdata: *mut u8,
        lpcbdata: *mut u32,
    ) -> i32;
    fn RegDeleteValueW(hkey: isize, lpvaluename: *const u16) -> i32;
    fn RegDeleteTreeW(hkey: isize, lpsubkey: *const u16) -> i32;
    fn RegCloseKey(hkey: isize) -> i32;
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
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

fn exe_dir() -> PathBuf {
    env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."))
}

fn normalize_dir_prefix(dir: &Path) -> String {
    let mut s = dir
        .to_string_lossy()
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_ascii_lowercase();
    s.push('\\');
    s
}

fn reset_island_stop_event() {
    let stop_name = to_wide("Local\\MetrolistDynamicIslandV2Stop");
    unsafe {
        if let Ok(h) = CreateEventW(None, true, false, PCWSTR(stop_name.as_ptr())) {
            let _ = ResetEvent(h);
            let _ = CloseHandle(h);
        }
    }
}

fn terminate_processes_inside_dir(dir: &Path) {
    let prefix = normalize_dir_prefix(dir);
    let self_pid = std::process::id();
    for exe_name in [
        "metrolist-island-sync.exe",
        "metrolist-island-sidecar.exe",
        "metrolist-dynamic-island.exe",
        "metro-wv2-helper.exe",
        "metrolist.exe",
        "didynamic.exe",
    ] {
        for pid in find_process_pids_by_exe(exe_name) {
            if pid == self_pid || pid == 0 {
                continue;
            }
            let Some(img) = process_image_path(pid) else {
                continue;
            };
            if img.replace('/', "\\").to_ascii_lowercase().starts_with(&prefix) {
                unsafe {
                    if let Ok(h) =
                        OpenProcess(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE, false, pid)
                    {
                        let _ = TerminateProcess(h, 0);
                        let _ = WaitForSingleObject(h, 5000);
                        let _ = CloseHandle(h);
                    } else if let Ok(h) = OpenProcess(PROCESS_TERMINATE, false, pid) {
                        let _ = TerminateProcess(h, 0);
                        let _ = CloseHandle(h);
                    }
                }
            }
        }
    }
}

fn reg_read_sz_hkcu(subkey: &str, value_name: &str) -> Option<String> {
    let sk = to_wide(subkey);
    let vn = to_wide(value_name);
    unsafe {
        let mut hk: isize = 0;
        if RegOpenKeyExW(HKEY_CURRENT_USER_RAW, sk.as_ptr(), 0, KEY_READ_RAW, &mut hk) != 0 {
            return None;
        }
        let mut ty: u32 = 0;
        let mut cb: u32 = 0;
        let rc1 = RegQueryValueExW(
            hk,
            vn.as_ptr(),
            ptr::null(),
            &mut ty,
            ptr::null_mut(),
            &mut cb,
        );
        if rc1 != 0 || ty != REG_SZ_RAW || cb < 2 {
            let _ = RegCloseKey(hk);
            return None;
        }
        let mut buf = vec![0u8; cb as usize];
        let rc2 = RegQueryValueExW(
            hk,
            vn.as_ptr(),
            ptr::null(),
            &mut ty,
            buf.as_mut_ptr(),
            &mut cb,
        );
        let _ = RegCloseKey(hk);
        if rc2 != 0 {
            return None;
        }
        let u16_len = (cb as usize) / 2;
        let slice = std::slice::from_raw_parts(buf.as_ptr() as *const u16, u16_len);
        let end = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
        Some(String::from_utf16_lossy(&slice[..end]))
    }
}

fn cleanup_registry_and_shortcuts_for_dir(install_dir: &Path) {
    let prefix = normalize_dir_prefix(install_dir);
    let install_norm = install_dir
        .to_string_lossy()
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_ascii_lowercase();

    let run_subkey = to_wide("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
    for val_name in ["Didynamic", "MetrolistDynamicIslandSync"] {
        if let Some(existing) =
            reg_read_sz_hkcu("Software\\Microsoft\\Windows\\CurrentVersion\\Run", val_name)
        {
            if existing
                .replace('/', "\\")
                .to_ascii_lowercase()
                .contains(&prefix)
            {
                unsafe {
                    let mut hk: isize = 0;
                    if RegOpenKeyExW(
                        HKEY_CURRENT_USER_RAW,
                        run_subkey.as_ptr(),
                        0,
                        KEY_SET_VALUE_RAW,
                        &mut hk,
                    ) == 0
                    {
                        let vn = to_wide(val_name);
                        let _ = RegDeleteValueW(hk, vn.as_ptr());
                        let _ = RegCloseKey(hk);
                    }
                }
            }
        }
    }

    let uninst_loc = reg_read_sz_hkcu(
        "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\Didynamic",
        "InstallLocation",
    )
    .map(|s| {
        s.replace('/', "\\")
            .trim_end_matches('\\')
            .to_ascii_lowercase()
    });

    if uninst_loc.as_deref() == Some(install_norm.as_str()) {
        unsafe {
            let parent = to_wide("Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall");
            let mut hk: isize = 0;
            if RegOpenKeyExW(
                HKEY_CURRENT_USER_RAW,
                parent.as_ptr(),
                0,
                KEY_SET_VALUE_RAW | 0x00010000,
                &mut hk,
            ) == 0
            {
                let child = to_wide("Didynamic");
                let _ = RegDeleteTreeW(hk, child.as_ptr());
                let _ = RegCloseKey(hk);
            }
        }

        if let Some(desk) = resolve_shell_folder(CSIDL_DESKTOPDIRECTORY)
            .or_else(|| env::var_os("USERPROFILE").map(|h| PathBuf::from(h).join("Desktop")))
        {
            let _ = fs::remove_file(desk.join("Didynamic.lnk"));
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
            let _ = fs::remove_file(progs.join("Didynamic.lnk"));
        }
    }
}

fn run_uninstall(install_dir: &Path, silent: bool) {
    if !silent {
        let title = to_wide("Uninstall Didynamic");
        let body = to_wide(
            "Remove Didynamic (Dynamic Island + bundled Metrolist) from your computer?\n\nYour personal music library and AI chat history will be kept safe.",
        );
        let ans = unsafe {
            MessageBoxW(
                Some(HWND(ptr::null_mut())),
                PCWSTR(body.as_ptr()),
                PCWSTR(title.as_ptr()),
                MB_YESNO | MB_ICONQUESTION,
            )
        };
        if ans != IDYES {
            return;
        }
    }

    let sync_exe = install_dir.join("island-sync").join("metrolist-island-sync.exe");
    if sync_exe.is_file() {
        let _ = Command::new(&sync_exe)
            .arg("--stop")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .status();
    }
    if is_metrolist_running() {
        gracefully_stop_metrolist(Duration::from_millis(2200));
    }
    terminate_processes_inside_dir(install_dir);
    thread::sleep(Duration::from_millis(350));
    cleanup_registry_and_shortcuts_for_dir(install_dir);

    let dir_str = install_dir.to_string_lossy().into_owned();
    if dir_str.len() > 10 {
        let cleanup_cmd = format!(
            "ping 127.0.0.1 -n 2 >nul & rmdir /s /q \"{}\"",
            dir_str.replace('"', "")
        );
        let _ = Command::new("cmd.exe")
            .args(["/C", &cleanup_cmd])
            .current_dir(env::temp_dir())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
    }

    if !silent {
        let title = to_wide("Didynamic Uninstalled");
        let body = to_wide("Didynamic has been uninstalled.");
        unsafe {
            let _ = MessageBoxW(
                Some(HWND(ptr::null_mut())),
                PCWSTR(body.as_ptr()),
                PCWSTR(title.as_ptr()),
                MB_ICONINFORMATION,
            );
        }
    }
}

fn main() {
    let args: Vec<String> = env::args().collect();
    if args.iter().any(|a| a == "--version") {
        let _ = writeln!(std::io::stdout(), "Didynamic 0.1.0");
        return;
    }
    if args.iter().any(|a| a == "--self-test") {
        let _ = writeln!(std::io::stdout(), "DIDYNAMIC_LAUNCHER_OK");
        return;
    }

    let cur_exe = env::current_exe().unwrap_or_default();
    let stem_lower = cur_exe
        .file_stem()
        .map(|s| s.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    let is_uninstall = stem_lower.starts_with("uninstall") || args.iter().any(|a| a == "--uninstall");
    let silent = args.iter().any(|a| a == "--silent");
    let island_only = args.iter().any(|a| a == "--island-only");
    let no_registry = args.iter().any(|a| a == "--no-registry");

    let root = exe_dir();
    if is_uninstall {
        run_uninstall(&root, silent);
        return;
    }

    let metrolist_exe = root.join("app").join("Metrolist.exe");
    let island_exe = root.join("island").join("metrolist-dynamic-island.exe");
    let sync_exe = root.join("island-sync").join("metrolist-island-sync.exe");
    let state_path = root.join("island").join("island-state.json");

    // 1. Pre-seed zero-login DPAPI pairing before Metrolist starts so first boot pairs instantaneously
    if !is_metrolist_running() {
        let _ = ensure_paired(&state_path, &metrolist_exe);
    }

    // 2. Launch or focus bundled Metrolist desktop app
    if !island_only && metrolist_exe.is_file() {
        if is_metrolist_running() {
            let _ = focus_metrolist(&metrolist_exe);
        } else {
            let mut cmd = Command::new(&metrolist_exe);
            if let Some(app_dir) = metrolist_exe.parent() {
                cmd.current_dir(app_dir);
            }
            cmd.stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            let _ = cmd.spawn();
        }
    }

    // 3. Reset stop event and ensure Dynamic Island overlay & supervisor run from THIS Didynamic directory
    reset_island_stop_event();
    let my_prefix = normalize_dir_prefix(&root);
    for (proc_name, target_bin) in [
        ("metrolist-island-sync.exe", &sync_exe),
        ("metrolist-dynamic-island.exe", &island_exe),
    ] {
        if !target_bin.is_file() {
            continue;
        }
        let mut already_mine = false;
        for pid in find_process_pids_by_exe(proc_name) {
            if let Some(img) = process_image_path(pid) {
                if img.replace('/', "\\").to_ascii_lowercase().starts_with(&my_prefix) {
                    already_mine = true;
                } else {
                    unsafe {
                        if let Ok(h) = OpenProcess(PROCESS_TERMINATE, false, pid) {
                            let _ = TerminateProcess(h, 0);
                            let _ = CloseHandle(h);
                        }
                    }
                }
            }
        }
        if !already_mine {
            thread::sleep(Duration::from_millis(120));
            let mut cmd = Command::new(target_bin);
            if proc_name == "metrolist-island-sync.exe" && no_registry {
                cmd.arg("--no-registry");
            }
            if let Some(parent) = target_bin.parent() {
                cmd.current_dir(parent);
            }
            cmd.stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .creation_flags(CREATE_NO_WINDOW);
            let _ = cmd.spawn();
        }
    }
}
