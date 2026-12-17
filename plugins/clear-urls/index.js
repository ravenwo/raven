// @description Removes common tracking parameters from links you send
// @version 0.1.0
// @author Raven
// @permissions messages
// @platform desktop
// @enabled false

const removeUtm = raven.settings.define({
  removeUtm: {
    type: "switch",
    title: "Remove UTM parameters",
    default: true,
  },
});

const TRACKERS = new Set([
  "fbclid",
  "gclid",
  "dclid",
  "msclkid",
  "mc_cid",
  "mc_eid",
  "igshid",
  "yclid",
  "vero_id",
  "vero_conv",
  "_hsenc",
  "_hsmi",
  "mkt_tok",
  "oly_anon_id",
  "oly_enc_id",
  "ref_src",
  "ref_url",
]);

function isTracker(key) {
  const normalized = key.toLowerCase();
  return TRACKERS.has(normalized) || (removeUtm.removeUtm && normalized.startsWith("utm_"));
}

function cleanUrl(input) {
  const hashAt = input.indexOf("#");
  const fragment = hashAt < 0 ? "" : input.slice(hashAt);
  const beforeFragment = hashAt < 0 ? input : input.slice(0, hashAt);
  const queryAt = beforeFragment.indexOf("?");
  if (queryAt < 0) return input;

  const base = beforeFragment.slice(0, queryAt);
  const query = beforeFragment.slice(queryAt + 1);
  const kept = [];
  let changed = false;

  for (const pair of query.split("&")) {
    const equalsAt = pair.indexOf("=");
    const rawKey = equalsAt < 0 ? pair : pair.slice(0, equalsAt);
    let key = rawKey;
    try {
      key = decodeURIComponent(rawKey.replace(/\+/g, " "));
    } catch (_) {
      // Preserve malformed or non-UTF8 keys rather than guessing.
    }

    if (isTracker(key)) {
      changed = true;
    } else {
      kept.push(pair);
    }
  }

  if (!changed) return input;
  return base + (kept.length ? "?" + kept.join("&") : "") + fragment;
}

function trimSentencePunctuation(link) {
  let end = link.length;
  while (end > 0 && /[.,!?;:\]]/.test(link[end - 1])) end--;
  while (end > 0 && link[end - 1] === ")") {
    const part = link.slice(0, end);
    const opens = (part.match(/\(/g) || []).length;
    const closes = (part.match(/\)/g) || []).length;
    if (closes <= opens) break;
    end--;
  }
  return end;
}

function cleanMessage(text) {
  return text.replace(/<https?:\/\/[^>\s]+>|https?:\/\/[^\s<>"'`]+/gi, (candidate) => {
    const bracketed = candidate.startsWith("<") && candidate.endsWith(">");
    const prefix = bracketed ? "<" : "";
    const suffix = bracketed ? ">" : "";
    const link = bracketed ? candidate.slice(1, -1) : candidate;
    const end = trimSentencePunctuation(link);
    return prefix + cleanUrl(link.slice(0, end)) + link.slice(end) + suffix;
  });
}

raven.messages.onSend((text) => {
  const cleaned = cleanMessage(text);
  return cleaned === text ? undefined : cleaned;
});
