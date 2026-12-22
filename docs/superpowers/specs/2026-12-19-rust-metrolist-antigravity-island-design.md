# Native Rust Dynamic Island for Metrolist & Antigravity — Design Specification (v2)

**Date:** 2026-12-19  
**Target Workspace:** `C:\Users\didi\AppData\Local\Programs\Metrolist`  
**Status:** Approved

---

## 1. Intent & Why

After live-testing v1 (which used the pre-compiled upstream `dynamic-island.exe` v0.6.4 binary + a sandboxed plugin), the user identified five concrete shortcomings caused by hard limits in the pre-compiled upstream binary and v1 bridge:

1. **Zero-Login Auto-Connect to Metrolist:** The user does not want a manual "Connect Metrolist Remote API / paste Bearer token" screen. Opening Metrolist and Dynamic Island must automatically connect Search, Playlists, Queue playback (`POST /api/v1/play` + `queue_index`/`queue_length` indicator), and Playback Controls out-of-the-box with zero manual token setup.
2. **Media Strictly Exclusive to Metrolist (No YouTube Shorts / Browser Leak):** Watching a YouTube Short in a web browser caused upstream `dynamic-island.exe` to hijack the Island with the browser's SMTC session and replay/mirror audio/video weirdly. Media controls, compact now-playing pill, and audio visualizer must respond **exclusively** to `Metrolist.Desktop` (`Metrolist.exe`) and completely ignore Chrome, Edge, Firefox, Spotify, VLC, and all other apps.
3. **4-Edge Screen Placement (`Atas`, `Bawah`, `Kiri`, `Kanan`):** Upstream `dynamic-island.exe` hardcodes `display.rs` to Top and Taskbar only. The user wants to place the Dynamic Island on **any of the 4 screen edges: Top (`Atas`), Bottom (`Bawah`), Left (`Kiri`), or Right (`Kanan`)**.
4. **Instant, Always-Synced Lyrics Without Manual Retry:** Relying only on external `lrclib.net` caused intermittent misses requiring manual Retry. Metrolist v14.2.0 already caches millisecond-accurate lyrics (`Lyprio` word/line JSON, LRC, and plain lyrics + `offsetMs`) locally in `C:\Users\didi\.local\share\metrolist\metrolist.db`. Lyrics must load directly from `metrolist.db` first, auto-poll while Metrolist fetches lyrics for newly played tracks, and auto-retry `lrclib.net` silently in the background with zero manual Retry clicks.
5. **Full Interactive Antigravity Live Chat & Sessions:** Upstream `dynamic-island.exe`'s Antigravity card only attempted a legacy Codeium quota RPC (`x-codeium-csrf-token`) and showed `"Antigravity is starting or its quota couldn't be read / No recent sessions"`. The user wants to genuinely **use Antigravity inside Dynamic Island**: list active/recent sessions, view real chat messages & live agent activity/token stats, and send replies or start new chats directly from the Island.
6. **Built in Rust ("pakai rust agar keren dan ringan"):** Replace the rigid pre-compiled binary with a purpose-built, ultra-lightweight **native Rust + WebView2 (`tao` + `wry` + `tray-icon`)** executable (~4–8 MB binary, ~20–25 MB RAM, zero 200 MB Electron Chromium bundle, zero 6 GB Visual Studio C++ install by using portable `llvm-mingw` UCRT + `rustup` `x86_64-pc-windows-gnullvm`).

---

## 2. Goals, Non-Goals, and Anti-Goals

### Goals
- Compile a native Rust Windows GUI executable `C:\Users\didi\AppData\Local\Programs\Metrolist\island\metrolist-dynamic-island.exe` (paired with `WebView2Loader.dll`) using `rustup` (`stable-x86_64-pc-windows-gnullvm`) and portable `llvm-mingw-20261215-ucrt-x86_64`.
- **Zero-Login Metrolist Pairing:** Automatically provision `remoteApiEnabled=true` in `C:\Users\didi\.config\metrolist\settings.properties` and register a `"Dynamic Island"` SHA-256 client token hash inside `C:\Users\didi\.local\state\metrolist\secrets.properties` (encrypted with Windows DPAPI entropy `"MetrolistDesktopSecretsV1"`), safely coordinating a one-time restart of `Metrolist.exe` only when not yet paired so in-memory settings flush never clobbers the token.
- **Metrolist-Only Media & Per-Process Visualizer:** Filter Windows SMTC sessions strictly to `SourceAppUserModelId` containing `"metrolist"` (case-insensitive) and read WASAPI peak audio levels (`IAudioMeterInformation`) strictly from `Metrolist.exe`'s own audio session PIDs. Never embed YouTube video iframes.
- **4-Edge Docking (`Top`, `Bottom`, `Left`, `Right`):** Support 1-click docking (in the Island UI and system tray menu) to Top-Center, Bottom-Center (above taskbar), Left-Center (vertical pill expanding rightward), and Right-Center (vertical pill expanding leftward), with both *Dynamic Notch* (matte obsidian) and *Windows Island* (animated gradient rim) styles and 40 Hz Win32 `WS_EX_TRANSPARENT` click-through hit-testing outside the active pill/panel rect.
- **Direct `metrolist.db` + Auto-Retry Lyrics Engine:** Query `C:\Users\didi\.local\share\metrolist\metrolist.db` read-only via Windows 11's built-in `C:\Windows\System32\winsqlite3.dll` FFI, parse `Lyprio` JSON (`lines[].startMs`/`endMs`/`text`/`words`), LRC, and plain lyrics with `offsetMs + song.lyricsOffset`, auto-poll `metrolist.db` for 6 seconds on new tracks, and silently auto-retry `lrclib.net` (3 attempts with backoff) when uncached.
- **Interactive Antigravity Live Chat Module:** Auto-discover the running Antigravity `language_server.exe` via `C:\Users\didi\.gemini\antigravity\daemon\hub_*.json` (`pid` match → `httpPort` + `csrfToken`), list conversations via `POST /product.v1.ConversationService/ListConversations`, tail live chat messages & real token usage from `C:\Users\didi\.gemini\antigravity\brain\<id>\.system_generated\logs\transcript.jsonl`, send replies to existing conversations via the official CLI `"C:\Users\didi\AppData\Local\Programs\antigravity\resources\bin\language_server.exe" agentapi send-message --title="Dynamic Island" <id> <prompt>` (without `--as-user`, which is restricted to scheduled sidecars), and create new conversations via `ConversationService/CreateConversation`.
- **Lifecycle Sync (`metrolist-island-sync.exe`):** Update the existing lightweight watcher so `metrolist-dynamic-island.exe` runs automatically whenever **either `Metrolist.exe` or `Antigravity.exe`** is running, and exits cleanly 2.5 seconds after both are closed.

### Non-Goals
- Supporting non-Metrolist media players (Spotify, Chrome, Edge, VLC) — intentionally excluded per user request.
- Modifying `C:\Users\didi\AppData\Local\Programs\Metrolist\app\Metrolist.exe` binary code.
- Installing Visual Studio 2022 C++ Build Tools (~6 GB) or Electron (~200 MB).

### Anti-Goals
- Any manual token paste / API login prompt for Metrolist.
- Dynamic Island reacting to, displaying, or replaying audio/video from YouTube Shorts or browser tabs.
- Blocking mouse clicks on desktop/browser areas outside the visible pill or expanded panel.
- Flashing `cmd.exe` / PowerShell windows during `agentapi.bat` or helper calls (`CREATE_NO_WINDOW` required everywhere).
- Corrupting Metrolist's `secrets.properties` (such as YouTube Music login cookies `innerTubeCookie`) during DPAPI auto-pairing.

---

## 3. Constraints

1. **Non-Invasive Metrolist Secret Store Safety:**
   - `C:\Users\didi\.local\state\metrolist\secrets.properties` holds the user's YouTube Music login (`innerTubeCookie`, `visitorData`, `accountName`, etc.) as a Java `Properties` payload encrypted with Win32 `CryptProtectData` using optional entropy `UTF8("MetrolistDesktopSecretsV1")`.
   - Before writing `secrets.properties` or `settings.properties`, Rust MUST create a timestamped `.bak` backup if none exists for this pairing, MUST only modify files while `Metrolist.exe` is **not** running (or before `Metrolist.exe` starts, because `DesktopFileSettings` flushes in-memory maps on JVM/native shutdown), and MUST round-trip every existing property byte-accurately using Java `.properties` escaping rules.
2. **Rust Toolchain Footprint:**
   - Portable `llvm-mingw-20261215-ucrt-x86_64.zip` (~175 MB download) + `rustup` minimal `stable-x86_64-pc-windows-gnullvm` (~150 MB).
   - Zero C/C++ crate compilation: SQLite uses Windows 11's system `C:\Windows\System32\winsqlite3.dll` via minimal Rust FFI (`sqlite3_open_v2`, `sqlite3_prepare_v2`, `sqlite3_bind_text`, `sqlite3_step`, `sqlite3_column_text`, `sqlite3_column_int`, `sqlite3_finalize`, `sqlite3_close_v2`, `sqlite3_busy_timeout`); HTTP uses pure-Rust `ureq` (`rustls`); WebView2 uses `tao` + `wry` + `tray-icon` + `WebView2Loader.dll`.
3. **Antigravity Local API Security:**
   - `csrfToken` read from `C:\Users\didi\.gemini\antigravity\daemon\hub_*.json` remains strictly in the Rust backend process; frontend JS communicates only with Rust IPC commands (`ag_list`, `ag_thread`, `ag_send`, `ag_new`, `ag_focus`).

---

## 4. Approaches Considered

| Approach | Summary | Trade-offs | Decision |
|---|---|---|---|
| **1. Native Rust (`tao` + `wry` + `tray-icon` + `windows-rs` + `winsqlite3.dll`) on `x86_64-pc-windows-gnullvm`** | Purpose-built Rust + WebView2 overlay executable with 4-edge docking, DPAPI auto-pairing, Metrolist-only SMTC & WASAPI per-PID audio meter, direct `metrolist.db` lyrics reader, and live Antigravity Chat bridge. | **Pros:** ~5 MB native Rust binary, ~20–25 MB RAM, honors user's explicit Rust request, 0 GB MSVC bloat (~320 MB total portable Rust+LLVM-MinGW), zero C compilation hurdles, 100% control over 4 edges & click-through. **Cons:** One-time 2–3 min portable Rust + LLVM-MinGW setup and initial Cargo build. | **Selected** |
| **2. Fork Full Upstream `heyyczer/windows-dynamic-island` (Tauri CLI + Bun + 35+ Crates incl. `wasmtime`)** | Clone upstream repo and rewrite `display.rs`, `window.rs`, `smtc.rs`, `antigravity.rs`, and React frontend. | **Pros:** Reuses upstream shell code. **Cons:** Pulls ~320 crates including `wasmtime`/`cranelift` (C/ASM build complexity on MinGW, much slower compile, ~15 modules the user explicitly asked NOT to show). | Rejected (over-bloated for Ponytail) |
| **3. Electron Overlay (`npm install electron`)** | Chromium + Node 24 transparent overlay window. | **Pros:** Fast JS prototyping. **Cons:** ~200 MB disk + ~180–250 MB RAM; user explicitly requested Rust for lightness. | Rejected |

---

## 5. Architecture & Component Design

### Directory Layout

```text
C:\Users\didi\AppData\Local\Programs\Metrolist\
├── app\                                # Untouched Metrolist v14.2.0
├── manager\                            # Untouched MetrolistManager
├── island\                             # Runtime deployment directory
│   ├── metrolist-dynamic-island.exe    # Compiled native Rust overlay binary (/SUBSYSTEM:WINDOWS)
│   ├── WebView2Loader.dll              # Copied from webview2-com-sys x64 build output
│   └── island-state.json               # Saved edge ("top"|"bottom"|"left"|"right"), style ("notch"|"pill"), paired token
├── rust-island\                        # Rust source crate
│   ├── Cargo.toml
│   ├── build.rs                        # Copies x64 WebView2Loader.dll next to output binary
│   ├── src\
│   │   ├── main.rs                     # Entry point, single-instance mutex, tao event loop, wry WebView2, tray-icon
│   │   ├── window.rs                   # 4-edge geometry, 40Hz cursor hit-test (WS_EX_TRANSPARENT), focus activation, fullscreen hide
│   │   ├── java_props.rs               # Lossless Java .properties parser & serializer (unit-tested)
│   │   ├── metrolist_pair.rs           # DPAPI secrets.properties + settings.properties auto-pairing & safe one-time Metrolist restart
│   │   ├── metrolist_api.rs            # HTTP client for 127.0.0.1:8765/api/v1/* (now_playing, search_songs, playlists, play, control)
│   │   ├── smtc_audio.rs               # Metrolist-only SMTC session reader/controller + per-PID WASAPI IAudioMeterInformation peak level
│   │   ├── lyrics.rs                   # winsqlite3.dll read-only metrolist.db reader (Lyprio JSON + LRC) + auto-polling + lrclib fallback
│   │   └── antigravity.rs              # daemon/hub_*.json discovery, ConversationService client, transcript.jsonl parser, agentapi sender
│   └── ui\
│       ├── index.html                  # Embedded single-bundle UI shell
│       ├── styles.css                  # 4-edge responsive Dynamic Notch & Gradient Pill styles (WCAG AA, prefers-reduced-motion)
│       └── app.js                      # Pure ES module UI controller (Player, Search, Playlists, Synced Lyrics, Antigravity Chat, Edge Switcher)
└── island-sync\
    ├── metrolist-island-sync.exe       # Updated C# lifecycle watcher (watches Metrolist.exe OR Antigravity.exe -> launches metrolist-dynamic-island.exe)
    └── src\MetrolistIslandSync.cs
```

### Subsystem Details

#### 1. 4-Edge Window Geometry & Click-Through (`src/window.rs`)
- **Overlay Canvas Sizes (Logical DIPs, DPI-scaled per monitor):**
  - `Edge::Top`: `620 × 390` anchored horizontally centered at `monitor.top + 0` (Notch) or `monitor.top + 8` (Pill).
  - `Edge::Bottom`: `620 × 390` anchored horizontally centered at `work_area.bottom - 390` (above taskbar).
  - `Edge::Left`: `600 × 400` anchored vertically centered at `monitor.left + 0` (Notch) or `monitor.left + 8` (Pill).
  - `Edge::Right`: `600 × 400` anchored vertically centered at `monitor.right - 600`.
- **Hit-Testing & Focus:**
  - Window created with `WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE`.
  - Frontend sends `{ type: "set_hit_rect", x, y, w, h, interactive }` whenever pill/panel resizes or animates.
  - A 25 ms timer checks `GetCursorPos` against the physical `hit_rect` (with a 6 px hover margin) and toggles `WS_EX_TRANSPARENT` off when inside, on when outside.
  - When the user clicks a text `<input>` or `<textarea>` (Song Search or Antigravity Chat), frontend sends `{ type: "request_keyboard_focus", active: true }`, which temporarily clears `WS_EX_NOACTIVATE` and calls `SetForegroundWindow(island_hwnd)` so typing works smoothly, then restores `WS_EX_NOACTIVATE` on collapse!

#### 2. Lossless DPAPI Auto-Pairing (`src/java_props.rs` + `src/metrolist_pair.rs`)
- `java_props.rs` parses and formats `.properties` lines preserving all existing keys/values (`\t`, `\n`, `\r`, `\\`, `\uXXXX`, `\:`, `\=`).
- `ensure_paired()` workflow:
  1. Loads `island\island-state.json`. If `metrolistToken` exists and `POST http://127.0.0.1:<port>/api/v1/now_playing` returns `200`, returns `Paired` immediately.
  2. If `Metrolist.exe` is running and port `8765` is closed or `401`: sends `WM_CLOSE` to `Metrolist.exe`'s main window (falling back to process termination only after 4s timeout) and waits until all `Metrolist.exe` processes exit so Metrolist's JVM/native shutdown hook finishes flushing its files first.
  3. Backs up `settings.properties` → `settings.properties.island.bak` and `secrets.properties` → `secrets.properties.island.bak` (once).
  4. Sets `remoteApiEnabled=true` in `settings.properties` (keeping user's `remoteApiPort` if set, else `8765`).
  5. Decrypts `secrets.properties` via `CryptUnprotectData` with entropy `b"MetrolistDesktopSecretsV1"` (or starts a fresh map if `secrets.properties` doesn't exist), parses `remoteApiClients` JSON array, removes any stale `"Dynamic Island"` entry we created previously, appends `{ "id": "<16-hex>", "name": "Dynamic Island", "tokenHash": "<64-hex-sha256>", "createdAt": <ms> }`, re-serializes `.properties`, encrypts via `CryptProtectData(..., CRYPTPROTECT_UI_FORBIDDEN)`, and writes atomically via `MoveFileExW`.
  6. Saves `metrolistToken` + `metrolistPort` in `island\island-state.json`.
  7. If `Metrolist.exe` was running in step 2, immediately restarts `app\Metrolist.exe` and waits up to 6s for `127.0.0.1:<port>` to answer `200 OK`.

#### 3. Strict Metrolist-Only SMTC & Per-PID Audio Visualizer (`src/smtc_audio.rs`)
- Every 400 ms on a dedicated background thread:
  - Filters `SessionManager::GetSessions()` strictly to `id.to_ascii_lowercase().contains("metrolist")`. If none exists, publishes `available: false` (even if Chrome/YouTube Shorts/Spotify is actively playing!).
  - Reads title, artist, album, base64 thumbnail (cached per `title|artist|album`), timeline position/duration, and `PlaybackStatus`.
  - Queries Windows Core Audio `IMMDeviceEnumerator` → default render endpoint → `IAudioSessionManager2::GetSessionEnumerator()`, finds the session whose `IAudioSessionControl2::GetProcessId()` belongs to `Metrolist.exe`, and reads `IAudioMeterInformation::GetPeakValue()` (`0.0..=1.0`) at 20 Hz while `playing == true` to animate the Island's visualizer bars with zero interference from browser audio!
  - Also supports per-app volume (`ISimpleAudioVolume` on `Metrolist.exe`) + SMTC seek (`TryChangePlaybackPositionAsync`) + Win32 `focus_metrolist()` (bringing `Metrolist.exe` main window to front or invoking `app\Metrolist.exe` single-instance restore if hidden in tray).

#### 4. Direct `metrolist.db` + Auto-Retry Lyrics (`src/lyrics.rs`)
- Triggered automatically whenever `(video_id, title, artist)` changes (obtaining `video_id` immediately from `POST /api/v1/now_playing`!):
  1. Opens `file:///C:/Users/didi/.local/share/metrolist/metrolist.db?mode=ro` via `winsqlite3.dll` (`SQLITE_OPEN_READONLY | SQLITE_OPEN_URI`).
  2. Looks up `lyrics` row by `id = video_id` (or by normalized `song.title` + artist match if `video_id` is temporarily empty), applying `offsetMs + COALESCE(song.lyricsOffset, 0)`.
  3. Parses:
     - **`Lyprio` JSON** (`{"lines":[{"startMs":...,"endMs":...,"text":"...","words":[...]}]}`) → line + optional word timestamps!
     - **LRC** (`[mm:ss.xx]` / `[mm:ss.xxx]`, stripping inline `<mm:ss.xx>` tags while keeping all words intact).
     - **Plain text**.
  4. **Zero-Retry Background Convergence:** If `metrolist.db` has no row yet (or has `LYRICS_NOT_FOUND_V2`), spawns a cancellation-aware background task for the current track that simultaneously:
     - Polls `metrolist.db` every `800 ms` up to `8` times (~6.4s) to catch Metrolist finishing its own lyrics download, AND
     - Queries `https://lrclib.net/api/get` then `/api/search` with up to 3 automatic retries (`0ms`, `1200ms`, `2500ms` backoff).
     - Whichever resolves synced lyrics first pushes immediately to the UI; if `metrolist.db` later yields richer `Lyprio` synced lyrics during that window, it upgrades seamlessly!

#### 5. Interactive Antigravity Live Chat (`src/antigravity.rs`)
- **Daemon Discovery:** Reads `C:\Users\didi\.gemini\antigravity\daemon\hub_*.json`, checks `OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid)` + exe name `language_server.exe` to find the live `{ httpPort, csrfToken }`.
- **IPC Operations:**
  - `ag_list`: Calls `POST http://127.0.0.1:<httpPort>/product.v1.ConversationService/ListConversations` (`{"pageSize": 25, "includeArchived": false}`) with `Connect-Protocol-Version: 1` and `x-antigravity-csrf-token: <csrfToken>`. Returns each conversation's `id`, title/summary, `runState`, `updateTime`, and `metadata.projectId` (plus distinct recent `projectId`s for new-chat creation). Also scans today's modified `brain\*\.system_generated\logs\transcript.jsonl` files to compute real `tokensToday` (`input_tokens + output_tokens`) and active model.
  - `ag_thread(conversationId)`: Reads the last ~120 lines of `C:\Users\didi\.gemini\antigravity\brain\<conversationId>\.system_generated\logs\transcript.jsonl`, extracting clean chat turns:
    - `USER_INPUT` → strips `<USER_REQUEST>...</USER_REQUEST>` wrapper and `<ADDITIONAL_METADATA>` blocks so only the user's real message text is displayed.
    - `SYSTEM_MESSAGE` sent via Dynamic Island (`[Message] ... title=Dynamic Island` or `[Dynamic Island]` prefix) → rendered cleanly as a user reply bubble in the Island chat transcript so messages sent from the Island appear seamlessly in-thread.
    - `PLANNER_RESPONSE` → extracts visible assistant `content` markdown/text AND surfaces live activity status when the latest turn has `tool_calls` or `runState == "RUN_STATE_RUNNING"` (e.g., *"Sedang menjalankan tool: run_command..."*).
  - `ag_send(conversationId, text)` (**Architect Call — Official CLI Path**): Spawns `"C:\Users\didi\AppData\Local\Programs\antigravity\resources\bin\language_server.exe" agentapi send-message --title="Dynamic Island" <conversationId> <text>` with `CREATE_NO_WINDOW` and `ANTIGRAVITY_LS_ADDRESS=127.0.0.1:<httpPort>` + `ANTIGRAVITY_CSRF_TOKEN=<csrfToken>` (`--as-user` is omitted because Antigravity restricts `--as-user` exclusively to scheduled sidecars; standard `agentapi send-message` is the documented, sanctioned command and immediately wakes the target conversation with `MESSAGE_PRIORITY_HIGH`).
  - `ag_new(prompt, model, projectId)` (**Architect Call — Active Workspace Inheritance**): Calls `POST http://127.0.0.1:<httpPort>/product.v1.ConversationService/CreateConversation` with `{"model": model, "projectId": projectId, "prompt": [{"text": prompt}]}` (omitting `projectId` only when the user selects *Tanpa Workspace*). By default in the UI, `+ Baru` inherits `metadata.projectId` from the currently selected (or most recent) conversation so the new agent session has access to the active workspace, with a compact dropdown to pick another recent `projectId` or *Tanpa Workspace*. Returns the new `conversation.id` and switches into that thread.
  - `ag_focus`: Brings `Antigravity.exe` main window to the foreground (`SetForegroundWindow`).

---

## 6. UI Layout & What Is Left to the Builder

- **4 Tabs inside the Expanded Dynamic Island:**
  1. **`Player` (Now Playing & Visualizer):** Album art, title/artist, live queue position badge (`Antrean X / Y` from `POST /api/v1/now_playing`, since Metrolist v14.2.0 `RemoteApi.kt` exposes queue count/index and `POST /api/v1/play` rather than a full queue-items list endpoint), interactive seek bar, Metrolist per-app volume slider, Play/Pause/Prev/Next, and **Buka Metrolist** button.
  2. **`Jelajah` (Metrolist Search & Playlists — Zero-Login):** Instant YouTube Music song search + Library Playlists (`Putar` / `Acak` / view songs) connected directly to auto-paired Metrolist Remote API (`POST /api/v1/search_songs`, `list_playlists`, `get_playlist`, `play`).
  3. **`Lirik` (Instant Synced Lyrics):** Auto-scrolling line/word-highlighted lyrics from `metrolist.db` (with source badge `Metrolist DB` / `LRCLIB`).
  4. **`Antigravity` (Live Chat & Sessions):** Session picker dropdown + `+ Baru` button (inheriting active workspace `projectId` by default) + `RUNNING/IDLE` & Today's Tokens pill, scrollable live chat transcript, and bottom chat input (`Ketik pesan ke Antigravity...` + `Enter` to send).
- **Quick Edge & Style Bar (top-right gear / tray menu):** 1-click position buttons **`Atas` | `Bawah` | `Kiri` | `Kanan`** and style toggle **`Notch` | `Gradient Pill`**.
- **Architect Calls Settled for the Builder:**
  1. **Zero-MSVC Rust Toolchain:** Portable `llvm-mingw` UCRT + `rustup` `x86_64-pc-windows-gnullvm` + system `winsqlite3.dll` FFI (~320 MB total toolchain, ~5 MB binary, ~20–25 MB RAM).
  2. **Safe DPAPI Auto-Pairing:** One-time graceful close-patch-relaunch of `Metrolist.exe` (with `.island.bak` backups) only if not yet paired, preventing Metrolist's shutdown hook from overwriting the injected token hash.
  3. **Lifecycle Trigger:** `metrolist-island-sync.exe` keeps the Island active whenever **either `Metrolist.exe` OR `Antigravity.exe`** is open (while media/visualizer remains strictly 100% Metrolist-only).
  4. **Antigravity Reply & Workspace Inheritance:** Uses documented `agentapi send-message --title="Dynamic Island"` (rendered as user bubbles in `ag_thread`) and inherits the active conversation's `projectId` by default on `+ Baru`.
- **Left to Builder:** Exact CSS spring animations per edge orientation, `cargo test` unit tests for `java_props`, DPAPI round-trip, Lyprio/LRC parser, `transcript.jsonl` message extractor, and 4-edge hit-rect math.
