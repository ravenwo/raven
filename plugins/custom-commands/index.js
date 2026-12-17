// @description Adds user-defined slash commands with local text templates
// @version 0.1.0
// @author Raven
// @platform desktop
// @enabled false

let settings;
const removers = [];

function clearCommands() {
  while (removers.length) removers.pop()();
}

function parseCommands(source) {
  const commands = [];
  for (const line of source.split(/\r?\n/)) {
    const splitAt = line.indexOf("=>");
    if (splitAt < 0) continue;

    const name = line.slice(0, splitAt).trim().toLowerCase();
    const response = line.slice(splitAt + 2);
    if (!/^[a-z][a-z0-9_-]{0,31}$/.test(name)) continue;
    commands.push({ name, response });
    if (commands.length >= 25) break;
  }
  return commands;
}

function registerCommands() {
  if (!settings) return;
  clearCommands();

  const seen = new Set();
  for (const command of parseCommands(settings.commands)) {
    if (seen.has(command.name)) continue;
    seen.add(command.name);
    try {
      const remove = raven.commands.register({
        name: command.name,
        description: "Raven local command",
        execute: (args) => command.response.split("{{args}}").join(args),
      });
      removers.push(remove);
    } catch (error) {
      raven.log.warn("Could not register custom command", command.name, String(error));
    }
  }
}

settings = raven.settings.define({
  commands: {
    type: "text",
    title: "Commands",
    description: "One per line: name => response. Use {{args}} for command text.",
    multiline: true,
    default: "",
    onChange: registerCommands,
  },
});

registerCommands();
raven.onUnload(clearCommands);
