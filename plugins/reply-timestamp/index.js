// @description Shows the referenced message timestamp on replies
// @version 0.1.0
// @author Raven
// @platform desktop
// @enabled false

raven.ui.addMessageAccessory({
  placement: "header",
  render: (context) => {
    const timestamp = context.message?.referenced_message?.timestamp;
    if (!timestamp) return undefined;

    const date = new Date(timestamp);
    if (Number.isNaN(date.getTime())) return undefined;
    return "Replied message: " + date.toLocaleString();
  },
});
