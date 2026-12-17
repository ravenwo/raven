// @description Trims common leading indentation from fenced code blocks
// @version 0.1.0
// @author Raven
// @permissions messages
// @platform desktop
// @enabled false

function stripCommonIndent(lines) {
  const indents = lines
    .filter((line) => line.trim().length > 0)
    .map((line) => (line.match(/^[\t ]*/) || [""])[0].length);
  if (!indents.length) return lines;
  const amount = Math.min(...indents);
  if (amount === 0) return lines;
  return lines.map((line) => (line.trim().length ? line.slice(amount) : line));
}

function unindentFencedBlocks(text) {
  const lines = text.split("\n");
  const output = [];
  let openFence = null;
  let code = [];

  for (const line of lines) {
    const fence = line.match(/^\s{0,3}(`{3,}|~{3,})(.*)$/);
    if (!openFence && fence) {
      openFence = { character: fence[1][0], length: fence[1].length };
      output.push(line);
      continue;
    }
    if (openFence && fence && fence[1][0] === openFence.character && fence[1].length >= openFence.length) {
      output.push(...stripCommonIndent(code));
      code = [];
      openFence = null;
      output.push(line);
      continue;
    }
    if (openFence) code.push(line);
    else output.push(line);
  }

  if (openFence) output.push(...stripCommonIndent(code));
  return output.join("\n");
}

raven.messages.onSend((text) => {
  const output = unindentFencedBlocks(text);
  return output === text ? undefined : output;
});
