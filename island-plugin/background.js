import { isMetrolistSession } from "./lib.mjs";

await island.ready;

let lastAmbientState = null;

function applyViews(music) {
  const showAmbient = Boolean(isMetrolistSession(music) && music.playing);
  if (showAmbient === lastAmbientState) return;
  lastAmbientState = showAmbient;

  const hubView = {
    active: false,
    icon: "icon.svg",
    accent: "#ff6b86",
    hidden: false,
  };
  if (showAmbient) {
    hubView.ambient = { icon: "icon.svg" };
  }

  void Promise.resolve(island.setView("hub", hubView)).catch(() => {});
  void Promise.resolve(
    island.setView("lyrics", {
      active: false,
      icon: "icon.svg",
      accent: "#ff6b86",
      hidden: false,
    })
  ).catch(() => {});
}

try {
  const initial = await island.providers.get("music");
  applyViews(initial);
  island.providers.subscribe("music", (state) => {
    applyViews(state);
  });
} catch {
  applyViews(null);
}
