use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Command;
use std::ptr;
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use windows::core::{Interface, BOOL};
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession,
    GlobalSystemMediaTransportControlsSessionManager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus,
};
use windows::Storage::Streams::{DataReader, IRandomAccessStreamReference};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, WPARAM};
use windows::Win32::Media::Audio::Endpoints::IAudioMeterInformation;
use windows::Win32::Media::Audio::{
    eConsole, eRender, IAudioSessionControl2, IAudioSessionManager2, IMMDeviceEnumerator,
    ISimpleAudioVolume, MMDeviceEnumerator,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_MULTITHREADED,
};
use windows::Win32::System::Threading::{
    AttachThreadInput, GetCurrentThreadId, OpenProcess, QueryFullProcessImageNameW,
    TerminateProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, SetFocus, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS,
    KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, VIRTUAL_KEY,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, BringWindowToTop, EnumWindows, GetForegroundWindow, GetWindow,
    GetWindowLongW, GetWindowRect, GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId,
    IsIconic, IsWindowVisible, PostMessageW, SetForegroundWindow, ShowWindow, ASFW_ANY,
    GWL_EXSTYLE, GW_OWNER, SW_RESTORE, SW_SHOW, WM_CLOSE, WS_EX_TOOLWINDOW,
};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[link(name = "kernel32", kind = "raw-dylib")]
extern "system" {
    fn K32EnumProcesses(lpid_process: *mut u32, cb: u32, lpcb_needed: *mut u32) -> i32;
}

#[link(name = "user32", kind = "raw-dylib")]
extern "system" {
    fn LoadImageW(
        hinst: isize,
        name: *const u16,
        r#type: u32,
        cx: i32,
        cy: i32,
        fuload: u32,
    ) -> isize;
    fn SendMessageTimeoutW(
        hwnd: isize,
        msg: u32,
        wparam: usize,
        lparam: isize,
        fuflags: u32,
        utimeout: u32,
        lpdwresult: *mut usize,
    ) -> isize;
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MediaSnapshot {
    pub available: bool,
    pub playing: bool,
    pub video_id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub thumbnail_data_url: String,
    pub position_ms: i64,
    pub duration_ms: i64,
    pub position_updated_ms: u64,
    pub audio_peak: f32,
    pub app_volume: f32,
    pub queue_index: i64,
    pub queue_length: i64,
}

static THUMB_CACHE: OnceLock<Mutex<Option<(String, String)>>> = OnceLock::new();
static METROLIST_PID_CACHE: OnceLock<Mutex<Option<(Instant, HashSet<u32>)>>> = OnceLock::new();

pub fn is_metrolist_aumid(aumid: &str) -> bool {
    let lower = aumid.trim().to_ascii_lowercase();
    !lower.is_empty() && lower.contains("metrolist")
}

pub fn find_process_pids_by_exe(exe_name_lower: &str) -> HashSet<u32> {
    let mut cap = 2048usize;
    let mut pids_buf;
    let mut bytes_returned: u32 = 0;
    loop {
        pids_buf = vec![0u32; cap];
        let buf_bytes = (cap * std::mem::size_of::<u32>()) as u32;
        let ok = unsafe { K32EnumProcesses(pids_buf.as_mut_ptr(), buf_bytes, &mut bytes_returned) };
        if ok == 0 {
            return HashSet::new();
        }
        if bytes_returned < buf_bytes || cap >= 32_768 {
            break;
        }
        cap *= 2;
    }
    let mut matched = HashSet::new();
    let count = (bytes_returned as usize) / std::mem::size_of::<u32>();
    for &pid in &pids_buf[..count] {
        if pid == 0 {
            continue;
        }
        if let Some(img) = process_image_path(pid) {
            let lower = img.to_ascii_lowercase();
            if lower.ends_with(&format!("\\{exe_name_lower}"))
                || lower.ends_with(&format!("/{exe_name_lower}"))
                || lower == exe_name_lower
            {
                matched.insert(pid);
            }
        }
    }
    matched
}

pub fn process_image_path(pid: u32) -> Option<String> {
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut size = buf.len() as u32;
        let res = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            windows::core::PWSTR(buf.as_mut_ptr()),
            &mut size,
        );
        let _ = CloseHandle(handle);
        res.ok()?;
        Some(String::from_utf16_lossy(&buf[..size as usize]))
    }
}

pub fn is_metrolist_running() -> bool {
    !find_process_pids_by_exe("metrolist.exe").is_empty()
}

pub fn gracefully_stop_metrolist(timeout: Duration) {
    let pids = find_process_pids_by_exe("metrolist.exe");
    if pids.is_empty() {
        return;
    }

    struct CloseCtx {
        pids: HashSet<u32>,
        visible_only: bool,
        closed_count: usize,
    }
    unsafe extern "system" fn close_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let ctx = &mut *(lparam.0 as *mut CloseCtx);
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if !ctx.pids.contains(&pid) {
            return BOOL(1);
        }
        if ctx.visible_only {
            let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
            let unowned = GetWindow(hwnd, GW_OWNER).map(|o| o.0.is_null()).unwrap_or(true);
            if !IsWindowVisible(hwnd).as_bool()
                || (ex_style & WS_EX_TOOLWINDOW.0) != 0
                || !unowned
                || GetWindowTextLengthW(hwnd) <= 0
            {
                return BOOL(1);
            }
        }
        let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
        ctx.closed_count += 1;
        BOOL(1)
    }

    let mut ctx = CloseCtx {
        pids,
        visible_only: true,
        closed_count: 0,
    };
    unsafe {
        let _ = EnumWindows(Some(close_cb), LPARAM(&mut ctx as *mut CloseCtx as isize));
        if ctx.closed_count == 0 {
            ctx.visible_only = false;
            let _ = EnumWindows(Some(close_cb), LPARAM(&mut ctx as *mut CloseCtx as isize));
        }
    }

    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if !is_metrolist_running() {
            return;
        }
        thread::sleep(Duration::from_millis(150));
    }

    // Fallback terminate only if still stuck after WM_CLOSE timeout
    for pid in find_process_pids_by_exe("metrolist.exe") {
        unsafe {
            if let Ok(h) = OpenProcess(PROCESS_TERMINATE, false, pid) {
                let _ = TerminateProcess(h, 0);
                let _ = CloseHandle(h);
            }
        }
    }
    thread::sleep(Duration::from_millis(350));
}

fn find_metrolist_smtc_session() -> Option<GlobalSystemMediaTransportControlsSession> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    let mgr = GlobalSystemMediaTransportControlsSessionManager::RequestAsync()
        .ok()?
        .join()
        .ok()?;
    let sessions = mgr.GetSessions().ok()?;
    let mut fallback: Option<GlobalSystemMediaTransportControlsSession> = None;
    for session in sessions {
        let aumid = session
            .SourceAppUserModelId()
            .map(|h| h.to_string_lossy())
            .unwrap_or_default();
        if !is_metrolist_aumid(&aumid) {
            continue;
        }
        let is_playing = session
            .GetPlaybackInfo()
            .ok()
            .and_then(|i| i.PlaybackStatus().ok())
            .map(|s| s == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing)
            .unwrap_or(false);
        if is_playing {
            return Some(session);
        }
        if fallback.is_none() {
            fallback = Some(session);
        }
    }
    fallback
}

fn read_thumbnail_data_url(thumb_ref: &IRandomAccessStreamReference) -> Option<String> {
    let stream = thumb_ref.OpenReadAsync().ok()?.join().ok()?;
    let size = stream.Size().ok()? as usize;
    if size == 0 || size > 4 * 1024 * 1024 {
        return None;
    }
    let input = stream.GetInputStreamAt(0).ok()?;
    let reader = DataReader::CreateDataReader(&input).ok()?;
    let loaded = reader.LoadAsync(size as u32).ok()?.join().ok()? as usize;
    if loaded == 0 {
        return None;
    }
    let mut buf = vec![0u8; loaded];
    reader.ReadBytes(&mut buf).ok()?;
    let mime = if buf.starts_with(&[0x89, b'P', b'N', b'G']) {
        "image/png"
    } else if buf.starts_with(b"RIFF") {
        "image/webp"
    } else {
        "image/jpeg"
    };
    Some(format!("data:{mime};base64,{}", BASE64.encode(&buf)))
}

pub fn poll_metrolist_media() -> MediaSnapshot {
    let Some(session) = find_metrolist_smtc_session() else {
        return MediaSnapshot::default();
    };

    let props = session.TryGetMediaPropertiesAsync().ok().and_then(|op| op.join().ok());
    let title = props
        .as_ref()
        .and_then(|p| p.Title().ok())
        .map(|s| s.to_string_lossy())
        .unwrap_or_default();
    let artist = props
        .as_ref()
        .and_then(|p| p.Artist().ok())
        .map(|s| s.to_string_lossy())
        .unwrap_or_default();
    let album = props
        .as_ref()
        .and_then(|p| p.AlbumTitle().ok())
        .map(|s| s.to_string_lossy())
        .unwrap_or_default();

    let playing = session
        .GetPlaybackInfo()
        .ok()
        .and_then(|i| i.PlaybackStatus().ok())
        .map(|s| s == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing)
        .unwrap_or(false);

    let (mut pos_ms, dur_ms) = session
        .GetTimelineProperties()
        .ok()
        .map(|tl| {
            let p = tl.Position().map(|t| t.Duration / 10_000).unwrap_or(0);
            let e = tl.EndTime().map(|t| t.Duration / 10_000).unwrap_or(0);
            // Extrapolate from SMTC LastUpdatedTime when playing
            let extra = if playing {
                tl.LastUpdatedTime()
                    .ok()
                    .map(|dt| {
                        const EPOCH_DIFF_100NS: i64 = 116_444_736_000_000_000;
                        if dt.UniversalTime <= EPOCH_DIFF_100NS {
                            return 0;
                        }
                        let updated_unix_ms = (dt.UniversalTime - EPOCH_DIFF_100NS) / 10_000;
                        let now_unix_ms = SystemTime::now()
                            .duration_since(UNIX_EPOCH)
                            .unwrap_or_default()
                            .as_millis() as i64;
                        (now_unix_ms - updated_unix_ms).clamp(0, 15_000)
                    })
                    .unwrap_or(0)
            } else {
                0
            };
            (p + extra, e)
        })
        .unwrap_or((0, 0));

    if dur_ms > 0 && pos_ms > dur_ms {
        pos_ms = dur_ms;
    }

    let cache_key = format!("{title}|{artist}|{album}");
    let cache = THUMB_CACHE.get_or_init(|| Mutex::new(None));
    let mut thumbnail_data_url = String::new();
    if !title.is_empty() {
        let cached_hit = cache
            .lock()
            .ok()
            .and_then(|g| g.as_ref().filter(|(k, _)| k == &cache_key).map(|(_, v)| v.clone()));
        if let Some(hit) = cached_hit {
            thumbnail_data_url = hit;
        } else if let Some(thumb_ref) = props.as_ref().and_then(|p| p.Thumbnail().ok()) {
            if let Some(data_url) = read_thumbnail_data_url(&thumb_ref) {
                thumbnail_data_url = data_url.clone();
                if let Ok(mut g) = cache.lock() {
                    *g = Some((cache_key, data_url));
                }
            }
        }
    }

    let (peak, vol) = metrolist_peak_and_volume();
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64;

    MediaSnapshot {
        available: !title.is_empty() || playing,
        playing,
        video_id: String::new(),
        title,
        artist,
        album,
        thumbnail_data_url,
        position_ms: pos_ms.max(0),
        duration_ms: dur_ms.max(0),
        position_updated_ms: now_ms,
        audio_peak: if playing { peak } else { 0.0 },
        app_volume: vol,
        queue_index: 0,
        queue_length: 0,
    }
}

fn cached_metrolist_pids() -> HashSet<u32> {
    let cache = METROLIST_PID_CACHE.get_or_init(|| Mutex::new(None));
    if let Ok(g) = cache.lock() {
        if let Some((ts, ref pids)) = *g {
            if ts.elapsed() < Duration::from_millis(1500) {
                return pids.clone();
            }
        }
    }
    let fresh = find_process_pids_by_exe("metrolist.exe");
    if let Ok(mut g) = cache.lock() {
        *g = Some((Instant::now(), fresh.clone()));
    }
    fresh
}

pub fn metrolist_peak_and_volume() -> (f32, f32) {
    let pids = cached_metrolist_pids();
    if pids.is_empty() {
        return (0.0, 1.0);
    }
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let Ok(enumerator) =
            CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL)
        else {
            return (0.0, 1.0);
        };
        let Ok(device) = enumerator.GetDefaultAudioEndpoint(eRender, eConsole) else {
            return (0.0, 1.0);
        };
        let Ok(mgr) = device.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else {
            return (0.0, 1.0);
        };
        let Ok(session_enum) = mgr.GetSessionEnumerator() else {
            return (0.0, 1.0);
        };
        let count = session_enum.GetCount().unwrap_or(0);
        let mut best_peak: f32 = 0.0;
        let mut found_vol: Option<f32> = None;

        for idx in 0..count {
            let Ok(ctrl) = session_enum.GetSession(idx) else {
                continue;
            };
            let Ok(ctrl2) = ctrl.cast::<IAudioSessionControl2>() else {
                continue;
            };
            let Ok(pid) = ctrl2.GetProcessId() else {
                continue;
            };
            if !pids.contains(&pid) {
                continue;
            }
            if let Ok(meter) = ctrl.cast::<IAudioMeterInformation>() {
                if let Ok(p) = meter.GetPeakValue() {
                    if p > best_peak {
                        best_peak = p;
                    }
                }
            }
            if found_vol.is_none() {
                if let Ok(sv) = ctrl.cast::<ISimpleAudioVolume>() {
                    if let Ok(v) = sv.GetMasterVolume() {
                        found_vol = Some(v);
                    }
                }
            }
        }
        (best_peak.clamp(0.0, 1.0), found_vol.unwrap_or(1.0).clamp(0.0, 1.0))
    }
}

pub fn set_metrolist_volume(level: f32) -> Result<(), String> {
    let pids = find_process_pids_by_exe("metrolist.exe");
    if pids.is_empty() {
        return Err("Metrolist tidak sedang berjalan".to_string());
    }
    let clamped = level.clamp(0.0, 1.0);
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let enumerator =
            CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL)
                .map_err(|e| e.to_string())?;
        let device = enumerator
            .GetDefaultAudioEndpoint(eRender, eConsole)
            .map_err(|e| e.to_string())?;
        let mgr = device
            .Activate::<IAudioSessionManager2>(CLSCTX_ALL, None)
            .map_err(|e| e.to_string())?;
        let session_enum = mgr.GetSessionEnumerator().map_err(|e| e.to_string())?;
        let count = session_enum.GetCount().unwrap_or(0);
        for idx in 0..count {
            let Ok(ctrl) = session_enum.GetSession(idx) else {
                continue;
            };
            let Ok(ctrl2) = ctrl.cast::<IAudioSessionControl2>() else {
                continue;
            };
            let Ok(pid) = ctrl2.GetProcessId() else {
                continue;
            };
            if !pids.contains(&pid) {
                continue;
            }
            if let Ok(sv) = ctrl.cast::<ISimpleAudioVolume>() {
                let _ = sv.SetMasterVolume(clamped, ptr::null());
            }
        }
    }
    Ok(())
}

pub fn control_smtc(action: &str, seek_ms: Option<i64>) -> Result<(), String> {
    let session = find_metrolist_smtc_session()
        .ok_or_else(|| "Sesi media Metrolist belum aktif".to_string())?;
    match action {
        "toggle" => {
            let _ = session
                .TryTogglePlayPauseAsync()
                .map_err(|e| e.to_string())?
                .join();
        }
        "play" | "resume" => {
            let _ = session.TryPlayAsync().map_err(|e| e.to_string())?.join();
        }
        "pause" => {
            let _ = session.TryPauseAsync().map_err(|e| e.to_string())?.join();
        }
        "next" => {
            let _ = session.TrySkipNextAsync().map_err(|e| e.to_string())?.join();
        }
        "previous" => {
            let _ = session
                .TrySkipPreviousAsync()
                .map_err(|e| e.to_string())?
                .join();
        }
        "seek" => {
            let target_ms = seek_ms.unwrap_or(0).max(0);
            let _ = session
                .TryChangePlaybackPositionAsync(target_ms * 10_000)
                .map_err(|e| e.to_string())?
                .join();
        }
        other => return Err(format!("Unknown media action: {other}")),
    }
    Ok(())
}

fn read_hwnd_title(hwnd: HWND) -> String {
    unsafe {
        let len = GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return String::new();
        }
        let mut buf = vec![0u16; (len as usize) + 2];
        let copied = GetWindowTextW(hwnd, &mut buf);
        if copied <= 0 {
            String::new()
        } else {
            String::from_utf16_lossy(&buf[..copied as usize])
                .trim()
                .to_string()
        }
    }
}

pub fn window_title_matches_session(win_title: &str, session_title: &str) -> bool {
    let wt_raw = win_title.trim();
    let st = session_title.trim();
    if wt_raw.is_empty() || st.is_empty() {
        return false;
    }
    let wt = wt_raw
        .strip_suffix(" - Antigravity")
        .or_else(|| wt_raw.strip_suffix(" — Antigravity"))
        .unwrap_or(wt_raw)
        .trim();
    if wt.eq_ignore_ascii_case(st) {
        return true;
    }
    let prefix = wt
        .trim_end_matches("...")
        .trim_end_matches('…')
        .trim();
    if prefix.chars().count() >= 4
        && st
            .to_lowercase()
            .starts_with(&prefix.to_lowercase())
    {
        return true;
    }
    st.chars().count() >= 4 && wt.to_lowercase().contains(&st.to_lowercase())
}

pub fn focus_window_by_exe_preferring_title(
    exe_name_lower: &str,
    preferred_title: &str,
    fallback_exe: Option<&Path>,
) -> Result<(isize, String, bool), String> {
    let pids = find_process_pids_by_exe(exe_name_lower);

    struct FindWinCtx<'a> {
        pids: HashSet<u32>,
        preferred_title: &'a str,
        visible_hwnd: Option<HWND>,
        visible_title: String,
        best_score: i64,
        any_hwnd: Option<HWND>,
    }

    unsafe extern "system" fn find_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let ctx = &mut *(lparam.0 as *mut FindWinCtx<'_>);
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if !ctx.pids.contains(&pid) {
            return BOOL(1);
        }
        let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        if (ex_style & WS_EX_TOOLWINDOW.0) != 0 {
            return BOOL(1);
        }
        if GetWindow(hwnd, GW_OWNER).is_ok_and(|owner| !owner.0.is_null()) {
            return BOOL(1);
        }
        let title_len = GetWindowTextLengthW(hwnd);
        if title_len <= 0 {
            return BOOL(1);
        }
        if IsWindowVisible(hwnd).as_bool() {
            let title = read_hwnd_title(hwnd);
            let mut r = windows::Win32::Foundation::RECT::default();
            let area = if GetWindowRect(hwnd, &mut r).is_ok() {
                let w = (r.right - r.left).max(1) as i64;
                let h = (r.bottom - r.top).max(1) as i64;
                w * h
            } else {
                1
            };
            let eff_area = if IsIconic(hwnd).as_bool() {
                area.max(500_000)
            } else {
                area
            };
            let title_bonus = if !ctx.preferred_title.is_empty()
                && window_title_matches_session(&title, ctx.preferred_title)
            {
                100_000_000
            } else {
                0
            };
            let score = eff_area + title_bonus;
            if score > ctx.best_score {
                ctx.best_score = score;
                ctx.visible_hwnd = Some(hwnd);
                ctx.visible_title = title;
            }
        } else if ctx.any_hwnd.is_none() {
            ctx.any_hwnd = Some(hwnd);
        }
        BOOL(1)
    }

    if !pids.is_empty() {
        let mut ctx = FindWinCtx {
            pids,
            preferred_title: preferred_title.trim(),
            visible_hwnd: None,
            visible_title: String::new(),
            best_score: 0,
            any_hwnd: None,
        };
        unsafe {
            let _ = AllowSetForegroundWindow(ASFW_ANY);
            let _ = EnumWindows(Some(find_cb), LPARAM(&mut ctx as *mut FindWinCtx<'_> as isize));
            if let Some(hwnd) = ctx.visible_hwnd.or(ctx.any_hwnd) {
                let cur_tid = GetCurrentThreadId();
                let fg_hwnd = GetForegroundWindow();
                let fg_tid = if !fg_hwnd.0.is_null() {
                    GetWindowThreadProcessId(fg_hwnd, None)
                } else {
                    0
                };
                let target_tid = GetWindowThreadProcessId(hwnd, None);

                let attached_fg = if fg_tid != 0 && fg_tid != cur_tid {
                    AttachThreadInput(cur_tid, fg_tid, true).as_bool()
                } else {
                    false
                };
                let attached_target =
                    if target_tid != 0 && target_tid != cur_tid && target_tid != fg_tid {
                        AttachThreadInput(cur_tid, target_tid, true).as_bool()
                    } else {
                        false
                    };

                if IsIconic(hwnd).as_bool() {
                    let _ = ShowWindow(hwnd, SW_RESTORE);
                } else {
                    let _ = ShowWindow(hwnd, SW_SHOW);
                }
                let _ = BringWindowToTop(hwnd);
                let _ = SetForegroundWindow(hwnd);
                let _ = SetFocus(Some(hwnd));

                if attached_target {
                    let _ = AttachThreadInput(cur_tid, target_tid, false);
                }
                if attached_fg {
                    let _ = AttachThreadInput(cur_tid, fg_tid, false);
                }

                if ctx.visible_hwnd.is_some() {
                    return Ok((hwnd.0 as isize, ctx.visible_title, false));
                }
            }
        }
    }

    if let Some(exe) = fallback_exe {
        if exe.is_file() {
            let mut cmd = Command::new(exe);
            if let Some(dir) = exe.parent() {
                cmd.current_dir(dir);
            }
            cmd.creation_flags(CREATE_NO_WINDOW);
            cmd.spawn().map_err(|e| e.to_string())?;
            return Ok((0, String::new(), true));
        }
    }
    Err(format!("Window for {exe_name_lower} was not found"))
}

pub fn focus_window_by_exe(exe_name_lower: &str, fallback_exe: Option<&Path>) -> Result<(), String> {
    focus_window_by_exe_preferring_title(exe_name_lower, "", fallback_exe).map(|_| ())
}

fn foreground_is_exe(exe_name_lower: &str) -> bool {
    let fg = unsafe { GetForegroundWindow() };
    if fg.0.is_null() {
        return false;
    }
    let mut pid = 0u32;
    unsafe {
        GetWindowThreadProcessId(fg, Some(&mut pid));
    }
    pid != 0 && find_process_pids_by_exe(exe_name_lower).contains(&pid)
}

fn make_vk_input(vk: u16, key_up: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(vk),
                wScan: 0,
                dwFlags: if key_up {
                    KEYEVENTF_KEYUP
                } else {
                    KEYBD_EVENT_FLAGS(0)
                },
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

fn make_unicode_input(code_unit: u16, key_up: bool) -> INPUT {
    let flags = if key_up {
        KEYEVENTF_UNICODE | KEYEVENTF_KEYUP
    } else {
        KEYEVENTF_UNICODE
    };
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(0),
                wScan: code_unit,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

/// Uses the documented Antigravity App Conversation Picker (`Ctrl + K` -> search query -> `Enter`)
/// strictly after verifying `exe_name_lower` holds foreground focus at every step, without touching clipboard.
pub fn send_ctrl_k_search_and_enter(exe_name_lower: &str, query: &str) -> bool {
    let clean = query.trim();
    if clean.is_empty() || !foreground_is_exe(exe_name_lower) {
        return false;
    }
    const VK_CONTROL_U16: u16 = 0x11;
    const VK_RETURN_U16: u16 = 0x0D;
    const VK_K_U16: u16 = 0x4B;
    const VK_A_U16: u16 = 0x41;

    let ctrl_k = [
        make_vk_input(VK_CONTROL_U16, false),
        make_vk_input(VK_K_U16, false),
        make_vk_input(VK_K_U16, true),
        make_vk_input(VK_CONTROL_U16, true),
    ];
    unsafe {
        let _ = SendInput(&ctrl_k, std::mem::size_of::<INPUT>() as i32);
    }
    thread::sleep(Duration::from_millis(160));

    if !foreground_is_exe(exe_name_lower) {
        return false;
    }
    let mut seq: Vec<INPUT> = vec![
        make_vk_input(VK_CONTROL_U16, false),
        make_vk_input(VK_A_U16, false),
        make_vk_input(VK_A_U16, true),
        make_vk_input(VK_CONTROL_U16, true),
    ];
    for cu in clean.encode_utf16() {
        seq.push(make_unicode_input(cu, false));
        seq.push(make_unicode_input(cu, true));
    }
    unsafe {
        let _ = SendInput(&seq, std::mem::size_of::<INPUT>() as i32);
    }
    thread::sleep(Duration::from_millis(220));

    if !foreground_is_exe(exe_name_lower) {
        return false;
    }
    let enter = [
        make_vk_input(VK_RETURN_U16, false),
        make_vk_input(VK_RETURN_U16, true),
    ];
    unsafe {
        let _ = SendInput(&enter, std::mem::size_of::<INPUT>() as i32);
    }
    true
}

pub fn focus_metrolist(metrolist_exe: &Path) -> Result<(), String> {
    focus_window_by_exe("metrolist.exe", Some(metrolist_exe))
}

static DIDYNAMIC_HICONS: OnceLock<(isize, isize)> = OnceLock::new();

pub fn sync_metrolist_window_icon(ico_path: &Path) {
    if !ico_path.is_file() {
        return;
    }
    let pids = cached_metrolist_pids();
    if pids.is_empty() {
        return;
    }
    let &(h_big, h_small) = DIDYNAMIC_HICONS.get_or_init(|| {
        let w: Vec<u16> = ico_path
            .as_os_str()
            .to_string_lossy()
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        // IMAGE_ICON = 1, LR_LOADFROMFILE = 0x0010
        let big = unsafe { LoadImageW(0, w.as_ptr(), 1, 256, 256, 0x0010) };
        let small = unsafe { LoadImageW(0, w.as_ptr(), 1, 32, 32, 0x0010) };
        (big, small)
    });
    if h_big == 0 || h_small == 0 {
        return;
    }

    struct BrandCtx {
        pids: HashSet<u32>,
        h_big: isize,
        h_small: isize,
    }
    unsafe extern "system" fn brand_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let ctx = &*(lparam.0 as *const BrandCtx);
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid != 0 && ctx.pids.contains(&pid) && IsWindowVisible(hwnd).as_bool() {
            let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
            // Note: Java AWT SunAwtFrame sets theAwtToolkitWindow as GW_OWNER, so do NOT filter !has_owner
            if (ex & WS_EX_TOOLWINDOW.0) == 0 {
                let raw = hwnd.0 as isize;
                let mut cur_big: usize = 0;
                let mut cur_small: usize = 0;
                // WM_GETICON = 0x007F, WM_SETICON = 0x0080, SMTO_ABORTIFHUNG = 0x0002
                let _ = SendMessageTimeoutW(raw, 0x007F, 1, 0, 0x0002, 120, &mut cur_big);
                let _ = SendMessageTimeoutW(raw, 0x007F, 0, 0, 0x0002, 120, &mut cur_small);
                if cur_big as isize != ctx.h_big || cur_small as isize != ctx.h_small {
                    let mut res: usize = 0;
                    let _ = SendMessageTimeoutW(raw, 0x0080, 1, ctx.h_big, 0x0002, 120, &mut res);
                    let _ = SendMessageTimeoutW(raw, 0x0080, 0, ctx.h_small, 0x0002, 120, &mut res);
                }
            }
        }
        BOOL(1)
    }

    let ctx = BrandCtx {
        pids,
        h_big,
        h_small,
    };
    unsafe {
        let _ = EnumWindows(Some(brand_cb), LPARAM(&ctx as *const BrandCtx as isize));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_is_metrolist_aumid_rejects_browsers_and_other_players() {
        assert!(is_metrolist_aumid("Metrolist.Desktop"));
        assert!(is_metrolist_aumid(
            "C:\\Users\\didi\\AppData\\Local\\Programs\\Metrolist\\app\\Metrolist.exe"
        ));
        assert!(is_metrolist_aumid("com.metrolist.desktop"));

        assert!(!is_metrolist_aumid("chrome.exe"));
        assert!(!is_metrolist_aumid("Google.Chrome.1234"));
        assert!(!is_metrolist_aumid("MSEdge"));
        assert!(!is_metrolist_aumid("308046B0AF4A39CB"));
        assert!(!is_metrolist_aumid("Spotify.exe"));
        assert!(!is_metrolist_aumid("VideoLAN.VLC"));
        assert!(!is_metrolist_aumid(""));

        // Verify K32EnumProcesses + process_image_path resolves our own live PID cleanly
        let own_img = process_image_path(std::process::id()).expect("own process image");
        let own_exe = std::path::Path::new(&own_img)
            .file_name()
            .unwrap()
            .to_string_lossy()
            .to_ascii_lowercase();
        let pids = find_process_pids_by_exe(&own_exe);
        assert!(pids.contains(&std::process::id()));

        // Verify truncated Antigravity window title matching for App ↗ session jump
        assert!(window_title_matches_session(
            "Connecting Antigravity To...",
            "Connecting Antigravity Tools & Sessions"
        ));
        assert!(window_title_matches_session(
            "Building Custom Sades ...",
            "Building Custom Sades Software"
        ));
        assert!(window_title_matches_session(
            "Casual Greeting - Antigravity",
            "Casual Greeting"
        ));
        assert!(!window_title_matches_session(
            "Connecting Antigravity To...",
            "Building Custom Sades Software"
        ));
    }
}
