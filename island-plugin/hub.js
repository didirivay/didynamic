import {
  METROLIST_EXE_TARGET,
  createCtlRunner,
  normalizePlaylists,
  normalizeSongs,
} from "./lib.mjs";

await island.ready;

const runCtl = createCtlRunner({
  isRunning: (target) => island.apps.isRunning(target),
  launch: (target, opts) => island.apps.launch(target, opts),
  readText: (path) => island.fs.readText(path),
  sleep: (ms) => new Promise((r) => setTimeout(r, ms)),
  now: () => Date.now(),
});

const el = (id) => document.getElementById(id);
const TAB_NAMES = ["search", "playlists", "api"];

let apiState = { configured: false, connected: false, port: 8765, error: "" };
let currentMusic = null;
let searchGen = 0;
let playlistGen = 0;
let alertTimer = null;

function t(key, fallback = "") {
  const val = island.t(key);
  return val && val !== key ? val : fallback;
}

function showInlineAlert(message) {
  const box = el("hub-alert");
  if (alertTimer) {
    clearTimeout(alertTimer);
    alertTimer = null;
  }
  if (!message) {
    box.hidden = true;
    box.textContent = "";
    return;
  }
  box.textContent = message;
  box.hidden = false;
  alertTimer = setTimeout(() => {
    box.hidden = true;
  }, 4500);
}

function updateConnectionFromCall(res) {
  if (!res) return;
  if (res.configured === false || res.statusCode === 401 || res.statusCode === 0) {
    apiState.connected = false;
    if (res.error) apiState.error = res.error;
    renderApiBadge();
  } else if (res.ok) {
    apiState.connected = true;
    renderApiBadge();
  }
}

function applyTranslations() {
  document.documentElement.lang = (island.locale || "id").startsWith("id") ? "id" : "en";
  el("btn-open-app").textContent = t("hub.openApp", "Buka Metrolist");
  el("btn-prev").setAttribute("aria-label", t("hub.prevTrack", "Previous track"));
  el("btn-next").setAttribute("aria-label", t("hub.nextTrack", "Next track"));
  el("tab-search").textContent = t("hub.tabSearch", "Cari Lagu");
  el("tab-playlists").textContent = t("hub.tabPlaylists", "Playlist");
  el("tab-api").textContent = t("hub.tabApi", "Remote API");
  el("search-label").textContent = t("hub.searchLabel", "Cari di YouTube Music");
  el("search-input").placeholder = t("hub.searchPlaceholder", "Ketik judul lagu atau penyanyi...");
  el("btn-search").textContent = t("hub.searchButton", "Cari");
  el("btn-back-playlists").textContent = t("hub.backToPlaylists", "Kembali");
  el("btn-refresh-playlists").textContent = t("hub.refresh", "Muat Ulang");
  el("api-guide-title").textContent = t("hub.apiGuideTitle", "Hubungkan Remote API Metrolist");
  el("api-step-1").textContent = t("hub.apiStep1");
  el("api-step-2").textContent = t("hub.apiStep2");
  el("api-step-3").textContent = t("hub.apiStep3");
  el("label-port").textContent = t("hub.portLabel", "Port");
  el("label-token").textContent = t("hub.tokenLabel", "Token Client");
  el("input-token").placeholder = t("hub.tokenPlaceholder", "Tempel token...");
  el("btn-save-api").textContent = t("hub.saveConnect", "Simpan & Hubungkan");
  renderHeader(currentMusic);
  renderApiBadge();
}

function renderHeader(music) {
  currentMusic = music;
  const hasTrack = Boolean(music?.available && music?.title);
  el("track-title").textContent = hasTrack ? music.title : "Metrolist";
  el("track-artist").textContent = hasTrack
    ? [music.artist, music.album].filter(Boolean).join(" • ")
    : t("hub.noTrack", "Metrolist siap.");
  el("cover-img").src = hasTrack && music.thumbnail ? music.thumbnail : "icon.svg";

  const playing = Boolean(music?.playing);
  el("btn-toggle").setAttribute(
    "aria-label",
    playing ? t("hub.pauseTrack", "Pause") : t("hub.playTrack", "Play")
  );
  el("icon-play").innerHTML = playing
    ? '<path d="M6 19h4V5H6v14zm8-14v14h4V5h-4z" />'
    : '<path d="M8 5v14l11-7z" />';
}

function renderApiBadge() {
  const dot = el("api-dot");
  const txt = el("api-status-text");
  if (apiState.connected) {
    dot.classList.add("online");
    txt.textContent = t("hub.apiConnected", "API Terhubung");
  } else {
    dot.classList.remove("online");
    txt.textContent = t("hub.apiSetupNeeded", "Hubungkan API");
  }
}

function switchTab(tab, focusTab = false) {
  showInlineAlert("");
  for (const name of TAB_NAMES) {
    const selected = name === tab;
    const btn = el(`tab-${name}`);
    btn.setAttribute("aria-selected", selected ? "true" : "false");
    btn.setAttribute("tabindex", selected ? "0" : "-1");
    el(`view-${name}`).hidden = !selected;
    if (selected && focusTab) {
      btn.focus();
    }
  }
  if (tab === "playlists") {
    void loadPlaylists();
  }
}

function renderMessage(container, text, isError = false) {
  container.innerHTML = "";
  const p = document.createElement("p");
  p.className = isError ? "state-msg error" : "state-msg";
  p.setAttribute("role", "status");
  p.textContent = text;
  container.appendChild(p);
}

function renderSongRows(container, songs) {
  container.innerHTML = "";
  if (songs.length === 0) {
    renderMessage(container, t("hub.noResults", "Lagu tidak ditemukan."));
    return;
  }
  for (const song of songs) {
    const btn = document.createElement("button");
    btn.type = "button";
    btn.className = "list-row";
    const main = document.createElement("span");
    main.className = "row-main";

    const title = document.createElement("span");
    title.className = "row-title";
    title.textContent = song.title;
    main.appendChild(title);

    if (song.artist) {
      const sub = document.createElement("span");
      sub.className = "row-sub";
      sub.textContent = song.artist;
      main.appendChild(sub);
    }

    btn.appendChild(main);

    if (song.duration) {
      const dur = document.createElement("span");
      dur.className = "row-meta";
      dur.textContent = song.duration;
      btn.appendChild(dur);
    }

    const playTag = document.createElement("span");
    playTag.className = "btn-secondary";
    playTag.textContent = t("hub.playNow", "Putar");
    btn.appendChild(playTag);

    btn.addEventListener("click", async () => {
      btn.disabled = true;
      try {
        const res = await runCtl(["play-songs", song.videoId, "false"], "last_action.json");
        updateConnectionFromCall(res);
        if (!res.ok) {
          showInlineAlert(res.error || "Gagal memutar lagu.");
        } else {
          showInlineAlert("");
        }
      } catch (err) {
        showInlineAlert(err instanceof Error ? err.message : String(err));
      } finally {
        btn.disabled = false;
      }
    });
    container.appendChild(btn);
  }
}

async function doSearch() {
  const query = el("search-input").value.trim();
  if (!query) return;
  if (!apiState.connected) {
    switchTab("api");
    el("api-feedback").textContent = apiState.error || t("hub.apiSetupNeeded");
    return;
  }
  const myGen = ++searchGen;
  const container = el("search-results");
  el("btn-search").disabled = true;
  renderMessage(container, t("hub.searching", "Mencari lagu..."));
  try {
    const res = await runCtl(["search", query], "search.json");
    updateConnectionFromCall(res);
    if (myGen !== searchGen) return;
    if (!res.ok) {
      renderMessage(container, res.error || "Pencarian gagal.", true);
      return;
    }
    renderSongRows(container, normalizeSongs(res.data));
  } catch (err) {
    if (myGen === searchGen) {
      renderMessage(container, err instanceof Error ? err.message : String(err), true);
    }
  } finally {
    if (myGen === searchGen) {
      el("btn-search").disabled = false;
    }
  }
}

async function loadPlaylists() {
  const myGen = ++playlistGen;
  const container = el("playlists-results");
  el("btn-back-playlists").hidden = true;
  if (!apiState.connected) {
    renderMessage(container, apiState.error || t("hub.apiSetupNeeded"), true);
    return;
  }
  renderMessage(container, t("hub.playlistsLoading", "Memuat playlist..."));
  try {
    const res = await runCtl(["playlists"], "playlists.json");
    updateConnectionFromCall(res);
    if (myGen !== playlistGen) return;
    if (!res.ok) {
      renderMessage(container, res.error || "Gagal memuat playlist.", true);
      return;
    }
    const playlists = normalizePlaylists(res.data);
    container.innerHTML = "";
    if (playlists.length === 0) {
      renderMessage(container, t("hub.playlistsEmpty", "Belum ada playlist."));
      return;
    }

    const songsUnit = t("hub.songsUnit", "lagu");
    for (const pl of playlists) {
      const row = document.createElement("div");
      row.className = "list-row";

      const openBtn = document.createElement("button");
      openBtn.type = "button";
      openBtn.className = "row-open-btn";

      const title = document.createElement("span");
      title.className = "row-title";
      title.textContent = pl.title;
      openBtn.appendChild(title);

      if (typeof pl.count === "number") {
        const sub = document.createElement("span");
        sub.className = "row-sub";
        sub.textContent = `${pl.count} ${songsUnit}`;
        openBtn.appendChild(sub);
      }

      openBtn.addEventListener("click", () => void loadPlaylistDetail(pl));

      const actions = document.createElement("div");
      actions.className = "row-actions";

      const playBtn = document.createElement("button");
      playBtn.type = "button";
      playBtn.className = "btn-primary";
      playBtn.textContent = t("hub.playNow", "Putar");
      playBtn.addEventListener("click", async () => {
        playBtn.disabled = true;
        try {
          const playRes = await runCtl(["play-playlist", pl.id, "false"], "last_action.json");
          updateConnectionFromCall(playRes);
          if (!playRes.ok) showInlineAlert(playRes.error || "Gagal memutar playlist.");
        } catch (err) {
          showInlineAlert(err instanceof Error ? err.message : String(err));
        } finally {
          playBtn.disabled = false;
        }
      });

      const shufBtn = document.createElement("button");
      shufBtn.type = "button";
      shufBtn.className = "btn-secondary";
      shufBtn.textContent = t("hub.shufflePlay", "Acak");
      shufBtn.addEventListener("click", async () => {
        shufBtn.disabled = true;
        try {
          const shufRes = await runCtl(["play-playlist", pl.id, "true"], "last_action.json");
          updateConnectionFromCall(shufRes);
          if (!shufRes.ok) showInlineAlert(shufRes.error || "Gagal memutar playlist.");
        } catch (err) {
          showInlineAlert(err instanceof Error ? err.message : String(err));
        } finally {
          shufBtn.disabled = false;
        }
      });

      actions.append(playBtn, shufBtn);
      row.append(openBtn, actions);
      container.appendChild(row);
    }
  } catch (err) {
    if (myGen === playlistGen) {
      renderMessage(container, err instanceof Error ? err.message : String(err), true);
    }
  }
}

async function loadPlaylistDetail(pl) {
  const myGen = ++playlistGen;
  const container = el("playlists-results");
  el("btn-back-playlists").hidden = false;
  renderMessage(container, `${pl.title}...`);
  try {
    const res = await runCtl(["playlist-songs", pl.id], "playlists.json");
    updateConnectionFromCall(res);
    if (myGen !== playlistGen) return;
    if (!res.ok) {
      renderMessage(container, res.error || "Gagal membuka isi playlist.", true);
      return;
    }
    renderSongRows(container, normalizeSongs(res.data));
  } catch (err) {
    if (myGen === playlistGen) {
      renderMessage(container, err instanceof Error ? err.message : String(err), true);
    }
  }
}

async function sendTransport(action) {
  const handled = await island.media.control(action, { app: "metrolist" }).catch(() => false);
  if (handled === false && apiState.connected) {
    await runCtl(["control", action], "last_action.json").catch(() => {});
  }
}

async function openOrFocusMetrolist() {
  const btn = el("btn-open-app");
  btn.disabled = true;
  try {
    const running = await island.apps.isRunning(METROLIST_EXE_TARGET).catch(() => false);
    if (!running) {
      await island.apps.launch(METROLIST_EXE_TARGET, { quiet: false });
    } else {
      await runCtl(["focus"], "last_action.json");
    }
  } finally {
    btn.disabled = false;
  }
}

async function checkInitialApiStatus() {
  try {
    const res = await runCtl(["status"], "status.json");
    apiState = {
      configured: Boolean(res.configured),
      connected: Boolean(res.connected),
      port: Number(res.port || 8765),
      error: res.error || "",
    };
    el("input-port").value = String(apiState.port);
    renderApiBadge();

    if (!apiState.connected) {
      renderMessage(el("search-results"), `${t("hub.apiStep1", "")} (${t("hub.apiSetupNeeded", "")})`);
      if (!apiState.configured) {
        switchTab("api");
      }
    } else {
      renderMessage(el("search-results"), t("hub.searchIdle"));
    }
  } catch {
    renderMessage(el("search-results"), t("hub.apiSetupNeeded"), true);
  }
}

el("cover-img").addEventListener("error", () => {
  if (!el("cover-img").src.endsWith("icon.svg")) {
    el("cover-img").src = "icon.svg";
  }
});

for (const inputId of ["search-input", "input-port", "input-token"]) {
  const input = el(inputId);
  input.addEventListener("focus", () => {
    void island.focus().catch(() => {});
  });
  input.addEventListener("mousedown", () => {
    void island.focus().catch(() => {});
  });
}

el("search-input").addEventListener("keydown", (e) => {
  if (e.key === "Enter") {
    e.preventDefault();
    if (!el("btn-search").disabled) {
      void doSearch();
    }
  }
});
el("btn-search").addEventListener("click", () => void doSearch());

el("tab-search").addEventListener("click", () => switchTab("search"));
el("tab-playlists").addEventListener("click", () => switchTab("playlists"));
el("tab-api").addEventListener("click", () => switchTab("api"));

el("hub-tablist").addEventListener("keydown", (e) => {
  const currentIdx = TAB_NAMES.findIndex((name) => el(`tab-${name}`) === document.activeElement);
  if (currentIdx === -1) return;
  let nextIdx = -1;
  if (e.key === "ArrowRight") nextIdx = (currentIdx + 1) % TAB_NAMES.length;
  else if (e.key === "ArrowLeft") nextIdx = (currentIdx - 1 + TAB_NAMES.length) % TAB_NAMES.length;
  else if (e.key === "Home") nextIdx = 0;
  else if (e.key === "End") nextIdx = TAB_NAMES.length - 1;

  if (nextIdx !== -1) {
    e.preventDefault();
    switchTab(TAB_NAMES[nextIdx], true);
  }
});

el("btn-back-playlists").addEventListener("click", () => void loadPlaylists());
el("btn-refresh-playlists").addEventListener("click", () => void loadPlaylists());

el("btn-prev").addEventListener("click", () => void sendTransport("previous"));
el("btn-toggle").addEventListener("click", () => void sendTransport("toggle"));
el("btn-next").addEventListener("click", () => void sendTransport("next"));
el("btn-open-app").addEventListener("click", () => void openOrFocusMetrolist());

el("btn-save-api").addEventListener("click", async () => {
  const parsedPort = Number(el("input-port").value);
  if (!Number.isInteger(parsedPort) || parsedPort < 1 || parsedPort > 65535) {
    el("api-feedback").textContent = "Port harus berupa angka 1 sampai 65535.";
    return;
  }
  const port = String(parsedPort);
  const token = el("input-token").value.trim();
  const saveBtn = el("btn-save-api");
  saveBtn.disabled = true;
  saveBtn.textContent = t("hub.saving", "Menghubungkan...");
  el("api-feedback").textContent = "";

  try {
    const res = await runCtl(["configure", port, token], "status.json");
    apiState = {
      configured: Boolean(res.configured),
      connected: Boolean(res.connected),
      port: Number(res.port || port),
      error: res.error || "",
    };
    renderApiBadge();

    if (res.connected) {
      el("input-token").value = "";
      el("api-feedback").textContent = t("hub.apiConnected", "API Terhubung");
      renderMessage(el("search-results"), t("hub.searchIdle"));
      switchTab("search");
    } else {
      el("api-feedback").textContent = res.error || "Gagal menghubungkan API.";
    }
  } catch (err) {
    el("api-feedback").textContent = err instanceof Error ? err.message : String(err);
  } finally {
    saveBtn.disabled = false;
    saveBtn.textContent = t("hub.saveConnect", "Simpan & Hubungkan");
  }
});

applyTranslations();
island.onLocaleChange(() => applyTranslations());

try {
  const music = await island.providers.get("music");
  renderHeader(music);
  island.providers.subscribe("music", (m) => renderHeader(m));
} catch {
  renderHeader(null);
}

void checkInitialApiStatus();
