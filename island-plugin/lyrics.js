import {
  activeLyricIndex,
  extrapolatePositionMs,
  pruneLyricsCacheIndex,
  resolveLyricsPayload,
} from "./lib.mjs";

await island.ready;

const el = (id) => document.getElementById(id);
const prefersReducedMotion = window.matchMedia("(prefers-reduced-motion: reduce)");
const CACHE_INDEX_KEY = "lrc:__index";
const MAX_CACHED_TRACKS = 40;

let currentMusic = null;
let loadedKey = "";
let lyricLines = [];
let lastActiveIdx = -2;

function t(key, fallback = "") {
  const val = island.t(key);
  return val && val !== key ? val : fallback;
}

function renderStatus(text, isError = false, allowRetry = false) {
  lyricLines = [];
  lastActiveIdx = -2;
  const box = el("lyrics-box");
  box.innerHTML = "";
  const p = document.createElement("p");
  p.className = isError ? "state-msg error" : "state-msg";
  p.setAttribute("role", "status");
  p.textContent = text;
  box.appendChild(p);
  el("btn-retry").hidden = !allowRetry;
}

function renderPayload(payload) {
  el("btn-retry").hidden = true;
  const box = el("lyrics-box");
  box.innerHTML = "";
  lyricLines = [];
  lastActiveIdx = -2;

  if (payload.kind === "instrumental") {
    renderStatus(t("lyrics.instrumental", "Lagu instrumental."));
    return;
  }
  if (payload.kind === "plain") {
    const pre = document.createElement("p");
    pre.className = "plain-lyrics";
    pre.textContent = payload.plainText;
    box.appendChild(pre);
    return;
  }
  if (payload.kind !== "synced" || payload.lines.length === 0) {
    renderStatus(t("lyrics.notFound", "Lirik belum tersedia."));
    return;
  }

  lyricLines = payload.lines;
  payload.lines.forEach((line, idx) => {
    const p = document.createElement("p");
    p.className = "lyric-line";
    p.dataset.idx = String(idx);
    p.textContent = line.text;
    box.appendChild(p);
  });
  syncHighlight();
}

function cleanQueryPart(text) {
  return String(text || "")
    .replace(/\((?:official|lyric|audio|video|remaster[^)]*|feat\.?[^)]*)\)/gi, "")
    .replace(/\[(?:official|lyric|audio|video|remaster[^\]]*)\]/gi, "")
    .trim();
}

async function saveBoundedLyricsCache(cacheKey, resolved) {
  try {
    await island.storage.set(cacheKey, resolved);
    const prevIdx = await island.storage.get(CACHE_INDEX_KEY).catch(() => []);
    const { index, evicted } = pruneLyricsCacheIndex(prevIdx, cacheKey, MAX_CACHED_TRACKS);
    for (const oldKey of evicted) {
      await island.storage.remove(oldKey).catch(() => {});
    }
    await island.storage.set(CACHE_INDEX_KEY, index);
  } catch {
    // Storage quota hit on unusually long plain lyrics: clear LRU cache once and retry
    try {
      await island.storage.clear();
      await island.storage.set(cacheKey, resolved);
      await island.storage.set(CACHE_INDEX_KEY, [cacheKey]);
    } catch {}
  }
}

async function fetchTrackLyrics(music, forceRefresh = false) {
  const title = String(music?.title || "").trim();
  const artist = String(music?.artist || "").trim();
  if (!music?.available || !title) {
    loadedKey = "";
    el("lyrics-title").textContent = t("lyrics.title", "Lirik");
    el("lyrics-artist").textContent = "";
    renderStatus(t("lyrics.idle", "Putar lagu di Metrolist."));
    return;
  }

  el("lyrics-title").textContent = title;
  el("lyrics-artist").textContent = artist;

  const durBucket = music.durationMs > 0 ? Math.round(music.durationMs / 1000) : 0;
  const key = `${title.toLowerCase()}|${artist.toLowerCase()}|${durBucket}`;
  if (!forceRefresh && key === loadedKey) return;
  loadedKey = key;

  const cacheKey = `lrc:${key}`;
  if (!forceRefresh) {
    const cached = await island.storage.get(cacheKey).catch(() => null);
    if (cached && typeof cached === "object" && cached.kind) {
      renderPayload(cached);
      return;
    }
  }

  renderStatus(t("lyrics.loading", "Mengambil lirik..."));

  try {
    const params = new URLSearchParams({
      track_name: title,
      artist_name: artist,
    });
    if (music.album) params.set("album_name", music.album);
    if (durBucket > 0) params.set("duration", String(durBucket));

    let resolved = { kind: "empty", lines: [], plainText: "" };
    const direct = await island.net.fetch(`https://lrclib.net/api/get?${params.toString()}`, {
      headers: { Accept: "application/json" },
    });
    if (direct.ok) {
      resolved = resolveLyricsPayload(await direct.json());
    }

    if (resolved.kind !== "synced" && resolved.kind !== "instrumental") {
      const cleaned = `${cleanQueryPart(title)} ${cleanQueryPart(artist)}`.trim();
      if (cleaned) {
        const searchRes = await island.net.fetch(`https://lrclib.net/api/search?q=${encodeURIComponent(cleaned)}`, {
          headers: { Accept: "application/json" },
        });
        if (searchRes.ok) {
          const list = await searchRes.json();
          if (Array.isArray(list) && list.length > 0) {
            const best =
              list.find((item) => item && typeof item.syncedLyrics === "string" && item.syncedLyrics.trim()) ||
              (resolved.kind === "empty" ? list[0] : null);
            if (best) {
              resolved = resolveLyricsPayload(best);
            }
          }
        }
      }
    }

    if (loadedKey !== key) return;
    if (resolved.kind !== "empty") {
      await saveBoundedLyricsCache(cacheKey, resolved);
    }
    renderPayload(resolved);
  } catch {
    if (loadedKey !== key) return;
    renderStatus(t("lyrics.error", "Gagal memuat lirik."), true, true);
  }
}

function syncHighlight() {
  if (!currentMusic || lyricLines.length === 0) return;
  const pos = extrapolatePositionMs(currentMusic, Date.now());
  const idx = activeLyricIndex(lyricLines, pos);
  if (idx === lastActiveIdx) return;
  lastActiveIdx = idx;

  const box = el("lyrics-box");
  const nodes = box.querySelectorAll(".lyric-line");
  nodes.forEach((node, i) => {
    node.classList.toggle("active", i === idx);
    node.classList.toggle("past", idx >= 0 && i < idx);
  });

  if (idx >= 0 && nodes[idx]) {
    nodes[idx].scrollIntoView({
      block: "center",
      behavior: prefersReducedMotion.matches ? "auto" : "smooth",
    });
  }
}

el("btn-retry").addEventListener("click", () => {
  void fetchTrackLyrics(currentMusic, true);
});

island.onLocaleChange(() => {
  document.documentElement.lang = (island.locale || "id").startsWith("id") ? "id" : "en";
  el("btn-retry").textContent = t("lyrics.retry", "Coba Lagi");
  if (!currentMusic?.available || !currentMusic?.title) {
    el("lyrics-title").textContent = t("lyrics.title", "Lirik");
    renderStatus(t("lyrics.idle"));
  }
});

document.documentElement.lang = (island.locale || "id").startsWith("id") ? "id" : "en";
el("btn-retry").textContent = t("lyrics.retry", "Coba Lagi");

try {
  currentMusic = await island.providers.get("music");
  void fetchTrackLyrics(currentMusic);
  island.providers.subscribe("music", (m) => {
    currentMusic = m;
    void fetchTrackLyrics(m);
    syncHighlight();
  });
} catch {
  renderStatus(t("lyrics.idle"));
}

setInterval(syncHighlight, 120);
