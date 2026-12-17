// @description Opens the locally cached message object
// @version 0.1.0
// @author Raven
// @platform desktop
// @enabled false

raven.ui.addMessageAction({
  label: "View cached message data",
  onPress: async (context) => {
    if (!context.message) {
      raven.ui.toast("This message is not in the local cache.");
      return;
    }

    const raw = JSON.stringify(context.message, null, 2);
    const choice = await raven.ui.showSheet({
      title: "Cached message data",
      text: raw,
      monospace: true,
      options: ["Copy JSON"],
    });
    if (choice === 0) {
      raven.ui.copy(raw);
      raven.ui.toast("Copied message data.");
    }
  },
});
