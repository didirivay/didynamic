import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import http from "node:http";
import { execFile } from "node:child_process";
import { promisify } from "node:util";

const execFileAsync = promisify(execFile);
const ROOT = "C:\\Users\\didi\\AppData\\Local\\Programs\\Metrolist";
const CTL_EXE = path.join(ROOT, "island-plugin", "metrolist-ctl.exe");

function readPeSubsystem(exePath) {
  const buf = fs.readFileSync(exePath);
  assert.equal(buf.toString("ascii", 0, 2), "MZ");
  const peOffset = buf.readUInt32LE(0x3c);
  assert.equal(buf.toString("ascii", peOffset, peOffset + 4), "PE\0\0");
  // OptionalHeader starts at peOffset + 24; Subsystem is at OptionalHeader + 68
  return buf.readUInt16LE(peOffset + 24 + 68);
}

function startMockMetrolistApi() {
  const requests = [];
  let forceUnauthorized = false;

  const server = http.createServer((req, res) => {
    let body = "";
    req.on("data", (chunk) => {
      body += chunk;
    });
    req.on("end", () => {
      requests.push({
        method: req.method,
        url: req.url,
        headers: req.headers,
        body: body ? JSON.parse(body) : null,
      });

      if (req.headers.origin) {
        res.writeHead(403, { "Content-Type": "application/json" });
        res.end(JSON.stringify({ error: "Origin header forbidden" }));
        return;
      }
      if (forceUnauthorized || req.headers.authorization !== "Bearer secret-token-123") {
        res.writeHead(401, { "Content-Type": "application/json" });
        res.end(JSON.stringify({ error: "Invalid client token" }));
        return;
      }

      res.writeHead(200, { "Content-Type": "application/json" });
      if (req.method === "GET" && req.url === "/api/v1/operations") {
        res.end(JSON.stringify({ operations: ["search_songs", "list_playlists", "get_playlist", "play", "playback_control", "now_playing"] }));
      } else if (req.method === "POST" && req.url === "/api/v1/now_playing") {
        res.end(JSON.stringify({ playing: false, title: "iqro'", artist: "Raim Laode", position_ms: 42000, queue_length: 5 }));
      } else if (req.method === "POST" && req.url === "/api/v1/search_songs") {
        res.end(JSON.stringify({ songs: [{ video_id: "vid_001", title: "Komang", artist: "Raim Laode" }] }));
      } else if (req.method === "POST" && req.url === "/api/v1/list_playlists") {
        res.end(JSON.stringify({ playlists: [{ id: "pl_1", name: "Favorit Malam", song_count: 12 }] }));
      } else if (req.method === "POST" && req.url === "/api/v1/get_playlist") {
        const parsed = body ? JSON.parse(body) : {};
        res.end(JSON.stringify({ playlist_id: parsed.playlist_id, songs: [{ video_id: "vid_002", title: "Lesung Pipi", artist: "Raim Laode" }] }));
      } else if (req.method === "POST" && req.url === "/api/v1/play") {
        res.end(JSON.stringify({ queued: 1 }));
      } else if (req.method === "POST" && req.url === "/api/v1/playback_control") {
        res.end(JSON.stringify({ status: "ok" }));
      } else {
        res.writeHead(404, { "Content-Type": "application/json" });
        res.end(JSON.stringify({ error: "Unknown operation" }));
      }
    });
  });

  return new Promise((resolve) => {
    server.listen(0, "127.0.0.1", () => {
      const { port } = server.address();
      resolve({
        port,
        requests,
        setUnauthorized: (v) => {
          forceUnauthorized = v;
        },
        close: () => new Promise((r) => server.close(r)),
      });
    });
  });
}

test("Task 2: metrolist-ctl.exe exists and is compiled as WindowsGui (PE Subsystem == 2, no console window)", () => {
  assert.equal(fs.existsSync(CTL_EXE), true, "metrolist-ctl.exe must exist");
  assert.equal(readPeSubsystem(CTL_EXE), 2, "Must be compiled with /target:winexe (Subsystem 2)");
});

test("Task 2: metrolist-ctl.exe handles unconfigured, configure, 401, connection-refused, search, playlists, play, and control atomically", async () => {
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), "metrolist-ctl-test-"));
  const cfgPath = path.join(tmpDir, "config.json");
  const stateDir = path.join(tmpDir, "state");
  const api = await startMockMetrolistApi();

  const runCtl = async (...args) => {
    await execFileAsync(CTL_EXE, ["--config", cfgPath, "--state-dir", stateDir, ...args], { timeout: 8000 });
  };

  try {
    // 1. Unconfigured status
    await runCtl("status", "req-unconf");
    const unconf = JSON.parse(fs.readFileSync(path.join(stateDir, "status.json"), "utf8"));
    assert.equal(unconf.requestId, "req-unconf");
    assert.equal(unconf.ok, false);
    assert.equal(unconf.configured, false);
    assert.equal(unconf.connected, false);

    // 2. Configure with valid token (must not send Origin header, must not leak token to state/)
    await runCtl("configure", "req-cfg-1", String(api.port), "secret-token-123");
    assert.equal(fs.existsSync(cfgPath), true, "config.json created outside stateDir");
    const statusRaw = fs.readFileSync(path.join(stateDir, "status.json"), "utf8");
    assert.equal(statusRaw.includes("secret-token-123"), false, "Bearer token must never be written to state/status.json");
    const cfgStatus = JSON.parse(statusRaw);
    assert.equal(cfgStatus.requestId, "req-cfg-1");
    assert.equal(cfgStatus.ok, true);
    assert.equal(cfgStatus.configured, true);
    assert.equal(cfgStatus.connected, true);
    assert.equal(cfgStatus.nowPlaying.title, "iqro'");
    assert.equal(api.requests.every((r) => !r.headers.origin), true, "No Origin header allowed");

    // 3. Search songs
    await runCtl("search", "req-search-1", "Raim Laode");
    const searchRes = JSON.parse(fs.readFileSync(path.join(stateDir, "search.json"), "utf8"));
    assert.equal(searchRes.requestId, "req-search-1");
    assert.equal(searchRes.ok, true);
    assert.equal(searchRes.query, "Raim Laode");
    assert.equal(searchRes.data.songs[0].video_id, "vid_001");

    // 4. Playlists & playlist detail
    await runCtl("playlists", "req-pl-1");
    const plList = JSON.parse(fs.readFileSync(path.join(stateDir, "playlists.json"), "utf8"));
    assert.equal(plList.requestId, "req-pl-1");
    assert.equal(plList.ok, true);
    assert.equal(plList.mode, "list");
    assert.equal(plList.data.playlists[0].id, "pl_1");

    await runCtl("playlist-songs", "req-pld-1", "pl_1");
    const plDetail = JSON.parse(fs.readFileSync(path.join(stateDir, "playlists.json"), "utf8"));
    assert.equal(plDetail.requestId, "req-pld-1");
    assert.equal(plDetail.ok, true);
    assert.equal(plDetail.mode, "detail");
    assert.equal(plDetail.playlistId, "pl_1");

    // 5. Play songs, play playlist, playback control
    await runCtl("play-songs", "req-play-1", "vid_001,vid_002", "true");
    const playAct = JSON.parse(fs.readFileSync(path.join(stateDir, "last_action.json"), "utf8"));
    assert.equal(playAct.requestId, "req-play-1");
    assert.equal(playAct.ok, true);
    const lastPlayReq = api.requests.find((r) => r.url === "/api/v1/play");
    assert.deepEqual(lastPlayReq.body.video_ids, ["vid_001", "vid_002"]);
    assert.equal(lastPlayReq.body.shuffle, true);

    await runCtl("play-playlist", "req-playpl-1", "pl_1", "false");
    const playPlAct = JSON.parse(fs.readFileSync(path.join(stateDir, "last_action.json"), "utf8"));
    assert.equal(playPlAct.requestId, "req-playpl-1");
    assert.equal(playPlAct.ok, true);
    const playRequests = api.requests.filter((r) => r.url === "/api/v1/play");
    assert.equal(playRequests.length, 2);
    assert.equal(playRequests[1].body.playlist_id, "pl_1");
    assert.equal(playRequests[1].body.shuffle, false);

    await runCtl("control", "req-ctrl-1", "toggle");
    const ctrlAct = JSON.parse(fs.readFileSync(path.join(stateDir, "last_action.json"), "utf8"));
    assert.equal(ctrlAct.requestId, "req-ctrl-1");
    assert.equal(ctrlAct.ok, true);
    const ctrlReq = api.requests.find((r) => r.url === "/api/v1/playback_control");
    assert.equal(ctrlReq.body.action, "toggle");
    const getPlReq = api.requests.find((r) => r.url === "/api/v1/get_playlist");
    assert.equal(getPlReq.body.playlist_id, "pl_1");

    // 5b. Failed configure (wrong token) must NOT clobber existing working config.json, and must report connected: false
    await runCtl("configure", "req-cfg-bad", String(api.port), "wrong-token");
    const badCfgStatus = JSON.parse(fs.readFileSync(path.join(stateDir, "status.json"), "utf8"));
    assert.equal(badCfgStatus.requestId, "req-cfg-bad");
    assert.equal(badCfgStatus.ok, false);
    assert.equal(badCfgStatus.connected, false);
    const savedCfgAfterBad = JSON.parse(fs.readFileSync(cfgPath, "utf8"));
    assert.equal(savedCfgAfterBad.token, "secret-token-123", "Failed configure must not overwrite previously working token");

    // 6. Review Focus #1: 401 Unauthorized still writes atomic JSON with requestId
    api.setUnauthorized(true);
    await runCtl("status", "req-401");
    const unauth = JSON.parse(fs.readFileSync(path.join(stateDir, "status.json"), "utf8"));
    assert.equal(unauth.requestId, "req-401");
    assert.equal(unauth.ok, false);
    assert.equal(unauth.configured, true);
    assert.equal(unauth.connected, false);
    assert.ok(unauth.error && unauth.error.includes("401"), `Expected 401 mention in error: ${unauth.error}`);

    // 7. Review Focus #1b: Connection refused still writes atomic JSON with requestId
    await api.close();
    await runCtl("status", "req-closed");
    const closedStatus = JSON.parse(fs.readFileSync(path.join(stateDir, "status.json"), "utf8"));
    assert.equal(closedStatus.requestId, "req-closed");
    assert.equal(closedStatus.ok, false);
    assert.equal(closedStatus.connected, false);
    assert.ok(typeof closedStatus.error === "string" && closedStatus.error.length > 0);
  } finally {
    try {
      await api.close();
    } catch {}
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
});

test("Task 2 (Review Focus #2): metrolist-ctl.exe focus --dry-run locates or handles Metrolist process cleanly without crashing", async () => {
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), "metrolist-focus-test-"));
  const stateDir = path.join(tmpDir, "state");
  try {
    await execFileAsync(CTL_EXE, ["--state-dir", stateDir, "--dry-run", "focus", "req-focus-1"], { timeout: 5000 });
    const res = JSON.parse(fs.readFileSync(path.join(stateDir, "last_action.json"), "utf8"));
    assert.equal(res.requestId, "req-focus-1");
    assert.equal(res.action, "focus");
    assert.equal(res.ok, true);
    assert.equal(typeof res.foundWindow, "boolean");
    assert.equal(typeof res.processRunning, "boolean");
  } finally {
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
});

test("Task 2 (Critical #2): metrolist-ctl.exe enforces <= 4s total budget against a hanging server and requires authenticated now_playing", async () => {
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), "metrolist-hang-test-"));
  const cfgPath = path.join(tmpDir, "config.json");
  const stateDir = path.join(tmpDir, "state");

  // Server 1: hangs forever without responding
  const sockets = new Set();
  const hangServer = http.createServer((_req, _res) => {});
  hangServer.on("connection", (s) => sockets.add(s));
  await new Promise((r) => hangServer.listen(0, "127.0.0.1", r));
  const hangPort = hangServer.address().port;

  // Server 2: returns 200 on /operations without auth, but 401 on /now_playing
  const splitServer = http.createServer((req, res) => {
    if (req.url === "/api/v1/operations") {
      res.writeHead(200, { "Content-Type": "application/json" });
      res.end(JSON.stringify({ operations: [] }));
    } else {
      res.writeHead(401, { "Content-Type": "application/json" });
      res.end(JSON.stringify({ error: "Unauthorized" }));
    }
  });
  await new Promise((r) => splitServer.listen(0, "127.0.0.1", r));
  const splitPort = splitServer.address().port;

  try {
    const start = Date.now();
    await execFileAsync(
      CTL_EXE,
      ["--config", cfgPath, "--state-dir", stateDir, "configure", "req-hang", String(hangPort), "tok"],
      { timeout: 6000 }
    );
    const elapsed = Date.now() - start;
    assert.ok(elapsed < 4500, `configure against hanging host must finish within 4.5s, took ${elapsed}ms`);
    const hangStatus = JSON.parse(fs.readFileSync(path.join(stateDir, "status.json"), "utf8"));
    assert.equal(hangStatus.requestId, "req-hang");
    assert.equal(hangStatus.connected, false);
    assert.equal(fs.existsSync(cfgPath), false, "Failed initial configure must not persist broken config.json");

    await execFileAsync(
      CTL_EXE,
      ["--config", cfgPath, "--state-dir", stateDir, "configure", "req-split", String(splitPort), "bad-tok"],
      { timeout: 5000 }
    );
    const splitStatus = JSON.parse(fs.readFileSync(path.join(stateDir, "status.json"), "utf8"));
    assert.equal(splitStatus.requestId, "req-split");
    assert.equal(splitStatus.ok, false, "200 /operations + 401 /now_playing must NOT count as connected");
    assert.equal(splitStatus.connected, false);
  } finally {
    for (const s of sockets) s.destroy();
    await new Promise((r) => hangServer.close(r));
    await new Promise((r) => splitServer.close(r));
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
});
