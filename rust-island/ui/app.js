const PLAY_SVG = '<path d="M8 5v14l11-7z"/>';
const PAUSE_SVG = '<path d="M6 19h4V5H6v14zm8-14v14h4V5h-4z"/>';

const AGENT_GLYPHS = {
  antigravity: `<svg width="14" height="14" viewBox="0 0 180 180" fill="none" aria-hidden="true"><path d="M144.248 149.062C151.748 154.688 162.998 150.938 152.685 140.625C121.748 110.625 128.31 28.125 89.8727 28.125C51.4352 28.125 57.9977 110.625 27.0602 140.625C15.8102 151.875 27.9977 154.688 35.4977 149.062C64.5602 129.375 62.6852 94.6875 89.8727 94.6875C117.06 94.6875 115.185 129.375 144.248 149.062Z" fill="#3186FF"/></svg>`,
  claude: `<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="#d97757" stroke-width="2.2" stroke-linecap="round" aria-hidden="true"><path d="M12 3v18"/><path d="M4.2 7.5 19.8 16.5"/><path d="M19.8 7.5 4.2 16.5"/></svg>`,
  hermes: `<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="#a78bfa" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M13 2 3 14h9l-1 8 10-12h-9l1-8z"/></svg>`,
  codex: `<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="#34d399" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><polyline points="4 17 10 11 4 5"/><line x1="12" x2="20" y1="19" y2="19"/></svg>`,
  gpt: `<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="#10a37f" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="12" cy="12" r="8.5"/><path d="M12 7v10"/><path d="M7.7 9.5 16.3 14.5"/><path d="M16.3 9.5 7.7 14.5"/></svg>`,
  gemini: `<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="#60a5fa" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M12 3c.9 4.6 4.4 8.1 9 9-4.6.9-8.1 4.4-9 9-.9-4.6-4.4-8.1-9-9 4.6-.9 8.1-4.4 9-9Z"/></svg>`,
};

const AGENT_RING_COLORS = {
  antigravity: "#3186ff",
  claude: "#d97757",
  hermes: "#a78bfa",
  codex: "#34d399",
  gpt: "#10a37f",
  gemini: "#60a5fa",
};

const RIM_PRESETS = {
  none: "",
  intelligence: "#0894ff, #c959dd, #ff2e54, #ff9004, #0894ff",
  aurora: "#7f5af0, #2cb1ff, #2cff9e, #7f5af0",
  sunset: "#ff5f6d, #ffc371, #ff5f6d",
  ocean: "#00c6ff, #0072ff, #00c6ff",
};

const TAB_HEIGHTS = {
  player: 214,
  lyrics: 294,
  explore: 334,
  antigravity: 424,
  settings: 414,
};

const VIZ_WEIGHTS = [0.6, 0.9, 1.0, 0.8, 0.55];
const accentCache = new Map();
const seenAlertIds = new Set();
const viewedAlertIds = new Set();
const unseenStickyAlerts = new Map();
const activePermissionAlerts = new Map();

const state = {
  expanded: false,
  pinned: false,
  pointerInside: false,
  openDropdown: null, // "session" | "model" | "project" | null
  activeTab: "player",
  edge: "top",
  style: "pill",
  rim: "intelligence",
  paired: false,
  pairError: "",
  accent: "rgb(255, 55, 95)",
  lastArtSrc: "",
  muted: false,
  preMuteVolume: 1,
  targetW: 168,
  targetH: 34,
  prevTargetRect: null,
  tabSwitchGraceUntil: 0,
  lastCollapseAt: 0,
  alert: null,
  media: {
    available: false,
    playing: false,
    video_id: "",
    title: "",
    artist: "",
    album: "",
    thumbnail_data_url: "",
    position_ms: 0,
    duration_ms: 0,
    position_updated_ms: 0,
    audio_peak: 0,
    app_volume: 1,
    queue_index: 0,
    queue_length: 0,
  },
  lyrics: {
    kind: "empty",
    source: "",
    lines: [],
    plain_text: "",
  },
  activeLyricIdx: -1,
  seeking: false,
  adjustingVol: false,
  // Multi-Agent API & Local Antigravity State
  providers: [
    {
      id: "antigravity",
      name: "Antigravity",
      enabled: true,
      logged_in: false,
      auth_mode: "none",
      use_api_mode: false,
      base_url: "https://generativelanguage.googleapis.com/v1beta",
      default_base_url: "https://generativelanguage.googleapis.com/v1beta",
      key_placeholder: "AIzaSy... (Gemini / Antigravity API Key)",
      masked_key: "",
      active_model: "gemini-2.5-flash",
      available_models: ["gemini-2.5-pro", "gemini-2.5-flash"],
      tokens_today: 0,
    },
    {
      id: "claude",
      name: "Claude",
      enabled: false,
      logged_in: false,
      auth_mode: "none",
      use_api_mode: true,
      base_url: "https://api.anthropic.com/v1",
      default_base_url: "https://api.anthropic.com/v1",
      key_placeholder: "sk-ant-... (Anthropic / OpenRouter API Key)",
      masked_key: "",
      active_model: "claude-sonnet-4-5",
      available_models: ["claude-sonnet-4-5", "claude-opus-4-5"],
      tokens_today: 0,
    },
    {
      id: "codex",
      name: "Codex",
      enabled: false,
      logged_in: false,
      auth_mode: "none",
      use_api_mode: true,
      base_url: "https://api.openai.com/v1",
      default_base_url: "https://api.openai.com/v1",
      key_placeholder: "sk-proj-... (OpenAI / Codex API Key)",
      masked_key: "",
      active_model: "codex-mini-latest",
      available_models: ["codex-mini-latest", "o4-mini", "gpt-4.1"],
      tokens_today: 0,
    },
    {
      id: "gpt",
      name: "GPT",
      enabled: false,
      logged_in: false,
      auth_mode: "none",
      use_api_mode: true,
      base_url: "https://api.openai.com/v1",
      default_base_url: "https://api.openai.com/v1",
      key_placeholder: "sk-proj-... (OpenAI / OpenRouter API Key)",
      masked_key: "",
      active_model: "gpt-4.1",
      available_models: ["gpt-4.1", "gpt-4o", "o4-mini", "o3", "gpt-4.1-mini"],
      tokens_today: 0,
    },
    {
      id: "hermes",
      name: "Hermes",
      enabled: false,
      logged_in: false,
      auth_mode: "none",
      use_api_mode: true,
      base_url: "https://inference-api.nousresearch.com/v1",
      default_base_url: "https://inference-api.nousresearch.com/v1",
      key_placeholder: "Nous Hermes / OpenRouter API Key (sk-or-...)",
      masked_key: "",
      active_model: "Hermes-3-Llama-3.1-405B",
      available_models: ["Hermes-3-Llama-3.1-405B", "Hermes-3-Llama-3.1-70B"],
      tokens_today: 0,
    },
  ],
  selectedProvider: "antigravity",
  editingApiKeyFor: null,
  lastLoginFormProvider: "",
  connectingProvider: false,
  apiSendingByProvider: {},
  apiSendStartedAt: {},
  apiQueueByProvider: {},
  apiSendingBySession: {},
  apiSendStartedAtBySession: {},
  apiQueueBySession: {},
  apiMessagesBySession: {},
  apiLiveStateBySession: {},
  apiNewChatDraftMode: {},
  selectedExtSessionByProvider: {},
  viewingHookKeyByApiProvider: {},
  agThreadsById: {},
  replyDraftBySession: {},
  lastPendingReplyBySession: {},
  activeComposerSessionKey: "",
  localAgWorkingSince: {},
  optimisticAgMessages: {},
  optimisticAgRunningUntil: {},
  lastCompactAgentGlyph: "",
  lastRenderedTasksSig: "",
  extAgentSessions: [],
  apiViews: {},
  agOverview: {
    connected: false,
    tokens_today: 0,
    active_model: "",
    available_models: [],
    sessions: [],
    recent_project_ids: [],
    error: "",
  },
  selectedAgId: "",
  modelOverrides: {},
  defaultModelOverride: "",
  lastPendingReplyText: "",
  hasStickyError: false,
  userOverrodeProject: false,
  explicitProjectVal: "",
  effectiveProjectVal: "",
  agThread: {
    conversation_id: "",
    run_state: "",
    active_activity: "",
    running_tasks: [],
    model: "",
    messages: [],
    pending_permission: null,
  },
  lastRenderedThreadSig: "",
  lastRenderedConvId: "",
  lastRenderedPermKey: "",
  lastRenderedWorking: false,
  permChoiceByKey: {},
  permFeedbackByKey: {},
  activePermSubmitFn: null,
  activePermSelectChoiceFn: null,
  chatAutoScroll: true,
};

function sendIpc(payload) {
  if (window.ipc && typeof window.ipc.postMessage === "function") {
    window.ipc.postMessage(JSON.stringify(payload));
  }
}

const el = (id) => document.getElementById(id);
const stage = el("viewport-stage");
const shell = el("island-shell");
const earLeft = el("ear-left");
const earRight = el("ear-right");
const compactBar = el("compact-bar");
const alertBar = el("alert-bar");
const expandedPanel = el("expanded-panel");

let collapseTimer = null;
let hoverExpandTimer = null;
let alertDismissTimer = null;
let alertRemainingMs = 0;
let alertTimerStartedAt = 0;

/** Extracts a vivid album-art color to tint the visualizer and glow (1:1 useAccentColor.ts). */
function extractAccentColor(src, onColor) {
  if (!src) {
    onColor("rgb(255, 55, 95)");
    return;
  }
  if (accentCache.has(src)) {
    onColor(accentCache.get(src));
    return;
  }
  const img = new Image();
  img.onload = () => {
    try {
      const size = 24;
      const canvas = document.createElement("canvas");
      canvas.width = size;
      canvas.height = size;
      const ctx = canvas.getContext("2d", { willReadFrequently: true });
      if (!ctx) return;
      ctx.drawImage(img, 0, 0, size, size);
      const { data } = ctx.getImageData(0, 0, size, size);
      let r = 0, g = 0, b = 0, total = 0;
      for (let i = 0; i < data.length; i += 4) {
        const pr = data[i], pg = data[i + 1], pb = data[i + 2];
        const max = Math.max(pr, pg, pb);
        const min = Math.min(pr, pg, pb);
        const sat = max === 0 ? 0 : (max - min) / max;
        const w = sat * sat * (max / 255) + 0.01;
        r += pr * w;
        g += pg * w;
        b += pb * w;
        total += w;
      }
      if (total > 0) {
        const ar = r / total, ag = g / total, ab = b / total;
        const maxC = Math.max(ar, ag, ab, 1);
        const scale = Math.min(235 / maxC, 2.2);
        const avg = (ar + ag + ab) / 3;
        const f = (c) => Math.round(Math.min(255, Math.max(0, (avg + (c - avg) * 1.28) * scale)));
        const vivid = `rgb(${f(ar)}, ${f(ag)}, ${f(ab)})`;
        accentCache.set(src, vivid);
        onColor(vivid);
      }
    } catch {
      onColor("rgb(255, 55, 95)");
    }
  };
  img.src = src;
}

/** Deterministic target DIP bounding box (avoids mid-animation ResizeObserver oscillation). */
function computeTargetDipRect(w, h) {
  const vw = window.innerWidth || 640;
  const vh = window.innerHeight || 450;
  const margin = state.style === "pill" ? 8 : 0;
  let x = 0;
  let y = 0;
  if (state.edge === "top") {
    x = (vw - w) / 2;
    y = margin;
  } else if (state.edge === "bottom") {
    x = (vw - w) / 2;
    y = vh - h - margin;
  } else if (state.edge === "left") {
    x = margin;
    y = (vh - h) / 2;
  } else {
    x = vw - w - margin;
    y = (vh - h) / 2;
  }
  return { x: Math.max(0, x), y: Math.max(0, y), w, h };
}

function unionRects(a, b) {
  if (!a) return b;
  const x0 = Math.min(a.x, b.x);
  const y0 = Math.min(a.y, b.y);
  const x1 = Math.max(a.x + a.w, b.x + b.w);
  const y1 = Math.max(a.y + a.h, b.y + b.h);
  return { x: x0, y: y0, w: x1 - x0, h: y1 - y0 };
}

function reportHitRect() {
  const target = computeTargetDipRect(state.targetW, state.targetH);
  const effective = Date.now() < state.tabSwitchGraceUntil
    ? unionRects(state.prevTargetRect, target)
    : target;
  sendIpc({
    cmd: "set_hit_rect",
    x: effective.x,
    y: effective.y,
    w: Math.max(32, effective.w),
    h: Math.max(12, effective.h),
  });
}

function syncSubSurfaceVisibility() {
  const showAlertToast = Boolean(state.alert && !state.expanded);
  compactBar.hidden = state.expanded || showAlertToast;
  alertBar.hidden = !showAlertToast;
  expandedPanel.hidden = !state.expanded;
  el("expanded-alert-banner").hidden = !(state.expanded && state.alert);

  if (state.alert) {
    shell.dataset.alertKind = state.alert.kind || "done";
  } else {
    delete shell.dataset.alertKind;
  }
}

function updateShellDimensions() {
  const verticalEdge = state.edge === "left" || state.edge === "right";
  const notch = state.style === "notch";
  const hasMedia = Boolean(state.media.available && state.media.title);
  const hasCompactAgent = Boolean(resolveActiveCompactAgent());

  let w, h, radius, ear;
  if (state.expanded) {
    w = 560;
    const baseH = TAB_HEIGHTS[state.activeTab] || 214;
    h = Math.min(436, baseH + (state.alert ? 30 : 0));
    radius = notch ? 32 : 34;
    ear = 14;
  } else if (state.alert) {
    w = 440;
    h = 82;
    radius = 26;
    ear = 12;
  } else if (verticalEdge) {
    w = hasMedia ? 42 : 36;
    h = (hasMedia ? 168 : 116) + (hasCompactAgent ? 26 : 0);
    radius = Math.round(w / 2);
    ear = 10;
  } else if (hasMedia) {
    w = hasCompactAgent ? 312 : 286;
    h = 38;
    radius = 19;
    ear = 10;
  } else {
    w = (notch ? 176 : 168) + (hasCompactAgent ? 44 : 0);
    h = notch ? 32 : 34;
    radius = Math.round(h / 2);
    ear = 9;
  }

  state.targetW = w;
  state.targetH = h;
  syncSubSurfaceVisibility();

  shell.style.width = `${w}px`;
  shell.style.height = `${h}px`;
  shell.style.borderRadius = `${radius}px`;
  earLeft.style.width = `${ear}px`;
  earLeft.style.height = `${ear}px`;
  earRight.style.width = `${ear}px`;
  earRight.style.height = `${ear}px`;

  reportHitRect();
  setTimeout(reportHitRect, 320);
}

function isTextInputFocused() {
  const a = document.activeElement;
  if (!a) return false;
  const tag = a.tagName;
  return tag === "INPUT" || tag === "TEXTAREA";
}

function closeAllDropdowns() {
  state.openDropdown = null;
  el("ag-session-menu").hidden = true;
  el("ag-session-trigger").setAttribute("aria-expanded", "false");
  el("ag-model-menu").hidden = true;
  el("ag-model-trigger").setAttribute("aria-expanded", "false");
  el("ag-project-menu").hidden = true;
  el("ag-project-trigger").setAttribute("aria-expanded", "false");
}

function toggleDropdown(which) {
  const next = state.openDropdown === which ? null : which;
  closeAllDropdowns();
  state.openDropdown = next;
  if (next === "session") {
    el("ag-session-menu").hidden = false;
    el("ag-session-trigger").setAttribute("aria-expanded", "true");
  } else if (next === "model") {
    el("ag-model-menu").hidden = false;
    el("ag-model-trigger").setAttribute("aria-expanded", "true");
  } else if (next === "project") {
    el("ag-project-menu").hidden = false;
    el("ag-project-trigger").setAttribute("aria-expanded", "true");
  }
}

function scrollChatToBottom(force) {
  const box = el("ag-messages");
  if (!box) return;
  if (force) {
    state.chatAutoScroll = true;
  }
  if (!force && !state.chatAutoScroll) {
    el("btn-ag-scroll-bottom").hidden = box.scrollHeight <= box.clientHeight + 24;
    return;
  }
  const applyScroll = () => {
    if (!force && !state.chatAutoScroll) return;
    box.scrollTop = box.scrollHeight + 9999;
    el("btn-ag-scroll-bottom").hidden = true;
  };
  applyScroll();
  requestAnimationFrame(applyScroll);
  setTimeout(applyScroll, 130);
  setTimeout(applyScroll, 330);
}

function setExpanded(next) {
  if (state.expanded === next) return;
  if (!next) {
    closeAllDropdowns();
    state.lastCollapseAt = Date.now();
    if (document.activeElement && typeof document.activeElement.blur === "function") {
      document.activeElement.blur();
    }
  }
  state.prevTargetRect = computeTargetDipRect(state.targetW, state.targetH);
  state.expanded = next;
  shell.dataset.expanded = String(next);
  sendIpc({ cmd: "set_expanded", expanded: next });

  if (next) {
    if (state.activeTab === "antigravity") {
      refreshSelectedAgentView();
      scrollChatToBottom(true);
    } else if (state.activeTab === "explore" && !el("explore-list").children.length) {
      sendIpc({ cmd: "metrolist_playlists" });
    }
  } else if (!state.alert) {
    restoreNextUnseenStickyAlert();
  }
  updateShellDimensions();
}

function switchTab(tabName) {
  closeAllDropdowns();
  state.prevTargetRect = computeTargetDipRect(state.targetW, state.targetH);
  state.tabSwitchGraceUntil = Date.now() + 920;
  setTimeout(reportHitRect, 940);

  state.activeTab = tabName;
  document.querySelectorAll(".dock-tab").forEach((b) => {
    b.classList.toggle("active", b.dataset.tab === tabName);
  });
  const map = {
    player: "tab-player",
    lyrics: "tab-lyrics",
    explore: "tab-explore",
    antigravity: "tab-antigravity",
    settings: "tab-settings",
  };
  Object.entries(map).forEach(([k, id]) => {
    el(id).hidden = k !== tabName;
  });
  if (tabName === "explore" && !el("explore-list").children.length) {
    showExploreBanner("Loading Metrolist playlists...");
    sendIpc({ cmd: "metrolist_playlists" });
  }
  if (tabName === "antigravity") {
    refreshSelectedAgentView();
    scrollChatToBottom(true);
  }
  if (tabName === "settings") {
    renderSettingsAgentToggles();
  }
  updateShellDimensions();
}

function getProviderObj(id) {
  return state.providers.find((p) => p.id === id) || null;
}

function isUsingLocalAntigravity(prov) {
  return Boolean(prov && prov.id === "antigravity" && prov.auth_mode === "local_app" && !prov.use_api_mode);
}

function refreshSelectedAgentView() {
  const prov = getProviderObj(state.selectedProvider);
  if (!prov) return;
  if (isUsingLocalAntigravity(prov)) {
    sendIpc({ cmd: "ag_refresh", conversation_id: state.selectedAgId });
  } else if (prov.logged_in) {
    const curView = state.apiViews[prov.id];
    sendIpc({
      cmd: "api_agent_load",
      provider: prov.id,
      session_id: (curView && curView.active_session_id) || "",
    });
  }
}

function openAgentInAiHub(providerId, forceApiSetup) {
  state.selectedProvider = providerId;
  state.editingApiKeyFor = forceApiSetup ? providerId : null;
  state.hasStickyError = false;
  state.lastRenderedThreadSig = "";
  el("api-login-error").hidden = true;
  setExpanded(true);
  switchTab("antigravity");
  renderAiHub();
  const prov = getProviderObj(providerId);
  if (prov && (!prov.logged_in || forceApiSetup)) {
    setTimeout(() => el("api-key-input").focus(), 60);
  }
}

// Multi-Agent Notification Popup Management
function isStickyAlert(alert) {
  return Boolean(alert && (alert.kind === "permission" || alert.kind === "input"));
}

function alertSessionKey(alert) {
  if (!alert) return "";
  return alert.conversation_id || alert.id || "";
}

function kindBadgeLabel(kind) {
  if (kind === "permission") return "PERMISSION";
  if (kind === "input") return "INPUT NEEDED";
  return "DONE";
}

function kindActionLabel(alert) {
  const cid = alert.conversation_id || "";
  const isAg = (alert.agent || "").toLowerCase() === "antigravity";
  const isApiChat = cid.startsWith("api:");
  if (alert.kind === "permission") return "Review";
  if (alert.kind === "input") return (isAg || isApiChat) ? "Reply" : "Review";
  return (isAg || isApiChat) ? "View Chat" : "Open";
}

function cancelAlertTimer() {
  if (alertDismissTimer) {
    clearTimeout(alertDismissTimer);
    alertDismissTimer = null;
  }
  alertRemainingMs = 0;
}

function scheduleAlertTimer(durationMs) {
  cancelAlertTimer();
  if (!state.alert || isStickyAlert(state.alert)) return;
  alertRemainingMs = durationMs;
  if (state.pointerInside) return;
  alertTimerStartedAt = Date.now();
  alertDismissTimer = setTimeout(() => {
    dismissAlert(false);
  }, durationMs);
}

function pauseAlertTimer() {
  if (!alertDismissTimer) return;
  clearTimeout(alertDismissTimer);
  alertDismissTimer = null;
  const elapsed = Date.now() - alertTimerStartedAt;
  alertRemainingMs = Math.max(2200, alertRemainingMs - elapsed);
}

function resumeAlertTimer() {
  if (!state.alert || isStickyAlert(state.alert) || alertDismissTimer) return;
  scheduleAlertTimer(Math.max(2500, alertRemainingMs || 6000));
}

function restoreNextUnseenStickyAlert() {
  for (const [key, candidate] of unseenStickyAlerts.entries()) {
    if (!candidate || viewedAlertIds.has(candidate.id)) {
      unseenStickyAlerts.delete(key);
      continue;
    }
    cancelAlertTimer();
    state.alert = candidate;
    renderAlertUi();
    return true;
  }
  return false;
}

function markStickyAlertViewed(convOrKey) {
  if (!convOrKey) return;
  const existing = unseenStickyAlerts.get(convOrKey);
  if (existing && existing.id) {
    viewedAlertIds.add(existing.id);
    if (viewedAlertIds.size > 400) {
      const oldest = viewedAlertIds.values().next().value;
      viewedAlertIds.delete(oldest);
    }
  }
  unseenStickyAlerts.delete(convOrKey);
  if (state.alert && alertSessionKey(state.alert) === convOrKey) {
    state.alert = null;
    if (!restoreNextUnseenStickyAlert()) {
      updateShellDimensions();
    }
  }
  renderMedia();
}

function renderAlertUi() {
  const a = state.alert;
  if (!a) {
    updateShellDimensions();
    return;
  }
  const kind = a.kind || "done";
  const badge = kindBadgeLabel(kind);
  const cta = kindActionLabel(a);
  const isAg = (a.agent || "").toLowerCase() === "antigravity";

  el("alert-icon-box").dataset.kind = kind;
  el("alert-icon-ag").hidden = !isAg;
  el("alert-icon-generic").hidden = isAg;

  const pill = el("alert-kind-pill");
  pill.dataset.kind = kind;
  pill.textContent = badge;

  el("alert-agent-name").textContent = a.agent || "Agent";
  const showSubTitle = a.title && a.title !== a.agent;
  el("alert-session-title").textContent = showSubTitle ? `• ${a.title}` : "";
  el("alert-detail").textContent = a.detail || "";

  const btnAction = el("btn-alert-action");
  btnAction.dataset.kind = kind;
  btnAction.textContent = cta;

  const expPill = el("exp-alert-pill");
  expPill.dataset.kind = kind;
  expPill.textContent = badge;
  el("exp-alert-text").textContent = `${a.agent}: ${a.detail || a.title || ""}`;
  el("btn-exp-alert-action").textContent = cta;

  updateShellDimensions();
}

function showAgentAlert(alert) {
  if (!alert || !alert.id) return;
  const key = alertSessionKey(alert);
  const sticky = isStickyAlert(alert);

  if (sticky) {
    activePermissionAlerts.set(key, alert);
    renderAiHub();
    renderMedia();
  }

  if (seenAlertIds.has(alert.id)) {
    if (sticky && !viewedAlertIds.has(alert.id)) {
      unseenStickyAlerts.set(key, alert);
      if (!state.alert) {
        restoreNextUnseenStickyAlert();
      }
    }
    return;
  }
  seenAlertIds.add(alert.id);
  if (seenAlertIds.size > 300) {
    const first = seenAlertIds.values().next().value;
    seenAlertIds.delete(first);
  }

  if (sticky) {
    // Strictly permanent: keep showing the notification toast/banner until the user explicitly checks it
    // (clicks Review / Reply / Close / Submit) OR the permission/chat ends!
    unseenStickyAlerts.set(key, alert);
    cancelAlertTimer();
    state.alert = alert;
    renderAlertUi();
    return;
  }

  // Non-sticky ("done") alert: do not overwrite an actively displayed unseen permission toast!
  if (state.alert && isStickyAlert(state.alert) && !viewedAlertIds.has(state.alert.id)) {
    return;
  }

  state.alert = alert;
  renderAlertUi();
  scheduleAlertTimer(8000);
}

function clearAgentAlertForSession(convId) {
  if (!convId) return;
  unseenStickyAlerts.delete(convId);
  const hadActivePerm = activePermissionAlerts.delete(convId);
  if (hadActivePerm) {
    state.lastRenderedThreadSig = "";
    renderAiHub();
    renderMedia();
  }
  if (!state.alert) return;
  if (alertSessionKey(state.alert) === convId && state.alert.kind !== "done") {
    state.alert = null;
    cancelAlertTimer();
    if (!restoreNextUnseenStickyAlert()) {
      updateShellDimensions();
    }
  }
}

function dismissAlert(explicitByUser) {
  cancelAlertTimer();
  if (!state.alert) {
    restoreNextUnseenStickyAlert();
    return;
  }
  const cur = state.alert;
  const key = alertSessionKey(cur);
  if (explicitByUser && isStickyAlert(cur)) {
    if (cur.id) viewedAlertIds.add(cur.id);
    unseenStickyAlerts.delete(key);
  }
  state.alert = null;
  if (!restoreNextUnseenStickyAlert()) {
    updateShellDimensions();
  }
}

function providerIdFromAgentName(agentName) {
  const lower = (agentName || "").toLowerCase();
  if (lower.includes("claude")) return "claude";
  if (lower.includes("codex")) return "codex";
  if (lower.includes("gpt") || lower.includes("openai")) return "gpt";
  if (lower.includes("hermes")) return "hermes";
  if (lower.includes("gemini")) return "gemini";
  if (lower.includes("antigravity")) return "antigravity";
  return `hook:${lower || "agent"}`;
}

function activeHookPermissionForProvider(provId) {
  for (const [k, al] of activePermissionAlerts.entries()) {
    if (k.startsWith("api:") || k.startsWith("acp:")) continue;
    if ((al.agent || "").toLowerCase() === "antigravity") continue;
    const mapped = providerIdFromAgentName(al.agent);
    if (mapped === provId || (al.agent || "").toLowerCase().includes(provId)) {
      return { key: k, alert: al };
    }
  }
  return null;
}

function hasAnyPermissionForProvider(provId) {
  if (activeHookPermissionForProvider(provId)) return true;
  const apiPrefix = `api:${provId}:`;
  for (const [k] of activePermissionAlerts.entries()) {
    if (k.startsWith(apiPrefix) || k === `api:${provId}`) return true;
  }
  for (const [k, ls] of Object.entries(state.apiLiveStateBySession)) {
    if (k.startsWith(`${provId}:`) && ls && ls.pending_permission) return true;
  }
  return false;
}

function activeHookSessionsForProvider(provId) {
  return (state.extAgentSessions || []).filter((s) => {
    if (!s || (s.agent || "").toLowerCase() === "antigravity") return false;
    const mapped = providerIdFromAgentName(s.agent);
    return mapped === provId || (s.agent || "").toLowerCase().includes(provId);
  });
}

function apiSessionKey(provId, sessionId) {
  return `${provId}:${sessionId || "__new__"}`;
}

function isProviderSendingAnyApiSession(provId) {
  const prefix = `${provId}:`;
  return Object.entries(state.apiSendingBySession).some(([k, v]) => k.startsWith(prefix) && Boolean(v))
    || Boolean(state.apiSendingByProvider[provId]);
}

function syncComposerSessionKey(nextKey) {
  const input = el("ag-reply-input");
  if (!input || !nextKey) return;
  if (state.activeComposerSessionKey === nextKey) return;
  if (state.activeComposerSessionKey) {
    state.replyDraftBySession[state.activeComposerSessionKey] = input.value;
  }
  state.activeComposerSessionKey = nextKey;
  input.value = state.replyDraftBySession[nextKey] || "";
}

function allCliHookEntriesForProvider(provId) {
  const map = new Map();
  activeHookSessionsForProvider(provId).forEach((s) => {
    map.set(s.session_key, {
      session_key: s.session_key,
      agent: s.agent,
      title: s.title || s.agent || "CLI Session",
      working: Boolean(s.working),
      session: s,
      alert: activePermissionAlerts.get(s.session_key) || null,
    });
  });
  for (const [k, al] of activePermissionAlerts.entries()) {
    if (k.startsWith("api:") || k.startsWith("acp:")) continue;
    if ((al.agent || "").toLowerCase() === "antigravity") continue;
    const mapped = providerIdFromAgentName(al.agent);
    if (mapped === provId || (al.agent || "").toLowerCase().includes(provId)) {
      const existing = map.get(k);
      if (existing) {
        existing.alert = al;
      } else {
        map.set(k, {
          session_key: k,
          agent: al.agent || "Agent",
          title: al.title || al.agent || "CLI Session",
          working: false,
          session: null,
          alert: al,
        });
      }
    }
  }
  return Array.from(map.values());
}

function isAnyLocalAntigravityRunning() {
  if (state.agOverview.sessions.some((s) => s.run_state === "RUN_STATE_RUNNING")) {
    return true;
  }
  if (
    state.agThread &&
    state.agThread.conversation_id === state.selectedAgId &&
    (state.agThread.run_state === "RUN_STATE_RUNNING" || state.agThread.has_active_bg_task)
  ) {
    return true;
  }
  const now = Date.now();
  return Object.values(state.optimisticAgRunningUntil).some((until) => until > now);
}

function resolveActiveCompactAgent() {
  const candidates = [];
  if (isAnyLocalAntigravityRunning()) {
    candidates.push({ id: "antigravity", name: "Antigravity", working: true, hasPerm: false });
  }
  for (const p of state.providers) {
    if (isProviderSendingAnyApiSession(p.id)) {
      candidates.push({ id: p.id, name: p.name, working: true, hasPerm: false });
    }
  }
  for (const sess of state.extAgentSessions || []) {
    if (sess && sess.working) {
      const pid = providerIdFromAgentName(sess.agent);
      const glyphId = AGENT_GLYPHS[pid] ? pid : "codex";
      candidates.push({
        id: glyphId,
        rawId: pid,
        name: sess.agent || "AI Agent",
        working: true,
        hasPerm: false,
      });
    }
  }
  if (candidates.length > 0) {
    const preferred = candidates.find(
      (c) => c.id === state.selectedProvider || c.rawId === state.selectedProvider
    );
    return preferred || candidates[0];
  }

  for (const [, al] of activePermissionAlerts.entries()) {
    const pid = providerIdFromAgentName(al.agent);
    const glyphId = AGENT_GLYPHS[pid] ? pid : "antigravity";
    return { id: glyphId, name: al.agent || "AI Agent", working: false, hasPerm: true };
  }
  if (state.agOverview.sessions.some((s) => s.has_pending_permission)) {
    return { id: "antigravity", name: "Antigravity", working: false, hasPerm: true };
  }
  return null;
}

function primaryWorkingAgentLabel() {
  const active = resolveActiveCompactAgent();
  return (active && active.name) || "AI Agent";
}

function collapseAndUnpinIsland() {
  if (state.pinned) {
    state.pinned = false;
    el("btn-pin").setAttribute("aria-pressed", "false");
  }
  setExpanded(false);
}

function handleAlertPrimaryAction() {
  const a = state.alert;
  if (!a) return;
  const isAg = (a.agent || "").toLowerCase() === "antigravity";
  const kind = a.kind;
  const cid = a.conversation_id || "";
  const key = alertSessionKey(a);
  if (a.id) viewedAlertIds.add(a.id);
  unseenStickyAlerts.delete(key);
  dismissAlert(true);

  if (cid.startsWith("api:")) {
    const rest = cid.slice(4);
    const [pid, targetSid] = rest.split(":");
    state.viewingHookKeyByApiProvider[pid] = "";
    state.apiNewChatDraftMode[pid] = false;
    openAgentInAiHub(pid, false);
    if (targetSid) {
      sendIpc({ cmd: "api_agent_load", provider: pid, session_id: targetSid });
    }
    scrollChatToBottom(true);
    return;
  }

  if (isAg) {
    state.selectedProvider = "antigravity";
    state.editingApiKeyFor = null;
    if (cid && (!cid.includes(":") || cid.startsWith("acp:"))) {
      selectAntigravitySession(cid);
    }
    setExpanded(true);
    switchTab("antigravity");
    scrollChatToBottom(true);
    if (kind === "input") {
      setTimeout(() => el("ag-reply-input").focus(), 90);
    }
    return;
  }

  // External CLI / Hook agent (Claude Code, Codex, Hermes, Gemini CLI, Cursor, etc.):
  // Select that exact CLI session_key so the permission card opens in its exact matching session!
  const targetPid = providerIdFromAgentName(a.agent);
  state.selectedProvider = targetPid;
  if (key) {
    state.selectedExtSessionByProvider[targetPid] = key;
    const knownProv = getProviderObj(targetPid);
    if (knownProv && knownProv.logged_in) {
      state.viewingHookKeyByApiProvider[targetPid] = key;
    }
  }
  state.editingApiKeyFor = null;
  state.lastRenderedThreadSig = "";
  setExpanded(true);
  switchTab("antigravity");
  renderAiHub();
  scrollChatToBottom(true);
  if (kind !== "permission" && kind !== "input") {
    sendIpc({ cmd: "focus_agent", agent: a.agent || "Agent" });
  }
}

function applyLayoutClasses() {
  stage.className = `stage edge-${state.edge} style-${state.style}`;
  shell.dataset.rim = state.rim || "intelligence";
  const stops = RIM_PRESETS[state.rim] || RIM_PRESETS.intelligence;
  if (stops) {
    document.documentElement.style.setProperty("--rim-stops", stops);
  }
  document.querySelectorAll("[data-edge]").forEach((b) => {
    b.classList.toggle("active", b.dataset.edge === state.edge);
  });
  document.querySelectorAll("[data-style]").forEach((b) => {
    b.classList.toggle("active", b.dataset.style === state.style);
  });
  document.querySelectorAll("[data-rim]").forEach((b) => {
    b.classList.toggle("active", b.dataset.rim === state.rim);
  });
  updateShellDimensions();
}

function formatDuration(ms) {
  if (!Number.isFinite(ms) || ms <= 0) return "0:00";
  const totalSec = Math.max(0, Math.floor(ms / 1000));
  const mins = Math.floor(totalSec / 60);
  const secs = totalSec % 60;
  return `${mins}:${String(secs).padStart(2, "0")}`;
}

function currentWallClock() {
  const d = new Date();
  return `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;
}

function currentExtrapolatedMs() {
  const m = state.media;
  if (!m.available) return 0;
  let pos = m.position_ms || 0;
  if (m.playing && m.position_updated_ms > 0) {
    const delta = Date.now() - m.position_updated_ms;
    if (delta > 0 && delta < 5000) pos += delta;
  }
  if (m.duration_ms > 0 && pos > m.duration_ms) pos = m.duration_ms;
  return Math.max(0, pos);
}

function updateMarquee(spanEl) {
  if (!spanEl || !spanEl.parentElement) return;
  const clipW = spanEl.parentElement.clientWidth;
  const textW = spanEl.scrollWidth;
  if (clipW > 20 && textW > clipW + 6) {
    spanEl.style.setProperty("--marquee-shift", `${clipW - textW - 10}px`);
    spanEl.classList.add("marquee-scrolling");
  } else {
    spanEl.classList.remove("marquee-scrolling");
    spanEl.style.removeProperty("--marquee-shift");
  }
}

const vizState = {
  tick: 0,
  peakRef: 0.05,
  avg: 0,
  compactBars: [0, 0, 0, 0, 0],
};

function startVisualizerLoop() {
  const compactNodes = Array.from(document.querySelectorAll("#compact-viz .vbar"));
  const heroNodes = Array.from(document.querySelectorAll("#hero-viz .vbar"));

  function frame() {
    requestAnimationFrame(frame);
    vizState.tick += 1;
    const rawLevel = state.media.playing ? (state.media.audio_peak || 0) : 0;
    vizState.peakRef = Math.max(rawLevel, vizState.peakRef * 0.995, 0.02);
    vizState.avg += (rawLevel - vizState.avg) * 0.05;
    const norm = rawLevel / vizState.peakRef;
    const punch = Math.max(0, (rawLevel - vizState.avg) / vizState.peakRef) * 2.2;
    const energy = rawLevel < 0.004 ? 0 : Math.min(1, norm * 0.55 + punch);

    for (let i = 0; i < 5; i++) {
      const wobble = 0.7 + 0.3 * Math.sin(vizState.tick / (4 + i * 1.3) + i * 2.1);
      const goal = Math.max(0, energy * VIZ_WEIGHTS[i] * wobble);
      const prev = vizState.compactBars[i];
      const k = goal > prev ? 0.5 : 0.14;
      const val = prev + (goal - prev) * k;
      vizState.compactBars[i] = val;

      if (compactNodes[i]) {
        compactNodes[i].style.height = `${(3 + 16 * val).toFixed(1)}px`;
      }
      if (heroNodes[i]) {
        heroNodes[i].style.height = `${(4.5 + 25.5 * val).toFixed(1)}px`;
      }
    }
  }
  requestAnimationFrame(frame);
}

function applyArtwork(imgEl, iconEl, src, glowBoxEl) {
  if (src) {
    imgEl.hidden = false;
    iconEl.hidden = true;
    imgEl.style.backgroundImage = `url("${src}")`;
    if (glowBoxEl) {
      glowBoxEl.style.boxShadow = `0 10px 38px -6px color-mix(in srgb, ${state.accent} 55%, transparent)`;
    }
  } else {
    imgEl.hidden = true;
    iconEl.hidden = false;
    imgEl.style.backgroundImage = "";
    if (glowBoxEl) {
      glowBoxEl.style.boxShadow = "none";
    }
  }
}

function renderMedia() {
  const m = state.media;
  const hasTrack = Boolean(m.available && m.title);
  const compactAgent = resolveActiveCompactAgent();
  const anyPermWaiting = Boolean(compactAgent && compactAgent.hasPerm);
  const anyAgRunning = Boolean(compactAgent && compactAgent.working);

  if (m.thumbnail_data_url !== state.lastArtSrc) {
    state.lastArtSrc = m.thumbnail_data_url || "";
    extractAccentColor(state.lastArtSrc, (color) => {
      state.accent = color;
      document.documentElement.style.setProperty("--accent", color);
      if (state.lastArtSrc) {
        el("hero-art-box").style.boxShadow = `0 10px 38px -6px color-mix(in srgb, ${color} 55%, transparent)`;
      }
    });
  }

  const badge = el("compact-ag-badge");
  if (compactAgent) {
    const gKey = AGENT_GLYPHS[compactAgent.id] ? compactAgent.id : "codex";
    badge.hidden = false;
    badge.dataset.mode = compactAgent.working ? "working" : "perm";
    badge.style.setProperty("--agent-ring-color", AGENT_RING_COLORS[gKey] || "#3186ff");
    badge.title = compactAgent.working
      ? `${compactAgent.name} is working`
      : `${compactAgent.name}: Approval needed`;
    if (state.lastCompactAgentGlyph !== gKey) {
      state.lastCompactAgentGlyph = gKey;
      const iconNode = el("compact-ag-icon");
      if (iconNode) iconNode.innerHTML = AGENT_GLYPHS[gKey];
    }
  } else {
    badge.hidden = true;
  }

  if (hasTrack) {
    el("compact-title").textContent = m.title;
    el("compact-sub").textContent = m.artist || "Metrolist";
    el("compact-sub-wrap").hidden = false;
  } else if (anyPermWaiting) {
    const firstPerm = activePermissionAlerts.values().next().value;
    el("compact-title").textContent = (firstPerm && firstPerm.agent) || "AI Agent";
    el("compact-sub").textContent = "Approval needed";
    el("compact-sub-wrap").hidden = false;
  } else {
    el("compact-title").textContent = "Metrolist";
    el("compact-sub").textContent = "";
    el("compact-sub-wrap").hidden = true;
  }

  applyArtwork(el("compact-art-img"), el("compact-art-icon"), hasTrack ? m.thumbnail_data_url : "", null);
  applyArtwork(el("hero-art-img"), el("hero-art-icon"), hasTrack ? m.thumbnail_data_url : "", el("hero-art-box"));

  el("music-empty").hidden = hasTrack;
  el("music-active").hidden = !hasTrack;

  if (hasTrack) {
    el("player-title").textContent = m.title;
    const subParts = [m.artist, m.album].filter(Boolean);
    el("player-artist").textContent = subParts.join(" • ") || "Metrolist";
  }

  el("icon-main-play").innerHTML = m.playing ? PAUSE_SVG : PLAY_SVG;

  const qBadge = el("queue-badge");
  if (m.queue_length > 0) {
    qBadge.hidden = false;
    qBadge.textContent = `${Math.min(m.queue_length, (m.queue_index || 0) + 1)}/${m.queue_length}`;
  } else {
    qBadge.hidden = true;
  }

  el("lyrics-track-name").textContent = hasTrack
    ? `${m.title}${m.artist ? " • " + m.artist : ""}`
    : "Waiting for Metrolist track";

  if (!state.adjustingVol) {
    const vol = Math.max(0, Math.min(1, m.app_volume ?? 1));
    el("vol-fill").style.setProperty("--vol-scale", String(vol));
    el("vol-track").setAttribute("aria-valuenow", String(Math.round(vol * 100)));
  }

  updateTimelineAndLyrics();
  updateShellDimensions();
  requestAnimationFrame(() => {
    updateMarquee(el("compact-title"));
    updateMarquee(el("compact-sub"));
    updateMarquee(el("player-title"));
    updateMarquee(el("player-artist"));
  });
}

function updateTimelineAndLyrics() {
  const m = state.media;
  const hasTrack = Boolean(m.available && m.title);
  const posMs = currentExtrapolatedMs();
  const durMs = m.duration_ms || 0;

  el("compact-clock").textContent = hasTrack ? formatDuration(posMs) : currentWallClock();

  if (!state.seeking) {
    const ratio = durMs > 0 ? Math.min(1, Math.max(0, posMs / durMs)) : 0;
    el("seek-fill").style.transform = `scaleX(${ratio.toFixed(4)})`;
    el("seek-track").setAttribute("aria-valuenow", String(Math.round(ratio * 100)));
    el("time-current").textContent = formatDuration(posMs);
    el("time-remaining").textContent = durMs > 0 ? `-${formatDuration(Math.max(0, durMs - posMs))}` : "0:00";
  }

  if (state.lyrics.kind === "synced" && state.lyrics.lines.length > 0) {
    const lines = state.lyrics.lines;
    let idx = -1;
    let lo = 0;
    let hi = lines.length - 1;
    while (lo <= hi) {
      const mid = (lo + hi) >> 1;
      if (lines[mid].start_ms <= posMs + 120) {
        idx = mid;
        lo = mid + 1;
      } else {
        hi = mid - 1;
      }
    }
    if (idx !== state.activeLyricIdx) {
      state.activeLyricIdx = idx;
      const container = el("lyrics-container");
      const nodes = container.querySelectorAll(".lyric-line-btn");
      nodes.forEach((n, i) => n.classList.toggle("active", i === idx));
      if (idx >= 0 && nodes[idx] && state.activeTab === "lyrics") {
        nodes[idx].scrollIntoView({ block: "center" });
      }
    }
  }
}

function renderLyricsBox() {
  const lyr = state.lyrics;
  const badge = el("lyrics-source-badge");
  const container = el("lyrics-container");
  state.activeLyricIdx = -1;

  if (lyr.source) {
    badge.hidden = false;
    badge.textContent = lyr.source;
  } else {
    badge.hidden = true;
  }

  container.innerHTML = "";
  if (lyr.kind === "loading") {
    const p = document.createElement("p");
    p.className = "faint-center";
    p.textContent = "Syncing lyrics from Metrolist...";
    container.appendChild(p);
    return;
  }
  if (lyr.kind === "instrumental") {
    const p = document.createElement("p");
    p.className = "faint-center";
    p.textContent = "Instrumental";
    container.appendChild(p);
    return;
  }
  if (lyr.kind === "synced" && lyr.lines.length > 0) {
    const frag = document.createDocumentFragment();
    lyr.lines.forEach((line) => {
      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = "lyric-line-btn";
      btn.textContent = line.text;
      btn.addEventListener("click", (e) => {
        e.stopPropagation();
        sendIpc({ cmd: "media_seek", position_ms: line.start_ms });
      });
      frag.appendChild(btn);
    });
    container.appendChild(frag);
    updateTimelineAndLyrics();
    return;
  }
  if (lyr.kind === "plain" && lyr.plain_text) {
    const div = document.createElement("div");
    div.className = "plain-lyrics";
    div.textContent = lyr.plain_text;
    container.appendChild(div);
    return;
  }
  const p = document.createElement("p");
  p.className = "faint-center";
  p.textContent = state.media.available
    ? "No lyrics available for this track yet."
    : "Play a song in Metrolist to view instant time-synced lyrics.";
  container.appendChild(p);
}

function showExploreBanner(text) {
  const b = el("explore-status");
  if (!text) {
    b.hidden = true;
    b.textContent = "";
  } else {
    b.hidden = false;
    b.textContent = text;
  }
}

function renderSongsList(songs, headingText) {
  showExploreBanner(headingText);
  const box = el("explore-list");
  box.innerHTML = "";
  if (!songs || songs.length === 0) {
    const p = document.createElement("p");
    p.className = "faint-center";
    p.textContent = "No songs found.";
    box.appendChild(p);
    return;
  }
  const allIds = songs.map((s) => s.video_id).filter(Boolean);
  const frag = document.createDocumentFragment();
  songs.forEach((song, index) => {
    const row = document.createElement("div");
    row.className = "song-row";
    row.setAttribute("role", "listitem");

    const info = document.createElement("div");
    info.className = "song-row-info";
    const t = document.createElement("div");
    t.className = "song-row-title";
    t.textContent = song.title || "Untitled";
    const sub = document.createElement("div");
    sub.className = "song-row-sub";
    const dur = song.duration_seconds > 0 ? ` • ${formatDuration(song.duration_seconds * 1000)}` : "";
    sub.textContent = `${song.artists || "Metrolist"}${dur}`;
    info.append(t, sub);

    const actions = document.createElement("div");
    actions.className = "song-row-actions";
    const playBtn = document.createElement("button");
    playBtn.type = "button";
    playBtn.className = "seg-btn active";
    playBtn.textContent = "Play";
    playBtn.addEventListener("click", (e) => {
      e.stopPropagation();
      const queueSlice = allIds.slice(index, index + 25);
      sendIpc({ cmd: "metrolist_play_songs", video_ids: queueSlice.length ? queueSlice : [song.video_id], shuffle: false });
      switchTab("player");
    });
    actions.appendChild(playBtn);
    row.append(info, actions);
    frag.appendChild(row);
  });
  box.appendChild(frag);
}

function renderPlaylistsList(playlists) {
  showExploreBanner(playlists.length ? `Playlists (${playlists.length})` : "");
  const box = el("explore-list");
  box.innerHTML = "";
  if (!playlists || playlists.length === 0) {
    const p = document.createElement("p");
    p.className = "faint-center";
    p.textContent = "Search for any song above to play instantly in Metrolist.";
    box.appendChild(p);
    return;
  }
  const frag = document.createDocumentFragment();
  playlists.forEach((pl) => {
    const pid = pl.playlist_id || pl.id;
    const title = pl.title || pl.name || "Playlist";
    const row = document.createElement("div");
    row.className = "song-row";
    row.setAttribute("role", "listitem");

    const info = document.createElement("div");
    info.className = "song-row-info";
    const t = document.createElement("div");
    t.className = "song-row-title";
    t.textContent = title;
    const sub = document.createElement("div");
    sub.className = "song-row-sub";
    sub.textContent = pl.song_count > 0 ? `${pl.song_count} tracks` : "Metrolist Playlist";
    info.append(t, sub);

    const actions = document.createElement("div");
    actions.className = "song-row-actions";

    const openBtn = document.createElement("button");
    openBtn.type = "button";
    openBtn.className = "seg-btn";
    openBtn.textContent = "Tracks";
    openBtn.addEventListener("click", (e) => {
      e.stopPropagation();
      showExploreBanner(`Loading ${title}...`);
      sendIpc({ cmd: "metrolist_playlist_detail", playlist_id: pid, title });
    });

    const shufBtn = document.createElement("button");
    shufBtn.type = "button";
    shufBtn.className = "seg-btn";
    shufBtn.textContent = "Shuffle";
    shufBtn.addEventListener("click", (e) => {
      e.stopPropagation();
      sendIpc({ cmd: "metrolist_play_playlist", playlist_id: pid, shuffle: true });
      switchTab("player");
    });

    const playBtn = document.createElement("button");
    playBtn.type = "button";
    playBtn.className = "seg-btn active";
    playBtn.textContent = "Play";
    playBtn.addEventListener("click", (e) => {
      e.stopPropagation();
      sendIpc({ cmd: "metrolist_play_playlist", playlist_id: pid, shuffle: false });
      switchTab("player");
    });

    actions.append(openBtn, shufBtn, playBtn);
    row.append(info, actions);
    frag.appendChild(row);
  });
  box.appendChild(frag);
}

function formatTokens(n) {
  if (!n || n <= 0) return "0";
  if (n >= 1_000_000) return `${(n / 1_000_000).toFixed(2)}M`;
  if (n >= 1_000) return `${(n / 1_000).toFixed(1)}K`;
  return String(n);
}

const MODEL_CATALOG = {
  "gemini-4-neon-xhigh": { short: "Neon (Extra)", full: "Gemini 4 Neon (Extra)" },
  "gemini-4-neon-high": { short: "Neon (High)", full: "Gemini 4 Neon (High)" },
  "gemini-4-carbon-high": { short: "Carbon (High)", full: "Gemini 4 Carbon (High)" },
  "gemini-4-carbon-medium": { short: "Carbon (Med)", full: "Gemini 4 Carbon (Medium)" },
  "gemini-helium-xhigh": { short: "Helium (Extra)", full: "Gemini Helium (Extra)" },
  "gemini-helium-tiered-xhigh": { short: "Helium (Extra)", full: "Gemini Helium (Extra)" },
  "gemini-4-hydrogen-high": { short: "Hydrogen (High)", full: "Gemini 4 Hydrogen (High)" },
  "gemini-4-hydrogen-xhigh": { short: "Hydrogen (Extra)", full: "Gemini 4 Hydrogen (Extra)" },
  "gemini-4-hydrogen-tiered-high": { short: "Hydrogen (High)", full: "Gemini 4 Hydrogen (High)" },
  "gemini-4-hydrogen-tiered-xhigh": { short: "Hydrogen (Extra)", full: "Gemini 4 Hydrogen (Extra)" },
  "claude-opus-5-5-high": { short: "Claude Opus 5.5", full: "Claude Opus 5.5" },
  "claude-sonnet-5-5-high": { short: "Claude Sonnet 5.5", full: "Claude Sonnet 5.5" },
  "gemini-pro-orchestrator": { short: "Orchestrator", full: "Orchestrator" },
  "gemini-pro-orchestrator-neon": { short: "Orchestrator Neon", full: "Orchestrator (Neon)" },
  "gemini-pro-orchestrator-carbon": { short: "Orchestrator Carbon", full: "Orchestrator (Carbon)" },
  pro: { short: "Pro", full: "Model Tier Pro" },
  flash: { short: "Flash", full: "Model Tier Flash" },
  flash_lite: { short: "Flash Lite", full: "Model Tier Lite" },
};

function describeModel(id) {
  if (!id) return { short: "Default Model", full: "Default Model" };
  if (MODEL_CATALOG[id]) return MODEL_CATALOG[id];
  const stripped = id.includes("/") ? id.split("/").pop() : id;
  const clean = stripped.replace(/^gemini-4-/, "Gemini ").replace(/-tiered/g, "");
  const short = clean.length > 19 ? `${clean.slice(0, 18)}…` : clean;
  return { short, full: id };
}

function showAgBanner(text, isError) {
  const bar = el("ag-activity-bar");
  state.hasStickyError = Boolean(isError);
  if (!text) {
    bar.hidden = true;
    bar.classList.remove("is-error");
    bar.textContent = "";
    return;
  }
  bar.hidden = false;
  bar.classList.toggle("is-error", Boolean(isError));
  bar.textContent = text;
}

// SETTINGS: 4-AGENT API TOGGLE GRID
function renderSettingsAgentToggles() {
  const box = el("settings-agent-toggles");
  if (!box) return;
  box.innerHTML = "";

  const frag = document.createDocumentFragment();
  state.providers.forEach((p) => {
    const tile = document.createElement("div");
    tile.className = "agent-toggle-tile";

    const left = document.createElement("div");
    left.className = "agent-tile-left";

    const glyph = document.createElement("span");
    glyph.className = "ag-agent-glyph";
    glyph.innerHTML = AGENT_GLYPHS[p.id] || "";

    const meta = document.createElement("div");
    meta.className = "agent-tile-meta";
    const nameEl = document.createElement("span");
    nameEl.className = "agent-tile-name";
    nameEl.textContent = p.name;

    const stEl = document.createElement("span");
    if (!p.enabled) {
      stEl.className = "agent-tile-status";
      stEl.textContent = "Disabled";
    } else if (p.logged_in && p.auth_mode === "local_app") {
      stEl.className = "agent-tile-status ok";
      stEl.textContent = "Ready (Headless)";
    } else if (p.logged_in) {
      stEl.className = "agent-tile-status ok";
      stEl.textContent = p.masked_key ? `API ${p.masked_key}` : "API Connected";
    } else {
      stEl.className = "agent-tile-status warn";
      stEl.textContent = "API Key Needed";
    }
    meta.append(nameEl, stEl);
    left.append(glyph, meta);

    const right = document.createElement("div");
    right.className = "agent-tile-right";

    if (p.enabled) {
      const jumpBtn = document.createElement("button");
      jumpBtn.type = "button";
      jumpBtn.className = "agent-jump-btn";
      if (!p.logged_in) {
        jumpBtn.textContent = "Login";
        jumpBtn.title = `Enter ${p.name} API Key`;
        jumpBtn.addEventListener("click", (e) => {
          e.stopPropagation();
          openAgentInAiHub(p.id, true);
        });
      } else if (p.id === "antigravity" && p.auth_mode === "local_app") {
        jumpBtn.textContent = "API";
        jumpBtn.title = "Connect Antigravity via API Key";
        jumpBtn.addEventListener("click", (e) => {
          e.stopPropagation();
          openAgentInAiHub(p.id, true);
        });
      } else {
        jumpBtn.textContent = "Open";
        jumpBtn.title = `Open ${p.name} chat`;
        jumpBtn.addEventListener("click", (e) => {
          e.stopPropagation();
          openAgentInAiHub(p.id, false);
        });
      }
      right.appendChild(jumpBtn);
    }

    const sw = document.createElement("button");
    sw.type = "button";
    sw.className = "ios-switch";
    sw.setAttribute("role", "switch");
    sw.setAttribute("aria-checked", String(Boolean(p.enabled)));
    sw.setAttribute("aria-label", `Enable ${p.name}`);
    const thumb = document.createElement("span");
    thumb.className = "ios-switch-thumb";
    sw.appendChild(thumb);

    sw.addEventListener("click", (e) => {
      e.stopPropagation();
      const nextOn = !p.enabled;
      p.enabled = nextOn;
      if (nextOn) {
        state.selectedProvider = p.id;
      }
      renderSettingsAgentToggles();
      renderAiHub();
      sendIpc({ cmd: "agent_provider_toggle", provider: p.id, enabled: nextOn });
    });

    right.appendChild(sw);
    tile.append(left, right);
    frag.appendChild(tile);
  });
  box.appendChild(frag);
}

// MULTI-AGENT AI HUB (Top Switcher + API Key Login Prompt + Chat & 1-4 Permission Workspace)
function buildDisplayAgentTabs() {
  const agLocalRunning = state.agOverview.sessions.some((s) => s.run_state === "RUN_STATE_RUNNING");
  const agLocalPerm = state.agOverview.sessions.some((s) => s.has_pending_permission || activePermissionAlerts.has(s.id));

  const tabs = state.providers
    .filter((p) => p.enabled)
    .map((p) => {
      const hookSessions = activeHookSessionsForProvider(p.id);
      const hookWorking = hookSessions.some((s) => s.working);
      const isAg = p.id === "antigravity";
      const isWorking = isProviderSendingAnyApiSession(p.id)
        || hookWorking
        || (isAg && isUsingLocalAntigravity(p) && agLocalRunning);
      const hasPerm = hasAnyPermissionForProvider(p.id)
        || (isAg && isUsingLocalAntigravity(p) && agLocalPerm);
      return {
        id: p.id,
        name: p.name,
        logged_in: p.logged_in,
        has_hook_perm: hasPerm,
        is_working: isWorking,
        has_live_hook: hookWorking,
        provider: p,
        hookOnlyAgent: null,
      };
    });

  // Surface any active external CLI permission hook (Claude Code, Codex, Hermes, Gemini CLI, Cursor)
  // even if the user has not enabled/signed into that provider via API Key!
  for (const [k, al] of activePermissionAlerts.entries()) {
    if (k.startsWith("api:") || k.startsWith("acp:")) continue;
    if ((al.agent || "").toLowerCase() === "antigravity") continue;
    const pid = providerIdFromAgentName(al.agent);
    const existing = tabs.find((t) => t.id === pid);
    if (existing) {
      existing.has_hook_perm = true;
    } else {
      const knownProv = getProviderObj(pid);
      tabs.push({
        id: pid,
        name: (knownProv && knownProv.name) || al.agent || "Agent",
        logged_in: Boolean(knownProv && knownProv.logged_in),
        has_hook_perm: true,
        is_working: false,
        has_live_hook: true,
        provider: knownProv || null,
        hookOnlyAgent: al.agent || "Agent",
      });
    }
  }

  // Also surface any actively working external CLI hook session (Claude Code, Codex, Hermes, Gemini)
  for (const sess of state.extAgentSessions || []) {
    if (!sess || !sess.working || (sess.agent || "").toLowerCase() === "antigravity") continue;
    const pid = providerIdFromAgentName(sess.agent);
    const existing = tabs.find((t) => t.id === pid);
    if (existing) {
      existing.is_working = true;
      existing.has_live_hook = true;
    } else {
      const knownProv = getProviderObj(pid);
      tabs.push({
        id: pid,
        name: (knownProv && knownProv.name) || sess.agent || "Agent",
        logged_in: Boolean(knownProv && knownProv.logged_in),
        has_hook_perm: false,
        is_working: true,
        has_live_hook: true,
        provider: knownProv || null,
        hookOnlyAgent: sess.agent || "Agent",
      });
    }
  }
  return tabs;
}

function renderAiAgentTabs(tabItems) {
  const bar = el("ai-agent-tabs");
  bar.innerHTML = "";
  const frag = document.createDocumentFragment();
  tabItems.forEach((item) => {
    const btn = document.createElement("button");
    btn.type = "button";
    btn.setAttribute("role", "tab");
    const active = item.id === state.selectedProvider;
    btn.setAttribute("aria-selected", String(active));
    btn.className = `ai-agent-pill${active ? " active" : ""}`;

    const glyphKey = item.id.startsWith("hook:") ? "codex" : item.id;
    const glyph = document.createElement("span");
    glyph.className = "ag-agent-glyph";
    glyph.innerHTML = AGENT_GLYPHS[glyphKey] || AGENT_GLYPHS.codex;

    const lbl = document.createElement("span");
    lbl.textContent = item.name;

    btn.title = item.has_hook_perm
      ? "Permission request waiting"
      : (item.is_working ? `${item.name} is working` : (item.logged_in ? "Connected" : "API Key not configured"));

    btn.append(glyph, lbl);
    btn.addEventListener("click", (e) => {
      e.stopPropagation();
      closeAllDropdowns();
      state.selectedProvider = item.id;
      state.editingApiKeyFor = null;
      state.hasStickyError = false;
      state.lastRenderedThreadSig = "";
      el("api-login-error").hidden = true;
      renderAiHub();
      refreshSelectedAgentView();
      if (!item.logged_in && !item.has_hook_perm && !item.has_live_hook) {
        setTimeout(() => el("api-key-input").focus(), 40);
      } else {
        scrollChatToBottom(true);
      }
    });
    frag.appendChild(btn);
  });
  bar.appendChild(frag);
}

function renderApiLoginCard(prov) {
  el("ai-no-enabled-card").hidden = true;
  el("ai-chat-workspace").hidden = true;
  el("api-login-card").hidden = false;

  const hasSavedKey = Boolean(prov.masked_key);
  el("api-login-title").textContent = hasSavedKey
    ? `${prov.name} API Key Settings`
    : `Connect ${prov.name} via API`;
  el("api-login-desc").textContent = hasSavedKey
    ? `Active API Key: ${prov.masked_key}. Enter a new key to replace it or click Disconnect.`
    : `${prov.name} is not signed in yet. Enter your ${prov.name} API Key to connect directly in Dynamic Island.`;

  const keyInput = el("api-key-input");
  const urlInput = el("api-baseurl-input");
  keyInput.placeholder = prov.key_placeholder || "Enter API Key...";
  urlInput.placeholder = prov.default_base_url || "https://...";

  if (state.lastLoginFormProvider !== prov.id) {
    state.lastLoginFormProvider = prov.id;
    keyInput.value = "";
    keyInput.type = "password";
    el("btn-toggle-key-vis").textContent = "Show";
    urlInput.value = prov.base_url || prov.default_base_url || "";
    el("api-login-error").hidden = true;
  }

  const canUseLocalAg = prov.id === "antigravity" && state.agOverview.connected;
  const backBtn = el("btn-api-back-local");
  if (canUseLocalAg) {
    backBtn.hidden = false;
    backBtn.textContent = "Use Local App";
  } else if (prov.logged_in && state.editingApiKeyFor === prov.id) {
    backBtn.hidden = false;
    backBtn.textContent = "Back";
  } else {
    backBtn.hidden = true;
  }

  el("btn-api-disconnect").hidden = !hasSavedKey;
  el("btn-api-connect").textContent = state.connectingProvider
    ? "Connecting..."
    : (hasSavedKey ? "Save API Key" : `Connect ${prov.name}`);
  el("btn-api-connect").disabled = state.connectingProvider;
}

function getLocalAgActiveThread(sessionId) {
  if (!sessionId) return null;
  if (state.agThread && state.agThread.conversation_id === sessionId) {
    return state.agThread;
  }
  return state.agThreadsById[sessionId] || null;
}

function getLocalEffectiveModelId() {
  const cid = state.selectedAgId;
  if (cid && state.modelOverrides[cid]) {
    return state.modelOverrides[cid];
  }
  const activeTh = getLocalAgActiveThread(cid);
  if (activeTh && activeTh.model) {
    return activeTh.model;
  }
  if (state.defaultModelOverride) {
    return state.defaultModelOverride;
  }
  return state.agOverview.active_model || "gemini-4-neon-high";
}

function selectAntigravitySession(sessionId) {
  if (!sessionId) return;
  closeAllDropdowns();
  state.selectedAgId = sessionId;
  state.userOverrodeProject = false;
  state.lastRenderedThreadSig = "";
  state.hasStickyError = false;
  state.chatAutoScroll = true;
  renderAiHub();
  sendIpc({ cmd: "ag_select_session", conversation_id: state.selectedAgId });
}

function renderLocalAntigravityWorkspace(prov) {
  const ov = state.agOverview;
  el("ag-active-agent-icon").innerHTML = AGENT_GLYPHS.antigravity;
  el("ag-brand-title").textContent = "Antigravity";
  el("btn-ag-open").hidden = true;
  el("btn-ag-api-manage").hidden = false;
  el("btn-ag-api-manage").textContent = "API";
  el("ag-new-workspace-row").hidden = false;
  el("ag-reply-input").placeholder = "Ask anything or reply to Antigravity...";

  el("ag-tokens-num").textContent = ov.connected ? formatTokens(ov.tokens_today) : "--";
  el("ag-tokens-sub").textContent = ov.connected
    ? `${ov.sessions.length} ${ov.sessions.length === 1 ? "session" : "sessions"}`
    : (ov.error || "Local app offline");

  if (!state.selectedAgId && ov.sessions.length > 0) {
    state.selectedAgId = ov.sessions[0].id;
    sendIpc({ cmd: "ag_select_session", conversation_id: state.selectedAgId });
  } else if (state.selectedAgId && !ov.sessions.some((s) => s.id === state.selectedAgId) && ov.sessions.length > 0) {
    state.selectedAgId = ov.sessions[0].id;
    sendIpc({ cmd: "ag_select_session", conversation_id: state.selectedAgId });
  }

  const curSession = ov.sessions.find((s) => s.id === state.selectedAgId);
  el("btn-ag-open").hidden = false;
  el("btn-ag-open").title = curSession
    ? `Open "${curSession.title}" in Antigravity`
    : "Open Antigravity";
  const activeThread = getLocalAgActiveThread(state.selectedAgId);
  el("ag-session-label").textContent = curSession
    ? curSession.title
    : (ov.connected ? "New Headless Session" : "No sessions yet (click + Chat)");

  const sessionMenu = el("ag-session-menu");
  sessionMenu.innerHTML = "";
  if (ov.sessions.length === 0) {
    const emptyBtn = document.createElement("button");
    emptyBtn.type = "button";
    emptyBtn.className = "ag-dropdown-opt selected";
    emptyBtn.textContent = ov.connected ? "New Headless Session" : "No sessions yet (click + Chat)";
    emptyBtn.addEventListener("click", (e) => {
      e.stopPropagation();
      closeAllDropdowns();
      el("ag-reply-input").focus();
    });
    sessionMenu.appendChild(emptyBtn);
  } else {
    const frag = document.createDocumentFragment();
    ov.sessions.forEach((s) => {
      const btn = document.createElement("button");
      btn.type = "button";
      btn.setAttribute("role", "option");
      const isSel = s.id === state.selectedAgId;
      const hasPerm = Boolean(s.has_pending_permission || activePermissionAlerts.has(s.id));
      const isWorking = Boolean(
        (s.run_state === "RUN_STATE_RUNNING" || (state.optimisticAgRunningUntil[s.id] || 0) > Date.now()) &&
        !hasPerm
      );
      btn.className = `ag-dropdown-opt${isSel ? " selected" : ""}`;
      if (isWorking) {
        const dot = document.createElement("span");
        dot.className = "ag-opt-dot working";
        dot.setAttribute("aria-hidden", "true");
        btn.appendChild(dot);
      }
      const txt = document.createElement("span");
      txt.className = "ag-opt-text";
      txt.textContent = hasPerm ? `${s.title} (Approval needed)` : s.title;
      btn.appendChild(txt);
      btn.addEventListener("click", (e) => {
        e.stopPropagation();
        selectAntigravitySession(s.id);
      });
      frag.appendChild(btn);
    });
    sessionMenu.appendChild(frag);
  }

  const threadMatchesSel = Boolean(activeThread && activeThread.conversation_id === state.selectedAgId);
  const optRunning = Boolean(
    (state.selectedAgId && (state.optimisticAgRunningUntil[state.selectedAgId] || 0) > Date.now()) ||
    (!state.selectedAgId && (state.optimisticAgRunningUntil.__creating__ || 0) > Date.now())
  );
  const running = Boolean(
    (curSession && curSession.run_state === "RUN_STATE_RUNNING") ||
    (threadMatchesSel && (activeThread.run_state === "RUN_STATE_RUNNING" || activeThread.has_active_bg_task)) ||
    optRunning
  );
  el("ag-run-badge").hidden = true;

  const currentModel = getLocalEffectiveModelId();
  const info = describeModel(currentModel);
  el("ag-model-label").textContent = info.short;
  el("ag-new-model-hint").textContent = `Model: ${info.short}`;

  const rawModels = Array.isArray(ov.available_models) && ov.available_models.length
    ? ov.available_models
    : Object.keys(MODEL_CATALOG).slice(0, 8);
  const ordered = [];
  const seenLabels = new Set();
  rawModels.forEach((m) => {
    const lbl = describeModel(m).full;
    if (seenLabels.has(lbl) && m !== currentModel) return;
    seenLabels.add(lbl);
    ordered.push(m);
  });
  if (currentModel && !ordered.includes(currentModel)) ordered.unshift(currentModel);

  const modelMenu = el("ag-model-menu");
  modelMenu.innerHTML = "";
  ordered.forEach((m) => {
    const d = describeModel(m);
    const isSel = m === currentModel || d.full === info.full;
    const btn = document.createElement("button");
    btn.type = "button";
    btn.className = `ag-dropdown-opt${isSel ? " selected" : ""}`;
    const dot = document.createElement("span");
    dot.className = `ag-opt-dot${isSel ? " running" : ""}`;
    const txt = document.createElement("span");
    txt.className = "ag-opt-text";
    txt.textContent = d.full;
    btn.append(dot, txt);
    btn.addEventListener("click", (e) => {
      e.stopPropagation();
      state.defaultModelOverride = m;
      if (state.selectedAgId) state.modelOverrides[state.selectedAgId] = m;
      closeAllDropdowns();
      renderLocalAntigravityWorkspace(prov);
      showAgBanner(`Selected model: ${d.full}`, false);
    });
    modelMenu.appendChild(btn);
  });

  const inheritedProj = (curSession && curSession.project_id) || ov.recent_project_ids[0] || "";
  state.effectiveProjectVal = state.userOverrodeProject ? state.explicitProjectVal : inheritedProj;
  const projectOptions = [];
  const seen = new Set();
  if (inheritedProj) {
    projectOptions.push({ value: inheritedProj, label: `Active (${inheritedProj.slice(0, 14)})` });
    seen.add(inheritedProj);
  }
  ov.recent_project_ids.forEach((pid) => {
    if (seen.has(pid)) return;
    seen.add(pid);
    projectOptions.push({ value: pid, label: pid.slice(0, 18) });
  });
  projectOptions.push({ value: "", label: "No Workspace" });
  const curProjOpt = projectOptions.find((o) => o.value === state.effectiveProjectVal) || projectOptions[0];
  el("ag-project-label").textContent = curProjOpt ? curProjOpt.label : "No Workspace";

  const projMenu = el("ag-project-menu");
  projMenu.innerHTML = "";
  projectOptions.forEach((opt) => {
    const btn = document.createElement("button");
    btn.type = "button";
    btn.className = `ag-dropdown-opt${opt.value === state.effectiveProjectVal ? " selected" : ""}`;
    const txt = document.createElement("span");
    txt.className = "ag-opt-text";
    txt.textContent = opt.label;
    btn.appendChild(txt);
    btn.addEventListener("click", (e) => {
      e.stopPropagation();
      state.userOverrodeProject = true;
      state.explicitProjectVal = opt.value;
      state.effectiveProjectVal = opt.value;
      el("ag-project-label").textContent = opt.label;
      closeAllDropdowns();
    });
    projMenu.appendChild(btn);
  });

  // Strictly match ONLY the currently selected Antigravity session (never synthesize fake INPUT cards from prose alerts!)
  let pendingPerm = threadMatchesSel ? (activeThread.pending_permission || null) : null;
  if (!pendingPerm && running && state.selectedAgId && activePermissionAlerts.has(state.selectedAgId)) {
    const ext = activePermissionAlerts.get(state.selectedAgId);
    const hasStructuredPerm = Boolean(
      ext &&
      ext.conversation_id === state.selectedAgId &&
      ext.pending_permission &&
      (ext.kind === "permission" ||
        ext.pending_permission.tool_name === "ask_question" ||
        (Array.isArray(ext.pending_permission.options) && ext.pending_permission.options.length > 0))
    );
    if (hasStructuredPerm) {
      pendingPerm = ext.pending_permission;
    }
  }

  const rawMsgs = threadMatchesSel && Array.isArray(activeThread.messages) ? activeThread.messages : [];
  let optList = (state.selectedAgId && state.optimisticAgMessages[state.selectedAgId]) || [];
  if (optList.length > 0 && rawMsgs.length > 0) {
    optList = optList.filter(
      (om) => !rawMsgs.some((rm) => rm.role === "user" && (rm.text || "").trim() === (om.text || "").trim())
    );
    state.optimisticAgMessages[state.selectedAgId] = optList;
  }
  const mergedMessages = optList.length > 0 ? [...rawMsgs, ...optList] : rawMsgs;

  const runningTasks = running && threadMatchesSel && Array.isArray(activeThread.running_tasks)
    ? activeThread.running_tasks
    : [];
  const activeActivityText = threadMatchesSel ? (activeThread.active_activity || "") : "";
  const startedAt = (state.selectedAgId && state.localAgWorkingSince[state.selectedAgId]) || 0;
  const elapsedSec = running && startedAt > 0 ? Math.max(0, Math.floor((Date.now() - startedAt) / 1000)) : 0;
  const targetConvId = state.selectedAgId || "none";
  syncComposerSessionKey(`antigravity_local:${targetConvId}`);

  renderMessagesStream(
    "antigravity_local",
    targetConvId,
    mergedMessages,
    "Antigravity",
    activeActivityText,
    pendingPerm,
    state.selectedAgId,
    running && !pendingPerm,
    runningTasks,
    "antigravity",
    elapsedSec
  );
}

function renderExternalHookOnlyWorkspace(tabItem, _hookMatch) {
  const entries = allCliHookEntriesForProvider(tabItem.id);
  let selectedKey = state.selectedExtSessionByProvider[tabItem.id] || "";
  if (!selectedKey || !entries.some((e) => e.session_key === selectedKey)) {
    const withPerm = entries.find((e) => e.alert);
    const withWork = entries.find((e) => e.working);
    const chosen = withPerm || withWork || entries[0] || null;
    selectedKey = chosen ? chosen.session_key : `${tabItem.id}:default`;
    state.selectedExtSessionByProvider[tabItem.id] = selectedKey;
  }

  const curEntry = entries.find((e) => e.session_key === selectedKey) || null;
  const liveSess = curEntry ? curEntry.session : null;
  const al = curEntry ? curEntry.alert : null;
  const agentTitle = (al && al.agent)
    || (liveSess && liveSess.agent)
    || tabItem.hookOnlyAgent
    || tabItem.name
    || "Agent";
  const glyphKey = tabItem.id.startsWith("hook:") ? "codex" : tabItem.id;
  const isWorking = Boolean(liveSess && liveSess.working);

  el("ag-active-agent-icon").innerHTML = AGENT_GLYPHS[glyphKey] || AGENT_GLYPHS.codex;
  el("ag-brand-title").textContent = agentTitle;
  el("btn-ag-open").hidden = false;
  el("btn-ag-api-manage").hidden = !tabItem.provider;
  el("btn-ag-api-manage").textContent = "API Key";
  el("ag-new-workspace-row").hidden = true;
  el("ag-run-badge").hidden = true;
  el("ag-tokens-num").textContent = "CLI";
  el("ag-tokens-sub").textContent = entries.length > 1
    ? `${entries.length} CLI sessions`
    : (isWorking ? "Running via Hook" : "Live Hook Connected");
  el("ag-session-label").textContent = (curEntry && curEntry.title) || `${agentTitle} Session`;
  el("ag-model-label").textContent = "CLI Session";

  const sessionMenu = el("ag-session-menu");
  sessionMenu.innerHTML = "";
  entries.forEach((ent) => {
    const btn = document.createElement("button");
    btn.type = "button";
    const isSel = ent.session_key === selectedKey;
    const isWorking = Boolean(ent.working && !ent.alert);
    btn.className = `ag-dropdown-opt${isSel ? " selected" : ""}`;
    if (isWorking) {
      const dot = document.createElement("span");
      dot.className = "ag-opt-dot working";
      dot.setAttribute("aria-hidden", "true");
      btn.appendChild(dot);
    }
    const txt = document.createElement("span");
    txt.className = "ag-opt-text";
    txt.textContent = ent.alert ? `${ent.title} (Approval needed)` : ent.title;
    btn.appendChild(txt);
    btn.addEventListener("click", (e) => {
      e.stopPropagation();
      closeAllDropdowns();
      state.selectedExtSessionByProvider[tabItem.id] = ent.session_key;
      state.lastRenderedThreadSig = "";
      renderAiHub();
    });
    sessionMenu.appendChild(btn);
  });

  el("ag-model-menu").innerHTML = "";
  el("ag-reply-input").placeholder = tabItem.provider
    ? `Click API Key above to enable direct ${tabItem.name} API chat...`
    : `${agentTitle} CLI live session`;

  // Strictly match permission ONLY if its conversation_id matches selectedKey!
  const extPerm = (al && (al.conversation_id || al.id) === selectedKey)
    ? (al.pending_permission || {
        step_index: 0,
        kind: al.kind || "permission",
        tool_name: al.agent || agentTitle,
        title: al.detail || `Allow ${agentTitle} action?`,
        command_or_detail: "",
        target_scope: "",
        request_id: al.id || "",
        interactive_hook: Boolean(al.interactive_hook),
      })
    : null;

  const syntheticMessages = [];
  if (liveSess && liveSess.session_key === selectedKey) {
    if (Array.isArray(liveSess.messages) && liveSess.messages.length > 0) {
      liveSess.messages.forEach((m) => {
        if (m && m.text) {
          syntheticMessages.push({
            role: m.role === "user" ? "user" : "assistant",
            text: m.text,
            timestamp: "",
          });
        }
      });
    } else if (liveSess.last_message) {
      syntheticMessages.push({
        role: "assistant",
        text: liveSess.last_message,
        timestamp: "",
      });
    }
  }
  const runningTasks = isWorking && liveSess && liveSess.session_key === selectedKey && Array.isArray(liveSess.running_tasks)
    ? liveSess.running_tasks
    : [];

  syncComposerSessionKey(`hook:${selectedKey}`);
  renderMessagesStream(
    `hook:${tabItem.id}`,
    selectedKey,
    syntheticMessages,
    agentTitle,
    (liveSess && liveSess.session_key === selectedKey && liveSess.activity) || "",
    extPerm,
    extPerm ? selectedKey : "",
    isWorking && !extPerm,
    runningTasks,
    glyphKey,
    0
  );
}

function renderApiProviderWorkspace(prov) {
  const cliEntries = allCliHookEntriesForProvider(prov.id);
  const viewingHookKey = state.viewingHookKeyByApiProvider[prov.id] || "";
  if (viewingHookKey && !cliEntries.some((e) => e.session_key === viewingHookKey)) {
    state.viewingHookKeyByApiProvider[prov.id] = "";
  }
  const activeHookEntry = cliEntries.find((e) => e.session_key === state.viewingHookKeyByApiProvider[prov.id]) || null;

  const view = state.apiViews[prov.id] || {
    provider: prov.id,
    sessions: [],
    active_session_id: "",
    active_model: prov.active_model,
    messages: [],
  };
  if (!state.apiViews[prov.id]) {
    sendIpc({ cmd: "api_agent_load", provider: prov.id, session_id: "" });
  }

  const effectiveApiSid = state.apiNewChatDraftMode[prov.id] ? "" : (view.active_session_id || "");
  const skey = apiSessionKey(prov.id, effectiveApiSid);

  el("ag-active-agent-icon").innerHTML = AGENT_GLYPHS[prov.id] || AGENT_GLYPHS.codex;
  el("ag-brand-title").textContent = prov.name;
  el("btn-ag-open").hidden = !(activeHookEntry || prov.id === "antigravity");
  el("btn-ag-open").title = activeHookEntry
    ? `Open ${activeHookEntry.title} window`
    : `Open ${prov.name}`;
  el("btn-ag-api-manage").hidden = false;
  el("btn-ag-api-manage").textContent = "API Key";
  el("ag-new-workspace-row").hidden = true;
  el("ag-run-badge").hidden = true;

  el("ag-tokens-num").textContent = formatTokens(prov.tokens_today || 0);
  el("ag-tokens-sub").textContent = prov.masked_key
    ? `API ${prov.masked_key}`
    : `${view.sessions.length} API sessions`;

  const curSess = effectiveApiSid ? view.sessions.find((s) => s.id === effectiveApiSid) : null;
  if (activeHookEntry) {
    el("ag-session-label").textContent = `CLI • ${activeHookEntry.title}`;
  } else {
    el("ag-session-label").textContent = curSess
      ? curSess.title
      : `New ${prov.name} Chat`;
  }

  const sessionMenu = el("ag-session-menu");
  sessionMenu.innerHTML = "";
  if (view.sessions.length === 0 && cliEntries.length === 0) {
    const b = document.createElement("button");
    b.type = "button";
    b.className = "ag-dropdown-opt selected";
    b.textContent = `New ${prov.name} Chat`;
    b.addEventListener("click", (e) => {
      e.stopPropagation();
      closeAllDropdowns();
    });
    sessionMenu.appendChild(b);
  } else {
    view.sessions.forEach((s) => {
      const btn = document.createElement("button");
      btn.type = "button";
      const isSel = !activeHookEntry && s.id === effectiveApiSid;
      const sessKey = apiSessionKey(prov.id, s.id);
      const sessRunning = Boolean(state.apiSendingBySession[sessKey]);
      const sessLive = state.apiLiveStateBySession[sessKey];
      const sessPerm = Boolean(
        (sessLive && sessLive.pending_permission) ||
        activePermissionAlerts.has(`api:${prov.id}:${s.id}`)
      );
      const isWorking = Boolean(sessRunning && !sessPerm);
      btn.className = `ag-dropdown-opt${isSel ? " selected" : ""}`;
      if (isWorking) {
        const dot = document.createElement("span");
        dot.className = "ag-opt-dot working";
        dot.setAttribute("aria-hidden", "true");
        btn.appendChild(dot);
      }
      const txt = document.createElement("span");
      txt.className = "ag-opt-text";
      txt.textContent = sessPerm ? `${s.title} (Approval needed)` : s.title;
      btn.appendChild(txt);
      btn.addEventListener("click", (e) => {
        e.stopPropagation();
        closeAllDropdowns();
        state.viewingHookKeyByApiProvider[prov.id] = "";
        state.apiNewChatDraftMode[prov.id] = false;
        state.lastRenderedThreadSig = "";
        sendIpc({ cmd: "api_agent_load", provider: prov.id, session_id: s.id });
      });
      sessionMenu.appendChild(btn);
    });
    cliEntries.forEach((ent) => {
      const btn = document.createElement("button");
      btn.type = "button";
      const isSel = Boolean(activeHookEntry && activeHookEntry.session_key === ent.session_key);
      const isWorking = Boolean(ent.working && !ent.alert);
      btn.className = `ag-dropdown-opt${isSel ? " selected" : ""}`;
      if (isWorking) {
        const dot = document.createElement("span");
        dot.className = "ag-opt-dot working";
        dot.setAttribute("aria-hidden", "true");
        btn.appendChild(dot);
      }
      const txt = document.createElement("span");
      txt.className = "ag-opt-text";
      txt.textContent = ent.alert ? `CLI • ${ent.title} (Approval needed)` : `CLI • ${ent.title}`;
      btn.appendChild(txt);
      btn.addEventListener("click", (e) => {
        e.stopPropagation();
        closeAllDropdowns();
        state.viewingHookKeyByApiProvider[prov.id] = ent.session_key;
        state.selectedExtSessionByProvider[prov.id] = ent.session_key;
        state.lastRenderedThreadSig = "";
        renderAiHub();
      });
      sessionMenu.appendChild(btn);
    });
  }

  const currentModel = view.active_model || prov.active_model || (prov.available_models[0] || "");
  const info = describeModel(currentModel);
  el("ag-model-label").textContent = activeHookEntry ? "CLI Session" : info.short;

  const models = Array.isArray(prov.available_models) && prov.available_models.length
    ? prov.available_models
    : [currentModel].filter(Boolean);
  const modelMenu = el("ag-model-menu");
  modelMenu.innerHTML = "";
  models.forEach((m) => {
    const d = describeModel(m);
    const isSel = m === currentModel;
    const btn = document.createElement("button");
    btn.type = "button";
    btn.className = `ag-dropdown-opt${isSel ? " selected" : ""}`;
    const dot = document.createElement("span");
    dot.className = `ag-opt-dot${isSel ? " running" : ""}`;
    const txt = document.createElement("span");
    txt.className = "ag-opt-text";
    txt.textContent = d.full;
    btn.append(dot, txt);
    btn.addEventListener("click", (e) => {
      e.stopPropagation();
      closeAllDropdowns();
      sendIpc({
        cmd: "api_agent_set_model",
        provider: prov.id,
        session_id: effectiveApiSid,
        model: m,
      });
      showAgBanner(`${prov.name} model: ${d.full}`, false);
    });
    modelMenu.appendChild(btn);
  });

  // If the user explicitly selected a CLI hook session from the dropdown (or clicked Review on a CLI permission),
  // render ONLY that exact CLI session; otherwise render ONLY the selected API chat session (zero cross-session bleed!).
  if (activeHookEntry) {
    el("ag-reply-input").placeholder = `${activeHookEntry.agent} CLI session (switch session above for API chat)...`;
    const al = activeHookEntry.alert;
    const liveSess = activeHookEntry.session;
    const extPerm = al
      ? (al.pending_permission || {
          step_index: 0,
          kind: al.kind || "permission",
          tool_name: al.agent || prov.name,
          title: al.detail || `Allow ${prov.name} action?`,
          command_or_detail: "",
          target_scope: "",
          request_id: al.id || "",
          interactive_hook: Boolean(al.interactive_hook),
        })
      : null;
    const cliMsgs = [];
    if (liveSess && Array.isArray(liveSess.messages) && liveSess.messages.length > 0) {
      liveSess.messages.forEach((m) => {
        if (m && m.text) cliMsgs.push({ role: m.role === "user" ? "user" : "assistant", text: m.text, timestamp: "" });
      });
    } else if (liveSess && liveSess.last_message) {
      cliMsgs.push({ role: "assistant", text: liveSess.last_message, timestamp: "" });
    }
    const cliWorking = Boolean(liveSess && liveSess.working);
    const cliTasks = cliWorking && Array.isArray(liveSess.running_tasks) ? liveSess.running_tasks : [];
    syncComposerSessionKey(`hook:${activeHookEntry.session_key}`);
    renderMessagesStream(
      `hook:${prov.id}`,
      activeHookEntry.session_key,
      cliMsgs,
      activeHookEntry.agent || prov.name,
      (liveSess && liveSess.activity) || "",
      extPerm,
      extPerm ? activeHookEntry.session_key : "",
      cliWorking && !extPerm,
      cliTasks,
      prov.id,
      0
    );
    return;
  }

  el("ag-reply-input").placeholder = `Message ${prov.name} directly...`;
  const liveState = state.apiLiveStateBySession[skey] || null;
  const apiStickyKey = effectiveApiSid ? `api:${prov.id}:${effectiveApiSid}` : `api:${prov.id}`;
  let apiPerm = (liveState && liveState.pending_permission) || null;
  if (!apiPerm && effectiveApiSid && activePermissionAlerts.has(apiStickyKey)) {
    const ext = activePermissionAlerts.get(apiStickyKey);
    if (ext && ext.pending_permission && ext.kind === "permission") {
      apiPerm = ext.pending_permission;
    }
  }

  const draftNewKey = apiSessionKey(prov.id, "");
  const sending = Boolean(state.apiSendingBySession[skey])
    || Boolean(effectiveApiSid && state.apiSendingBySession[draftNewKey]);
  const startedAt = state.apiSendStartedAtBySession[skey]
    || (effectiveApiSid ? state.apiSendStartedAtBySession[draftNewKey] : 0)
    || 0;
  const elapsedSec = sending && startedAt > 0 ? Math.max(0, Math.floor((Date.now() - startedAt) / 1000)) : 0;
  const liveTasks = liveState && Array.isArray(liveState.running_tasks) && liveState.running_tasks.length > 0
    ? liveState.running_tasks
    : null;
  const runningTasks = liveTasks
    || (sending
      ? [
          {
            kind: "api",
            label: `Generating (${info.short})`,
            detail: elapsedSec > 0 ? `${elapsedSec}s` : "streaming",
          },
        ]
      : []);
  const activityLine = (liveState && liveState.activity)
    || (sending ? `Generating response with ${info.short}...` : "");

  const sessionMsgs = state.apiNewChatDraftMode[prov.id]
    ? (state.apiMessagesBySession[skey] || [])
    : ((effectiveApiSid === view.active_session_id ? view.messages : state.apiMessagesBySession[skey]) || []);

  syncComposerSessionKey(`api:${skey}`);
  renderMessagesStream(
    `api:${prov.id}`,
    effectiveApiSid || `new:${prov.id}`,
    sessionMsgs,
    prov.name,
    activityLine,
    apiPerm,
    apiPerm ? apiStickyKey : "",
    sending && !apiPerm,
    runningTasks,
    prov.id,
    elapsedSec
  );
}

function extractQuestionChoices(pendingPerm) {
  if (Array.isArray(pendingPerm.options) && pendingPerm.options.length > 0) {
    return pendingPerm.options.map((s) => String(s || "").trim()).filter(Boolean);
  }
  const raw = String(pendingPerm.command_or_detail || "").trim();
  if (!raw) return [];
  const lines = raw.split(/\r?\n/).map((l) => l.trim()).filter(Boolean);
  const parsed = [];
  for (const line of lines) {
    const m = /^(?:-\s*\[(\d+)\]|(\d+)[.)])\s+(.+)$/.exec(line);
    if (m && m[3]) {
      parsed.push(m[3].trim());
    }
  }
  return parsed.length >= 2 ? parsed : [];
}

function buildChatPermissionCardEl(pendingPerm, assistantName, isAgLocal, stickyKey, permStateKey) {
  const card = document.createElement("div");
  const kind = pendingPerm.kind === "input" ? "input" : "permission";
  const interactive = Boolean(pendingPerm.interactive_hook && pendingPerm.request_id);
  const questionChoices = kind === "input" ? extractQuestionChoices(pendingPerm) : [];
  card.className = "chat-permission-card";
  card.dataset.kind = kind;

  const head = document.createElement("div");
  head.className = "chat-perm-head";

  const headLeft = document.createElement("div");
  headLeft.className = "chat-perm-head-left";

  const badge = document.createElement("span");
  badge.className = "chat-perm-badge";
  badge.textContent = kind === "input" ? "QUESTION" : "PERMISSION";

  const titleEl = document.createElement("div");
  titleEl.className = "chat-perm-title";
  titleEl.textContent = pendingPerm.title || `Allow ${assistantName} action?`;
  headLeft.append(badge, titleEl);

  const toolSpan = document.createElement("span");
  toolSpan.className = "chat-perm-tool";
  toolSpan.textContent = pendingPerm.tool_name || assistantName;
  head.append(headLeft, toolSpan);
  card.appendChild(head);

  if (pendingPerm.command_or_detail && questionChoices.length === 0) {
    const pre = document.createElement("pre");
    pre.className = "chat-perm-code";
    pre.textContent = pendingPerm.command_or_detail;
    card.appendChild(pre);
  }

  if (kind === "input") {
    if (questionChoices.length > 0) {
      const otherNum = questionChoices.length + 1;
      let selectedQ = state.permChoiceByKey[permStateKey] || 1;
      if (selectedQ < 1 || selectedQ > otherNum) selectedQ = 1;

      const qWrap = document.createElement("div");
      qWrap.className = "chat-perm-options";
      qWrap.setAttribute("role", "radiogroup");
      qWrap.setAttribute("aria-label", "Answer options");

      const customInput = document.createElement("input");
      customInput.type = "text";
      customInput.className = "chat-perm-feedback";
      customInput.placeholder = "Type your custom answer...";
      customInput.value = state.permFeedbackByKey[permStateKey] || "";
      customInput.hidden = selectedQ !== otherNum;
      customInput.addEventListener("input", () => {
        state.permFeedbackByKey[permStateKey] = customInput.value;
      });

      const qButtons = [];
      const selectQ = (num) => {
        if (num < 1 || num > otherNum) return;
        selectedQ = num;
        state.permChoiceByKey[permStateKey] = num;
        qButtons.forEach((b, idx) => {
          const active = idx + 1 === num;
          b.classList.toggle("selected", active);
          b.setAttribute("aria-checked", String(active));
        });
        customInput.hidden = num !== otherNum;
        if (num === otherNum) {
          setTimeout(() => customInput.focus(), 20);
        }
        scrollChatToBottom(true);
      };

      const submitQuestionAnswer = () => {
        let answer = "";
        if (selectedQ === otherNum) {
          answer = (customInput.value || "").trim();
          if (!answer) {
            customInput.focus();
            return;
          }
        } else {
          const label = questionChoices[selectedQ - 1] || "";
          answer = `${selectedQ}. ${label}`;
        }
        if (stickyKey) markStickyAlertViewed(stickyKey);
        submitActiveComposerText(answer);
      };

      customInput.addEventListener("keydown", (e) => {
        if (e.key === "Enter") {
          e.preventDefault();
          e.stopPropagation();
          submitQuestionAnswer();
        }
      });

      const allQDefs = [
        ...questionChoices.map((txt, idx) => ({ num: idx + 1, main: txt, sub: "" })),
        { num: otherNum, main: "Other", sub: " (type your own answer)" },
      ];
      allQDefs.forEach((od) => {
        const rowBtn = document.createElement("button");
        rowBtn.type = "button";
        rowBtn.setAttribute("role", "radio");
        const isSel = od.num === selectedQ;
        rowBtn.setAttribute("aria-checked", String(isSel));
        rowBtn.className = `chat-perm-opt${isSel ? " selected" : ""}`;

        const numBadge = document.createElement("span");
        numBadge.className = "chat-perm-num";
        numBadge.textContent = String(od.num);

        const lblSpan = document.createElement("span");
        lblSpan.className = "chat-perm-opt-lbl";
        lblSpan.appendChild(document.createTextNode(od.main));
        if (od.sub) {
          const dim = document.createElement("span");
          dim.className = "chat-perm-opt-dim";
          dim.textContent = od.sub;
          lblSpan.appendChild(dim);
        }

        rowBtn.append(numBadge, lblSpan);
        rowBtn.addEventListener("click", (e) => {
          e.stopPropagation();
          selectQ(od.num);
        });
        rowBtn.addEventListener("dblclick", (e) => {
          e.stopPropagation();
          selectQ(od.num);
          if (od.num !== otherNum) submitQuestionAnswer();
        });
        qButtons.push(rowBtn);
        qWrap.appendChild(rowBtn);
      });

      card.append(qWrap, customInput);

      const actions = document.createElement("div");
      actions.className = "chat-perm-actions";
      const hint = document.createElement("span");
      hint.className = "chat-perm-hint";
      hint.textContent = `Press 1-${otherNum} then Submit right here`;

      const submitBtn = document.createElement("button");
      submitBtn.type = "button";
      submitBtn.className = "chat-perm-btn";
      submitBtn.textContent = "Submit ↵";
      submitBtn.addEventListener("click", (e) => {
        e.stopPropagation();
        submitQuestionAnswer();
      });

      actions.append(hint, submitBtn);
      card.appendChild(actions);
      state.activePermSelectChoiceFn = selectQ;
      state.activePermSubmitFn = submitQuestionAnswer;
      return card;
    }

    const inlineInput = document.createElement("input");
    inlineInput.type = "text";
    inlineInput.className = "chat-perm-feedback";
    inlineInput.placeholder = `Reply directly to ${assistantName}...`;
    inlineInput.value = state.permFeedbackByKey[permStateKey] || "";
    inlineInput.addEventListener("input", () => {
      state.permFeedbackByKey[permStateKey] = inlineInput.value;
    });

    const submitFreeReply = () => {
      const val = (inlineInput.value || el("ag-reply-input").value || "").trim();
      if (!val) {
        inlineInput.focus();
        return;
      }
      if (stickyKey) markStickyAlertViewed(stickyKey);
      inlineInput.value = "";
      state.permFeedbackByKey[permStateKey] = "";
      submitActiveComposerText(val);
    };

    inlineInput.addEventListener("keydown", (e) => {
      if (e.key === "Enter") {
        e.preventDefault();
        e.stopPropagation();
        submitFreeReply();
      }
    });

    const actions = document.createElement("div");
    actions.className = "chat-perm-actions";
    const hint = document.createElement("span");
    hint.className = "chat-perm-hint";
    hint.textContent = "Type above or below and click Submit";
    const btn = document.createElement("button");
    btn.type = "button";
    btn.className = "chat-perm-btn";
    btn.textContent = "Submit ↵";
    btn.addEventListener("click", (e) => {
      e.stopPropagation();
      submitFreeReply();
    });
    actions.append(hint, btn);
    card.append(inlineInput, actions);
    state.activePermSubmitFn = submitFreeReply;
    state.activePermSelectChoiceFn = null;
    return card;
  }

  // Permission Options 1..4 (1:1 Antigravity / Claude Code / Codex / Gemini CLI options)
  let selectedChoice = state.permChoiceByKey[permStateKey] || 1;
  const scopeRaw = (pendingPerm.target_scope || "").trim();
  const shortScope = scopeRaw.length > 32 ? `${scopeRaw.slice(0, 31)}…` : scopeRaw;
  const scopeSuffix = shortScope ? ` '${shortScope}'` : "";

  const optionDefs = [
    { num: 1, main: "Yes, allow this time", sub: "" },
    {
      num: 2,
      main: scopeSuffix ? `Yes, and always allow${scopeSuffix}` : "Yes, and always allow in this conversation",
      sub: scopeSuffix ? " in this conversation" : "",
    },
    { num: 3, main: `Yes, and always allow${scopeSuffix}`, sub: "" },
    { num: 4, main: "No", sub: " (tell the agent what to do instead)", aria: "No (tell the agent what to do instead)" },
  ];

  const optsWrap = document.createElement("div");
  optsWrap.className = "chat-perm-options";
  optsWrap.setAttribute("role", "radiogroup");
  optsWrap.setAttribute("aria-label", "Permission options");

  const feedbackInput = document.createElement("input");
  feedbackInput.type = "text";
  feedbackInput.className = "chat-perm-feedback";
  feedbackInput.placeholder = "Tell the agent what to do instead...";
  feedbackInput.value = state.permFeedbackByKey[permStateKey] || "";
  feedbackInput.hidden = selectedChoice !== 4;
  feedbackInput.addEventListener("input", () => {
    state.permFeedbackByKey[permStateKey] = feedbackInput.value;
  });

  const submitBtn = document.createElement("button");
  submitBtn.type = "button";
  submitBtn.className = "chat-perm-btn";

  const optButtons = [];
  const canDirectSubmit = interactive || isAgLocal;
  const updateSubmitLabel = () => {
    if (canDirectSubmit) {
      submitBtn.textContent = "Submit ↵";
    } else {
      submitBtn.textContent = `Open in ${assistantName} (#${selectedChoice}) ↗`;
    }
  };

  const selectChoice = (choiceNum) => {
    selectedChoice = choiceNum;
    state.permChoiceByKey[permStateKey] = choiceNum;
    optButtons.forEach((b, idx) => {
      const active = idx + 1 === choiceNum;
      b.classList.toggle("selected", active);
      b.setAttribute("aria-checked", String(active));
    });
    feedbackInput.hidden = choiceNum !== 4;
    updateSubmitLabel();
    if (choiceNum === 4) {
      setTimeout(() => feedbackInput.focus(), 20);
    }
    scrollChatToBottom(true);
  };

  const submitDecision = (deferToApp) => {
    if (stickyKey) {
      markStickyAlertViewed(stickyKey);
    }
    const fb = (feedbackInput.value || "").trim();
    if (interactive) {
      sendIpc({
        cmd: "resolve_permission",
        request_id: pendingPerm.request_id,
        conversation_id: stickyKey || "",
        agent: assistantName,
        choice: selectedChoice,
        feedback: fb,
        defer_to_app: Boolean(deferToApp),
      });
      if (deferToApp && !(pendingPerm.request_id || "").startsWith("in-island-perm:")) {
        collapseAndUnpinIsland();
      }
      return;
    }

    if (isAgLocal && state.selectedAgId) {
      const targetCid = state.selectedAgId;
      clearAgentAlertForSession(targetCid);
      const curTh = getLocalAgActiveThread(targetCid);
      if (curTh) {
        curTh.pending_permission = null;
      }
      const curSess = state.agOverview.sessions.find((s) => s.id === targetCid);
      if (curSess) {
        curSess.has_pending_permission = false;
        curSess.run_state = "RUN_STATE_RUNNING";
      }
      if (!state.localAgWorkingSince[targetCid]) {
        state.localAgWorkingSince[targetCid] = Date.now();
      }
      state.optimisticAgRunningUntil[targetCid] = Date.now() + 5000;
      state.lastRenderedThreadSig = "";
      renderAiHub();
      renderMedia();
      sendIpc({
        cmd: "ag_takeover_permission",
        conversation_id: targetCid,
        choice: deferToApp ? 4 : selectedChoice,
        tool_name: pendingPerm.tool_name || "tool",
        target_scope: pendingPerm.target_scope || pendingPerm.command_or_detail || "",
        feedback: deferToApp ? "Skip this tool action." : fb,
        model: state.modelOverrides[targetCid] || "",
      });
      return;
    }

    if (selectedChoice === 4 && fb && navigator.clipboard && typeof navigator.clipboard.writeText === "function") {
      navigator.clipboard.writeText(fb).catch(() => {});
    }
    collapseAndUnpinIsland();
    sendIpc({
      cmd: "resolve_permission",
      request_id: "",
      conversation_id: stickyKey || "",
      agent: assistantName,
      choice: selectedChoice,
      feedback: fb,
      defer_to_app: true,
    });
  };

  feedbackInput.addEventListener("keydown", (e) => {
    if (e.key === "Enter") {
      e.preventDefault();
      e.stopPropagation();
      submitDecision(false);
    }
  });

  optionDefs.forEach((od) => {
    const rowBtn = document.createElement("button");
    rowBtn.type = "button";
    rowBtn.setAttribute("role", "radio");
    const isSel = od.num === selectedChoice;
    rowBtn.setAttribute("aria-checked", String(isSel));
    rowBtn.className = `chat-perm-opt${isSel ? " selected" : ""}`;

    const numBadge = document.createElement("span");
    numBadge.className = "chat-perm-num";
    numBadge.textContent = String(od.num);

    const lblSpan = document.createElement("span");
    lblSpan.className = "chat-perm-opt-lbl";
    lblSpan.appendChild(document.createTextNode(od.main));
    if (od.sub) {
      const dim = document.createElement("span");
      dim.className = "chat-perm-opt-dim";
      dim.textContent = od.sub;
      lblSpan.appendChild(dim);
    }

    rowBtn.append(numBadge, lblSpan);
    rowBtn.addEventListener("click", (e) => {
      e.stopPropagation();
      selectChoice(od.num);
    });
    rowBtn.addEventListener("dblclick", (e) => {
      e.stopPropagation();
      selectChoice(od.num);
      if (od.num !== 4) submitDecision(false);
    });
    optButtons.push(rowBtn);
    optsWrap.appendChild(rowBtn);
  });

  card.append(optsWrap, feedbackInput);

  const actions = document.createElement("div");
  actions.className = "chat-perm-actions";

  const hint = document.createElement("span");
  hint.className = "chat-perm-hint";
  hint.textContent = canDirectSubmit
    ? "Press 1-4 then Submit right here"
    : `Focuses ${assistantName} window to confirm`;

  const btns = document.createElement("div");
  btns.className = "chat-perm-btns";

  const skipBtn = document.createElement("button");
  skipBtn.type = "button";
  skipBtn.className = "chat-perm-skip-btn";
  skipBtn.textContent = "Skip";
  skipBtn.addEventListener("click", (e) => {
    e.stopPropagation();
    submitDecision(true);
  });

  updateSubmitLabel();
  submitBtn.addEventListener("click", (e) => {
    e.stopPropagation();
    submitDecision(false);
  });

  btns.append(skipBtn, submitBtn);
  actions.append(hint, btns);
  card.appendChild(actions);

  state.activePermSelectChoiceFn = selectChoice;
  state.activePermSubmitFn = () => submitDecision(false);
  return card;
}

function summarizeWorkingStatus(activeActivity, runningTasks, assistantName) {
  const tasks = Array.isArray(runningTasks)
    ? runningTasks.filter((t) => t && t.kind !== "thinking" && t.kind !== "api")
    : [];
  if (tasks.length > 0) {
    const parts = tasks.slice(0, 2).map((t) => {
      if (t.kind === "step" && t.detail) return `${t.detail}: ${t.label}`;
      return t.detail ? `${t.label} (${t.detail})` : t.label;
    });
    return parts.join(" • ");
  }
  if (activeActivity) return activeActivity;
  return `${assistantName || "Agent"} is thinking...`;
}

function renderRunningTasksStrip(runningTasks, glyphKey) {
  const strip = el("ag-running-tasks");
  if (!strip) return;
  const list = Array.isArray(runningTasks)
    ? runningTasks.filter((t) => t && t.kind !== "thinking")
    : [];
  if (list.length === 0) {
    strip.hidden = true;
    state.lastRenderedTasksSig = "";
    const pillsEmpty = el("ag-task-pills");
    if (pillsEmpty) pillsEmpty.innerHTML = "";
    return;
  }

  const ringColor = AGENT_RING_COLORS[glyphKey] || "#3186ff";
  strip.style.setProperty("--task-ring-color", ringColor);
  strip.hidden = false;

  const countNode = el("ag-task-count");
  if (countNode) {
    countNode.textContent = list.length === 1 ? "TASK (1)" : `TASKS (${list.length})`;
  }

  // Keep #ag-task-spinner permanently mounted in DOM so its CSS rotation NEVER resets or stutters!
  const tasksSig = JSON.stringify(list);
  if (tasksSig === state.lastRenderedTasksSig) {
    return;
  }
  state.lastRenderedTasksSig = tasksSig;

  const pills = el("ag-task-pills");
  if (!pills) return;
  pills.innerHTML = "";
  const frag = document.createDocumentFragment();
  list.forEach((task) => {
    const chip = document.createElement("div");
    chip.className = "ag-task-chip";
    chip.dataset.kind = task.kind || "tool";
    const fullTip = [task.label, task.detail].filter(Boolean).join(" • ");
    if (fullTip) chip.title = fullTip;

    const dot = document.createElement("span");
    dot.className = "ag-task-kind-dot";
    const lbl = document.createElement("span");
    lbl.className = "ag-task-lbl";
    lbl.textContent = task.label || "Working";
    chip.append(dot, lbl);

    if (task.detail) {
      const det = document.createElement("span");
      det.className = "ag-task-det";
      det.textContent = task.detail;
      chip.appendChild(det);
    }
    frag.appendChild(chip);
  });
  pills.appendChild(frag);
}

function buildChatLoadingBubbleEl(assistantName, glyphKey, activityText, elapsedSec) {
  const wrap = document.createElement("div");
  wrap.className = "chat-loading-bubble";
  wrap.setAttribute("role", "status");

  const resolvedGlyph = AGENT_GLYPHS[glyphKey] ? glyphKey : "antigravity";
  const avatar = document.createElement("span");
  avatar.className = "chat-loading-avatar";
  avatar.innerHTML = AGENT_GLYPHS[resolvedGlyph];

  const body = document.createElement("div");
  body.className = "chat-loading-body";

  const head = document.createElement("div");
  head.className = "chat-loading-head";
  const nameSpan = document.createElement("span");
  nameSpan.textContent = assistantName || "AI Agent";

  const dots = document.createElement("span");
  dots.className = "chat-loading-dots";
  dots.setAttribute("aria-hidden", "true");
  dots.append(
    document.createElement("span"),
    document.createElement("span"),
    document.createElement("span")
  );
  head.append(nameSpan, dots);

  const elapsedNode = document.createElement("span");
  elapsedNode.className = "chat-loading-elapsed";
  elapsedNode.hidden = !(elapsedSec > 0);
  elapsedNode.textContent = elapsedSec > 0 ? `${elapsedSec}s` : "";
  head.appendChild(elapsedNode);

  const status = document.createElement("div");
  status.className = "chat-loading-status";
  status.textContent = activityText || `${assistantName || "Agent"} is working...`;

  body.append(head, status);
  wrap.append(avatar, body);
  return wrap;
}

function renderMessagesStream(
  scopeKey,
  convId,
  messages,
  assistantName,
  activeActivity,
  pendingPerm,
  stickyKey,
  isWorking,
  runningTasks,
  glyphKey,
  elapsedSec
) {
  const box = el("ag-messages");
  renderRunningTasksStrip(runningTasks, glyphKey || "antigravity");

  if (!state.hasStickyError && !pendingPerm && !isWorking && !activeActivity) {
    showAgBanner("", false);
  } else if (!state.hasStickyError && (pendingPerm || isWorking)) {
    showAgBanner("", false);
  }

  const fullConvKey = `${scopeKey}:${convId}`;
  const switchedConversation = fullConvKey !== state.lastRenderedConvId;
  const curPermKey = pendingPerm
    ? `${fullConvKey}:${pendingPerm.step_index}:${pendingPerm.kind}:${pendingPerm.tool_name}:${pendingPerm.request_id || ""}:${pendingPerm.title}`
    : "";
  const permJustAppeared = Boolean(curPermKey && curPermKey !== state.lastRenderedPermKey);
  const workingNow = Boolean(isWorking && !pendingPerm);
  const workingJustStarted = workingNow && !state.lastRenderedWorking;

  const statusLine = workingNow
    ? (activeActivity || summarizeWorkingStatus(activeActivity, runningTasks, assistantName))
    : "";

  const sig = JSON.stringify([
    fullConvKey,
    (messages || []).length,
    (messages && messages[messages.length - 1]) || null,
    pendingPerm || null,
    workingNow,
    statusLine,
  ]);
  if (sig === state.lastRenderedThreadSig) {
    if (workingNow) {
      const elapsedNode = box.querySelector(".chat-loading-elapsed");
      if (elapsedNode) {
        elapsedNode.hidden = !(elapsedSec > 0);
        elapsedNode.textContent = elapsedSec > 0 ? `${elapsedSec}s` : "";
      }
    }
    if (switchedConversation || permJustAppeared || workingJustStarted) {
      state.lastRenderedConvId = fullConvKey;
      state.lastRenderedPermKey = curPermKey;
      state.lastRenderedWorking = workingNow;
      scrollChatToBottom(true);
    }
    return;
  }
  state.lastRenderedThreadSig = sig;
  state.lastRenderedConvId = fullConvKey;
  state.lastRenderedPermKey = curPermKey;
  state.lastRenderedWorking = workingNow;

  if (!pendingPerm) {
    state.activePermSubmitFn = null;
    state.activePermSelectChoiceFn = null;
  }

  box.innerHTML = "";
  if ((!messages || messages.length === 0) && !pendingPerm && !workingNow) {
    const p = document.createElement("p");
    p.className = "faint-center";
    p.textContent = `Type a message below to start chatting with ${assistantName}.`;
    box.appendChild(p);
    el("btn-ag-scroll-bottom").hidden = true;
    return;
  }

  const frag = document.createDocumentFragment();
  (messages || []).forEach((msg) => {
    const div = document.createElement("div");
    div.className = `chat-msg ${msg.role === "user" ? "user" : "assistant"}`;
    const roleSpan = document.createElement("span");
    roleSpan.className = "chat-author";
    roleSpan.textContent = msg.role === "user"
      ? (msg.via_island ? "You • Island" : "You")
      : assistantName;
    const body = document.createTextNode(msg.text);
    div.append(roleSpan, body);
    frag.appendChild(div);
  });

  if (workingNow) {
    frag.appendChild(
      buildChatLoadingBubbleEl(
        assistantName,
        glyphKey || "antigravity",
        statusLine,
        elapsedSec || 0
      )
    );
  }

  if (pendingPerm) {
    const isAgLocal = scopeKey === "antigravity_local";
    frag.appendChild(
      buildChatPermissionCardEl(
        pendingPerm,
        assistantName,
        isAgLocal,
        stickyKey,
        curPermKey || fullConvKey
      )
    );
  }

  box.appendChild(frag);
  scrollChatToBottom(switchedConversation || permJustAppeared || workingJustStarted);
}

function renderAiHub() {
  const anyPerm = activePermissionAlerts.size > 0
    || state.agOverview.sessions.some((s) => s.has_pending_permission);
  const anyRunning = state.agOverview.sessions.some((s) => s.run_state === "RUN_STATE_RUNNING")
    || state.providers.some((p) => isProviderSendingAnyApiSession(p.id))
    || (state.extAgentSessions || []).some((s) => s && s.working)
    || anyPerm;
  const liveDot = el("tab-ag-live");
  liveDot.hidden = !anyRunning;
  liveDot.classList.toggle("has-perm", anyPerm);

  const displayTabs = buildDisplayAgentTabs();
  renderAiAgentTabs(displayTabs);

  if (displayTabs.length === 0) {
    el("ai-no-enabled-card").hidden = false;
    el("api-login-card").hidden = true;
    el("ai-chat-workspace").hidden = true;
    return;
  }

  if (!displayTabs.some((t) => t.id === state.selectedProvider)) {
    state.selectedProvider = displayTabs[0].id;
    state.editingApiKeyFor = null;
  }

  const curTab = displayTabs.find((t) => t.id === state.selectedProvider) || displayTabs[0];
  const curProv = curTab.provider;
  const hookMatch = activeHookPermissionForProvider(curTab.id);

  // If a CLI hook permission or live CLI working session is active for this agent
  // (e.g. Claude Code / Codex / Hermes / Gemini CLI), show the live chat & task workspace immediately!
  if ((!curProv || !curProv.logged_in) && (hookMatch || curTab.has_live_hook) && state.editingApiKeyFor !== curTab.id) {
    state.lastLoginFormProvider = "";
    el("ai-no-enabled-card").hidden = true;
    el("api-login-card").hidden = true;
    el("ai-chat-workspace").hidden = false;
    renderExternalHookOnlyWorkspace(curTab, hookMatch);
    return;
  }

  if (curProv && (!curProv.logged_in || state.editingApiKeyFor === curProv.id)) {
    renderApiLoginCard(curProv);
    return;
  }

  state.lastLoginFormProvider = "";
  el("ai-no-enabled-card").hidden = true;
  el("api-login-card").hidden = true;
  el("ai-chat-workspace").hidden = false;

  if (curProv && isUsingLocalAntigravity(curProv)) {
    renderLocalAntigravityWorkspace(curProv);
  } else if (curProv) {
    renderApiProviderWorkspace(curProv);
  } else {
    renderExternalHookOnlyWorkspace(curTab, hookMatch);
  }
}

// Host -> UI entry point
window.__islandPush = function (msg) {
  if (!msg || typeof msg !== "object") return;
  switch (msg.type) {
    case "init":
      state.edge = msg.edge || "top";
      state.style = msg.style || "pill";
      state.rim = msg.rim || "intelligence";
      state.paired = Boolean(msg.paired);
      applyLayoutClasses();
      renderSettingsAgentToggles();
      renderAiHub();
      renderMedia();
      break;
    case "layout":
      state.edge = msg.edge || state.edge;
      state.style = msg.style || state.style;
      state.rim = msg.rim || state.rim;
      applyLayoutClasses();
      break;
    case "media":
      state.paired = Boolean(msg.paired);
      state.pairError = msg.pair_error || "";
      state.media = msg.media || state.media;
      renderMedia();
      break;
    case "peak":
      state.media.audio_peak = msg.peak || 0;
      state.media.playing = Boolean(msg.playing);
      break;
    case "lyrics":
      state.lyrics = msg.lyrics || state.lyrics;
      renderLyricsBox();
      break;
    case "explore_songs":
      renderSongsList(msg.songs || [], msg.heading || "Search Results");
      break;
    case "explore_playlists":
      renderPlaylistsList(msg.playlists || []);
      break;
    case "explore_error":
      showExploreBanner(msg.error || "Waiting for Metrolist...");
      break;
    case "agent_providers":
      if (Array.isArray(msg.providers) && msg.providers.length) {
        state.providers = msg.providers;
        renderSettingsAgentToggles();
        renderAiHub();
      }
      break;
    case "agent_provider_connected":
      state.connectingProvider = false;
      state.editingApiKeyFor = null;
      state.lastLoginFormProvider = "";
      el("api-key-input").value = "";
      el("api-login-error").hidden = true;
      if (msg.provider) {
        state.selectedProvider = msg.provider;
      }
      renderAiHub();
      setTimeout(() => el("ag-reply-input").focus(), 60);
      break;
    case "agent_provider_auth_error":
      state.connectingProvider = false;
      el("btn-api-connect").disabled = false;
      el("api-login-error").hidden = false;
      el("api-login-error").textContent = msg.error || "Failed to verify API Key.";
      renderAiHub();
      break;
    case "api_agent_view":
      if (msg.view && msg.view.provider) {
        const pid = msg.view.provider;
        const sid = msg.view.active_session_id || "";
        const skey = apiSessionKey(pid, sid);
        const newDraftKey = apiSessionKey(pid, "");
        if (sid && state.apiSendingBySession[newDraftKey]) {
          state.apiNewChatDraftMode[pid] = false;
          state.apiSendingBySession[skey] = true;
          state.apiSendStartedAtBySession[skey] = state.apiSendStartedAtBySession[newDraftKey] || Date.now();
          if (state.apiQueueBySession[newDraftKey] && state.apiQueueBySession[newDraftKey].length > 0) {
            state.apiQueueBySession[skey] = [
              ...(state.apiQueueBySession[skey] || []),
              ...state.apiQueueBySession[newDraftKey],
            ];
            delete state.apiQueueBySession[newDraftKey];
          }
          delete state.apiSendingBySession[newDraftKey];
          delete state.apiSendStartedAtBySession[newDraftKey];
        }
        const queued = state.apiQueueBySession[skey] || [];
        const baseMsgs = Array.isArray(msg.view.messages) ? msg.view.messages : [];
        if (queued.length > 0) {
          const extraUserMsgs = queued.map((q) => ({ role: "user", text: q.text, timestamp: "" }));
          msg.view.messages = [...baseMsgs, ...extraUserMsgs];
        }
        if (sid) {
          state.apiMessagesBySession[skey] = msg.view.messages || [];
        }
        state.apiViews[pid] = msg.view;
        state.lastRenderedThreadSig = "";
        renderAiHub();
      }
      break;
    case "api_agent_live_state":
      if (msg.provider && msg.session_id) {
        const pid = msg.provider;
        const sid = msg.session_id;
        const skey = apiSessionKey(pid, sid);
        const newDraftKey = apiSessionKey(pid, "");
        if (state.apiSendingBySession[newDraftKey]) {
          state.apiNewChatDraftMode[pid] = false;
          state.apiSendingBySession[skey] = true;
          state.apiSendStartedAtBySession[skey] = state.apiSendStartedAtBySession[newDraftKey] || Date.now();
          delete state.apiSendingBySession[newDraftKey];
          delete state.apiSendStartedAtBySession[newDraftKey];
        }
        state.apiLiveStateBySession[skey] = {
          running_tasks: Array.isArray(msg.running_tasks) ? msg.running_tasks : [],
          activity: msg.activity || "",
          pending_permission: msg.pending_permission || null,
        };
        state.lastRenderedThreadSig = "";
        renderAiHub();
        renderMedia();
      }
      break;
    case "api_agent_sent_ok":
      if (msg.provider) {
        const pid = msg.provider;
        const doneSid = msg.session_id || "";
        const reqSid = msg.requested_session_id || "";
        const reqKey = apiSessionKey(pid, reqSid);
        const doneKey = apiSessionKey(pid, doneSid);
        delete state.apiLiveStateBySession[reqKey];
        delete state.apiLiveStateBySession[doneKey];

        // Migrate any queued follow-up messages if this was a brand-new session ("__new__" -> doneSid)
        if (!reqSid && doneSid) {
          state.apiNewChatDraftMode[pid] = false;
          if (state.apiQueueBySession[reqKey] && state.apiQueueBySession[reqKey].length > 0) {
            state.apiQueueBySession[doneKey] = [
              ...(state.apiQueueBySession[doneKey] || []),
              ...state.apiQueueBySession[reqKey],
            ];
            delete state.apiQueueBySession[reqKey];
          }
          delete state.apiSendingBySession[reqKey];
          delete state.apiSendStartedAtBySession[reqKey];
          delete state.apiMessagesBySession[reqKey];
        }

        const q = state.apiQueueBySession[doneKey] || [];
        if (q.length > 0) {
          const nextItem = q.shift();
          state.apiQueueBySession[doneKey] = q;
          state.apiSendingBySession[doneKey] = true;
          state.apiSendStartedAtBySession[doneKey] = Date.now();
          sendIpc({
            cmd: "api_agent_send",
            provider: pid,
            session_id: doneSid,
            text: nextItem.text,
            model: nextItem.model || "",
          });
        } else {
          state.apiSendingBySession[doneKey] = false;
          delete state.apiSendStartedAtBySession[doneKey];
          state.apiSendingBySession[reqKey] = false;
          delete state.apiSendStartedAtBySession[reqKey];
        }
        delete state.lastPendingReplyBySession[`api:${reqKey}`];
        delete state.lastPendingReplyBySession[`api:${doneKey}`];
      }
      state.hasStickyError = false;
      state.lastRenderedThreadSig = "";
      renderAiHub();
      renderMedia();
      break;
    case "api_agent_error": {
      let errSessionKey = "";
      if (msg.provider) {
        const pid = msg.provider;
        const reqSid = msg.session_id || "";
        const reqKey = apiSessionKey(pid, reqSid);
        errSessionKey = `api:${reqKey}`;
        state.apiSendingBySession[reqKey] = false;
        delete state.apiSendStartedAtBySession[reqKey];
        state.apiQueueBySession[reqKey] = [];
        delete state.apiLiveStateBySession[reqKey];
      }
      showAgBanner(msg.error || "Failed to send message to API Agent.", true);
      if (errSessionKey && state.lastPendingReplyBySession[errSessionKey]) {
        const failedText = state.lastPendingReplyBySession[errSessionKey];
        state.replyDraftBySession[errSessionKey] = failedText;
        if (state.activeComposerSessionKey === errSessionKey && !el("ag-reply-input").value) {
          el("ag-reply-input").value = failedText;
        }
      }
      renderAiHub();
      renderMedia();
      break;
    }
    case "ext_agent_sessions":
      state.extAgentSessions = Array.isArray(msg.sessions) ? msg.sessions : [];
      state.extAgentSessions.forEach((sess) => {
        if (sess && !sess.working && sess.session_key && activePermissionAlerts.has(sess.session_key)) {
          const existing = activePermissionAlerts.get(sess.session_key);
          if (existing && existing.kind === "permission") {
            clearAgentAlertForSession(sess.session_key);
          }
        }
      });
      renderAiHub();
      renderMedia();
      break;
    case "ag_overview":
      state.agOverview = msg.overview || state.agOverview;
      {
        const agProv = getProviderObj("antigravity");
        if (agProv && state.agOverview.connected && !agProv.use_api_mode) {
          agProv.logged_in = true;
          agProv.auth_mode = "local_app";
        }
      }
      if (state.agOverview && Array.isArray(state.agOverview.sessions)) {
        const activeIds = new Set();
        state.agOverview.sessions.forEach((s) => {
          if (s.run_state === "RUN_STATE_RUNNING") {
            activeIds.add(s.id);
            if (!state.localAgWorkingSince[s.id]) {
              state.localAgWorkingSince[s.id] = Date.now();
            }
          } else {
            delete state.localAgWorkingSince[s.id];
            if (activePermissionAlerts.has(s.id)) {
              const existing = activePermissionAlerts.get(s.id);
              if (existing && existing.kind === "permission") {
                clearAgentAlertForSession(s.id);
              }
            }
          }
        });
        Object.keys(state.localAgWorkingSince).forEach((k) => {
          if (!activeIds.has(k)) delete state.localAgWorkingSince[k];
        });
      }
      renderAiHub();
      renderMedia();
      break;
    case "ag_thread":
      if (msg.thread && msg.thread.conversation_id) {
        const tid = msg.thread.conversation_id;
        state.agThreadsById[tid] = msg.thread;
        // If this session resumed working without any active permission/input gate, clear any stale input/permission alert for it!
        if (msg.thread.run_state === "RUN_STATE_RUNNING" && !msg.thread.pending_permission && activePermissionAlerts.has(tid)) {
          clearAgentAlertForSession(tid);
        }
      }
      if (!state.selectedAgId || (msg.thread && msg.thread.conversation_id === state.selectedAgId)) {
        state.agThread = msg.thread;
        if (state.agThread.conversation_id && state.agThread.model && state.modelOverrides[state.agThread.conversation_id] === state.agThread.model) {
          delete state.modelOverrides[state.agThread.conversation_id];
        }
        renderAiHub();
        renderMedia();
      }
      break;
    case "ag_created":
      if (msg.conversation_id) {
        delete state.optimisticAgRunningUntil.__creating__;
        delete state.lastPendingReplyBySession["antigravity_local:none"];
        el("ag-new-form").hidden = true;
        el("btn-ag-new-toggle").setAttribute("aria-expanded", "false");
        el("ag-new-input").value = "";
        selectAntigravitySession(msg.conversation_id);
      }
      break;
    case "ag_sent_ok":
      if (state.selectedAgId) {
        delete state.lastPendingReplyBySession[`antigravity_local:${state.selectedAgId}`];
      }
      state.hasStickyError = false;
      break;
    case "ag_error": {
      delete state.optimisticAgRunningUntil.__creating__;
      const errCid = state.selectedAgId;
      const errKey = errCid ? `antigravity_local:${errCid}` : "antigravity_local:none";
      if (errCid && Array.isArray(state.optimisticAgMessages[errCid])) {
        state.optimisticAgMessages[errCid].pop();
        delete state.optimisticAgRunningUntil[errCid];
        state.lastRenderedThreadSig = "";
        renderAiHub();
        renderMedia();
      }
      showAgBanner(msg.error || "An error occurred in Antigravity.", true);
      if (errKey && state.lastPendingReplyBySession[errKey]) {
        const failedText = state.lastPendingReplyBySession[errKey];
        state.replyDraftBySession[errKey] = failedText;
        if (state.activeComposerSessionKey === errKey && !el("ag-reply-input").value) {
          el("ag-reply-input").value = failedText;
        }
      }
      break;
    }
    case "permission_resolved":
      if (msg.message) {
        showAgBanner(msg.message, false);
      }
      break;
    case "agent_alert":
      showAgentAlert(msg.alert);
      break;
    case "agent_alert_clear":
      clearAgentAlertForSession(msg.conversation_id);
      break;
  }
};

// Hover / Click Expand & Oscillation-Free Auto-Collapse
compactBar.addEventListener("click", () => setExpanded(true));
compactBar.addEventListener("keydown", (e) => {
  if (e.key === "Enter" || e.key === " ") {
    e.preventDefault();
    setExpanded(true);
  }
});

el("alert-body-click").addEventListener("click", (e) => {
  e.stopPropagation();
  handleAlertPrimaryAction();
});
el("btn-alert-action").addEventListener("click", (e) => {
  e.stopPropagation();
  handleAlertPrimaryAction();
});
el("btn-alert-dismiss").addEventListener("click", (e) => {
  e.stopPropagation();
  dismissAlert(true);
});
el("btn-exp-alert-action").addEventListener("click", (e) => {
  e.stopPropagation();
  handleAlertPrimaryAction();
});
el("btn-exp-alert-close").addEventListener("click", (e) => {
  e.stopPropagation();
  dismissAlert(true);
});

function scheduleAutoCollapse(delayMs) {
  if (collapseTimer) clearTimeout(collapseTimer);
  collapseTimer = setTimeout(() => {
    if (state.pointerInside || state.pinned || state.openDropdown || isTextInputFocused()) {
      return;
    }
    const remainingGrace = state.tabSwitchGraceUntil - Date.now();
    if (remainingGrace > 0) {
      scheduleAutoCollapse(remainingGrace + 120);
      return;
    }
    setExpanded(false);
  }, delayMs);
}

shell.addEventListener("mouseenter", () => {
  state.pointerInside = true;
  if (collapseTimer) {
    clearTimeout(collapseTimer);
    collapseTimer = null;
  }
  if (state.alert) {
    pauseAlertTimer();
  }
  if (state.alert && !state.expanded) {
    return;
  }
  if (!state.expanded && Date.now() - state.lastCollapseAt > 380) {
    if (hoverExpandTimer) clearTimeout(hoverExpandTimer);
    hoverExpandTimer = setTimeout(() => {
      if (state.pointerInside && !state.expanded && !state.alert) {
        setExpanded(true);
      }
    }, 260);
  }
});

shell.addEventListener("mouseleave", () => {
  state.pointerInside = false;
  if (hoverExpandTimer) {
    clearTimeout(hoverExpandTimer);
    hoverExpandTimer = null;
  }
  if (state.alert) {
    resumeAlertTimer();
  }
  if (state.expanded && !state.pinned && !state.openDropdown && !isTextInputFocused()) {
    scheduleAutoCollapse(520);
  }
});

document.querySelectorAll(".dock-tab").forEach((btn) => {
  btn.addEventListener("click", (e) => {
    e.stopPropagation();
    switchTab(btn.dataset.tab);
  });
});

el("btn-empty-explore").addEventListener("click", (e) => {
  e.stopPropagation();
  switchTab("explore");
});

el("btn-goto-agent-settings").addEventListener("click", (e) => {
  e.stopPropagation();
  switchTab("settings");
});

el("btn-pin").addEventListener("click", (e) => {
  e.stopPropagation();
  state.pinned = !state.pinned;
  el("btn-pin").setAttribute("aria-pressed", String(state.pinned));
});

// API Login Form Events
el("btn-toggle-key-vis").addEventListener("click", (e) => {
  e.stopPropagation();
  const inp = el("api-key-input");
  const show = inp.type === "password";
  inp.type = show ? "text" : "password";
  el("btn-toggle-key-vis").textContent = show ? "Hide" : "Show";
});

el("api-key-input").addEventListener("input", () => {
  const val = el("api-key-input").value.trim();
  const prov = getProviderObj(state.selectedProvider);
  if (prov && val.startsWith("sk-or-")) {
    const urlInp = el("api-baseurl-input");
    if (!urlInp.value || urlInp.value === prov.default_base_url) {
      urlInp.value = "https://openrouter.ai/api/v1";
    }
  }
});

el("api-login-card").addEventListener("submit", (e) => {
  e.preventDefault();
  const prov = getProviderObj(state.selectedProvider);
  if (!prov || state.connectingProvider) return;
  const apiKey = el("api-key-input").value.trim();
  const baseUrl = el("api-baseurl-input").value.trim();
  if (!apiKey) {
    el("api-login-error").hidden = false;
    el("api-login-error").textContent = `Please enter your ${prov.name} API Key first.`;
    el("api-key-input").focus();
    return;
  }
  state.connectingProvider = true;
  el("api-login-error").hidden = true;
  renderAiHub();
  sendIpc({
    cmd: "agent_provider_connect",
    provider: prov.id,
    api_key: apiKey,
    base_url: baseUrl,
  });
});

el("btn-api-disconnect").addEventListener("click", (e) => {
  e.stopPropagation();
  const prov = getProviderObj(state.selectedProvider);
  if (!prov) return;
  state.editingApiKeyFor = null;
  state.lastLoginFormProvider = "";
  el("api-key-input").value = "";
  sendIpc({ cmd: "agent_provider_disconnect", provider: prov.id });
});

el("btn-api-back-local").addEventListener("click", (e) => {
  e.stopPropagation();
  const prov = getProviderObj(state.selectedProvider);
  state.editingApiKeyFor = null;
  state.lastLoginFormProvider = "";
  if (prov && prov.id === "antigravity" && state.agOverview.connected) {
    sendIpc({ cmd: "agent_provider_set_mode", provider: "antigravity", use_api_mode: false });
  }
  renderAiHub();
});

el("btn-ag-api-manage").addEventListener("click", (e) => {
  e.stopPropagation();
  closeAllDropdowns();
  state.editingApiKeyFor = state.selectedProvider;
  state.lastLoginFormProvider = "";
  renderAiHub();
  setTimeout(() => el("api-key-input").focus(), 40);
});

// Custom In-DOM Dropdown Wiring
el("ag-session-trigger").addEventListener("click", (e) => {
  e.stopPropagation();
  toggleDropdown("session");
});
el("ag-model-trigger").addEventListener("click", (e) => {
  e.stopPropagation();
  toggleDropdown("model");
});
el("ag-project-trigger").addEventListener("click", (e) => {
  e.stopPropagation();
  toggleDropdown("project");
});

document.addEventListener("click", (e) => {
  if (state.openDropdown && !e.target.closest(".ag-dropdown-wrap")) {
    closeAllDropdowns();
  }
});

document.addEventListener("keydown", (e) => {
  if (
    state.expanded &&
    state.activeTab === "antigravity" &&
    !isTextInputFocused() &&
    state.activePermSelectChoiceFn
  ) {
    if (/^[1-9]$/.test(e.key)) {
      e.preventDefault();
      state.activePermSelectChoiceFn(Number(e.key));
      return;
    }
    if (e.key === "Enter" && state.activePermSubmitFn) {
      e.preventDefault();
      state.activePermSubmitFn();
      return;
    }
  }

  if (e.key === "Escape") {
    if (state.openDropdown) {
      e.stopPropagation();
      closeAllDropdowns();
      return;
    }
    if (state.editingApiKeyFor) {
      state.editingApiKeyFor = null;
      renderAiHub();
      return;
    }
    if (state.alert && !state.expanded) {
      dismissAlert(true);
      return;
    }
    if (state.expanded) {
      collapseAndUnpinIsland();
    }
  }
});

document.querySelectorAll("[data-edge]").forEach((btn) => {
  btn.addEventListener("click", () => {
    state.edge = btn.dataset.edge;
    applyLayoutClasses();
    sendIpc({ cmd: "set_layout", edge: state.edge, style: state.style, rim: state.rim });
  });
});

document.querySelectorAll("[data-style]").forEach((btn) => {
  btn.addEventListener("click", () => {
    state.style = btn.dataset.style;
    applyLayoutClasses();
    sendIpc({ cmd: "set_layout", edge: state.edge, style: state.style, rim: state.rim });
  });
});

document.querySelectorAll("[data-rim]").forEach((btn) => {
  btn.addEventListener("click", () => {
    state.rim = btn.dataset.rim;
    applyLayoutClasses();
    sendIpc({ cmd: "set_layout", edge: state.edge, style: state.style, rim: state.rim });
  });
});

// Music Controls, Pointer-Capture Seek & Volume
el("btn-prev").addEventListener("click", (e) => { e.stopPropagation(); sendIpc({ cmd: "media_control", action: "previous" }); });
el("btn-play-toggle").addEventListener("click", (e) => { e.stopPropagation(); sendIpc({ cmd: "media_control", action: "toggle" }); });
el("btn-next").addEventListener("click", (e) => { e.stopPropagation(); sendIpc({ cmd: "media_control", action: "next" }); });
el("btn-art-focus").addEventListener("click", (e) => { e.stopPropagation(); collapseAndUnpinIsland(); sendIpc({ cmd: "focus_metrolist" }); });
el("btn-title-focus").addEventListener("click", (e) => { e.stopPropagation(); collapseAndUnpinIsland(); sendIpc({ cmd: "focus_metrolist" }); });

const seekTrack = el("seek-track");
function seekFromEvent(e, commit) {
  const dur = state.media.duration_ms || 0;
  if (!dur) return;
  const r = seekTrack.getBoundingClientRect();
  const ratio = Math.min(1, Math.max(0, (e.clientX - r.left) / Math.max(1, r.width)));
  el("seek-fill").style.transform = `scaleX(${ratio.toFixed(4)})`;
  const target = Math.round(ratio * dur);
  el("time-current").textContent = formatDuration(target);
  el("time-remaining").textContent = `-${formatDuration(Math.max(0, dur - target))}`;
  if (commit) sendIpc({ cmd: "media_seek", position_ms: target });
}
seekTrack.addEventListener("pointerdown", (e) => {
  e.stopPropagation();
  state.seeking = true;
  seekTrack.setPointerCapture(e.pointerId);
  seekFromEvent(e, false);
});
seekTrack.addEventListener("pointermove", (e) => {
  if (state.seeking && seekTrack.hasPointerCapture(e.pointerId)) seekFromEvent(e, false);
});
seekTrack.addEventListener("pointerup", (e) => {
  if (state.seeking) {
    seekFromEvent(e, true);
    state.seeking = false;
  }
});
seekTrack.addEventListener("lostpointercapture", () => { state.seeking = false; });
seekTrack.addEventListener("keydown", (e) => {
  const dur = state.media.duration_ms || 0;
  if (!dur) return;
  if (e.key === "ArrowRight" || e.key === "ArrowLeft") {
    e.preventDefault();
    const delta = e.key === "ArrowRight" ? 5000 : -5000;
    const nextPos = Math.min(dur, Math.max(0, currentExtrapolatedMs() + delta));
    sendIpc({ cmd: "media_seek", position_ms: nextPos });
  }
});

const volTrack = el("vol-track");
function setVolumeRatio(ratio) {
  const clamped = Math.min(1, Math.max(0, ratio));
  state.muted = clamped === 0;
  if (clamped > 0) state.preMuteVolume = clamped;
  el("vol-fill").style.setProperty("--vol-scale", String(clamped));
  volTrack.setAttribute("aria-valuenow", String(Math.round(clamped * 100)));
  sendIpc({ cmd: "media_volume", level: clamped });
}
volTrack.addEventListener("pointerdown", (e) => {
  e.stopPropagation();
  state.adjustingVol = true;
  volTrack.setPointerCapture(e.pointerId);
  const r = volTrack.getBoundingClientRect();
  setVolumeRatio((e.clientX - r.left) / Math.max(1, r.width));
});
volTrack.addEventListener("pointermove", (e) => {
  if (state.adjustingVol && volTrack.hasPointerCapture(e.pointerId)) {
    const r = volTrack.getBoundingClientRect();
    setVolumeRatio((e.clientX - r.left) / Math.max(1, r.width));
  }
});
volTrack.addEventListener("lostpointercapture", () => {
  setTimeout(() => { state.adjustingVol = false; }, 400);
});
volTrack.addEventListener("keydown", (e) => {
  if (e.key === "ArrowRight" || e.key === "ArrowUp" || e.key === "ArrowLeft" || e.key === "ArrowDown") {
    e.preventDefault();
    const cur = state.media.app_volume ?? 1;
    const step = (e.key === "ArrowRight" || e.key === "ArrowUp") ? 0.05 : -0.05;
    setVolumeRatio(cur + step);
  }
});
el("btn-mute").addEventListener("click", (e) => {
  e.stopPropagation();
  if (!state.muted && (state.media.app_volume ?? 1) > 0.01) {
    state.preMuteVolume = state.media.app_volume ?? 1;
    setVolumeRatio(0);
  } else {
    setVolumeRatio(state.preMuteVolume || 0.8);
  }
});

// Explore
el("search-form").addEventListener("submit", (e) => {
  e.preventDefault();
  const q = el("search-input").value.trim();
  if (!q) return;
  showExploreBanner(`Searching "${q}"...`);
  sendIpc({ cmd: "metrolist_search", query: q });
});
el("btn-show-playlists").addEventListener("click", (e) => {
  e.stopPropagation();
  showExploreBanner("Loading Metrolist playlists...");
  sendIpc({ cmd: "metrolist_playlists" });
});

// AI Chat Scroll, New Session & Reply Composer (Unified Local + API Providers)
el("ag-messages").addEventListener("scroll", () => {
  const box = el("ag-messages");
  const dist = box.scrollHeight - box.scrollTop - box.clientHeight;
  state.chatAutoScroll = dist <= 54;
  el("btn-ag-scroll-bottom").hidden = state.chatAutoScroll || box.scrollHeight <= box.clientHeight + 24;
});
el("btn-ag-scroll-bottom").addEventListener("click", (e) => {
  e.stopPropagation();
  scrollChatToBottom(true);
});

el("btn-ag-open").addEventListener("click", (e) => {
  e.stopPropagation();
  const brand = (el("ag-brand-title").textContent || "Antigravity").trim();
  const prov = getProviderObj(state.selectedProvider);
  let activeCid = "";
  let activeTitle = "";
  if (prov && isUsingLocalAntigravity(prov)) {
    activeCid = state.selectedAgId || "";
    const curSess = state.agOverview.sessions.find((s) => s.id === activeCid);
    activeTitle = (curSess && curSess.title) || "";
  } else if (prov) {
    const hookKey = state.viewingHookKeyByApiProvider[prov.id] || state.selectedExtSessionByProvider[prov.id] || "";
    const hookEntries = allCliHookEntriesForProvider(prov.id);
    const curHook = hookEntries.find((x) => x.session_key === hookKey);
    activeTitle = (curHook && curHook.title) || "";
  } else {
    const hookKey = state.selectedExtSessionByProvider[state.selectedProvider] || "";
    const hookEntries = allCliHookEntriesForProvider(state.selectedProvider);
    const curHook = hookEntries.find((x) => x.session_key === hookKey);
    activeTitle = (curHook && curHook.title) || "";
  }
  collapseAndUnpinIsland();
  if (brand.toLowerCase() === "antigravity") {
    sendIpc({
      cmd: "focus_antigravity",
      conversation_id: activeCid,
      title: activeTitle,
    });
  } else {
    sendIpc({
      cmd: "focus_agent",
      agent: brand,
      conversation_id: activeCid,
      title: activeTitle,
    });
  }
});

el("btn-ag-new-toggle").addEventListener("click", (e) => {
  e.stopPropagation();
  closeAllDropdowns();
  const prov = getProviderObj(state.selectedProvider);
  if (prov && !isUsingLocalAntigravity(prov)) {
    state.viewingHookKeyByApiProvider[prov.id] = "";
    state.apiNewChatDraftMode[prov.id] = true;
    const newSkey = apiSessionKey(prov.id, "");
    state.apiMessagesBySession[newSkey] = [];
    state.lastRenderedThreadSig = "";
    renderAiHub();
    el("ag-reply-input").focus();
    return;
  }
  const form = el("ag-new-form");
  const nextHidden = !form.hidden;
  form.hidden = nextHidden;
  el("btn-ag-new-toggle").setAttribute("aria-expanded", String(!nextHidden));
  if (!nextHidden) el("ag-new-input").focus();
});

el("ag-reply-input").addEventListener("input", () => {
  if (state.activeComposerSessionKey) {
    state.replyDraftBySession[state.activeComposerSessionKey] = el("ag-reply-input").value;
  }
});

el("ag-new-form").addEventListener("submit", (e) => {
  e.preventDefault();
  const prompt = el("ag-new-input").value.trim();
  if (!prompt) return;
  const projectId = state.effectiveProjectVal;
  const model = getLocalEffectiveModelId() || "gemini-4-neon-high";
  showAgBanner("Starting new Antigravity session...", false);
  sendIpc({ cmd: "ag_new", prompt, model, project_id: projectId });
});

function submitActiveComposerText(rawText) {
  const input = el("ag-reply-input");
  const text = String(rawText ?? "").trim();
  if (!text) return;

  const prov = getProviderObj(state.selectedProvider);
  if (prov && !isUsingLocalAntigravity(prov)) {
    if (state.viewingHookKeyByApiProvider[prov.id]) {
      showAgBanner(`Select an API session from the dropdown above to chat with ${prov.name} directly.`, false);
      return;
    }
    const view = state.apiViews[prov.id] || { sessions: [], active_session_id: "", active_model: prov.active_model, messages: [] };
    const targetSid = state.apiNewChatDraftMode[prov.id] ? "" : (view.active_session_id || "");
    const skey = apiSessionKey(prov.id, targetSid);
    const fullCompKey = `api:${skey}`;

    state.lastPendingReplyBySession[fullCompKey] = text;
    state.replyDraftBySession[fullCompKey] = "";
    input.value = "";
    state.chatAutoScroll = true;
    clearAgentAlertForSession(`api:${prov.id}`);
    clearAgentAlertForSession(`api:${prov.id}:${targetSid}`);
    if (state.apiLiveStateBySession[skey]) {
      state.apiLiveStateBySession[skey].pending_permission = null;
    }

    const prevMsgs = state.apiNewChatDraftMode[prov.id]
      ? (state.apiMessagesBySession[skey] || [])
      : [...(view.messages || [])];
    const updatedMsgs = [...prevMsgs, { role: "user", text, timestamp: "" }];
    state.apiMessagesBySession[skey] = updatedMsgs;
    if (!state.apiNewChatDraftMode[prov.id]) {
      view.messages = updatedMsgs;
      state.apiViews[prov.id] = view;
    }
    const chosenApiModel = view.active_model || prov.active_model || "";

    if (state.apiSendingBySession[skey]) {
      const q = state.apiQueueBySession[skey] || [];
      q.push({ text, model: chosenApiModel });
      state.apiQueueBySession[skey] = q;
      state.lastRenderedThreadSig = "";
      renderAiHub();
      renderMedia();
      scrollChatToBottom(true);
      return;
    }

    state.apiSendingBySession[skey] = true;
    state.apiSendStartedAtBySession[skey] = Date.now();
    state.lastRenderedThreadSig = "";
    renderAiHub();
    renderMedia();
    sendIpc({
      cmd: "api_agent_send",
      provider: prov.id,
      session_id: targetSid,
      text,
      model: chosenApiModel,
    });
    scrollChatToBottom(true);
    return;
  }

  if (!prov) return;

  if (!state.selectedAgId) {
    const projectId = state.effectiveProjectVal;
    const model = getLocalEffectiveModelId() || "gemini-4-neon-high";
    const pendingKey = "antigravity_local:none";
    state.lastPendingReplyBySession[pendingKey] = text;
    state.replyDraftBySession[pendingKey] = "";
    input.value = "";
    state.chatAutoScroll = true;
    state.optimisticAgRunningUntil.__creating__ = Date.now() + 8000;
    state.lastRenderedThreadSig = "";
    renderAiHub();
    renderMedia();
    sendIpc({ cmd: "ag_new", prompt: text, model, project_id: projectId });
    return;
  }
  const agCompKey = `antigravity_local:${state.selectedAgId}`;
  state.lastPendingReplyBySession[agCompKey] = text;
  state.replyDraftBySession[agCompKey] = "";
  input.value = "";
  state.chatAutoScroll = true;
  clearAgentAlertForSession(state.selectedAgId);
  const curTh = getLocalAgActiveThread(state.selectedAgId);
  if (curTh) {
    curTh.pending_permission = null;
  }
  if (!state.localAgWorkingSince[state.selectedAgId]) {
    state.localAgWorkingSince[state.selectedAgId] = Date.now();
  }
  state.optimisticAgRunningUntil[state.selectedAgId] = Date.now() + 5000;
  const optArr = state.optimisticAgMessages[state.selectedAgId] || [];
  optArr.push({ role: "user", text, timestamp: "", via_island: true });
  state.optimisticAgMessages[state.selectedAgId] = optArr;
  const curAgSess = state.agOverview.sessions.find((s) => s.id === state.selectedAgId);
  if (curAgSess) {
    curAgSess.run_state = "RUN_STATE_RUNNING";
    curAgSess.has_pending_permission = false;
  }
  state.lastRenderedThreadSig = "";
  renderAiHub();
  renderMedia();
  const chosenModel = state.modelOverrides[state.selectedAgId] || "";
  sendIpc({
    cmd: "ag_send",
    conversation_id: state.selectedAgId,
    text,
    model: chosenModel,
  });
  scrollChatToBottom(true);
}

el("ag-reply-form").addEventListener("submit", (e) => {
  e.preventDefault();
  submitActiveComposerText(el("ag-reply-input").value);
});

window.addEventListener("resize", () => reportHitRect());
window.addEventListener("blur", () => {
  state.seeking = false;
  state.adjustingVol = false;
});

startVisualizerLoop();
setInterval(() => updateTimelineAndLyrics(), 250);
setInterval(() => {
  if (!state.expanded || state.activeTab !== "antigravity") return;
  const anyTimedWork = Object.values(state.apiSendingBySession).some(Boolean)
    || Object.keys(state.localAgWorkingSince).length > 0;
  if (anyTimedWork) {
    renderAiHub();
  }
}, 1000);

requestAnimationFrame(() => {
  renderSettingsAgentToggles();
  renderAiHub();
  updateShellDimensions();
  sendIpc({ cmd: "ui_ready" });
});
