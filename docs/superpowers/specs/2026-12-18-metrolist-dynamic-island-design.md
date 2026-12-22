# Metrolist Dynamic Island for Windows — Design Specification

**Date:** 2026-12-18  
**Target Workspace:** `C:\Users\didi\AppData\Local\Programs\Metrolist`  
**Status:** Approved

---

## 1. Intent & Why

The user wants the exact macOS/iPhone-style **Dynamic Island for Windows** experience from [`HeyyCzer/windows-dynamic-island`](https://github.com/heyyczer/windows-dynamic-island) positioned at the top-center of their Windows laptop screen, **dedicated exclusively to their installed Metrolist v14.2.0 desktop player**:

1. **Same Dynamic Island look & feel as the GitHub project:** Top-center notch / floating gradient-rim pill, smooth hover expansion, compact track + live audio visualizer when collapsed, and album art + interactive seek bar + system/app volume mixer + transport controls when expanded.
2. **Filled purely with Metrolist:** Inside the Dynamic Island, besides Now Playing & Visualizer, the user gets **YouTube Music song search, library playlist browser & playback, real-time synced lyrics, and 1-click Focus/Open Metrolist window** — without unrelated clutter modules (Claude Code, GitHub issues, Ask Claude, Clipboard, etc.).
3. **Lifecycle strictly bound to Metrolist:** The Dynamic Island must **not** sit permanently on screen when Metrolist is closed. Opening `Metrolist.exe` automatically brings up the Dynamic Island at top-center; quitting `Metrolist.exe` automatically closes the Dynamic Island.
4. **Live trial on this laptop:** Must be installed, configured, and running immediately against the user's existing `Metrolist.exe` v14.2.0 installation.

---

## 2. Goals, Non-Goals, and Anti-Goals

### Goals
- Install `HeyyCzer/windows-dynamic-island` (latest stable `v0.6.4` portable x64 build, SHA-256 verified) cleanly under `C:\Users\didi\AppData\Local\Programs\Metrolist\island\`.
- Pre-configure Dynamic Island so only **Music** (SMTC Now Playing, Album Art, Seek, Audio Visualizer, Volume), **Activities** (volume/status HUD), **Metrolist Hub** (Search Songs, Playlists, Transport, Focus Window), and **Metrolist Lyrics** (live line-synced LRC lyrics) are enabled and pinned to the Island tab bar by default.
- Bridge Dynamic Island's strict plugin sandbox (`HTTPS-only` `net.fetch`, no raw localhost HTTP) to Metrolist v14.2.0's built-in **Remote API (`http://127.0.0.1:8765/api/v1/*`)** and Win32 window focus (`Metrolist.Desktop` → `Metrolist.exe` HWND) via a zero-dependency native helper (`metrolist-ctl.exe`) compiled with Windows' built-in `.NET Framework 4` `csc.exe`.
- Run a zero-CPU background lifecycle watcher (`metrolist-island-sync.exe`, registered in `HKCU\...\Run`) that automatically launches `dynamic-island.exe` whenever `Metrolist.exe` is running and cleanly terminates `dynamic-island.exe` whenever `Metrolist.exe` exits.
- Keep `C:\Users\didi\AppData\Local\Programs\Metrolist\app\Metrolist.exe` (274 MB compiled binary) 100% unmodified so official updates via `MetrolistManager.exe` continue working without breaking anything.

### Non-Goals
- Recompiling `Metrolist.exe` from Kotlin Multiplatform source (`Miniplayer.kt`) or recompiling `dynamic-island.exe` from Rust/Tauri source (avoids ~6–8 GB of OpenJDK 25 / Gradle / MSVC C++ / Rust toolchain downloads).
- Building cloud sync, multi-device remote access, or custom installers beyond this Windows user profile.

### Anti-Goals (Failure Conditions Even If Technically Working)
- **Two overlapping Dynamic Islands** at the top-center of the screen (e.g., running both `windows-dynamic-island` and a second Compose miniplayer window at top-center).
- **Dynamic Island staying stuck on screen** when Metrolist is completely quit (not running in tray or window), or autostarting Dynamic Island on Windows boot before Metrolist is opened.
- **Console window flashes (`cmd.exe` / PowerShell popups)** whenever the user clicks Search, Play, or Focus inside the Dynamic Island.
- **Modifying or corrupting `app\Metrolist.exe`** such that `MetrolistManager.exe` updates fail or overwrite the user's setup.

---

## 3. Constraints

1. **Installed Metrolist Environment:**
   - `C:\Users\didi\AppData\Local\Programs\Metrolist\app\Metrolist.exe` is a pre-compiled 274 MB GraalVM native binary (v14.2.0).
   - Already exposes Windows SMTC with `SourceAppUserModelId = "Metrolist.Desktop"` (track title, artist, album, thumbnail, play/pause/prev/next, timeline seek) and Core Audio per-app mixer session (`Metrolist.exe`).
   - Already includes an opt-in **Remote API** (`Settings → Integrations → Remote API`, default `http://127.0.0.1:8765/api/v1/*`, Bearer token auth, refuses requests carrying an `Origin` header).
2. **Host Machine Toolchains:**
   - Available: Windows 10/11 x64, `git`, `node` v24.22.3, `npm`, `winget`, PowerShell 5.1, and built-in `.NET Framework 4` C# compiler (`C:\Windows\Microsoft.NET\Framework64\v4.0.30319\csc.exe`).
   - Not installed: JDK 25, Rust/Cargo, Bun, Visual Studio C++ Build Tools.
3. **`windows-dynamic-island` v0.6.4 Plugin Sandbox Constraints:**
   - Supports Plugin SDK `"1.1"` (`plugin.json`, `background` JS module, `modules` HTML panels).
   - `island.net.fetch` strictly enforces `https://` (`src-tauri/src/plugins/net.rs` rejects `http://` and uses `ureq` with `https_only(true)`).
   - `island.apps.launch(target, { args, quiet: true })` executes a declared `$LOCALAPPDATA/.../*.exe` via `ShellExecuteW` only when a process with that `.exe` stem is **not** currently running (`apps.rs`). Therefore any CLI helper invoked by the plugin must be a fast, short-lived `/target:winexe` executable (0 console window, <300 ms runtime per action, serialized on the JS side).
   - `island.fs.readText(path)` reads UTF-8 text/JSON files up to 5 MB under granted `$LOCALAPPDATA/...` glob paths.
   - Built-in `focus.rs` fails to focus `Metrolist.Desktop` because `"metrolist"` does not contain `"metrolist.desktop"`. Our helper provides reliable Win32 window focus/restore for `Metrolist.exe`.
   - Tauri stores config & plugin registry in `%APPDATA%\com.heyyczer.dynamicisland\settings.json` and `%APPDATA%\com.heyyczer.dynamicisland\plugins\registry.json`.

---

## 4. Approaches Considered

| Approach | Summary | Trade-offs | Decision |
|---|---|---|---|
| **1. Portable `windows-dynamic-island` + Metrolist Plugin/Bridge + Lifecycle Sync** | Install official `v0.6.4` portable `dynamic-island.exe`, pre-seed Metrolist-only module layout & Developer Mode plugin (`Hub` + `Lyrics`), bridge localhost Remote API & window focus via `csc.exe`-compiled `metrolist-ctl.exe`, and bind Island startup/shutdown to `Metrolist.exe` via `metrolist-island-sync.exe`. | **Pros:** Exact GitHub Dynamic Island UI, 0 GB compiler downloads, `Metrolist.exe` stays 100% original & update-safe, Island appears only while Metrolist runs, includes synced lyrics + search + playlists. **Cons:** Requires 1-time copy-paste of Metrolist Remote API token for Search/Playlists (SMTC controls & synced lyrics work immediately even before token setup). | **Selected (Ponytail call)** |
| **2. Rebuild Metrolist `Miniplayer.kt` from Kotlin Source + `windows-dynamic-island`** | Clone `MetrolistGroup/Metrolist` v14.2.0, install OpenJDK 25.0.5+, rewrite `Miniplayer.kt` into a top-center Compose Dynamic Island, and repackage Metrolist alongside `windows-dynamic-island`. | **Pros:** Direct in-process access to Metrolist internal state without Remote API token. **Cons:** ~1.7 GB JDK/Gradle download, 20–30 min build, creates **two colliding top-center Islands** if `windows-dynamic-island` runs too, Compose Windows lacks `windows-dynamic-island`'s click-through transparent WebView2 animations, and `MetrolistManager` updates overwrite the binary. | Rejected (violates single-Island anti-goal & Ponytail minimal-bloat principle) |
| **3. Fork & Recompile `windows-dynamic-island` in Rust/Tauri** | Patch `smtc.rs`, `focus.rs`, `net.rs` and add a native Rust/React Metrolist provider inside `windows-dynamic-island`. | **Pros:** Single `dynamic-island.exe` binary without `metrolist-ctl.exe`. **Cons:** Requires ~5–6 GB Visual Studio C++ Build Tools + Windows 11 SDK + Rust 1.98 + Bun on a laptop that has none of them. | Rejected |

---

## 5. Architecture & Component Design

### Directory Layout (inside `C:\Users\didi\AppData\Local\Programs\Metrolist`)

```text
C:\Users\didi\AppData\Local\Programs\Metrolist\
├── app\                          # Existing untouched Metrolist v14.2.0 installation
├── manager\                      # Existing untouched MetrolistManager
├── island\                       # Extracted Dynamic.Island_0.6.4_x64-portable.zip
│   └── dynamic-island.exe
├── island-plugin\                # Dynamic Island SDK 1.1 Plugin ("metrolist")
│   ├── plugin.json
│   ├── icon.svg
│   ├── background.js             # Tracks provider:music, updates compact view if needed
│   ├── hub.html                  # Panel 1: Search songs, Playlists, Focus Metrolist, API Token setup
│   ├── hub.js
│   ├── lyrics.html               # Panel 2: Real-time line-synced LRC lyrics (via lrclib.net + SMTC clock)
│   ├── lyrics.js
│   ├── styles.css                # Shared dark glass / Dynamic Island styling
│   ├── locales\
│   │   ├── en.json
│   │   └── id.json
│   ├── metrolist-ctl.exe         # Short-lived Win32 helper (/target:winexe, no console window)
│   ├── config.json               # Local Remote API port (8765) & Bearer token (outside state/)
│   └── state\                    # JSON output files read by plugin via island.fs.readText
│       ├── status.json           # API connection health + masked tokenconfigured boolean + requestId
│       ├── search.json           # Latest search_songs results + requestId
│       ├── playlists.json        # Latest list_playlists & get_playlist songs + requestId
│       └── last_action.json      # Result/error of last play / playback_control / focus command
├── island-sync\
│   ├── metrolist-island-sync.exe # Background lifecycle daemon (/target:winexe)
│   └── src\                      # C# sources for metrolist-ctl.cs & metrolist-island-sync.cs
│       ├── MetrolistCtl.cs
│       └── MetrolistIslandSync.cs
└── docs\superpowers\specs\
    └── 2026-12-18-metrolist-dynamic-island-design.md
```

### Component 1: `metrolist-ctl.exe` (Local API & Window Focus Bridge)
Compiled with `C:\Windows\Microsoft.NET\Framework64\v4.0.30319\csc.exe /target:winexe /optimize+`:
- **Why `/target:winexe`:** Runs with `SUBSYSTEM:WINDOWS` so `ShellExecuteW` from `island.apps.launch` never flashes a console window.
- **Concurrency & Lifetime:** Takes a `requestId` argument, executes one operation with a 4-second HTTP timeout, writes the JSON result atomically (write `.tmp` then move/overwrite target file in `island-plugin\state\`), and exits immediately (<200 ms typical) so `apps.isRunning` returns `false` for subsequent calls. The JS caller queues commands sequentially and polls `island.fs.readText` (every 120 ms up to 5 s) until `response.requestId === sentRequestId`.
- **Supported CLI Commands:**
  1. `focus <reqId>`: Enumerates windows belonging to `Metrolist.exe` (matching visible main window, or hidden/minimized window / tray restore; if minimized or hidden to tray, sends `SW_RESTORE` / `SW_SHOW` or launches `app\Metrolist.exe` so Metrolist's single-instance handler brings its main UI up, then `AttachThreadInput` + `SetForegroundWindow`). Writes status to `state\last_action.json`.
  2. `configure <reqId> <port> <token>`: Saves `{ "port": 8765, "token": "..." }` to `island-plugin\config.json` (never written into `state\`), immediately probes `GET http://127.0.0.1:<port>/api/v1/operations` + `POST /api/v1/now_playing` (without any `Origin` header, with `Authorization: Bearer <token>`), and writes connection health (`connected`, `configured`, `error`, `nowPlaying`) to `state\status.json`.
  3. `status <reqId>`: Probes `POST /api/v1/now_playing` using saved `config.json` and updates `state\status.json`.
  4. `search <reqId> <query>`: Calls `POST /api/v1/search_songs` with `{"query": "..."}` and writes `{ requestId, ok, query, songs: [...] }` to `state\search.json`.
  5. `playlists <reqId>`: Calls `POST /api/v1/list_playlists` with `{}` and writes `{ requestId, ok, playlists: [...] }` to `state\playlists.json`.
  6. `playlist-songs <reqId> <playlistId>`: Calls `POST /api/v1/get_playlist` with `{"playlist_id": "..."}` (handling exact schema discovered from `/api/v1/operations`) and updates `state\playlists.json`.
  7. `play-songs <reqId> <commaSeparatedVideoIds> [shuffle]`: Calls `POST /api/v1/play` to play selected song(s) immediately in Metrolist and writes `state\last_action.json`.
  8. `play-playlist <reqId> <playlistId> [shuffle]`: Calls `POST /api/v1/play` for a playlist (with optional shuffle) and writes `state\last_action.json`.
  9. `control <reqId> <toggle|pause|resume|next|previous>`: Calls `POST /api/v1/playback_control` and writes `state\last_action.json`.
- **Dynamic Schema Self-Check:** Because Metrolist v14.2.0 exposes `GET /api/v1/operations` with exact parameter schemas for `play`, `get_playlist`, `search_songs`, and `playback_control`, `metrolist-ctl.exe` also supports `operations <reqId>` (and inspects `/api/v1/operations` during testing/verification) so payload field names match Metrolist v14.2.0 100%.

### Component 2: Dynamic Island Plugin (`id: "metrolist"`, SDK `"1.1"`)
- **`plugin.json` Manifest:**
  - `id`: `"metrolist"`, `version`: `"1.0.0"`, `sdk`: `"1.1"`
  - `background`: `"background.js"`
  - `modules`:
    1. `hub` (`title: "hub.title"` → `"Metrolist"`, `panel: "hub.html"`, `size: { "width": 560, "height": 280 }`):
       - **Top bar:** Mini Now-Playing strip (from `provider:music`: live title, artist, play/pause/prev/next via `island.media.control(..., { app: "metrolist" })`) + **"Buka Metrolist"** button (calls `metrolist-ctl.exe focus`, or launches `Metrolist.exe` if closed) + API status badge/gear.
       - **Sub-tabs inside Hub:**
         - **Cari Lagu (Search):** Input field (`island.focus()` on click so WebView2 accepts keyboard input in the non-focused overlay!) + instant YouTube Music search via Metrolist Remote API -> click any song row to play immediately in Metrolist!
         - **Playlist:** Lists all local & YouTube Music playlists from Metrolist -> 1-click **Play** or **Shuffle**, or expand songs inside the playlist.
         - **Setup API (shown automatically if Remote API isn't connected yet):** Clear 3-step Indonesian mini-guide (*"Buka Metrolist → Settings → Integrations → Remote API → Enable → Add client → Paste Token"*) with port (`8765`) & token input (`Save & Connect`).
    2. `lyrics` (`title: "lyrics.title"` → `"Lirik"`, `panel: "lyrics.html"`, `size: { "width": 560, "height": 240 }`):
       - Works **immediately out-of-the-box without Remote API token**!
       - Subscribes to `provider:music` (`title`, `artist`, `album`, `durationMs`, `positionMs`, `positionAt`, `playing`).
       - Fetches synced LRC lyrics over HTTPS via `island.net.fetch("https://lrclib.net/api/get?...")` (with fallback to `https://lrclib.net/api/search?q=...`), caches per track in `island.storage`.
       - Extrapolates playback clock at 100 ms intervals (`positionMs + (Date.now() - positionAt)` while `playing`) and auto-scrolls / highlights the active lyric line smoothly with Dynamic Island styling!
  - `permissions`:
    - `"provider:music"`
    - `"media:control"`
    - `"network:lrclib.net"`
    - `"fs:read:$LOCALAPPDATA/Programs/Metrolist/island-plugin/state/**"`
    - `"launch:$LOCALAPPDATA/Programs/Metrolist/app/Metrolist.exe"`
    - `"launch:$LOCALAPPDATA/Programs/Metrolist/island-plugin/metrolist-ctl.exe"`

### Component 3: `metrolist-island-sync.exe` (Config Seeder & Lifecycle Watcher)
Compiled with `csc.exe /target:winexe /optimize+`:
1. **Single-Instance Mutex:** Uses named mutex `Local\MetrolistDynamicIslandSync` so duplicate watcher instances never spawn. Supports `--stop` flag to cleanly shut down both the watcher and `dynamic-island.exe`.
2. **Idempotent First-Run Seeding (`%APPDATA%\com.heyyczer.dynamicisland\`):**
   - Ensures `plugins\registry.json` contains `"metrolist"` with `devPath` pointing to `C:\Users\didi\AppData\Local\Programs\Metrolist\island-plugin` and all 6 permissions in `granted`.
   - Seeds `settings.json` (preserving any existing user appearance preferences, setting defaults only on initial install or `--reset-config`):
     - `module.music.enabled`: `true`
     - `module.activities.enabled`: `true`
     - `module.ai-agents.enabled`: `false`
     - `module.ask.enabled`: `false`
     - `module.find.enabled`: `false`
     - `module.notifications.enabled`: `false`
     - `module.shelf.enabled`: `false`
     - `module.clipboard.enabled`: `false`
     - `module.github.enabled`: `false`
     - `module.hydration.enabled`: `false`
     - `module.monitor.enabled`: `false`
     - `module.clock.enabled`: `false`
     - `island.order`: `["music", "plugin:metrolist:hub", "plugin:metrolist:lyrics"]`
     - `island.pinned`: `["music", "plugin:metrolist:hub", "plugin:metrolist:lyrics"]`
     - `island.pinnedAlways`: `["music", "plugin:metrolist:hub", "plugin:metrolist:lyrics"]`
   - Ensures `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` does **not** have `Dynamic Island` autostarting directly, and instead registers `MetrolistDynamicIslandSync` -> `"C:\Users\didi\AppData\Local\Programs\Metrolist\island-sync\metrolist-island-sync.exe"`.
3. **Lifecycle Loop (every 1.5 seconds):**
   - Checks `Process.GetProcessesByName("Metrolist")`.
   - **When `Metrolist` is running** and `dynamic-island` is NOT running: ensures plugin registry is present, then starts `C:\Users\didi\AppData\Local\Programs\Metrolist\island\dynamic-island.exe`.
   - **When `Metrolist` is NOT running** and `dynamic-island` IS running (after a 2-second debounce so brief Metrolist restarts don't flicker): terminates `dynamic-island.exe` cleanly so the Dynamic Island disappears from the desktop.

---

## 6. What Is Left to the Builder

- Exact CSS visual polish of `hub.html` and `lyrics.html` (matching `windows-dynamic-island`'s `--island-text`, `--island-card`, `--island-accent` variables and crisp dark glass layout, with proper contrast and keyboard focus).
- Exact JSON field mapping for Metrolist v14.2.0's `/api/v1/operations` responses (e.g. handling both snake_case and camelCase fields defensively in `MetrolistCtl.cs` and `hub.js`).
- End-to-end verification tests:
  1. Unit/CLI self-check of `metrolist-ctl.exe` (`status`, `focus`, LRC parser check).
  2. Live lifecycle check on the user's laptop: verify `dynamic-island.exe` launches immediately because `Metrolist.exe` is currently running, verify `GET http://127.0.0.1:5199/status` responds with live Metrolist media state, and verify `registry.json` + `settings.json` load cleanly with zero plugin errors.
