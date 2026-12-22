import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { execFile } from "node:child_process";
import { promisify } from "node:util";

const execFileAsync = promisify(execFile);
const ROOT = "C:\\Users\\didi\\AppData\\Local\\Programs\\Metrolist";
const SYNC_EXE = path.join(ROOT, "island-sync", "metrolist-island-sync.exe");

function readPeSubsystem(exePath) {
  const buf = fs.readFileSync(exePath);
  assert.equal(buf.toString("ascii", 0, 2), "MZ");
  const peOffset = buf.readUInt32LE(0x3c);
  assert.equal(buf.toString("ascii", peOffset, peOffset + 4), "PE\0\0");
  return buf.readUInt16LE(peOffset + 24 + 68);
}

test("metrolist-island-sync.exe exists and is compiled as WindowsGui (PE Subsystem == 2)", () => {
  assert.equal(fs.existsSync(SYNC_EXE), true, "metrolist-island-sync.exe must exist");
  assert.equal(readPeSubsystem(SYNC_EXE), 2, "Must be compiled with /target:winexe (Subsystem 2)");
});

test("v2 dual-trigger lifecycle: launches metrolist-dynamic-island.exe when Metrolist OR Antigravity runs, stops when both close", async () => {
  // 1. Metrolist running, Antigravity closed, Island closed -> LAUNCH
  const r1 = await execFileAsync(SYNC_EXE, ["--dry-run-state", "1", "0", "0"], { timeout: 5000 });
  const j1 = JSON.parse(r1.stdout.trim());
  assert.equal(j1.targetExe.toLowerCase().endsWith("metrolist-dynamic-island.exe"), true);
  assert.equal(j1.decision, "LAUNCH");

  // 2. Metrolist closed, Antigravity running, Island closed -> LAUNCH
  const r2 = await execFileAsync(SYNC_EXE, ["--dry-run-state", "0", "1", "0"], { timeout: 5000 });
  const j2 = JSON.parse(r2.stdout.trim());
  assert.equal(j2.decision, "LAUNCH");

  // 3. Either running, Island already running -> KEEP
  const r3 = await execFileAsync(SYNC_EXE, ["--dry-run-state", "1", "1", "1"], { timeout: 5000 });
  const j3 = JSON.parse(r3.stdout.trim());
  assert.equal(j3.decision, "KEEP");

  // 4. Both closed, Island running -> STOP
  const r4 = await execFileAsync(SYNC_EXE, ["--dry-run-state", "0", "0", "1"], { timeout: 5000 });
  const j4 = JSON.parse(r4.stdout.trim());
  assert.equal(j4.decision, "STOP");

  // 5. Both closed, Island running, BUT auto-pairing mutex/flag is active -> KEEP (Critical #2: never kill mid-pairing!)
  const r5 = await execFileAsync(SYNC_EXE, ["--dry-run-state", "0", "0", "1", "1"], { timeout: 5000 });
  const j5 = JSON.parse(r5.stdout.trim());
  assert.equal(j5.decision, "KEEP");

  // 6. Both closed, Island closed -> IDLE
  const r6 = await execFileAsync(SYNC_EXE, ["--dry-run-state", "0", "0", "0"], { timeout: 5000 });
  const j6 = JSON.parse(r6.stdout.trim());
  assert.equal(j6.decision, "IDLE");
});

test("--seed-only initializes island-state.json defaults without overwriting user edge/style or corrupt files", async () => {
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), "island-v2-state-"));
  const stateFile = path.join(tmpDir, "island-state.json");
  try {
    await execFileAsync(SYNC_EXE, ["--seed-only", "--state-file", stateFile, "--no-registry"], { timeout: 5000 });
    const s1 = JSON.parse(fs.readFileSync(stateFile, "utf8"));
    assert.equal(s1.edge, "top");
    assert.equal(s1.style, "pill");

    // User switches to left + notch -> preserved on subsequent --seed-only
    s1.edge = "left";
    s1.style = "notch";
    fs.writeFileSync(stateFile, JSON.stringify(s1), "utf8");
    await execFileAsync(SYNC_EXE, ["--seed-only", "--state-file", stateFile, "--no-registry"], { timeout: 5000 });
    const s2 = JSON.parse(fs.readFileSync(stateFile, "utf8"));
    assert.equal(s2.edge, "left");
    assert.equal(s2.style, "notch");

    // Corrupt/partial JSON is never wiped
    const broken = '{"edge":"right","metrolistToken":';
    fs.writeFileSync(stateFile, broken, "utf8");
    await execFileAsync(SYNC_EXE, ["--seed-only", "--state-file", stateFile, "--no-registry"], { timeout: 5000 });
    assert.equal(fs.readFileSync(stateFile, "utf8"), broken);
  } finally {
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
});
