export const CTL_TARGET = "$LOCALAPPDATA/Programs/Metrolist/island-plugin/metrolist-ctl.exe";
export const METROLIST_EXE_TARGET = "$LOCALAPPDATA/Programs/Metrolist/app/Metrolist.exe";
export const STATE_PREFIX = "$LOCALAPPDATA/Programs/Metrolist/island-plugin/state";

export function parseLrc(lrcText) {
  if (typeof lrcText !== "string" || !lrcText.trim()) return [];
  const entries = [];
  const lineRows = lrcText.split(/\r?\n/);
  const tagRegex = /\[(\d{1,3}):(\d{2})(?:[.:](\d{1,3}))?\]/g;

  for (const rawLine of lineRows) {
    const timestamps = [];
    let lastIndex = 0;
    let match;
    tagRegex.lastIndex = 0;
    while ((match = tagRegex.exec(rawLine)) !== null) {
      const min = Number(match[1]);
      const sec = Number(match[2]);
      const fracRaw = match[3] || "0";
      const ms =
        fracRaw.length === 1
          ? Number(fracRaw) * 100
          : fracRaw.length === 2
            ? Number(fracRaw) * 10
            : Number(fracRaw.slice(0, 3));
      timestamps.push(min * 60_000 + sec * 1_000 + ms);
      lastIndex = tagRegex.lastIndex;
    }
    if (timestamps.length === 0) continue;
    const text = rawLine.slice(lastIndex).trim();
    if (!text) continue;
    for (const timeMs of timestamps) {
      entries.push({ timeMs, text });
    }
  }

  entries.sort((a, b) => a.timeMs - b.timeMs);
  return entries;
}

export function activeLyricIndex(lines, positionMs) {
  if (!Array.isArray(lines) || lines.length === 0) return -1;
  if (typeof positionMs !== "number" || !Number.isFinite(positionMs) || positionMs < lines[0].timeMs) return -1;

  let lo = 0;
  let hi = lines.length - 1;
  let ans = 0;
  while (lo <= hi) {
    const mid = (lo + hi) >> 1;
    if (lines[mid].timeMs <= positionMs) {
      ans = mid;
      lo = mid + 1;
    } else {
      hi = mid - 1;
    }
  }
  return ans;
}

export function extrapolatePositionMs(music, nowMs) {
  if (!music || typeof music.positionMs !== "number" || !Number.isFinite(music.positionMs)) return 0;
  let pos = Math.max(0, music.positionMs);
  if (music.playing && typeof music.positionAt === "number" && music.positionAt > 0 && nowMs > music.positionAt) {
    pos += nowMs - music.positionAt;
  }
  if (typeof music.durationMs === "number" && music.durationMs > 0) {
    pos = Math.min(pos, music.durationMs);
  }
  return pos;
}

export function resolveLyricsPayload(record) {
  if (!record || typeof record !== "object") {
    return { kind: "empty", lines: [], plainText: "" };
  }
  if (record.instrumental === true) {
    return { kind: "instrumental", lines: [], plainText: "" };
  }
  if (typeof record.syncedLyrics === "string" && record.syncedLyrics.trim()) {
    const lines = parseLrc(record.syncedLyrics);
    if (lines.length > 0) {
      // Omit duplicate plainText on synced records so island.storage stays compact
      return { kind: "synced", lines, plainText: "" };
    }
  }
  if (typeof record.plainLyrics === "string" && record.plainLyrics.trim()) {
    return { kind: "plain", lines: [], plainText: record.plainLyrics.trim() };
  }
  return { kind: "empty", lines: [], plainText: "" };
}

export function pruneLyricsCacheIndex(existingIndex, newKey, maxEntries = 40) {
  const clean = Array.isArray(existingIndex)
    ? existingIndex.filter((k) => typeof k === "string" && k && k !== newKey)
    : [];
  clean.push(newKey);
  const evicted = [];
  while (clean.length > maxEntries) {
    evicted.push(clean.shift());
  }
  return { index: clean, evicted };
}

let reqSeq = 0;

export function createCtlRunner({ isRunning, launch, readText, sleep, now }) {
  let chain = Promise.resolve();

  const executeOne = async (args, stateFile) => {
    const verb = String(args[0] || "status");
    const rest = args.slice(1).map((x) => String(x));
    const reqId = `r_${now()}_${++reqSeq}`;

    const waitBusyStart = now();
    let stillBusy = false;
    while (true) {
      let running = false;
      try {
        running = Boolean(await isRunning(CTL_TARGET));
      } catch {
        running = false;
      }
      if (!running) break;
      if (now() - waitBusyStart > 3800) {
        stillBusy = true;
        break;
      }
      await sleep(70);
    }

    if (stillBusy) {
      return {
        requestId: reqId,
        ok: false,
        error: "Jembatan Metrolist sedang sibuk memproses perintah sebelumnya.",
      };
    }

    let started = false;
    try {
      const launchRes = await launch(CTL_TARGET, {
        args: [verb, reqId, ...rest],
        quiet: true,
      });
      started = launchRes !== false;
    } catch (err) {
      return {
        requestId: reqId,
        ok: false,
        error: err instanceof Error ? err.message : String(err),
      };
    }

    if (!started) {
      return {
        requestId: reqId,
        ok: false,
        error: "Gagal menjalankan jembatan metrolist-ctl.exe.",
      };
    }

    const targetPath = `${STATE_PREFIX}/${stateFile}`;
    const pollStart = now();
    while (now() - pollStart < 6000) {
      await sleep(90);
      try {
        const raw = await readText(targetPath);
        if (raw) {
          const parsed = JSON.parse(raw);
          if (parsed && parsed.requestId === reqId) {
            return parsed;
          }
        }
      } catch {
        // File not written yet or mid-replace; retry on next tick.
      }
    }

    return {
      requestId: reqId,
      ok: false,
      error: "Waktu tunggu habis saat menghubungi jembatan Metrolist.",
    };
  };

  return (args, stateFile) => {
    const next = chain.then(
      () => executeOne(args, stateFile),
      () => executeOne(args, stateFile)
    );
    chain = next.catch(() => {});
    return next;
  };
}

function formatDurationSeconds(sec) {
  if (typeof sec !== "number" || !Number.isFinite(sec) || sec <= 0) return "";
  const total = Math.floor(sec);
  const m = Math.floor(total / 60);
  const s = total % 60;
  return `${m}:${s < 10 ? "0" : ""}${s}`;
}

export function normalizeSongs(raw) {
  const list = Array.isArray(raw)
    ? raw
    : Array.isArray(raw?.songs)
      ? raw.songs
      : Array.isArray(raw?.tracks)
        ? raw.tracks
        : Array.isArray(raw?.results)
          ? raw.results
          : Array.isArray(raw?.items)
            ? raw.items
            : [];

  const out = [];
  for (const item of list) {
    if (!item || typeof item !== "object") continue;
    const videoId = String(item.video_id || item.videoId || item.id || "").trim();
    const title = String(item.title || item.name || "").trim();
    if (!videoId || !title) continue;

    let artist = "";
    if (typeof item.artist === "string") {
      artist = item.artist.trim();
    } else if (typeof item.artists === "string") {
      artist = item.artists.trim();
    } else if (Array.isArray(item.artists)) {
      artist = item.artists
        .map((a) => (typeof a === "string" ? a : a?.name || ""))
        .filter(Boolean)
        .join(", ");
    } else if (typeof item.author === "string") {
      artist = item.author.trim();
    }

    let duration = "";
    if (typeof item.duration === "string") {
      duration = item.duration.trim();
    } else if (typeof item.duration_text === "string") {
      duration = item.duration_text.trim();
    } else if (typeof item.duration_seconds === "number") {
      duration = formatDurationSeconds(item.duration_seconds);
    } else if (typeof item.durationSeconds === "number") {
      duration = formatDurationSeconds(item.durationSeconds);
    } else if (typeof item.duration_ms === "number") {
      duration = formatDurationSeconds(item.duration_ms / 1000);
    } else if (typeof item.duration === "number") {
      duration = formatDurationSeconds(item.duration);
    }

    out.push({ videoId, title, artist, duration });
  }
  return out;
}

export function normalizePlaylists(raw) {
  const list = Array.isArray(raw)
    ? raw
    : Array.isArray(raw?.playlists)
      ? raw.playlists
      : Array.isArray(raw?.items)
        ? raw.items
        : [];

  const out = [];
  for (const item of list) {
    if (!item || typeof item !== "object") continue;
    const id = String(item.id || item.playlist_id || item.playlistId || item.browse_id || "").trim();
    const title = String(item.title || item.name || "").trim();
    if (!id || !title) continue;

    const rawCount = item.song_count ?? item.songCount ?? item.count ?? item.track_count;
    const count = typeof rawCount === "number" ? rawCount : undefined;
    const editable = Boolean(item.editable ?? item.is_editable ?? false);
    out.push({ id, title, count, editable });
  }
  return out;
}

export function isMetrolistSession(music) {
  if (!music || !music.available) return false;
  const appId = String(music.appId || "").toLowerCase();
  const appName = String(music.appName || "").toLowerCase();
  return appId.includes("metrolist") || appName.includes("metrolist");
}
