// @description Toggles silent notifications for the next message you send
// @version 0.1.0
// @author Raven
// @permissions discord
// @platform desktop
// @enabled false

const SILENT_FLAG = 1 << 12;
const ICON = '<svg viewBox="0 0 24 24"><path d="M18 9a6 6 0 0 0-9.4-4.9l1.5 1.5A4 4 0 0 1 16 9v4l1.6 2H7.8l1.8 1.8c.1.1.3.2.4.2h8a1 1 0 0 0 .8-1.6L18 13V9zM4.3 3 3 4.3l3.1 3.1A6 6 0 0 0 6 9v4l-2 2.4A1 1 0 0 0 4.8 17h1.4l5 5 1.3-1.3L4.3 3z"/></svg>';

let silentNext = false;
let button;

function updateButton() {
  button?.update({
    label: silentNext ? "Silent message: on" : "Send next message silently",
    tint: silentNext ? 0xfff0b429 : null,
  });
}

button = raven.ui.addComposerButton({
  icon: ICON,
  label: "Send next message silently",
  onPress: () => {
    silentNext = !silentNext;
    updateButton();
  },
});

raven.discord.onRequest(
  { method: "POST", pathPrefix: "/channels/", pathSuffix: "/messages" },
  (request) => {
    if (!silentNext) return undefined;
    const body = request.json();
    if (!body || typeof body !== "object") return undefined;

    silentNext = false;
    updateButton();
    return { body: Object.assign({}, body, { flags: (Number(body.flags) || 0) | SILENT_FLAG }) };
  },
);

raven.onUnload(() => {
  silentNext = false;
});
