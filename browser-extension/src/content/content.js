// Raven Web content script: keeps one <style> element in Discord's page in
// sync with the theme the background worker built.

(() => {
  const STYLE_ID = "raven-web-theme";
  const api = globalThis.browser ?? globalThis.chrome;

  function apply(css) {
    const existing = document.getElementById(STYLE_ID);
    if (!css) {
      if (existing) existing.remove();
      return;
    }
    if (existing) {
      if (existing.textContent !== css) existing.textContent = css;
      return;
    }
    const style = document.createElement("style");
    style.id = STYLE_ID;
    style.textContent = css;
    const parent = document.head || document.documentElement;
    if (parent) parent.appendChild(style);
  }

  api.runtime.onMessage.addListener((message) => {
    if (message && message.type === "raven:apply") apply(message.css || "");
  });

  try {
    const pending = api.runtime.sendMessage({ type: "raven:hello" });
    if (pending && typeof pending.then === "function") {
      pending
        .then((reply) => {
          if (reply && typeof reply.css === "string") apply(reply.css);
        })
        .catch(() => {});
    }
  } catch {
    // The extension was reloaded while this page stayed open.
  }
})();
