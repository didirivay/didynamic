# Native Rust Dynamic Island for Metrolist & Antigravity (v2) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Build and deploy a lightweight native Rust + WebView2 Dynamic Island (`island\metrolist-dynamic-island.exe`) with zero-login DPAPI Metrolist auto-pairing, strictly Metrolist-only SMTC & per-PID WASAPI audio visualizer, 4-edge screen placement (`Atas`, `Bawah`, `Kiri`, `Kanan`), instant `metrolist.db` (`Lyprio` + LRC) synced lyrics with automatic background convergence, and full interactive Antigravity live chat & session control.

**Architecture:** Compile a zero-C-dependency Rust crate (`rust-island\`) targeting `x86_64-pc-windows-gnullvm` via portable `llvm-mingw` UCRT + `rustup`, linking Windows 11's built-in `winsqlite3.dll` (`raw-dylib`), SChannel TLS (`ureq` + `native-tls`), Win32/WinRT (`windows`), and system WebView2 (`tao` + `wry` + `tray-icon`). Embed a single-bundle accessible ES-module UI (`ui\index.html`, `ui\styles.css`, `ui\app.js`) communicating over `wry` IPC, and update `island-sync\metrolist-island-sync.exe` so the Island automatically runs whenever either `Metrolist.exe` or `Antigravity.exe` is active.

**Tech Stack:** Rust stable (`x86_64-pc-windows-gnullvm`), portable `llvm-mingw-20261215-ucrt-x86_64`, `tao` + `wry` + `tray-icon`, `windows` crate (DPAPI, SMTC, Core Audio WASAPI, Win32 HWND), `winsqlite3.dll` (`raw-dylib` FFI), `ureq` (`native-tls` / Windows SChannel), `sha2`, `base64`, C# 5 (`csc.exe /target:winexe`), Node.js v24 `node:test`.

**Spec:** `c:\Users\didi\AppData\Local\Programs\Metrolist\docs\superpowers\specs\2026-12-19-rust-metrolist-antigravity-island-design.md`

## Global Constraints

- Never modify files inside `C:\Users\didi\AppData\Local\Programs\Metrolist\app\` or `manager\`, and never initialize Git in `C:\Users\didi\AppData\Local\Programs\Metrolist`.
- Do not install Visual Studio C++ Build Tools or Electron; store portable `llvm-mingw` + `cargo`/`rustup` under `C:\Users\didi\AppData\Local\Programs\Metrolist\.toolchains\` so the system stays clean and self-contained.
- `metrolist-dynamic-island.exe` and `metrolist-island-sync.exe` MUST compile as Windows GUI subsystem (`#![cfg_attr(not(test), windows_subsystem = "windows")]` / `/target:winexe`), and every child process (`language_server.exe agentapi`, `Metrolist.exe`) MUST spawn with `CREATE_NO_WINDOW` (`0x08000000`).
- Before writing `C:\Users\didi\.config\metrolist\settings.properties` or `C:\Users\didi\.local\state\metrolist\secrets.properties`, create `.island.bak` backups (if not already present), ensure `Metrolist.exe` is not running during the file write so its JVM/native shutdown hook cannot overwrite the paired client token, preserve every existing Java `.properties` key/value losslessly, and write atomically via `MoveFileExW`.
- Media state and audio visualizer levels MUST come strictly from `Metrolist.exe` (`SourceAppUserModelId` containing `"metrolist"` case-insensitive; WASAPI `IAudioSessionControl2::GetProcessId()` matching `Metrolist.exe` PIDs). Never display or play YouTube Shorts / browser SMTC sessions.
- Antigravity `csrfToken` from `C:\Users\didi\.gemini\antigravity\daemon\hub_*.json` MUST remain strictly inside Rust; use only documented `ConversationService` Connect HTTP+JSON endpoints and `language_server.exe agentapi send-message --title="Dynamic Island" <conversationId> <text>` (never `--as-user` or undocumented internal RPCs).
- UI copy and HTML/CSS/JS MUST obey `antislop` Hard Gates: zero em-dashes (`—`) in UI text, WCAG AA contrast >= 4.5:1 for normal text (>= 3:1 large text), visible `:focus-visible`, `cursor: pointer` on enabled controls, `prefers-reduced-motion: reduce`, real data only (no fake stats/placeholders), and explicit loading/empty/error states.

## Review Focus

1. **Java `.properties` cookie & Unicode round-trip integrity during DPAPI auto-pairing:** `secrets.properties` stores `innerTubeCookie` (containing `=`, `:`, `;`, `/`, `\`) and Unicode account names; parsing + updating `remoteApiClients` + serializing must preserve every existing property byte-accurately without truncating values at `=`/`:` or mangling `\uXXXX` escapes (pinned in Task 2 `java_props` + `metrolist_pair` tests).
2. **Lyrics `"LYRICS_NOT_FOUND_V2"` sentinel, `Lyprio` JSON offsets, and inline LRC tags:** `metrolist.db` stores `"LYRICS_NOT_FOUND_V2"` when Metrolist has not found lyrics yet, `Lyprio` JSON (`lines[].startMs`/`endMs`/`text`/`words`) with `lyrics.offsetMs + song.lyricsOffset`, and LRC with `<mm:ss.xx>` inline tags; parser must treat `"LYRICS_NOT_FOUND_V2"` as empty/pending (triggering background polling + silent `lrclib.net` retry rather than showing `"LYRICS_NOT_FOUND_V2"` on screen) and clamp negative shifted timestamps to `0` (pinned in Task 2 `lyrics` tests).
3. **Stale `hub_*.json` files & noisy `transcript.jsonl` wrappers in Antigravity module:** `daemon\` may contain dead `hub_*.json` files from previous sessions, `USER_INPUT` turns wrap text in `<USER_REQUEST>...</USER_REQUEST>` + `<ADDITIONAL_METADATA>`, and Island-sent replies arrive as `SYSTEM_MESSAGE` (`title="Dynamic Island"` / `[Dynamic Island]`). Discovery must pick only a live `language_server.exe` PID, and `ag_thread` must display clean user turns + Island-sent replies while ignoring internal subagent system notifications (pinned in Task 3 `antigravity` tests).
4. **4-Edge (`Top`, `Bottom`, `Left`, `Right`) geometry & click-through clamping above taskbar:** `Bottom` must anchor to `work_area.bottom - canvas_h` (never hidden under taskbar), `Left`/`Right` must place vertical pill hit-rects within the overlay canvas, and cursor positions outside `hit_rect` padded by 6 px must return `transparent = true` so desktop clicks never get blocked (pinned in Task 4 `window` tests).
5. **Lifecycle cutover from v1 `dynamic-island.exe` to v2 `metrolist-dynamic-island.exe` across both Metrolist and Antigravity:** `metrolist-island-sync.exe` must keep the v2 Island running when *either* `Metrolist` *or* `Antigravity` is running, shut it down cleanly 2.5s after *both* close, and stop any leftover v1 `dynamic-island.exe` during cutover (pinned in Task 5 `test-sync.mjs` & `test-install.mjs`).

---

### Task 1: Bootstrap Portable `llvm-mingw` + `rustup` (`x86_64-pc-windows-gnullvm`) & `rust-island` Crate Skeleton

**Files:**
- Create: `C:\Users\didi\AppData\Local\Programs\Metrolist\.toolchains\env.ps1`
- Create: `C:\Users\didi\AppData\Local\Programs\Metrolist\rust-island\Cargo.toml`
- Create: `C:\Users\didi\AppData\Local\Programs\Metrolist\rust-island\build.rs`
- Create: `C:\Users\didi\AppData\Local\Programs\Metrolist\rust-island\src\lib.rs`
- Create: `C:\Users\didi\AppData\Local\Programs\Metrolist\rust-island\src\main.rs`

**Interfaces:**
- Consumes: `https://github.com/mstorsjo/llvm-mingw/releases/download/20261215/llvm-mingw-20261215-ucrt-x86_64.zip` and `https://win.rustup.rs/x86_64`
- Produces: `.toolchains\env.ps1` helper setting `RUSTUP_HOME`, `CARGO_HOME`, and `PATH` (`llvm-mingw\bin` + `cargo\bin`), plus compiling `rust-island` crate with `build.rs` copying `x64\WebView2Loader.dll` into `C:\Users\didi\AppData\Local\Programs\Metrolist\island\WebView2Loader.dll`.

- [ ] **Step 1: Verify Rust toolchain is not yet present (RED)**

Run: `if (Test-Path 'C:\Users\didi\AppData\Local\Programs\Metrolist\.toolchains\cargo\bin\cargo.exe') { 'PRESENT' } else { throw 'MISSING_TOOLCHAIN' }`
Expected: FAIL with `MISSING_TOOLCHAIN`

- [ ] **Step 2: Install portable `llvm-mingw` UCRT + `rustup` (`stable-x86_64-pc-windows-gnullvm`, `--profile minimal`) under `.toolchains\`**

Download and unpack `llvm-mingw-20261215-ucrt-x86_64.zip` into `.toolchains\llvm-mingw`, install `rustup-init.exe -y --no-modify-path --default-host x86_64-pc-windows-gnullvm --default-toolchain stable --profile minimal` with `RUSTUP_HOME=.toolchains\rustup` and `CARGO_HOME=.toolchains\cargo`, and write `.toolchains\env.ps1`.

- [ ] **Step 3: Create `rust-island\Cargo.toml`, `build.rs`, `src\lib.rs`, and `src\main.rs` with toolchain smoke test**

Configure `Cargo.toml` with pure-Rust Windows crates (`tao`, `wry`, `tray-icon`, `windows`, `ureq` with `native-tls` + `json`, `serde`, `serde_json`, `sha2`, `base64`), `build.rs` locating `x64\WebView2Loader.dll` in `OUT_DIR`'s sibling build directories and copying it to `..\island\WebView2Loader.dll`, and `#[test] fn toolchain_winsqlite3_and_dpapi_smoke()` in `src\lib.rs`.

- [ ] **Step 4: Run `cargo test` to verify toolchain, `winsqlite3.dll` `raw-dylib`, and `WebView2Loader.dll` copy (GREEN)**

Run: `. 'C:\Users\didi\AppData\Local\Programs\Metrolist\.toolchains\env.ps1'; cargo test --manifest-path 'C:\Users\didi\AppData\Local\Programs\Metrolist\rust-island\Cargo.toml'`
Expected: PASS (`toolchain_winsqlite3_and_dpapi_smoke ... ok` and `island\WebView2Loader.dll` exists)

---

### Task 2: Metrolist Zero-Login DPAPI Pairing, Remote API Client, Metrolist-Only SMTC/WASAPI, and `metrolist.db` Lyrics Engine

**Files:**
- Create: `C:\Users\didi\AppData\Local\Programs\Metrolist\rust-island\src\java_props.rs`
- Create: `C:\Users\didi\AppData\Local\Programs\Metrolist\rust-island\src\metrolist_pair.rs`
- Create: `C:\Users\didi\AppData\Local\Programs\Metrolist\rust-island\src\metrolist_api.rs`
- Create: `C:\Users\didi\AppData\Local\Programs\Metrolist\rust-island\src\smtc_audio.rs`
- Create: `C:\Users\didi\AppData\Local\Programs\Metrolist\rust-island\src\lyrics.rs`
- Modify: `C:\Users\didi\AppData\Local\Programs\Metrolist\rust-island\src\lib.rs`

**Interfaces:**
- Consumes: Win32 `CryptProtectData`/`CryptUnprotectData` (`windows`), WinRT `GlobalSystemMediaTransportControlsSessionManager`, Core Audio `IMMDeviceEnumerator`/`IAudioSessionManager2`/`IAudioMeterInformation`/`ISimpleAudioVolume`, `winsqlite3.dll` (`raw-dylib`), `ureq`.
- Produces:
  - `java_props::JavaProps::{parse, get, set, to_properties_string}`
  - `metrolist_pair::{dpapi_encrypt, dpapi_decrypt, patch_pairing_files, ensure_paired, PairingState}`
  - `metrolist_api::MetrolistClient::{new, now_playing, search_songs, list_playlists, get_playlist, play_songs, play_playlist, playback_control}`
  - `smtc_audio::{is_metrolist_aumid, poll_metrolist_media, metrolist_peak_and_volume, set_metrolist_volume, control_smtc, focus_metrolist, MediaSnapshot}`
  - `lyrics::{parse_lyrics_record, query_metrolist_db_lyrics, resolve_track_lyrics, LyricsPayload, LyricLine, LyricWord}`

- [ ] **Step 1: Write failing unit tests for `java_props`, DPAPI pairing, AUMID filtering, `metrolist.db` SQLite + `Lyprio`/LRC parsing, and Remote API client (RED)**

Add unit tests covering:
- `test_java_props_roundtrips_cookies_and_unicode` (`innerTubeCookie` containing `=`, `:`, `;`, `\`, Unicode `accountName`, updating `remoteApiEnabled=true` & `remoteApiClients` JSON)
- `test_dpapi_metrolist_entropy_roundtrip_and_client_injection` (encrypt/decrypt with `b"MetrolistDesktopSecretsV1"`, `.island.bak` creation, SHA-256 token hash matching `ApiClientStore.kt`, replacing stale `"Dynamic Island"` entry while keeping user's other API clients & cookies intact)
- `test_is_metrolist_aumid_rejects_browsers_and_other_players` (`"Metrolist.Desktop"` / `"com.metrolist.app"` -> `true`; `"chrome.exe"` / `"MSEdge"` / `"Spotify.exe"` -> `false`)
- `test_lyrics_parses_lyprio_lrc_offsets_and_ignores_not_found_sentinel` (`Lyprio` JSON with word & line timestamps + positive/negative `offsetMs`, `[mm:ss.xxx]` + `<mm:ss.xx>` LRC, `"LYRICS_NOT_FOUND_V2"` treated as `Empty`, and read-only SQLite query against a real temporary SQLite DB via `winsqlite3.dll`)
- `test_metrolist_api_omits_origin_and_sends_bearer_token` (local `TcpListener` verifying `Authorization: Bearer <tok>`, absence of `Origin` header, and `now_playing` / `search_songs` / `play` JSON parsing)

- [ ] **Step 2: Run `cargo test` to verify RED failures**

Run: `. 'C:\Users\didi\AppData\Local\Programs\Metrolist\.toolchains\env.ps1'; cargo test --manifest-path 'C:\Users\didi\AppData\Local\Programs\Metrolist\rust-island\Cargo.toml'`
Expected: FAIL (unimplemented module functions / assertion failures)

- [ ] **Step 3: Implement `java_props.rs`, `metrolist_pair.rs`, `metrolist_api.rs`, `smtc_audio.rs`, and `lyrics.rs`**

Implement lossless `.properties` codec, DPAPI pairing + safe graceful `Metrolist.exe` close-patch-relaunch (`WM_CLOSE` -> wait exit -> atomic `MoveFileExW` -> relaunch `app\Metrolist.exe`), shared-timeout `MetrolistClient`, strict `is_metrolist_aumid` SMTC + per-PID WASAPI `IAudioMeterInformation` peak meter & `ISimpleAudioVolume`, and `winsqlite3.dll` read-only `metrolist.db` reader with 8 × 800 ms background polling + 3-attempt silent `lrclib.net` convergence.

- [ ] **Step 4: Run `cargo test` to verify all Task 2 tests pass (GREEN)**

Run: `. 'C:\Users\didi\AppData\Local\Programs\Metrolist\.toolchains\env.ps1'; cargo test --manifest-path 'C:\Users\didi\AppData\Local\Programs\Metrolist\rust-island\Cargo.toml'`
Expected: PASS (0 failures)

---

### Task 3: Interactive Antigravity Live Chat & Daemon Discovery Module (`src/antigravity.rs`)

**Files:**
- Create: `C:\Users\didi\AppData\Local\Programs\Metrolist\rust-island\src\antigravity.rs`
- Modify: `C:\Users\didi\AppData\Local\Programs\Metrolist\rust-island\src\lib.rs`

**Interfaces:**
- Consumes: `C:\Users\didi\.gemini\antigravity\daemon\hub_*.json`, `ConversationService` (`ListConversations`, `CreateConversation`), `C:\Users\didi\.gemini\antigravity\brain\<id>\.system_generated\logs\transcript.jsonl`, `"C:\Users\didi\AppData\Local\Programs\antigravity\resources\bin\language_server.exe" agentapi send-message --title="Dynamic Island"`.
- Produces:
  - `antigravity::{select_live_hub, list_conversations_and_stats, read_conversation_thread, send_reply, create_conversation, focus_antigravity, AgOverview, AgSessionSummary, AgThread, AgMessage}`

- [ ] **Step 1: Write failing unit tests for live `hub_*.json` selection, `transcript.jsonl` message extraction, token aggregation, and `ConversationService` HTTP calls (RED)**

Add unit tests covering:
- `test_selects_only_live_language_server_hub` (ignores dead PIDs and PIDs whose process name is not `language_server.exe`, picks newest live hub)
- `test_transcript_extracts_clean_user_island_and_assistant_turns` (strips `<USER_REQUEST>` and `<ADDITIONAL_METADATA>` from `USER_INPUT`, renders `[Message] ... Dynamic Island` `SYSTEM_MESSAGE` turns as user bubbles, ignores internal `Subagent ... has gone idle` system messages, extracts `PLANNER_RESPONSE` text + latest active `tool_calls` status, and sums today's `input_tokens + output_tokens`)
- `test_conversation_service_list_and_create_passes_csrf_and_project_id` (local `TcpListener` verifying `Connect-Protocol-Version: 1`, `x-antigravity-csrf-token`, `ListConversations` `metadata.projectId` extraction, and `CreateConversation` payload with inherited `projectId`)

- [ ] **Step 2: Run `cargo test` to verify RED failures**

Run: `. 'C:\Users\didi\AppData\Local\Programs\Metrolist\.toolchains\env.ps1'; cargo test --manifest-path 'C:\Users\didi\AppData\Local\Programs\Metrolist\rust-island\Cargo.toml'`
Expected: FAIL

- [ ] **Step 3: Implement `src/antigravity.rs`**

Implement live `hub_*.json` discovery via `OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION)` + `QueryFullProcessImageNameW`, `ConversationService` HTTP client (`ListConversations`, `CreateConversation`), tail reader & token aggregator for `transcript.jsonl`, `CREATE_NO_WINDOW` `language_server.exe agentapi send-message --title="Dynamic Island"` sender, and Win32 `focus_antigravity()`.

- [ ] **Step 4: Run `cargo test` to verify all Task 3 tests pass (GREEN)**

Run: `. 'C:\Users\didi\AppData\Local\Programs\Metrolist\.toolchains\env.ps1'; cargo test --manifest-path 'C:\Users\didi\AppData\Local\Programs\Metrolist\rust-island\Cargo.toml'`
Expected: PASS (0 failures)

---

### Task 4: 4-Edge Click-Through Overlay Window (`src/window.rs`, `src/main.rs`) & Embedded Dynamic Island UI (`ui/*`)

**Files:**
- Create: `C:\Users\didi\AppData\Local\Programs\Metrolist\rust-island\src\window.rs`
- Create: `C:\Users\didi\AppData\Local\Programs\Metrolist\rust-island\ui\index.html`
- Create: `C:\Users\didi\AppData\Local\Programs\Metrolist\rust-island\ui\styles.css`
- Create: `C:\Users\didi\AppData\Local\Programs\Metrolist\rust-island\ui\app.js`
- Modify: `C:\Users\didi\AppData\Local\Programs\Metrolist\rust-island\src\lib.rs`
- Modify: `C:\Users\didi\AppData\Local\Programs\Metrolist\rust-island\src\main.rs`
- Create: `C:\Users\didi\AppData\Local\Programs\Metrolist\island\metrolist-dynamic-island.exe`

**Interfaces:**
- Consumes: Modules from Tasks 2 & 3, `tao`, `wry`, `tray-icon`.
- Produces:
  - `window::{DockEdge, IslandStyle, MonitorBounds, compute_canvas_rect, should_enable_click_through, apply_overlay_styles, set_click_through, set_keyboard_focusable}`
  - Embedded UI (`include_str!("../ui/index.html")` + inline `styles.css` & `app.js`) with 4 tabs (`Player`, `Jelajah`, `Lirik`, `Antigravity`), 4-edge switcher (`Atas`, `Bawah`, `Kiri`, `Kanan`), style toggle (`Notch`, `Gradient Pill`), and system tray menu.
  - Release binary `C:\Users\didi\AppData\Local\Programs\Metrolist\island\metrolist-dynamic-island.exe` (`WindowsGui`, `--self-test` diagnostic mode exiting `0` when WebView2/SQLite/DPAPI/Antigravity subsystems initialize cleanly).

- [ ] **Step 1: Write failing unit tests for 4-edge geometry, click-through hit-testing, and UI `antislop` quality gates (RED)**

Add Rust tests in `window.rs` (`test_four_edge_canvas_and_hit_rect_math` covering `Top`, `Bottom` above taskbar `work_area`, `Left`, `Right` at 100% & 125% DPI, plus 6 px hover padding click-through math) and UI audit test `test_embedded_ui_has_no_em_dash_and_meets_accessibility_contracts` verifying zero `—` (`\u{2014}`) characters in `ui\index.html`, `ui\styles.css`, and `ui\app.js`, presence of `:focus-visible`, `prefers-reduced-motion: reduce`, `cursor: pointer`, and 4-edge controls.

- [ ] **Step 2: Run `cargo test` to verify RED failures**

Run: `. 'C:\Users\didi\AppData\Local\Programs\Metrolist\.toolchains\env.ps1'; cargo test --manifest-path 'C:\Users\didi\AppData\Local\Programs\Metrolist\rust-island\Cargo.toml'`
Expected: FAIL

- [ ] **Step 3: Implement `src/window.rs`, `ui/index.html`, `ui/styles.css`, `ui/app.js`, and `src/main.rs`, then build release `metrolist-dynamic-island.exe`**

Implement 4-edge Win32 transparent overlay (`WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE`), 25 ms cursor hit-test timer, on-demand keyboard focus activation for `<input>`/`<textarea>`, fullscreen-app auto-hide, system tray menu (`Posisi: Atas/Bawah/Kiri/Kanan`, `Gaya: Notch/Gradient Pill`, `Buka Metrolist`, `Buka Antigravity`, `Keluar`), full IPC router in `main.rs`, and accessible 4-tab Indonesian UI. Build `--release` and copy `target\release\metrolist-dynamic-island.exe` into `island\metrolist-dynamic-island.exe`.

- [ ] **Step 4: Run `cargo test` and `metrolist-dynamic-island.exe --self-test` to verify GREEN**

Run: `. 'C:\Users\didi\AppData\Local\Programs\Metrolist\.toolchains\env.ps1'; cargo test --manifest-path 'C:\Users\didi\AppData\Local\Programs\Metrolist\rust-island\Cargo.toml'; & 'C:\Users\didi\AppData\Local\Programs\Metrolist\island\metrolist-dynamic-island.exe' --self-test; $LASTEXITCODE`
Expected: PASS (`0` test failures and `--self-test` exits `0`)

---

### Task 5: Update `metrolist-island-sync.exe` Lifecycle Watcher, Cut Over from v1, Run Automated Suites & Live Laptop Trial

**Files:**
- Modify: `C:\Users\didi\AppData\Local\Programs\Metrolist\island-sync\src\MetrolistIslandSync.cs`
- Modify: `C:\Users\didi\AppData\Local\Programs\Metrolist\island-sync\tests\test-install.mjs`
- Modify: `C:\Users\didi\AppData\Local\Programs\Metrolist\island-sync\tests\test-sync.mjs`
- Create: `C:\Users\didi\AppData\Local\Programs\Metrolist\island-sync\metrolist-island-sync.exe`

**Interfaces:**
- Consumes: `island\metrolist-dynamic-island.exe` + `island\WebView2Loader.dll` from Task 4.
- Produces: Updated `metrolist-island-sync.exe` watching `Metrolist.exe` OR `Antigravity.exe`, launching `island\metrolist-dynamic-island.exe`, stopping v1 `dynamic-island.exe` cleanly on startup/cutover, and keeping `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\MetrolistDynamicIslandSync` registered.

- [ ] **Step 1: Update `test-install.mjs` and `test-sync.mjs` for v2 Rust binary + Metrolist/Antigravity dual-trigger lifecycle and watch them fail (RED)**

Update `test-install.mjs` to assert `island\metrolist-dynamic-island.exe` (`PE Subsystem == 2` WindowsGui) + `island\WebView2Loader.dll` exist, and update `test-sync.mjs` to test `--dry-run-state` when: (a) Metrolist only is open -> launches `metrolist-dynamic-island.exe`, (b) Antigravity only is open -> launches `metrolist-dynamic-island.exe`, (c) neither is open -> closes `metrolist-dynamic-island.exe`.

- [ ] **Step 2: Run `node --test` on `test-install.mjs` and `test-sync.mjs` to verify RED**

Run: `node --test "C:\Users\didi\AppData\Local\Programs\Metrolist\island-sync\tests\test-sync.mjs"`
Expected: FAIL (`MetrolistIslandSync.cs` still targets v1 `dynamic-island.exe` and ignores `Antigravity`)

- [ ] **Step 3: Stop running v1 daemon (`task-290`), update & compile `MetrolistIslandSync.cs` -> `metrolist-island-sync.exe`**

Stop v1 `metrolist-island-sync.exe --stop` / `task-290`, update `MetrolistIslandSync.cs` to monitor `Metrolist` OR `Antigravity` and manage `metrolist-dynamic-island.exe` (also terminating any leftover v1 `dynamic-island.exe`), and compile with `C:\Windows\Microsoft.NET\Framework64\v4.0.30319\csc.exe /target:winexe /optimize+`.

- [ ] **Step 4: Run full `cargo test` + `node --test` suites, run Final Code Review (`pro` subagent), and launch v2 live on laptop**

Run:
1. `. 'C:\Users\didi\AppData\Local\Programs\Metrolist\.toolchains\env.ps1'; cargo test --manifest-path 'C:\Users\didi\AppData\Local\Programs\Metrolist\rust-island\Cargo.toml'`
2. `node --test "C:\Users\didi\AppData\Local\Programs\Metrolist\island-sync\tests\test-install.mjs" "C:\Users\didi\AppData\Local\Programs\Metrolist\island-sync\tests\test-sync.mjs"`
3. Dispatch independent `pro` code-reviewer subagent, fix any Critical/Important findings via RED→GREEN TDD, then start `metrolist-island-sync.exe` (`Start-Process -Wait`, `IsDaemon: true`) and verify live Metrolist auto-pairing (`200 OK` on `127.0.0.1:8765`), `metrolist-dynamic-island.exe` running, `Metrolist.exe` running, and live Antigravity session discovery.
Expected: All Cargo & Node tests GREEN, final review clean, and v2 Rust Dynamic Island running live on the user's screen.
