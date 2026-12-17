// @description Replaces uploaded attachment names while preserving file extensions
// @version 0.1.0
// @author Raven
// @permissions discord
// @platform desktop
// @enabled false

const ALPHABET = "0123456789abcdefghijklmnopqrstuvwxyz";
let lastTimestamp = 0;
let schemaWarningShown = false;

const settings = raven.settings.define({
  method: {
    type: "select",
    title: "Generated name style",
    default: "random",
    options: [
      { value: "random", label: "Random characters" },
      { value: "consistent", label: "Consistent name" },
      { value: "timestamp", label: "Timestamp" },
    ],
  },
  randomLength: {
    type: "number",
    title: "Random name length",
    default: 10,
  },
  consistentName: {
    type: "text",
    title: "Consistent name",
    default: "file",
  },
  prefix: {
    type: "text",
    title: "Prefix",
    default: "",
  },
});

function safePart(value) {
  return String(value || "").replace(/[^A-Za-z0-9_-]/g, "").slice(0, 64);
}

function fileExtension(filename) {
  const value = String(filename || "");
  const lower = value.toLowerCase();
  const start = lower.endsWith(".tar.gz") ? value.length - 7 : value.lastIndexOf(".");
  if (start < 0) return "";
  const suffix = value.slice(start);
  const extension = suffix.startsWith(".tar.") ? suffix.slice(5) : suffix.slice(1);
  return extension.length > 0 && extension.length <= 16 && /^[A-Za-z0-9.]+$/.test(extension)
    ? suffix
    : "";
}

function randomName(length) {
  let result = "";
  for (let index = 0; index < length; index += 1) {
    result += ALPHABET[Math.floor(Math.random() * ALPHABET.length)];
  }
  return result;
}

function nextName(originalFilename) {
  const prefix = safePart(settings.prefix);
  const extension = fileExtension(originalFilename);
  let base;
  if (settings.method === "consistent") {
    base = safePart(settings.consistentName) || "file";
  } else if (settings.method === "timestamp") {
    lastTimestamp = Math.max(Date.now(), lastTimestamp + 1);
    base = String(lastTimestamp);
  } else {
    const requested = Number(settings.randomLength);
    const length = Number.isFinite(requested) ? Math.round(requested) : 10;
    base = randomName(Math.max(1, Math.min(32, length)));
  }
  return prefix + base + extension;
}

function uploadList(body) {
  if (!body || typeof body !== "object") return null;
  if (Array.isArray(body.files)) return body.files;
  if (Array.isArray(body.attachments)) return body.attachments;
  return null;
}

function anonymiseUpload(request) {
  const body = request.json();
  const files = uploadList(body);
  if (!files) {
    if (!schemaWarningShown) {
      schemaWarningShown = true;
      raven.log.debug("Phoenix upload request did not expose a supported filename list");
    }
    return;
  }

  const updated = { ...body };
  const field = Array.isArray(body.files) ? "files" : "attachments";
  updated[field] = files.map((file) => {
    if (!file || typeof file.filename !== "string" || !file.filename) return file;
    return { ...file, filename: nextName(file.filename) };
  });
  return { body: updated };
}

function renameSentAttachments(request) {
  const body = request.json();
  if (!body || !Array.isArray(body.attachments)) return;
  let changed = false;
  const attachments = body.attachments.map((attachment) => {
    const uploaded = attachment?.uploaded_filename;
    if (typeof uploaded !== "string" || !uploaded) return attachment;
    const basename = uploaded.split(/[\\/]/).pop();
    if (!basename || typeof attachment.filename !== "string") return attachment;
    changed = true;
    return { ...attachment, filename: basename };
  });
  return changed ? { body: { ...body, attachments } } : undefined;
}

raven.discord.onRequest(
  { method: "POST", pathPrefix: "/channels/" },
  (request) => {
    if (/^\/channels\/\d+\/attachments$/.test(request.path)) return anonymiseUpload(request);
    if (/^\/channels\/\d+\/messages$/.test(request.path)) return renameSentAttachments(request);
  },
);

raven.discord.onRequest(
  { method: "PATCH", pathPrefix: "/channels/" },
  (request) => {
    if (/^\/channels\/\d+\/messages\/\d+$/.test(request.path)) return renameSentAttachments(request);
  },
);
