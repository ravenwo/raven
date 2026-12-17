// @description Collapses the channel sidebar to the server rail
// @version 0.1.0
// @author Raven
// @platform desktop
// @enabled false

if (typeof raven.ui.collapseChannels === "function") {
  let collapsed = false;
  let handle = null;
  raven.ui.addHeaderButton({
    id: "collapse-channels",
    label: "Toggle Channels",
    onPress: () => {
      collapsed = !collapsed;
      if (collapsed) { handle = raven.ui.collapseChannels(); }
      else if (handle) { handle(); handle = null; }
    }
  });
}
