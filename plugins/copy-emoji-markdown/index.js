// @description Copies custom emoji markup from a cached message
// @version 0.1.0
// @author Raven
// @platform desktop,mobile
// @enabled false

function customEmojis(message) {
  const content = String(message?.content || "");
  const found = new Map();
  const pattern = /<(a?):([A-Za-z0-9_]{2,32}):(\d{17,20})>/g;
  for (const match of content.matchAll(pattern)) {
    const markup = match[0];
    if (!found.has(markup)) {
      found.set(markup, {
        markup,
        label: `:${match[2]}:${match[1] ? " (animated)" : ""}`,
      });
    }
    if (found.size >= 40) break;
  }
  return [...found.values()];
}

raven.ui.addMessageAction({
  label: "Copy emoji markup",
  visible: (context) => customEmojis(context.message).length > 0,
  onPress: async (context) => {
    const emojis = customEmojis(context.message);
    if (!emojis.length) return;

    const choice = await raven.ui.choose({
      title: "Copy custom emoji",
      options: emojis.map((emoji) => emoji.label),
    });
    if (choice < 0 || choice >= emojis.length) return;

    raven.ui.copy(emojis[choice].markup);
    raven.ui.toast("Copied emoji markup.");
  },
});
