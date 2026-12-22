import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { pathToFileURL } from "node:url";

const ROOT = "C:\\Users\\didi\\AppData\\Local\\Programs\\Metrolist";
const PLUGIN_DIR = path.join(ROOT, "island-plugin");

function resolveDotKey(obj, dotted) {
  return dotted.split(".").reduce((acc, part) => (acc && typeof acc === "object" ? acc[part] : undefined), obj);
}

test("Task 3: plugin.json, locales, assets, and HTML/CSS pass SDK 1.1 & accessibility/copy gates", () => {
  const manifestPath = path.join(PLUGIN_DIR, "plugin.json");
  assert.equal(fs.existsSync(manifestPath), true, "plugin.json must exist");
  const manifest = JSON.parse(fs.readFileSync(manifestPath, "utf8"));

  assert.equal(manifest.id, "metrolist");
  assert.equal(manifest.sdk, "1.1");
  assert.match(manifest.version, /^\d+\.\d+\.\d+$/);
  assert.equal(fs.existsSync(path.join(PLUGIN_DIR, manifest.icon)), true, "icon must exist");
  assert.equal(fs.existsSync(path.join(PLUGIN_DIR, manifest.background)), true, "background script must exist");

  const expectedPerms = [
    "provider:music",
    "media:control",
    "network:lrclib.net",
    "fs:read:$LOCALAPPDATA/Programs/Metrolist/island-plugin/state/**",
    "launch:$LOCALAPPDATA/Programs/Metrolist/app/Metrolist.exe",
    "launch:$LOCALAPPDATA/Programs/Metrolist/island-plugin/metrolist-ctl.exe",
  ];
  assert.deepEqual(manifest.permissions, expectedPerms);

  const en = JSON.parse(fs.readFileSync(path.join(PLUGIN_DIR, "locales", "en.json"), "utf8"));
  const id = JSON.parse(fs.readFileSync(path.join(PLUGIN_DIR, "locales", "id.json"), "utf8"));

  for (const key of [manifest.name, manifest.description, ...manifest.modules.map((m) => m.title)]) {
    assert.equal(typeof resolveDotKey(en, key), "string", `en.json missing ${key}`);
    assert.equal(typeof resolveDotKey(id, key), "string", `id.json missing ${key}`);
  }

  assert.equal(manifest.modules.length, 2);
  for (const mod of manifest.modules) {
    const panelPath = path.join(PLUGIN_DIR, mod.panel);
    assert.equal(fs.existsSync(panelPath), true, `Panel ${mod.panel} must exist`);
    assert.ok(mod.size.width >= 160 && mod.size.width <= 900);
    assert.ok(mod.size.height >= 60 && mod.size.height <= 600);

    const html = fs.readFileSync(panelPath, "utf8");
    assert.equal(html.includes("\u2014"), false, `${mod.panel} must not contain em-dash characters`);
    assert.match(html, /<html\s+lang=/i);
    assert.match(html, /<main[\s>]/i);
  }

  assert.equal(JSON.stringify(en).includes("\u2014"), false, "en.json must not contain em-dash");
  assert.equal(JSON.stringify(id).includes("\u2014"), false, "id.json must not contain em-dash");

  const css = fs.readFileSync(path.join(PLUGIN_DIR, "styles.css"), "utf8");
  assert.match(css, /:focus-visible/);
  assert.match(css, /cursor:\s*pointer/);
  assert.match(css, /prefers-reduced-motion:\s*reduce/);
});

test("Task 3 (Review Focus #4): parseLrc, activeLyricIndex, extrapolatePositionMs, and resolveLyricsPayload handle edge cases", async () => {
  const libUrl = pathToFileURL(path.join(PLUGIN_DIR, "lib.mjs")).href;
  const lib = await import(libUrl);

  const lrc = [
    "[ar:Raim Laode]",
    "[ti:Komang]",
    "[00:05.50]Baris pertama",
    "[00:12.345][00:30.00]Reff berulang",
    "[01:02.05]Baris akhir",
  ].join("\n");

  const lines = lib.parseLrc(lrc);
  assert.deepEqual(lines, [
    { timeMs: 5500, text: "Baris pertama" },
    { timeMs: 12345, text: "Reff berulang" },
    { timeMs: 30000, text: "Reff berulang" },
    { timeMs: 62050, text: "Baris akhir" },
  ]);

  assert.equal(lib.activeLyricIndex(lines, 1000), -1);
  assert.equal(lib.activeLyricIndex(lines, 5500), 0);
  assert.equal(lib.activeLyricIndex(lines, 19000), 1);
  assert.equal(lib.activeLyricIndex(lines, 99000), 3);

  assert.equal(
    lib.extrapolatePositionMs({ playing: true, positionMs: 10000, positionAt: 5000, durationMs: 20000 }, 8500),
    13500
  );
  assert.equal(
    lib.extrapolatePositionMs({ playing: true, positionMs: 19000, positionAt: 5000, durationMs: 20000 }, 9000),
    20000
  );
  assert.equal(
    lib.extrapolatePositionMs({ playing: false, positionMs: 10000, positionAt: 5000, durationMs: 20000 }, 9000),
    10000
  );

  assert.equal(lib.resolveLyricsPayload({ instrumental: true }).kind, "instrumental");
  assert.equal(lib.resolveLyricsPayload({ syncedLyrics: null, plainLyrics: "Bait satu\nBait dua" }).kind, "plain");
  assert.equal(lib.resolveLyricsPayload({ syncedLyrics: "[00:01.00]Halo" }).kind, "synced");
  assert.equal(lib.resolveLyricsPayload(null).kind, "empty");
});

test("Task 3 (Review Focus #3): createCtlRunner serializes rapid calls, waits for isRunning=false, and matches requestId", async () => {
  const libUrl = pathToFileURL(path.join(PLUGIN_DIR, "lib.mjs")).href;
  const lib = await import(libUrl);

  let runningChecks = 0;
  let activeLaunch = false;
  const launches = [];
  const files = new Map();
  let clock = 1000;

  const runner = lib.createCtlRunner({
    isRunning: async () => {
      runningChecks++;
      // Simulate previous process still exiting on the very first check
      return runningChecks === 1 || activeLaunch;
    },
    launch: async (target, opts) => {
      assert.equal(activeLaunch, false, "Must never launch two metrolist-ctl processes concurrently");
      activeLaunch = true;
      launches.push({ target, opts });
      const [verb, reqId] = opts.args;
      // First read returns stale requestId, second returns matching requestId
      setTimeout(() => {
        activeLaunch = false;
        const fileKey = verb === "search" ? "search.json" : "status.json";
        files.set(fileKey, JSON.stringify({ requestId: reqId, ok: true, verb }));
      }, 10);
      return true;
    },
    readText: async (virtualPath) => {
      const name = virtualPath.split("/").pop();
      return files.get(name) ?? JSON.stringify({ requestId: "stale-id", ok: false });
    },
    sleep: (ms) => new Promise((r) => setTimeout(r, Math.min(ms, 8))),
    now: () => (clock += 25),
  });

  const [r1, r2] = await Promise.all([
    runner(["status"], "status.json"),
    runner(["search", "Komang"], "search.json"),
  ]);

  assert.equal(r1.ok, true);
  assert.equal(r1.verb, "status");
  assert.equal(r2.ok, true);
  assert.equal(r2.verb, "search");
  assert.equal(launches.length, 2);
  assert.equal(launches[0].opts.quiet, true);
});

test("Task 3: normalizeSongs and normalizePlaylists handle Metrolist Remote API snake_case and camelCase payloads", async () => {
  const libUrl = pathToFileURL(path.join(PLUGIN_DIR, "lib.mjs")).href;
  const lib = await import(libUrl);

  const songs = lib.normalizeSongs({
    songs: [
      { video_id: "abc12345678", title: "iqro'", artist: "Raim Laode", duration: "3:42" },
      { id: "xyz98765432", title: "Komang", artists: [{ name: "Raim Laode" }], duration_seconds: 222 },
    ],
  });
  assert.equal(songs.length, 2);
  assert.equal(songs[0].videoId, "abc12345678");
  assert.equal(songs[1].videoId, "xyz98765432");
  assert.equal(songs[1].artist, "Raim Laode");
  assert.equal(songs[1].duration, "3:42");

  const playlists = lib.normalizePlaylists({
    playlists: [
      { id: "PL_01", name: "Lagu Santai", song_count: 18, editable: true },
      { playlist_id: "PL_02", title: "Fokus Kerja", count: 7 },
    ],
  });
  assert.equal(playlists.length, 2);
  assert.deepEqual(playlists[0], { id: "PL_01", title: "Lagu Santai", count: 18, editable: true });
  assert.deepEqual(playlists[1], { id: "PL_02", title: "Fokus Kerja", count: 7, editable: false });
});

test("Task 3 (Important #2, #5, #7): createCtlRunner handles launch=false/stuck busy, pruneLyricsCacheIndex bounds storage, and CSS/ARIA meet WCAG AA", async () => {
  const libUrl = pathToFileURL(path.join(PLUGIN_DIR, "lib.mjs")).href;
  const lib = await import(libUrl);

  // 1. launch() returning false fails fast without polling 5.5s
  let readCalls = 0;
  let fakeNow = 1000;
  const fastFailRunner = lib.createCtlRunner({
    isRunning: async () => false,
    launch: async () => false,
    readText: async () => {
      readCalls++;
      return null;
    },
    sleep: async () => {},
    now: () => (fakeNow += 1000),
  });
  const resFalse = await fastFailRunner(["status"], "status.json");
  assert.equal(resFalse.ok, false);
  assert.equal(readCalls, 0, "Must not poll state file if apps.launch returned false");

  // 2. Bounded LRU index for 1MB island.storage cap
  assert.equal(typeof lib.pruneLyricsCacheIndex, "function", "pruneLyricsCacheIndex must be exported");
  let idx = ["k1", "k2", "k3"];
  const r1 = lib.pruneLyricsCacheIndex(idx, "k2", 3);
  assert.deepEqual(r1.index, ["k1", "k3", "k2"]);
  assert.deepEqual(r1.evicted, []);
  const r2 = lib.pruneLyricsCacheIndex(r1.index, "k4", 3);
  assert.deepEqual(r2.index, ["k3", "k2", "k4"]);
  assert.deepEqual(r2.evicted, ["k1"]);

  // 3. WCAG AA & ARIA checks on lyrics.html, hub.html, styles.css
  const lyricsHtml = fs.readFileSync(path.join(PLUGIN_DIR, "lyrics.html"), "utf8");
  assert.equal(
    /id="lyrics-box"[^>]*aria-live/i.test(lyricsHtml),
    false,
    "lyrics-box must not have aria-live on the whole lyric container"
  );
  const hubHtml = fs.readFileSync(path.join(PLUGIN_DIR, "hub.html"), "utf8");
  assert.match(hubHtml, /id="tab-search"[^>]*tabindex="0"/i);
  assert.match(hubHtml, /id="tab-playlists"[^>]*tabindex="-1"/i);

  const css = fs.readFileSync(path.join(PLUGIN_DIR, "styles.css"), "utf8");
  assert.equal(css.includes("var(--island-text"), false, "Fixed dark surfaces must pair with fixed light --ml-text");
  assert.equal(css.includes("#e43a5f"), false, "Hover color #e43a5f failed WCAG AA 4.5:1 with white text");
});
