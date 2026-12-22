use crate::winhttp::{http_request, url_encode};
use serde::{Deserialize, Serialize};
use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_int, c_void};
use std::path::{Path, PathBuf};
use std::ptr;
use std::thread;
use std::time::Duration;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct LyricWord {
    pub start_ms: i64,
    pub end_ms: i64,
    pub text: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct LyricLine {
    pub start_ms: i64,
    pub end_ms: i64,
    pub text: String,
    #[serde(default)]
    pub words: Vec<LyricWord>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct LyricsPayload {
    /// "synced" | "plain" | "instrumental" | "loading" | "empty"
    pub kind: String,
    pub source: String,
    pub lines: Vec<LyricLine>,
    pub plain_text: String,
}

#[derive(Deserialize)]
struct LyprioRoot {
    #[serde(default)]
    lines: Vec<LyprioLineRaw>,
}

#[derive(Deserialize)]
struct LyprioLineRaw {
    #[serde(rename = "startMs", default)]
    start_ms: i64,
    #[serde(rename = "endMs", default)]
    end_ms: i64,
    #[serde(default)]
    text: String,
    #[serde(default)]
    words: Vec<LyprioWordRaw>,
}

#[derive(Deserialize)]
struct LyprioWordRaw {
    #[serde(rename = "startMs", default)]
    start_ms: i64,
    #[serde(rename = "endMs", default)]
    end_ms: i64,
    #[serde(default)]
    text: String,
}

const SQLITE_OK: c_int = 0;
const SQLITE_ROW: c_int = 100;
const SQLITE_OPEN_READONLY: c_int = 0x0000_0001;
const SQLITE_OPEN_URI: c_int = 0x0000_0040;

#[link(name = "winsqlite3", kind = "raw-dylib")]
extern "system" {
    fn sqlite3_open_v2(
        filename: *const c_char,
        pp_db: *mut *mut c_void,
        flags: c_int,
        z_vfs: *const c_char,
    ) -> c_int;
    fn sqlite3_busy_timeout(db: *mut c_void, ms: c_int) -> c_int;
    fn sqlite3_prepare_v2(
        db: *mut c_void,
        z_sql: *const c_char,
        n_byte: c_int,
        pp_stmt: *mut *mut c_void,
        pz_tail: *mut *const c_char,
    ) -> c_int;
    fn sqlite3_bind_text(
        stmt: *mut c_void,
        index: c_int,
        val: *const c_char,
        n: c_int,
        destructor: *const c_void,
    ) -> c_int;
    fn sqlite3_step(stmt: *mut c_void) -> c_int;
    fn sqlite3_column_text(stmt: *mut c_void, i_col: c_int) -> *const c_char;
    fn sqlite3_column_int64(stmt: *mut c_void, i_col: c_int) -> i64;
    fn sqlite3_finalize(stmt: *mut c_void) -> c_int;
    fn sqlite3_close_v2(db: *mut c_void) -> c_int;
}

pub fn default_metrolist_db_path() -> Option<PathBuf> {
    let home = std::env::var_os("USERPROFILE")?;
    Some(
        PathBuf::from(home)
            .join(".local")
            .join("share")
            .join("metrolist")
            .join("metrolist.db"),
    )
}

fn strip_inline_lrc_word_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'<' {
            if let Some(rel_end) = s[i..].find('>') {
                let inside = &s[i + 1..i + rel_end];
                if inside.contains(':')
                    && inside
                        .chars()
                        .all(|c| c.is_ascii_digit() || c == ':' || c == '.')
                {
                    i += rel_end + 1;
                    continue;
                }
            }
        }
        let ch = s[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn parse_lrc_tag_ms(tag: &str) -> Option<i64> {
    let colon = tag.find(':')?;
    let mins: i64 = tag[..colon].parse().ok()?;
    let rest = &tag[colon + 1..];
    let (secs, frac_ms) = if let Some(sep) = rest.find(['.', ':']) {
        let s: i64 = rest[..sep].parse().ok()?;
        let frac = &rest[sep + 1..];
        if !frac.chars().all(|c| c.is_ascii_digit()) {
            return None;
        }
        let ms = match frac.len() {
            0 => 0,
            1 => frac.parse::<i64>().ok()? * 100,
            2 => frac.parse::<i64>().ok()? * 10,
            _ => frac[..3].parse::<i64>().ok()?,
        };
        (s, ms)
    } else {
        (rest.parse::<i64>().ok()?, 0)
    };
    Some(mins * 60_000 + secs * 1_000 + frac_ms)
}

fn parse_lrc_lines(raw: &str, total_offset_ms: i64) -> Vec<LyricLine> {
    let mut entries: Vec<(i64, String)> = Vec::new();
    for raw_line in raw.lines() {
        let mut s = raw_line.trim();
        let mut timestamps = Vec::new();
        while let Some(rest) = s.strip_prefix('[') {
            let Some(close) = rest.find(']') else {
                break;
            };
            let inside = &rest[..close];
            if let Some(ms) = parse_lrc_tag_ms(inside) {
                timestamps.push((ms + total_offset_ms).max(0));
                s = &rest[close + 1..];
            } else {
                break;
            }
        }
        if timestamps.is_empty() {
            continue;
        }
        let clean = strip_inline_lrc_word_tags(s.trim());
        if clean.is_empty() {
            continue;
        }
        for ts in timestamps {
            entries.push((ts, clean.clone()));
        }
    }

    entries.sort_by_key(|(ts, _)| *ts);
    let mut lines = Vec::with_capacity(entries.len());
    for (idx, (start_ms, text)) in entries.iter().enumerate() {
        let end_ms = entries
            .get(idx + 1)
            .map(|(next_ts, _)| (*next_ts).max(*start_ms + 400))
            .unwrap_or(*start_ms + 5_000);
        lines.push(LyricLine {
            start_ms: *start_ms,
            end_ms,
            text: text.clone(),
            words: Vec::new(),
        });
    }
    lines
}

pub fn parse_lyrics_record(raw: &str, total_offset_ms: i64, source_label: &str) -> LyricsPayload {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.eq_ignore_ascii_case("LYRICS_NOT_FOUND_V2")
        || trimmed.eq_ignore_ascii_case("LYRICS_NOT_FOUND")
    {
        return LyricsPayload {
            kind: "empty".to_string(),
            source: source_label.to_string(),
            lines: Vec::new(),
            plain_text: String::new(),
        };
    }

    if trimmed.starts_with('{') {
        if let Ok(root) = serde_json::from_str::<LyprioRoot>(trimmed) {
            let mut lines: Vec<LyricLine> = root
                .lines
                .into_iter()
                .filter_map(|l| {
                    let txt = l.text.trim().to_string();
                    if txt.is_empty() && l.words.is_empty() {
                        return None;
                    }
                    let start_ms = (l.start_ms + total_offset_ms).max(0);
                    let end_ms = (l.end_ms + total_offset_ms).max(start_ms + 250);
                    let words: Vec<LyricWord> = l
                        .words
                        .into_iter()
                        .map(|w| {
                            let ws = (w.start_ms + total_offset_ms).max(0);
                            let we = (w.end_ms + total_offset_ms).max(ws);
                            LyricWord {
                                start_ms: ws,
                                end_ms: we,
                                text: w.text,
                            }
                        })
                        .collect();
                    let final_text = if txt.is_empty() {
                        words.iter().map(|w| w.text.as_str()).collect::<String>().trim().to_string()
                    } else {
                        txt
                    };
                    if final_text.is_empty() {
                        return None;
                    }
                    Some(LyricLine {
                        start_ms,
                        end_ms,
                        text: final_text,
                        words,
                    })
                })
                .collect();
            lines.sort_by_key(|l| l.start_ms);
            if !lines.is_empty() {
                return LyricsPayload {
                    kind: "synced".to_string(),
                    source: source_label.to_string(),
                    lines,
                    plain_text: String::new(),
                };
            }
        }
    }

    let lrc_lines = parse_lrc_lines(trimmed, total_offset_ms);
    if !lrc_lines.is_empty() {
        return LyricsPayload {
            kind: "synced".to_string(),
            source: source_label.to_string(),
            lines: lrc_lines,
            plain_text: String::new(),
        };
    }

    LyricsPayload {
        kind: "plain".to_string(),
        source: source_label.to_string(),
        lines: Vec::new(),
        plain_text: trimmed.to_string(),
    }
}

fn path_to_sqlite_ro_uri(db_path: &Path) -> String {
    let forward = db_path.to_string_lossy().replace('\\', "/");
    let encoded = forward.replace(' ', "%20").replace('#', "%23").replace('?', "%3F");
    if encoded.starts_with('/') {
        format!("file://{encoded}?mode=ro")
    } else {
        format!("file:///{encoded}?mode=ro")
    }
}

pub fn should_upgrade_lyrics(current_kind: &str, candidate_kind: &str) -> bool {
    if candidate_kind == "empty" || candidate_kind.is_empty() {
        return false;
    }
    if current_kind == "synced" && candidate_kind != "synced" {
        return false;
    }
    true
}

pub fn query_metrolist_db_lyrics(
    db_path: &Path,
    video_id: &str,
    title: &str,
    artist: &str,
) -> Option<LyricsPayload> {
    if !db_path.is_file() {
        return None;
    }
    let uri = CString::new(path_to_sqlite_ro_uri(db_path)).ok()?;

    unsafe {
        let mut db: *mut c_void = ptr::null_mut();
        if sqlite3_open_v2(
            uri.as_ptr(),
            &mut db,
            SQLITE_OPEN_READONLY | SQLITE_OPEN_URI,
            ptr::null(),
        ) != SQLITE_OK
        {
            if !db.is_null() {
                sqlite3_close_v2(db);
            }
            return None;
        }
        sqlite3_busy_timeout(db, 600);

        struct DbGuard(*mut c_void);
        impl Drop for DbGuard {
            fn drop(&mut self) {
                unsafe {
                    sqlite3_close_v2(self.0);
                }
            }
        }
        let _guard = DbGuard(db);

        let run_query = |sql: &str, params: &[&str]| -> Option<(String, String, i64)> {
            if params.is_empty() || params[0].trim().is_empty() {
                return None;
            }
            let c_sql = CString::new(sql).ok()?;
            let mut stmt: *mut c_void = ptr::null_mut();
            if sqlite3_prepare_v2(db, c_sql.as_ptr(), -1, &mut stmt, ptr::null_mut()) != SQLITE_OK {
                return None;
            }
            for (i, p) in params.iter().enumerate() {
                let Ok(cp) = CString::new(p.trim()) else {
                    sqlite3_finalize(stmt);
                    return None;
                };
                sqlite3_bind_text(stmt, (i + 1) as c_int, cp.as_ptr(), -1, (-1isize) as *const c_void);
            }
            let mut row = None;
            if sqlite3_step(stmt) == SQLITE_ROW {
                let txt_ptr = sqlite3_column_text(stmt, 0);
                let prov_ptr = sqlite3_column_text(stmt, 1);
                let offset = sqlite3_column_int64(stmt, 2);
                if !txt_ptr.is_null() {
                    let raw_lyrics = CStr::from_ptr(txt_ptr).to_string_lossy().into_owned();
                    let provider = if prov_ptr.is_null() {
                        "Metrolist".to_string()
                    } else {
                        CStr::from_ptr(prov_ptr).to_string_lossy().into_owned()
                    };
                    row = Some((raw_lyrics, provider, offset));
                }
            }
            sqlite3_finalize(stmt);
            row
        };

        let hit = if !video_id.trim().is_empty() {
            run_query(
                "SELECT COALESCE(NULLIF(l.userLyrics, ''), l.lyrics), l.provider, l.offsetMs + COALESCE(s.lyricsOffset, 0)
                 FROM lyrics l
                 LEFT JOIN song s ON s.id = l.id
                 WHERE l.id = ?1
                   AND l.lyrics NOT IN ('', 'LYRICS_NOT_FOUND_V2', 'LYRICS_NOT_FOUND')
                 LIMIT 1",
                &[video_id],
            )?
        } else {
            let by_artist = if !artist.trim().is_empty() {
                run_query(
                    "SELECT COALESCE(NULLIF(l.userLyrics, ''), l.lyrics), l.provider, l.offsetMs + COALESCE(s.lyricsOffset, 0)
                     FROM lyrics l
                     JOIN song s ON s.id = l.id
                     WHERE LOWER(s.title) = LOWER(?1)
                       AND l.lyrics NOT IN ('', 'LYRICS_NOT_FOUND_V2', 'LYRICS_NOT_FOUND')
                       AND EXISTS (
                           SELECT 1 FROM song_artist_map sam
                           JOIN artist a ON a.id = sam.artistId
                           WHERE sam.songId = s.id
                             AND (INSTR(LOWER(?2), LOWER(a.name)) > 0 OR INSTR(LOWER(a.name), LOWER(?2)) > 0)
                       )
                     LIMIT 1",
                    &[title, artist],
                )
            } else {
                None
            };
            by_artist.or_else(|| {
                run_query(
                    "SELECT COALESCE(NULLIF(l.userLyrics, ''), l.lyrics), l.provider, l.offsetMs + COALESCE(s.lyricsOffset, 0)
                     FROM lyrics l
                     JOIN song s ON s.id = l.id
                     WHERE LOWER(s.title) = LOWER(?1)
                       AND l.lyrics NOT IN ('', 'LYRICS_NOT_FOUND_V2', 'LYRICS_NOT_FOUND')
                     LIMIT 1",
                    &[title],
                )
            })?
        };

        let label = format!("Metrolist DB ({})", hit.1);
        let parsed = parse_lyrics_record(&hit.0, hit.2, &label);
        if parsed.kind == "empty" {
            None
        } else {
            Some(parsed)
        }
    }
}

#[derive(Deserialize)]
struct LrcLibItem {
    #[serde(default)]
    instrumental: bool,
    #[serde(rename = "syncedLyrics", default)]
    synced_lyrics: Option<String>,
    #[serde(rename = "plainLyrics", default)]
    plain_lyrics: Option<String>,
}

fn lrclib_item_to_payload(item: &LrcLibItem) -> Option<LyricsPayload> {
    if item.instrumental {
        return Some(LyricsPayload {
            kind: "instrumental".to_string(),
            source: "LRCLIB".to_string(),
            lines: Vec::new(),
            plain_text: String::new(),
        });
    }
    if let Some(synced) = item.synced_lyrics.as_deref() {
        let p = parse_lyrics_record(synced, 0, "LRCLIB");
        if p.kind == "synced" {
            return Some(p);
        }
    }
    if let Some(plain) = item.plain_lyrics.as_deref() {
        let p = parse_lyrics_record(plain, 0, "LRCLIB");
        if p.kind == "plain" {
            return Some(p);
        }
    }
    None
}

pub fn fetch_lrclib_with_retry(
    title: &str,
    artist: &str,
    duration_sec: i64,
) -> Option<LyricsPayload> {
    let clean_title = title.trim();
    if clean_title.is_empty() {
        return None;
    }
    let clean_artist = artist.trim();
    let backoffs = [0u64, 1100, 2200];

    for (attempt, &delay_ms) in backoffs.iter().enumerate() {
        if delay_ms > 0 {
            thread::sleep(Duration::from_millis(delay_ms));
        }

        if !clean_artist.is_empty() {
            let mut get_url = format!(
                "https://lrclib.net/api/get?track_name={}&artist_name={}",
                url_encode(clean_title),
                url_encode(clean_artist)
            );
            if duration_sec > 0 {
                get_url.push_str(&format!("&duration={duration_sec}"));
            }
            if let Ok(resp) = http_request("GET", &get_url, &[("Accept", "application/json")], None, 4000) {
                if resp.status == 200 {
                    if let Ok(item) = serde_json::from_str::<LrcLibItem>(&resp.body) {
                        if let Some(p) = lrclib_item_to_payload(&item) {
                            return Some(p);
                        }
                    }
                }
            }
        }

        let search_url = if clean_artist.is_empty() {
            format!(
                "https://lrclib.net/api/search?track_name={}",
                url_encode(clean_title)
            )
        } else {
            format!(
                "https://lrclib.net/api/search?track_name={}&artist_name={}",
                url_encode(clean_title),
                url_encode(clean_artist)
            )
        };

        match http_request("GET", &search_url, &[("Accept", "application/json")], None, 4500) {
            Ok(resp) if resp.status == 200 => {
                if let Ok(items) = serde_json::from_str::<Vec<LrcLibItem>>(&resp.body) {
                    if let Some(synced) = items
                        .iter()
                        .filter_map(lrclib_item_to_payload)
                        .find(|p| p.kind == "synced")
                    {
                        return Some(synced);
                    }
                    if let Some(any_hit) = items.iter().find_map(lrclib_item_to_payload) {
                        return Some(any_hit);
                    }
                }
                // 200 OK with empty results means LRCLIB genuinely has no entry; no need for further network retries
                if attempt >= 1 {
                    break;
                }
            }
            _ => continue,
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::CString;
    use std::os::raw::{c_char, c_int, c_void};
    use std::ptr;

    #[link(name = "winsqlite3", kind = "raw-dylib")]
    extern "system" {
        fn sqlite3_open(filename: *const c_char, pp_db: *mut *mut c_void) -> c_int;
        fn sqlite3_exec(
            db: *mut c_void,
            sql: *const c_char,
            callback: *const c_void,
            arg: *mut c_void,
            errmsg: *mut *mut c_char,
        ) -> c_int;
        fn sqlite3_close(db: *mut c_void) -> c_int;
    }

    #[test]
    fn test_lyrics_parses_lyprio_lrc_offsets_and_ignores_not_found_sentinel() {
        let sentinel = parse_lyrics_record("LYRICS_NOT_FOUND_V2", 0, "Metrolist DB");
        assert_eq!(sentinel.kind, "empty");
        assert!(sentinel.lines.is_empty());
        assert!(sentinel.plain_text.is_empty());

        let lyprio_json = r#"{"agents":{},"lines":[{"agent":"v1","startMs":200,"endMs":1500,"part":0,"text":"Aku yang dipaksa","words":[{"startMs":200,"endMs":600,"text":"Aku "},{"startMs":600,"endMs":1500,"text":"yang dipaksa"}]}]}"#;
        let lyprio = parse_lyrics_record(lyprio_json, -500, "Metrolist DB");
        assert_eq!(lyprio.kind, "synced");
        assert_eq!(lyprio.lines.len(), 1);
        assert_eq!(lyprio.lines[0].start_ms, 0);
        assert_eq!(lyprio.lines[0].end_ms, 1000);
        assert_eq!(lyprio.lines[0].text, "Aku yang dipaksa");
        assert_eq!(lyprio.lines[0].words.len(), 2);
        assert_eq!(lyprio.lines[0].words[1].start_ms, 100);

        let lrc = "[00:10.250] <00:10.25>Secukupnya <00:11.00>saja\n[00:14.05]Baris kedua";
        let parsed_lrc = parse_lyrics_record(lrc, 100, "LRCLIB");
        assert_eq!(parsed_lrc.kind, "synced");
        assert_eq!(parsed_lrc.lines.len(), 2);
        assert_eq!(parsed_lrc.lines[0].start_ms, 10_350);
        assert_eq!(parsed_lrc.lines[0].text, "Secukupnya saja");
        assert_eq!(parsed_lrc.lines[1].start_ms, 14_150);

        let db_file = std::env::temp_dir().join(format!(
            "test_metrolist_lyrics_{}.db",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&db_file);
        unsafe {
            let mut db: *mut c_void = ptr::null_mut();
            let c_path = CString::new(db_file.to_string_lossy().as_bytes()).unwrap();
            assert_eq!(sqlite3_open(c_path.as_ptr(), &mut db), 0);
            let setup_sql = CString::new(
                "CREATE TABLE song (id TEXT PRIMARY KEY, title TEXT, lyricsOffset INTEGER NOT NULL DEFAULT 0);
                 CREATE TABLE lyrics (id TEXT PRIMARY KEY, lyrics TEXT NOT NULL, provider TEXT NOT NULL DEFAULT 'Unknown', offsetMs INTEGER NOT NULL DEFAULT 0, userLyrics TEXT);
                 INSERT INTO song (id, title, lyricsOffset) VALUES ('yt_abc', 'Secukupnya', 50);
                 INSERT INTO lyrics (id, lyrics, provider, offsetMs, userLyrics) VALUES ('yt_abc', '[00:05.00]Kapan terakhir kali', 'Lyprio', 150, NULL);
                 INSERT INTO song (id, title, lyricsOffset) VALUES ('yt_miss', 'NoLyricSong', 0);
                 INSERT INTO lyrics (id, lyrics, provider, offsetMs, userLyrics) VALUES ('yt_miss', 'LYRICS_NOT_FOUND_V2', 'Unknown', 0, NULL);",
            )
            .unwrap();
            assert_eq!(
                sqlite3_exec(
                    db,
                    setup_sql.as_ptr(),
                    ptr::null(),
                    ptr::null_mut(),
                    ptr::null_mut()
                ),
                0
            );
            sqlite3_close(db);
        }

        let hit = query_metrolist_db_lyrics(&db_file, "yt_abc", "Secukupnya", "Hindia")
            .expect("Expected lyrics row from sqlite");
        assert_eq!(hit.kind, "synced");
        assert_eq!(hit.lines[0].start_ms, 5_200);
        assert_eq!(hit.lines[0].text, "Kapan terakhir kali");

        assert!(query_metrolist_db_lyrics(&db_file, "yt_miss", "NoLyricSong", "Artist").is_none());

        let _ = std::fs::remove_file(&db_file);
    }

    #[test]
    fn test_title_fallback_respects_artist_in_metrolist_db() {
        let db_file = std::env::temp_dir().join(format!(
            "test_metrolist_artist_lyrics_{}.db",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&db_file);
        unsafe {
            let mut db: *mut c_void = ptr::null_mut();
            let c_path = CString::new(db_file.to_string_lossy().as_bytes()).unwrap();
            assert_eq!(sqlite3_open(c_path.as_ptr(), &mut db), 0);
            let setup_sql = CString::new(
                "CREATE TABLE song (id TEXT PRIMARY KEY, title TEXT, lyricsOffset INTEGER NOT NULL DEFAULT 0);
                 CREATE TABLE artist (id TEXT PRIMARY KEY, name TEXT NOT NULL);
                 CREATE TABLE song_artist_map (songId TEXT NOT NULL, artistId TEXT NOT NULL, position INTEGER NOT NULL);
                 CREATE TABLE lyrics (id TEXT PRIMARY KEY, lyrics TEXT NOT NULL, provider TEXT NOT NULL DEFAULT 'Unknown', offsetMs INTEGER NOT NULL DEFAULT 0, userLyrics TEXT);
                 INSERT INTO song VALUES ('s_wrong', 'Evaluasi', 0);
                 INSERT INTO artist VALUES ('a_wrong', 'Other Band');
                 INSERT INTO song_artist_map VALUES ('s_wrong', 'a_wrong', 0);
                 INSERT INTO lyrics VALUES ('s_wrong', '[00:01.00]Wrong artist lyrics', 'Lyprio', 0, NULL);
                 INSERT INTO song VALUES ('s_right', 'Evaluasi', 0);
                 INSERT INTO artist VALUES ('a_right', 'Hindia');
                 INSERT INTO song_artist_map VALUES ('s_right', 'a_right', 0);
                 INSERT INTO lyrics VALUES ('s_right', '[00:02.00]Bilas muka gosok gigi', 'Lyprio', 0, NULL);",
            )
            .unwrap();
            assert_eq!(
                sqlite3_exec(db, setup_sql.as_ptr(), ptr::null(), ptr::null_mut(), ptr::null_mut()),
                0
            );
            sqlite3_close(db);
        }

        // Empty video_id fallback must pick Hindia's "Evaluasi", NOT "Other Band"'s!
        let hit = query_metrolist_db_lyrics(&db_file, "", "Evaluasi", "Hindia")
            .expect("Expected Hindia lyrics");
        assert_eq!(hit.lines[0].text, "Bilas muka gosok gigi");

        let _ = std::fs::remove_file(&db_file);
    }
}
