use std::ffi::c_void;
use std::ptr;

#[derive(Debug, Clone)]
pub struct HttpResponse {
    pub status: u16,
    pub body: String,
}

const WINHTTP_ACCESS_TYPE_DEFAULT_PROXY: u32 = 0;
const WINHTTP_ACCESS_TYPE_NO_PROXY: u32 = 1;
const MAX_HTTP_BODY_BYTES: usize = 8 * 1024 * 1024;
const WINHTTP_FLAG_SECURE: u32 = 0x0080_0000;
const WINHTTP_ADDREQ_FLAG_ADD: u32 = 0x2000_0000;
const WINHTTP_ADDREQ_FLAG_REPLACE: u32 = 0x8000_0000;
const WINHTTP_QUERY_STATUS_CODE: u32 = 19;
const WINHTTP_QUERY_FLAG_NUMBER: u32 = 0x2000_0000;

#[link(name = "winhttp", kind = "raw-dylib")]
extern "system" {
    fn WinHttpOpen(
        psz_agent_w: *const u16,
        dw_access_type: u32,
        psz_proxy_w: *const u16,
        psz_proxy_bypass_w: *const u16,
        dw_flags: u32,
    ) -> *mut c_void;

    fn WinHttpSetTimeouts(
        h_internet: *mut c_void,
        n_resolve_timeout: i32,
        n_connect_timeout: i32,
        n_send_timeout: i32,
        n_receive_timeout: i32,
    ) -> i32;

    fn WinHttpConnect(
        h_session: *mut c_void,
        pswz_server_name: *const u16,
        n_server_port: u16,
        dw_reserved: u32,
    ) -> *mut c_void;

    fn WinHttpOpenRequest(
        h_connect: *mut c_void,
        pwsz_verb: *const u16,
        pwsz_object_name: *const u16,
        pwsz_version: *const u16,
        pwsz_referrer: *const u16,
        ppwsz_accept_types: *const *const u16,
        dw_flags: u32,
    ) -> *mut c_void;

    fn WinHttpAddRequestHeaders(
        h_request: *mut c_void,
        lpsz_headers: *const u16,
        dw_headers_length: u32,
        dw_modifiers: u32,
    ) -> i32;

    fn WinHttpSendRequest(
        h_request: *mut c_void,
        lpsz_headers: *const u16,
        dw_headers_length: u32,
        lp_optional: *const c_void,
        dw_optional_length: u32,
        dw_total_length: u32,
        dw_context: usize,
    ) -> i32;

    fn WinHttpReceiveResponse(h_request: *mut c_void, lp_reserved: *mut c_void) -> i32;

    fn WinHttpQueryHeaders(
        h_request: *mut c_void,
        dw_info_level: u32,
        pwsz_name: *const u16,
        lp_buffer: *mut c_void,
        lpdw_buffer_length: *mut u32,
        lpdw_index: *mut u32,
    ) -> i32;

    fn WinHttpQueryDataAvailable(
        h_request: *mut c_void,
        lpdw_number_of_bytes_available: *mut u32,
    ) -> i32;

    fn WinHttpReadData(
        h_request: *mut c_void,
        lp_buffer: *mut c_void,
        dw_number_of_bytes_to_read: u32,
        lpdw_number_of_bytes_read: *mut u32,
    ) -> i32;

    fn WinHttpCloseHandle(h_internet: *mut c_void) -> i32;
}

struct HandleGuard(*mut c_void);
impl Drop for HandleGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                WinHttpCloseHandle(self.0);
            }
        }
    }
}

fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn parse_url(url: &str) -> Result<(bool, String, u16, String), String> {
    let (secure, rest) = if let Some(r) = url.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = url.strip_prefix("http://") {
        (false, r)
    } else {
        return Err(format!("Unsupported URL scheme: {url}"));
    };

    let (host_port, path) = match rest.find('/') {
        Some(idx) => (&rest[..idx], rest[idx..].to_string()),
        None => (rest, "/".to_string()),
    };

    let (host, port) = match host_port.rfind(':') {
        Some(idx) if !host_port[idx + 1..].contains(']') => {
            let p: u16 = host_port[idx + 1..]
                .parse()
                .map_err(|_| format!("Invalid port in URL: {url}"))?;
            (host_port[..idx].to_string(), p)
        }
        _ => (host_port.to_string(), if secure { 443 } else { 80 }),
    };

    if host.is_empty() {
        return Err(format!("Empty host in URL: {url}"));
    }
    Ok((secure, host, port, path))
}

pub fn url_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 8);
    for b in input.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            b' ' => out.push_str("%20"),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

pub fn http_request(
    method: &str,
    url: &str,
    headers: &[(&str, &str)],
    body: Option<&[u8]>,
    timeout_ms: i32,
) -> Result<HttpResponse, String> {
    let (secure, host, port, path) = parse_url(url)?;
    let agent_w = to_wide_null("MetrolistDynamicIsland/2.0");
    let host_w = to_wide_null(&host);
    let verb_w = to_wide_null(method);
    let path_w = to_wide_null(&path);

    unsafe {
        let is_loopback = host == "127.0.0.1" || host.eq_ignore_ascii_case("localhost");
        let access_type = if is_loopback {
            WINHTTP_ACCESS_TYPE_NO_PROXY
        } else {
            WINHTTP_ACCESS_TYPE_DEFAULT_PROXY
        };
        let session = HandleGuard(WinHttpOpen(
            agent_w.as_ptr(),
            access_type,
            ptr::null(),
            ptr::null(),
            0,
        ));
        if session.0.is_null() {
            return Err("WinHttpOpen failed".to_string());
        }

        let t = timeout_ms.max(500);
        WinHttpSetTimeouts(session.0, t, t, t, t);

        let connect = HandleGuard(WinHttpConnect(session.0, host_w.as_ptr(), port, 0));
        if connect.0.is_null() {
            return Err(format!("WinHttpConnect failed for {host}:{port}"));
        }

        let flags = if secure { WINHTTP_FLAG_SECURE } else { 0 };
        let request = HandleGuard(WinHttpOpenRequest(
            connect.0,
            verb_w.as_ptr(),
            path_w.as_ptr(),
            ptr::null(),
            ptr::null(),
            ptr::null(),
            flags,
        ));
        if request.0.is_null() {
            return Err("WinHttpOpenRequest failed".to_string());
        }

        for (k, v) in headers {
            let line = format!("{k}: {v}\r\n");
            let line_w: Vec<u16> = line.encode_utf16().collect();
            let ok = WinHttpAddRequestHeaders(
                request.0,
                line_w.as_ptr(),
                line_w.len() as u32,
                WINHTTP_ADDREQ_FLAG_ADD | WINHTTP_ADDREQ_FLAG_REPLACE,
            );
            if ok == 0 {
                return Err(format!("WinHttpAddRequestHeaders failed for {k}"));
            }
        }

        let (body_ptr, body_len) = match body {
            Some(bytes) if !bytes.is_empty() => (bytes.as_ptr() as *const c_void, bytes.len() as u32),
            _ => (ptr::null(), 0u32),
        };

        if WinHttpSendRequest(
            request.0,
            ptr::null(),
            0,
            body_ptr,
            body_len,
            body_len,
            0,
        ) == 0
        {
            return Err(format!("HTTP send failed to {url}"));
        }

        if WinHttpReceiveResponse(request.0, ptr::null_mut()) == 0 {
            return Err(format!("HTTP receive failed from {url}"));
        }

        let mut status_code: u32 = 0;
        let mut status_len: u32 = std::mem::size_of::<u32>() as u32;
        if WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            ptr::null(),
            &mut status_code as *mut u32 as *mut c_void,
            &mut status_len,
            ptr::null_mut(),
        ) == 0
        {
            return Err("WinHttpQueryHeaders failed".to_string());
        }

        let mut out = Vec::new();
        loop {
            let mut avail: u32 = 0;
            if WinHttpQueryDataAvailable(request.0, &mut avail) == 0 {
                return Err("WinHttpQueryDataAvailable failed".to_string());
            }
            if avail == 0 {
                break;
            }
            let to_read = avail.min(65_536);
            let mut chunk = vec![0u8; to_read as usize];
            let mut read_bytes: u32 = 0;
            if WinHttpReadData(
                request.0,
                chunk.as_mut_ptr() as *mut c_void,
                to_read,
                &mut read_bytes,
            ) == 0
            {
                return Err("WinHttpReadData failed".to_string());
            }
            if read_bytes == 0 {
                break;
            }
            if out.len() + (read_bytes as usize) > MAX_HTTP_BODY_BYTES {
                return Err("HTTP response exceeded 8 MiB limit".to_string());
            }
            out.extend_from_slice(&chunk[..read_bytes as usize]);
        }

        Ok(HttpResponse {
            status: status_code as u16,
            body: String::from_utf8_lossy(&out).into_owned(),
        })
    }
}
