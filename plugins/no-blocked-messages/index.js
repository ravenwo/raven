// @description Hides messages from blocked users and optionally ignored users
// @version 0.1.0
// @author Raven
// @permissions discord gateway
// @platform desktop,mobile
// @enabled false

const RELATIONSHIP_BLOCKED = 2;
const MAX_RELATIONSHIPS = 10_000;
const relationships = new Map();
let ready = false;
let generation = 0;

const settings = raven.settings.define({
  applyToIgnored: {
    type: "switch",
    title: "Also hide ignored users",
    description: "Uses the ignored state Phoenix already stores for this account.",
    default: true,
  },
});

function relationId(value) {
  const id = value?.id ?? value?.user?.id;
  return id == null ? "" : String(id);
}

function isHidden(userId) {
  const relationship = relationships.get(String(userId));
  return Boolean(
    relationship?.blocked || (settings.applyToIgnored && relationship?.ignored),
  );
}

function applyRelationship(value) {
  const id = relationId(value);
  if (!id) return;
  relationships.set(id, {
    blocked: Number(value?.type) === RELATIONSHIP_BLOCKED,
    ignored: value?.user_ignored === true,
  });
  while (relationships.size > MAX_RELATIONSHIPS) {
    relationships.delete(relationships.keys().next().value);
  }
}

function onRelationshipRemove(value) {
  const id = relationId(value);
  if (id) relationships.delete(id);
}

function parseStoredRelationships(rows) {
  for (const row of rows || []) {
    const raw = row?.relationship;
    if (typeof raw !== "string") continue;
    try {
      applyRelationship(JSON.parse(raw));
    } catch (error) {
      raven.log.debug("Skipping malformed cached relationship", String(error));
    }
  }
}

async function loadRelationships() {
  const currentGeneration = generation;
  ready = false;
  relationships.clear();

  try {
    const rows = await raven.stores.sql(
      "SELECT CAST(v AS TEXT) AS relationship FROM relationships",
    );
    if (currentGeneration !== generation) return;
    parseStoredRelationships(rows);
  } catch (error) {
    raven.log.debug("Cached relationships are unavailable", String(error));
  }

  try {
    const response = await raven.discord.get("/users/@me/relationships");
    if (currentGeneration !== generation) return;
    if (response.ok) {
      const value = await response.json();
      if (Array.isArray(value)) {
        for (const relationship of value) applyRelationship(relationship);
      }
      ready = true;
    }
  } catch (error) {
    raven.log.debug("Relationship refresh is unavailable", String(error));
  }

  if (currentGeneration === generation) ready = true;
}

function filterMessage(message) {
  const authorId = message?.author?.id;
  return !ready || !authorId || !isHidden(authorId);
}

for (const eventName of ["messageCreate", "messageUpdate"]) {
  const event = raven.gateway[eventName];
  if (!event) continue;
  raven.hook(event, {
    before: (message) => (filterMessage(message) ? undefined : false),
  });
}

for (const eventName of ["relationshipAdd", "relationshipUpdate"]) {
  const event = raven.gateway[eventName];
  if (!event) continue;
  raven.on(event, (value) => {
    applyRelationship(value);
  });
}

if (raven.gateway.relationshipRemove) {
  raven.on(raven.gateway.relationshipRemove, onRelationshipRemove);
}

raven.discord.onResponse(
  { method: "GET", pathPrefix: "/channels/" },
  (response) => {
    if (!ready || !/^\/channels\/\d+\/messages$/.test(response.path)) return;
    const messages = response.json();
    if (!Array.isArray(messages)) return;
    const filtered = messages.filter(filterMessage);
    return filtered.length === messages.length ? undefined : { body: filtered };
  },
);

function clearState() {
  generation += 1;
  relationships.clear();
  ready = false;
}

raven.onAccountSwitch(() => {
  clearState();
  loadRelationships();
});
raven.onUnload(clearState);

loadRelationships();
