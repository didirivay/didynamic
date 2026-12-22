import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { execFileSync } from "node:child_process";

const ROOT = "C:\\Users\\didi\\AppData\\Local\\Programs\\Metrolist";
const ISLAND_DIR = path.join(ROOT, "island");
const RUST_EXE = path.join(ISLAND_DIR, "metrolist-dynamic-island.exe");
const LOADER_DLL = path.join(ISLAND_DIR, "WebView2Loader.dll");

function readPeSubsystem(exePath) {
  const buf = fs.readFileSync(exePath);
  assert.equal(buf.toString("ascii", 0, 2), "MZ");
  const peOffset = buf.readUInt32LE(0x3c);
  assert.equal(buf.toString("ascii", peOffset, peOffset + 4), "PE\0\0");
  return buf.readUInt16LE(peOffset + 24 + 68);
}

test("v2 Rust binary metrolist-dynamic-island.exe & WebView2Loader.dll exist and use WindowsGui subsystem", () => {
  assert.equal(fs.existsSync(RUST_EXE), true, "metrolist-dynamic-island.exe must exist in island\\");
  assert.equal(fs.existsSync(LOADER_DLL), true, "WebView2Loader.dll must exist next to metrolist-dynamic-island.exe");

  const stat = fs.statSync(RUST_EXE);
  assert.ok(stat.size > 400_000 && stat.size < 15_000_000, `Unexpected size: ${stat.size}`);
  assert.equal(readPeSubsystem(RUST_EXE), 2, "metrolist-dynamic-island.exe must be WindowsGui (Subsystem 2)");
});

test("v2 Rust binary passes --self-test (winsqlite3, DPAPI, 4-edge math, Antislop UI check)", () => {
  const out = execFileSync(RUST_EXE, ["--self-test"], { encoding: "utf8", timeout: 8000 });
  assert.match(out, /SELF_TEST_OK/);
});
