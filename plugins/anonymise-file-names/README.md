# Anonymise File Names

Replaces attachment names in supported Phoenix upload request bodies, preserving normal extensions (including `.tar.gz`), then aligns the message attachment name with Discord's uploaded filename. Choose random, consistent, or timestamp names, plus an optional prefix. The name is changed for the whole upload; Phoenix's current plugin API does not expose a per-file switch.

The module is off by default and uses the signed-in account's `discord` request hook. Phoenix upload body formats can change; if a build does not expose a JSON filename list, Raven leaves it untouched and logs one debug line. This only changes the name Discord receives for new uploads; it cannot rename existing files.
