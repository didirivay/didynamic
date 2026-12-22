pub mod acp_client;
pub mod agent_events;
pub mod antigravity;
pub mod api_agents;
pub mod java_props;
pub mod lyrics;
pub mod metrolist_api;
pub mod metrolist_pair;
pub mod smtc_audio;
pub mod window;
pub mod winhttp;

use std::ffi::CStr;
use std::os::raw::c_char;

#[link(name = "winsqlite3", kind = "raw-dylib")]
extern "system" {
    pub fn sqlite3_libversion() -> *const c_char;
}

pub fn winsqlite_version() -> String {
    unsafe {
        let ptr = sqlite3_libversion();
        if ptr.is_null() {
            String::new()
        } else {
            CStr::from_ptr(ptr).to_string_lossy().into_owned()
        }
    }
}

#[cfg(test)]
mod smoke_tests {
    use super::*;

    #[test]
    fn toolchain_winsqlite3_and_dpapi_smoke() {
        let ver = winsqlite_version();
        assert!(
            ver.starts_with("3."),
            "Expected winsqlite3 version 3.x, got {ver}"
        );
    }
}
