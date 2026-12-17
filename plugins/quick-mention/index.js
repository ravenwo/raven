// @description Copies a user's Discord mention token from their context menu
// @version 0.1.0
// @author Raven
// @permissions
// @platform desktop
// @enabled false

raven.ui.addMenuAction({
  target: "user",
  label: "Copy mention",
  visible: (context) => Boolean(context.userId || context.id),
  onPress: (context) => {
    const userId = context.userId || context.id;
    raven.ui.copy(`<@${userId}>`);
    raven.ui.toast("Mention copied");
  },
});
