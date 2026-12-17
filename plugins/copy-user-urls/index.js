// @description Copies a user's Discord profile URL
// @version 0.1.0
// @author Raven
// @platform desktop
// @enabled false

raven.ui.addMenuAction?.({
  target: "user",
  label: "Copy profile URL",
  onPress: (context) => {
    const userId = context.userId || context.id;
    if (!userId) return;
    raven.ui.copy("https://discord.com/users/" + encodeURIComponent(userId));
    raven.ui.toast("Copied profile URL.");
  },
});
