# Metrolist Dynamic Island Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Install `HeyyCzer/windows-dynamic-island` v0.6.4 inside the Metrolist directory, equip it with a dedicated `metrolist` Dynamic Island plugin (Song Search, Playlists, Synced Lyrics, and Win32 Window Focus), and bind its lifecycle via `metrolist-island-sync.exe` so the Dynamic Island appears only when `Metrolist.exe` runs and closes when `Metrolist.exe` exits.

**Architecture:** Extract official portable `dynamic-island.exe` under `island\`, build two zero-console `/target:winexe` helpers (`metrolist-ctl.exe` for localhost Remote API + Win32 focus, `metrolist-island-sync.exe` for `%APPDATA%\com.heyyczer.dynamicisland` seeding + process lifecycle sync) using Windows' built-in `.NET Framework 4` `csc.exe`, and load an SDK `1.1` plugin (`island-plugin\`) in Developer Mode with non-Metrolist modules turned off by default.

**Tech Stack:** `windows-dynamic-island` v0.6.4 (Tauri v2 / WebView2, Plugin SDK 1.1), C# 5 (`.NET Framework 4.x` `csc.exe`, Win32 P/Invoke, `HttpWebRequest`), Vanilla ES Modules / HTML5 / CSS3, Node.js v24 `node:test` for automated verification.

**Spec:** `c:\Users\didi\AppData\Local\Programs\Metrolist\docs\superpowers\specs\2026-12-18-metrolist-dynamic-island-design.md`

## Global Constraints

- Active workspace `C:\Users\didi\AppData\Local\Programs\Metrolist` is a live installed program folder (not a Git repository); never initialize Git or modify files inside `app\` or `manager\`.
- Never download external compilers (no JDK 25, Rust, Bun, or Visual Studio Build Tools); compile C# helpers exclusively with `C:\Windows\Microsoft.NET\Framework64\v4.0.30319\csc.exe /target:winexe /optimize+`.
- Both `.exe` helpers MUST be compiled as `WindowsGui` (`PE Subsystem == 2`) so `ShellExecuteW` and background startup never flash a console window.
- `windows-dynamic-island` v0.6.4 portable zip (`https://github.com/HeyyCzer/windows-dynamic-island/releases/download/v0.6.4/Dynamic.Island_0.6.4_x64-portable.zip`) MUST match SHA-256 `087fb9c1285f18c075935e32d12e97a4bfcc705f9b457fadc529589af06eefcf`.
- Plugin manifest MUST target `"sdk": "1.1"`, id `"metrolist"`, and declare exact permissions: `provider:music`, `media:control`, `network:lrclib.net`, `fs:read:$LOCALAPPDATA/Programs/Metrolist/island-plugin/state/**`, `launch:$LOCALAPPDATA/Programs/Metrolist/app/Metrolist.exe`, `launch:$LOCALAPPDATA/Programs/Metrolist/island-plugin/metrolist-ctl.exe`.
- Metrolist Remote API token lives only in `island-plugin\config.json` (never inside `island-plugin\state\`), and HTTP requests to `127.0.0.1` MUST omit any `Origin` header.

## Review Focus

1. **Remote API disabled, unreachable, or `401 Unauthorized`:** `metrolist-ctl.exe` must still atomically write JSON containing the exact `requestId`, `"ok": false`, `"configured": <bool>`, `"connected": false`, and `"error": "<reason>"` within 4 seconds so the UI never hangs waiting for a response.
2. **`Metrolist.exe` hidden in system tray (`IsWindowVisible == false`):** `metrolist-ctl.exe focus` must fall back to showing/restoring a hidden `Metrolist.exe` window or invoking `app\Metrolist.exe` (triggering Metrolist's single-instance restore) when no visible top-level window exists.
3. **Rapid consecutive clicks in Dynamic Island Hub while `metrolist-ctl.exe` is still exiting:** `ctlQueue` in `lib.mjs` must serialize calls, wait for `island.apps.isRunning` to clear before calling `island.apps.launch`, and match `response.requestId === requestId`.
4. **Tracks with `[mm:ss.xxx]` 3-digit millisecond LRC tags, multi-timestamp lines, `instrumental: true`, or plain-only lyrics on `lrclib.net`:** `parseLrc` and `resolveLyricsPayload` in `lib.mjs` must handle all four cases without throwing or showing a blank screen.
5. **Preserving user theme edits & surviving brief Metrolist restarts:** `metrolist-island-sync.exe` must write default module flags only when `_metrolistSeeded` is absent in `settings.json` (keeping user appearance settings intact on later launches) and wait 2.5 seconds after `Metrolist.exe` disappears before closing `dynamic-island.exe`.

---

### Task 1: Download, Verify & Unpack `windows-dynamic-island` v0.6.4 Portable

**Files:**
- Create: `C:\Users\didi\AppData\Local\Programs\Metrolist\island\dynamic-island.exe` (extracted from release archive)
- Test: `C:\Users\didi\AppData\Local\Programs\Metrolist\island-sync\tests\test-install.mjs`

**Interfaces:**
- Consumes: Official GitHub Release asset `Dynamic.Island_0.6.4_x64-portable.zip`
- Produces: Executable `C:\Users\didi\AppData\Local\Programs\Metrolist\island\dynamic-island.exe` verified against upstream SHA-256

- [x] **Step 1: Write the failing installation verification test**

Create `island-sync\tests\test-install.mjs` using `node:test` and `node:assert/strict` asserting:
- `island\dynamic-island.exe` exists and size is > 3,000,000 bytes
- `island\.portable-sha256` records `087fb9c1285f18c075935e32d12e97a4bfcc705f9b457fadc529589af06eefcf`

- [x] **Step 2: Run test to verify it fails**

Run: `node --test "C:\Users\didi\AppData\Local\Programs\Metrolist\island-sync\tests\test-install.mjs"`
Expected: FAIL (`dynamic-island.exe` does not exist)

- [x] **Step 3: Download, verify SHA-256, and extract `Dynamic.Island_0.6.4_x64-portable.zip`**

Download to a temporary zip under `island\`, assert `Get-FileHash -Algorithm SHA256` equals `087FB9C1285F18C075935E32D12E97A4BFCC705F9B457FADC529589AF06EEFCF` (abort and delete on mismatch), expand into `C:\Users\didi\AppData\Local\Programs\Metrolist\island\`, write `island\.portable-sha256`, and remove the zip.

- [x] **Step 4: Run test to verify it passes**

Run: `node --test "C:\Users\didi\AppData\Local\Programs\Metrolist\island-sync\tests\test-install.mjs"`
Expected: PASS

---

### Task 2: Build & Test `metrolist-ctl.exe` (Local Remote API & Win32 Focus Bridge)

**Files:**
- Create: `C:\Users\didi\AppData\Local\Programs\Metrolist\island-sync\src\MetrolistCtl.cs`
- Create: `C:\Users\didi\AppData\Local\Programs\Metrolist\island-plugin\metrolist-ctl.exe`
- Test: `C:\Users\didi\AppData\Local\Programs\Metrolist\island-sync\tests\test-ctl.mjs`

**Interfaces:**
- Consumes: `island-plugin\config.json` (`{ "port": 8765, "token": "<bearer>" }`, optional `--config <path>` and `--state-dir <path>` overrides for isolated testing)
- Produces: `island-plugin\metrolist-ctl.exe` supporting CLI verbs:
  - `focus <reqId>` → writes `state\last_action.json`: `{ requestId, ok, action: "focus", focused: bool, launchedFallback: bool, error? }`
  - `configure <reqId> <port> <token>` → writes `config.json` (outside `state\`), probes `/api/v1/operations` + `/api/v1/now_playing`, writes `state\status.json`: `{ requestId, ok, configured: bool, connected: bool, port: int, nowPlaying?, operations?, error? }`
  - `status <reqId>` → probes `/api/v1/now_playing`, writes `state\status.json`
  - `search <reqId> <query>` → calls `POST /api/v1/search_songs` (`{"query": "<query>"}`), writes `state\search.json`: `{ requestId, ok, query, data, error? }`
  - `playlists <reqId>` → calls `POST /api/v1/list_playlists` (`{}`), writes `state\playlists.json`: `{ requestId, ok, mode: "list", data, error? }`
  - `playlist-songs <reqId> <playlistId>` → calls `POST /api/v1/get_playlist` (`{"playlist_id": "<playlistId>"}`), writes `state\playlists.json`: `{ requestId, ok, mode: "detail", playlistId, data, error? }`
  - `play-songs <reqId> <csvVideoIds> [shuffle]` → calls `POST /api/v1/play` (`{"video_ids": [...], "shuffle": bool}`), writes `state\last_action.json`
  - `play-playlist <reqId> <playlistId> [shuffle]` → calls `POST /api/v1/play` (`{"playlist_id": "<playlistId>", "shuffle": bool}`), writes `state\last_action.json`
  - `control <reqId> <toggle|pause|resume|next|previous>` → calls `POST /api/v1/playback_control` (`{"action": "<op>"}`), writes `state\last_action.json`

- [x] **Step 1: Write the failing test suite for `metrolist-ctl.exe`**

Create `island-sync\tests\test-ctl.mjs` testing against an ephemeral `node:http` mock Metrolist Remote API server and temp `--config` / `--state-dir`:
- Verifies PE header subsystem of `metrolist-ctl.exe` is `2` (`IMAGE_SUBSYSTEM_WINDOWS_GUI`, zero console popup).
- Verifies `status` when unconfigured writes `{ requestId, ok: false, configured: false, connected: false }`.
- Verifies `configure` saves token outside `state\`, sends `Authorization: Bearer test-tok` with **no** `Origin` header, and writes `connected: true` to `status.json` without leaking the token into `status.json`.
- Verifies `401` and connection-refused responses still write atomic JSON with matching `requestId`, `ok: false`, and readable `error` (Review Focus #1).
- Verifies `search`, `playlists`, `playlist-songs`, `play-songs`, `play-playlist`, and `control` hit exact `/api/v1/*` routes and preserve JSON payloads.
- Verifies `focus` returns `ok: true` with `requestId` against the live/mock process check (Review Focus #2: hidden/tray fallback path exists when no visible window is found).

- [x] **Step 2: Run test to verify it fails**

Run: `node --test "C:\Users\didi\AppData\Local\Programs\Metrolist\island-sync\tests\test-ctl.mjs"`
Expected: FAIL (`metrolist-ctl.exe` not built yet)

- [x] **Step 3: Implement `MetrolistCtl.cs` and compile `island-plugin\metrolist-ctl.exe`**

Use `System.Web.Script.Serialization.JavaScriptSerializer` (`System.Web.Extensions.dll`) for dependency-free JSON serialization/parsing in `.NET Framework 4`, `HttpWebRequest` (4000 ms timeout, `Proxy = null`, UTF-8 JSON), atomic `.tmp` + `File.Copy(..., overwrite: true)` + `File.Delete(.tmp)` writes, and Win32 `EnumWindows` + `QueryFullProcessImageName` + `ShowWindow` + `AttachThreadInput` + `SetForegroundWindow` (falling back to launching `app\Metrolist.exe` when `Metrolist` has no visible top-level window so single-instance wakes the tray UI).
Compile with:
`& 'C:\Windows\Microsoft.NET\Framework64\v4.0.30319\csc.exe' /nologo /optimize+ /target:winexe /r:System.Web.Extensions.dll /out:'C:\Users\didi\AppData\Local\Programs\Metrolist\island-plugin\metrolist-ctl.exe' 'C:\Users\didi\AppData\Local\Programs\Metrolist\island-sync\src\MetrolistCtl.cs'`

- [x] **Step 4: Run test to verify it passes**

Run: `node --test "C:\Users\didi\AppData\Local\Programs\Metrolist\island-sync\tests\test-ctl.mjs"`
Expected: PASS (all subtests green)

---

### Task 3: Build & Test `island-plugin\` (`metrolist` Dynamic Island SDK 1.1 Plugin)

**Files:**
- Create: `C:\Users\didi\AppData\Local\Programs\Metrolist\island-plugin\plugin.json`
- Create: `C:\Users\didi\AppData\Local\Programs\Metrolist\island-plugin\icon.svg`
- Create: `C:\Users\didi\AppData\Local\Programs\Metrolist\island-plugin\locales\en.json`
- Create: `C:\Users\didi\AppData\Local\Programs\Metrolist\island-plugin\locales\id.json`
- Create: `C:\Users\didi\AppData\Local\Programs\Metrolist\island-plugin\lib.mjs`
- Create: `C:\Users\didi\AppData\Local\Programs\Metrolist\island-plugin\styles.css`
- Create: `C:\Users\didi\AppData\Local\Programs\Metrolist\island-plugin\background.js`
- Create: `C:\Users\didi\AppData\Local\Programs\Metrolist\island-plugin\hub.html`
- Create: `C:\Users\didi\AppData\Local\Programs\Metrolist\island-plugin\hub.js`
- Create: `C:\Users\didi\AppData\Local\Programs\Metrolist\island-plugin\lyrics.html`
- Create: `C:\Users\didi\AppData\Local\Programs\Metrolist\island-plugin\lyrics.js`
- Test: `C:\Users\didi\AppData\Local\Programs\Metrolist\island-sync\tests\test-plugin.mjs`

**Interfaces:**
- Consumes: `metrolist-ctl.exe` CLI & `state\*.json` outputs from Task 2; `window.island` SDK 1.1 API (`providers.get/subscribe("music")`, `media.control`, `net.fetch`, `fs.readText`, `apps.isRunning/launch`, `focus`, `storage`)
- Produces:
  - `lib.mjs` exports:
    - `parseLrc(lrcText: string): Array<{ timeMs: number, text: string }>`
    - `activeLyricIndex(lines: Array<{ timeMs: number }>, positionMs: number): number`
    - `extrapolatePositionMs(music: { playing?: boolean, positionMs?: number, positionAt?: number, durationMs?: number }, nowMs: number): number`
    - `resolveLyricsPayload(apiRecord: object | null): { kind: "synced" | "plain" | "instrumental" | "empty", lines: Array<{ timeMs: number, text: string }>, plainText: string }`
    - `createCtlRunner(deps: { isRunning, launch, readText, sleep, now }): (args: string[], stateFile: string) => Promise<object>`
    - `normalizeSongs(raw: unknown): Array<{ videoId: string, title: string, artist: string, duration?: string }>`
    - `normalizePlaylists(raw: unknown): Array<{ id: string, title: string, count?: number }>`
  - Valid Developer Mode plugin package at `C:\Users\didi\AppData\Local\Programs\Metrolist\island-plugin` exposing modules `hub` (`560×280`) and `lyrics` (`560×240`)

- [x] **Step 1: Write the failing test suite for plugin manifest & pure logic**

Create `island-sync\tests\test-plugin.mjs` asserting:
- `plugin.json` conforms to `windows-dynamic-island` SDK 1.1 manifest schema (`id === "metrolist"`, `sdk === "1.1"`, all referenced files exist relative to `island-plugin\`, every `name`/`description`/`title` key resolves in both `locales/en.json` and `locales/id.json`, all 6 permissions match `permissions.md` syntax).
- `parseLrc`, `activeLyricIndex`, `extrapolatePositionMs`, and `resolveLyricsPayload` handle `[01:02.34]`, `[01:02.345]`, multi-timestamp lines, `instrumental: true`, and plain lyrics fallback (Review Focus #4).
- `createCtlRunner` serializes concurrent calls, waits while `isRunning` returns `true`, launches `metrolist-ctl.exe` with `quiet: true`, and resolves only when `readText` returns JSON matching the generated `requestId` (Review Focus #3).
- `normalizeSongs` and `normalizePlaylists` handle snake_case and camelCase shapes returned by Metrolist's Remote API.

- [x] **Step 2: Run test to verify it fails**

Run: `node --test "C:\Users\didi\AppData\Local\Programs\Metrolist\island-sync\tests\test-plugin.mjs"`
Expected: FAIL (`lib.mjs` / `plugin.json` missing)

- [x] **Step 3: Implement `lib.mjs`, `plugin.json`, locales, `background.js`, `hub.html/js`, `lyrics.html/js`, and `styles.css`**

- `background.js`: Subscribes to `provider:music`; sets `island.setView("hub", ...)` / `island.setView("lyrics", ...)` icon & accent (`#ff4e6b`) without hijacking the compact pill from `music` (which already renders track + live visualizer at priority 50).
- `hub.html` + `hub.js`: Dark Dynamic Island glass UI with Now-Playing header + **"Buka Metrolist"** button (`focus` or `apps.launch("$LOCALAPPDATA/Programs/Metrolist/app/Metrolist.exe")`), plus **Cari Lagu**, **Playlist**, and **API** tabs. Calls `island.focus()` on text input focus so WebView2 routes keystrokes to the search/token inputs.
- `lyrics.html` + `lyrics.js`: Subscribes to `provider:music`, queries `https://lrclib.net/api/get` then `/api/search` via `island.net.fetch`, caches by `title|artist` in `island.storage`, and highlights/auto-scrolls the current synced lyric line every 120 ms.

- [x] **Step 4: Run test to verify it passes**

Run: `node --test "C:\Users\didi\AppData\Local\Programs\Metrolist\island-sync\tests\test-plugin.mjs"`
Expected: PASS

---

### Task 4: Build & Test `metrolist-island-sync.exe` Lifecycle Watcher + Live Laptop Trial

**Files:**
- Create: `C:\Users\didi\AppData\Local\Programs\Metrolist\island-sync\src\MetrolistIslandSync.cs`
- Create: `C:\Users\didi\AppData\Local\Programs\Metrolist\island-sync\metrolist-island-sync.exe`
- Test: `C:\Users\didi\AppData\Local\Programs\Metrolist\island-sync\tests\test-sync.mjs`

**Interfaces:**
- Consumes: `island\dynamic-island.exe` (Task 1), `island-plugin\` (Task 3)
- Produces:
  - `island-sync\metrolist-island-sync.exe` supporting flags:
    - *(no args)*: Seeds `%APPDATA%\com.heyyczer.dynamicisland`, ensures `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\MetrolistDynamicIslandSync` is set (and removes any direct `Dynamic Island` Run entry), acquires mutex `Local\MetrolistDynamicIslandSync`, and runs the 1.5s Metrolist → Dynamic Island lifecycle loop (2.5s exit debounce).
    - `--seed-only [--appdata <dir>] [--no-registry]`: Runs idempotent config + plugin registry seeding and exits `0` (for deterministic testing).
    - `--reset-config`: Re-applies Metrolist-only module layout defaults to `settings.json`.
    - `--stop`: Signals/terminates running `metrolist-island-sync` and `dynamic-island` processes cleanly.

- [x] **Step 1: Write the failing test suite for `metrolist-island-sync.exe`**

Create `island-sync\tests\test-sync.mjs` asserting:
- PE header subsystem of `metrolist-island-sync.exe` is `2` (`IMAGE_SUBSYSTEM_WINDOWS_GUI`).
- `--seed-only --appdata <tempDir> --no-registry` creates `com.heyyczer.dynamicisland\settings.json` with `module.music.enabled === true`, `module.activities.enabled === true`, all 10 non-Metrolist built-in modules `false`, `island.pinnedAlways` equal to `["music", "plugin:metrolist:hub", "plugin:metrolist:lyrics"]`, and `_metrolistSeeded === true`.
- Running `--seed-only` a second time after a user edits `"appearance.style": "windows"` or `"module.clock.enabled": true` preserves the user's edited values while still repairing `plugins\registry.json` if missing (Review Focus #5).
- `plugins\registry.json` contains `installed.metrolist` with `devPath` pointing to the canonical `island-plugin` directory and all 6 exact permissions in `granted`.

- [x] **Step 2: Run test to verify it fails**

Run: `node --test "C:\Users\didi\AppData\Local\Programs\Metrolist\island-sync\tests\test-sync.mjs"`
Expected: FAIL (`metrolist-island-sync.exe` not built yet)

- [x] **Step 3: Implement `MetrolistIslandSync.cs` and compile `island-sync\metrolist-island-sync.exe`**

Compile with:
`& 'C:\Windows\Microsoft.NET\Framework64\v4.0.30319\csc.exe' /nologo /optimize+ /target:winexe /r:System.Web.Extensions.dll /out:'C:\Users\didi\AppData\Local\Programs\Metrolist\island-sync\metrolist-island-sync.exe' 'C:\Users\didi\AppData\Local\Programs\Metrolist\island-sync\src\MetrolistIslandSync.cs'`

- [x] **Step 4: Run full automated test suite across Tasks 1–4**

Run: `node --test "C:\Users\didi\AppData\Local\Programs\Metrolist\island-sync\tests\test-install.mjs" "C:\Users\didi\AppData\Local\Programs\Metrolist\island-sync\tests\test-ctl.mjs" "C:\Users\didi\AppData\Local\Programs\Metrolist\island-sync\tests\test-plugin.mjs" "C:\Users\didi\AppData\Local\Programs\Metrolist\island-sync\tests\test-sync.mjs"`
Expected: PASS (100% pass rate)

- [x] **Step 5: Launch live on laptop & verify end-to-end with running `Metrolist.exe`**

1. Start `C:\Users\didi\AppData\Local\Programs\Metrolist\island-sync\metrolist-island-sync.exe`.
2. Wait 3 seconds and assert:
   - `Get-Process metrolist-island-sync, dynamic-island, Metrolist` shows all 3 running.
   - `%APPDATA%\com.heyyczer.dynamicisland\plugins\registry.json` and `settings.json` exist and are valid JSON.
   - `Invoke-RestMethod http://127.0.0.1:5199/status` responds `200 OK` with live media data from `Metrolist.Desktop`.
