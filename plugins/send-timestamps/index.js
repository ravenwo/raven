// @description Sends a native Discord timestamp with /timestamp
// @version 0.1.0
// @author Raven
// @platform desktop
// @enabled false

const FORMATS = new Set(["t", "T", "d", "D", "f", "F", "R"]);

raven.commands.register({
  name: "timestamp",
  description: "Send a Discord timestamp for now",
  execute: (args) => {
    const requested = String(args || "").trim();
    const format = FORMATS.has(requested) ? requested : "F";
    const seconds = Math.floor(Date.now() / 1000);
    return `<t:${seconds}:${format}>`;
  },
});
