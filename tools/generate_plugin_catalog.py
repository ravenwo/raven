"""Build a machine-readable index for Raven's standalone feature modules."""

from __future__ import annotations

import json
import re
from pathlib import Path


ROOT = Path(__file__).resolve().parents[1]
PLUGIN_ROOT = ROOT / "plugins"
OUTPUT = PLUGIN_ROOT / "catalog.json"
FIELDS = {
    "description": "description",
    "version": "version",
    "author": "author",
    "permissions": "permissions",
    "platform": "platforms",
}
REQUIRED_FIELDS = {"description", "version", "author", "platform"}
KNOWN_PERMISSIONS = {"gateway", "rewrite", "discord", "discord-read", "discord-write", "http", "messages", "gateway-send", "hooks", "native"}
KNOWN_PLATFORMS = {"desktop", "mobile", "windows", "linux", "macos", "android", "ios"}


def parse_header(source: str, plugin_id: str) -> dict[str, object]:
    header = source.split("\n\n", 1)[0]
    values: dict[str, str] = {}
    for line in header.splitlines():
        match = re.fullmatch(r"\s*//\s*@([\w-]+)\s*(.*?)\s*", line)
        if match:
            values[match.group(1)] = match.group(2)

    missing = [key for key in REQUIRED_FIELDS if key not in values]
    if missing:
        raise ValueError(f"{plugin_id}: missing metadata: {', '.join(missing)}")

    permissions = {item.strip() for item in re.split(r"[\s,]+", values.get("permissions", "")) if item.strip()}
    unknown_permissions = permissions - KNOWN_PERMISSIONS
    if unknown_permissions:
        raise ValueError(f"{plugin_id}: unknown permissions: {', '.join(sorted(unknown_permissions))}")

    platforms = {item.strip() for item in values["platform"].split(",") if item.strip()}
    unknown_platforms = platforms - KNOWN_PLATFORMS
    if unknown_platforms:
        raise ValueError(f"{plugin_id}: unknown platforms: {', '.join(sorted(unknown_platforms))}")

    return {
        "id": plugin_id,
        **{
            output: [item.strip() for item in values.get(field, "").split(",") if item.strip()]
            if field in ("permissions", "platform")
            else values[field]
            for field, output in FIELDS.items()
        },
        "enabledByDefault": values.get("enabled") != "false",
        "entry": f"plugins/{plugin_id}/index.js",
        "readme": f"plugins/{plugin_id}/README.md",
    }


def main() -> None:
    catalog = []
    for directory in sorted(PLUGIN_ROOT.iterdir(), key=lambda item: item.name.casefold()):
        if not directory.is_dir() or directory.name.startswith("_"):
            continue
        entry = directory / "index.js"
        if not entry.is_file():
            raise ValueError(f"{directory.name}: index.js is missing")
        if not (directory / "README.md").is_file():
            raise ValueError(f"{directory.name}: README.md is missing")
        catalog.append(parse_header(entry.read_text(encoding="utf-8"), directory.name))

    OUTPUT.write_bytes(
        (json.dumps({"schemaVersion": 1, "plugins": catalog}, indent=2) + "\n").encode("utf-8")
    )
    print(f"Wrote {len(catalog)} plugin records to {OUTPUT.relative_to(ROOT)}")


if __name__ == "__main__":
    main()
