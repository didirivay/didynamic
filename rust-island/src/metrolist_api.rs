use crate::winhttp::http_request;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SongItem {
    #[serde(default)]
    pub video_id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub artists: String,
    #[serde(default)]
    pub album: String,
    #[serde(default)]
    pub duration_seconds: i64,
    #[serde(default)]
    pub thumbnail_url: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct NowPlayingResponse {
    #[serde(default)]
    pub song: Option<SongItem>,
    #[serde(default)]
    pub is_playing: bool,
    #[serde(default)]
    pub position_seconds: i64,
    #[serde(default)]
    pub duration_seconds: i64,
    #[serde(default)]
    pub queue_length: i64,
    #[serde(default)]
    pub queue_index: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PlaylistSummary {
    #[serde(default)]
    pub playlist_id: String,
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub song_count: i64,
}

impl PlaylistSummary {
    pub fn effective_id(&self) -> &str {
        if !self.playlist_id.is_empty() {
            &self.playlist_id
        } else {
            &self.id
        }
    }

    pub fn effective_title(&self) -> &str {
        if !self.title.is_empty() {
            &self.title
        } else {
            &self.name
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PlaylistDetail {
    #[serde(default)]
    pub playlist: Option<PlaylistSummary>,
    #[serde(default)]
    pub songs: Vec<SongItem>,
}

#[derive(Debug, Clone)]
pub struct MetrolistClient {
    pub port: u16,
    pub token: String,
    pub timeout_ms: i32,
}

impl MetrolistClient {
    pub fn new(port: u16, token: String) -> Self {
        Self {
            port,
            token,
            timeout_ms: 3200,
        }
    }

    fn post_json(&self, endpoint: &str, payload: &serde_json::Value) -> Result<serde_json::Value, String> {
        let url = format!("http://127.0.0.1:{}/api/v1/{endpoint}", self.port);
        let auth = format!("Bearer {}", self.token);
        let body_bytes = serde_json::to_vec(payload).map_err(|e| e.to_string())?;
        // Never include an Origin header: Metrolist RemoteApi.kt rejects Origin with 403
        let headers = [
            ("Content-Type", "application/json"),
            ("Accept", "application/json"),
            ("Authorization", auth.as_str()),
        ];
        let resp = http_request("POST", &url, &headers, Some(&body_bytes), self.timeout_ms)?;
        if !(200..300).contains(&resp.status) {
            return Err(format!("Metrolist HTTP {}: {}", resp.status, resp.body));
        }
        serde_json::from_str(&resp.body).map_err(|e| format!("Invalid JSON from {endpoint}: {e}"))
    }

    pub fn now_playing(&self) -> Result<NowPlayingResponse, String> {
        let val = self.post_json("now_playing", &serde_json::json!({}))?;
        serde_json::from_value(val).map_err(|e| e.to_string())
    }

    pub fn search_songs(&self, query: &str, limit: usize) -> Result<Vec<SongItem>, String> {
        let val = self.post_json(
            "search_songs",
            &serde_json::json!({ "query": query, "limit": limit }),
        )?;
        if val.is_array() {
            serde_json::from_value(val).map_err(|e| e.to_string())
        } else if let Some(arr) = val.get("songs").or_else(|| val.get("results")) {
            serde_json::from_value(arr.clone()).map_err(|e| e.to_string())
        } else {
            Ok(Vec::new())
        }
    }

    pub fn list_playlists(&self) -> Result<Vec<PlaylistSummary>, String> {
        let val = self.post_json("list_playlists", &serde_json::json!({}))?;
        if val.is_array() {
            serde_json::from_value(val).map_err(|e| e.to_string())
        } else if let Some(arr) = val.get("playlists") {
            serde_json::from_value(arr.clone()).map_err(|e| e.to_string())
        } else {
            Ok(Vec::new())
        }
    }

    pub fn get_playlist(&self, playlist_id: &str) -> Result<PlaylistDetail, String> {
        let val = self.post_json(
            "get_playlist",
            &serde_json::json!({ "playlist_id": playlist_id }),
        )?;
        if val.is_array() {
            let songs: Vec<SongItem> = serde_json::from_value(val).map_err(|e| e.to_string())?;
            Ok(PlaylistDetail {
                playlist: None,
                songs,
            })
        } else {
            serde_json::from_value(val).map_err(|e| e.to_string())
        }
    }

    pub fn play_songs(&self, video_ids: &[String], shuffle: bool) -> Result<i64, String> {
        let val = self.post_json(
            "play",
            &serde_json::json!({ "video_ids": video_ids, "shuffle": shuffle }),
        )?;
        Ok(val
            .get("queued_songs")
            .and_then(|v| v.as_i64())
            .unwrap_or(video_ids.len() as i64))
    }

    pub fn play_playlist(&self, playlist_id: &str, shuffle: bool) -> Result<i64, String> {
        let val = self.post_json(
            "play",
            &serde_json::json!({ "playlist_id": playlist_id, "shuffle": shuffle }),
        )?;
        Ok(val.get("queued_songs").and_then(|v| v.as_i64()).unwrap_or(1))
    }

    pub fn playback_control(&self, action: &str) -> Result<NowPlayingResponse, String> {
        let val = self.post_json("playback_control", &serde_json::json!({ "action": action }))?;
        serde_json::from_value(val).map_err(|e| e.to_string())
    }
}

pub fn is_unauthorized_error(err: &str) -> bool {
    err.starts_with("Metrolist HTTP 401") || err.starts_with("Metrolist HTTP 403")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread;

    #[test]
    fn test_metrolist_api_omits_origin_and_sends_bearer_token() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();

        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = [0u8; 4096];
            let n = stream.read(&mut buf).unwrap();
            let req = String::from_utf8_lossy(&buf[..n]).to_string();
            let lower = req.to_ascii_lowercase();
            assert!(
                lower.contains("authorization: bearer secret-tok-99"),
                "Missing Bearer header in: {req}"
            );
            assert!(
                !lower.contains("\r\norigin:"),
                "Must never send Origin header to Metrolist Remote API: {req}"
            );
            let body = r#"{"song":{"video_id":"vid123","title":"Evaluasi","artists":"Hindia"},"is_playing":true,"position_seconds":42,"duration_seconds":195,"queue_length":12,"queue_index":2}"#;
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            stream.write_all(resp.as_bytes()).unwrap();
        });

        let client = MetrolistClient::new(port, "secret-tok-99".to_string());
        let np = client.now_playing().expect("now_playing should succeed");
        assert!(np.is_playing);
        assert_eq!(np.queue_length, 12);
        assert_eq!(np.queue_index, 2);
        let song = np.song.expect("song present");
        assert_eq!(song.video_id, "vid123");
        assert_eq!(song.title, "Evaluasi");
        server.join().unwrap();

        assert!(is_unauthorized_error("Metrolist HTTP 401: Unauthorized"));
        assert!(!is_unauthorized_error("WinHttpSendRequest failed"));
    }
}
