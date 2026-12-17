// @description Adds a composer toggle to automatically spoiler outgoing messages
// @version 0.1.0
// @author Raven
// @permissions messages
// @platform desktop
// @enabled false

let active = false;
raven.ui.addComposerButton({
  id: "spoiler-mode",
  label: "Toggle Spoiler Mode",
  onPress: () => {
    active = !active;
    raven.ui.toast(active ? "Spoiler mode enabled" : "Spoiler mode disabled");
  }
});
raven.messages.onSend((content) => {
  const text = String(content || "");
  if (!active || !text || (text.startsWith("||") && text.endsWith("||"))) return text;
  return `||${text}||`;
});
