"""Generate the public GitHub plugin index from community plugin folders."""

from __future__ import annotations

import hashlib
import json
import re
from pathlib import Path


ROOT = Path(__file__).resolve().parents[1]
PLUGIN_ROOT = ROOT / "catalog" / "plugins"
OUTPUT = ROOT / "catalog" / "index.json"
BUNDLED = ROOT / "plugins" / "catalog.json"
REPOSITORY = "ravenwo/raven"
BRANCH = "main"
ID_PATTERN = re.compile(r"^[a-z0-9][a-z0-9_-]{0,63}$")
HEADER_PATTERN = re.compile(r"^\s*//\s*@([\w-]+)\s*(.*?)\s*$")


def metadata(source: str, plugin_id: str) -> dict[str, object]:
    values: dict[str, str] = {}
    header = source.split("\n\n", 1)[0]
    for line in header.splitlines():
        match = HEADER_PATTERN.fullmatch(line)
        if match:
            values[match.group(1)] = match.group(2)

    description = values.get("description", "").strip()
    platform = [item.strip() for item in values.get("platform", "").split(",") if item.strip()]
    if not description:
        raise ValueError(f"{plugin_id}: add a short @description to index.js")
    if not platform:
        raise ValueError(f"{plugin_id}: add @platform metadata to index.js")

    return {
        "name": plugin_id,
        "description": description,
        "platform": platform if len(platform) > 1 else platform[0],
        "format": "js",
    }


def main() -> None:
    bundled = {
        plugin["id"]
        for plugin in json.loads(BUNDLED.read_text(encoding="utf-8"))["plugins"]
    }
    entries = []
    for directory in sorted(PLUGIN_ROOT.iterdir(), key=lambda item: item.name.casefold()):
        if not directory.is_dir() or directory.name.startswith("_"):
            continue
        plugin_id = directory.name
        if not ID_PATTERN.fullmatch(plugin_id):
            raise ValueError(f"invalid community plugin ID: {plugin_id}")
        if plugin_id in bundled:
            continue

        entry_path = directory / "index.js"
        readme_path = directory / "README.md"
        if not entry_path.is_file() or not readme_path.is_file():
            raise ValueError(f"{plugin_id}: include index.js and README.md")
        source_bytes = entry_path.read_bytes()
        source = source_bytes.decode("utf-8")
        entry = metadata(source, plugin_id)
        entry["url"] = (
            f"https://raw.githubusercontent.com/{REPOSITORY}/{BRANCH}/"
            f"catalog/plugins/{plugin_id}/index.js"
        )
        entry["sha256"] = hashlib.sha256(source_bytes).hexdigest()
        entries.append(entry)

    OUTPUT.write_text(json.dumps(entries, indent=2) + "\n", encoding="utf-8")
    print(f"Wrote {len(entries)} community plugin records to {OUTPUT.relative_to(ROOT)}")


if __name__ == "__main__":
    main()
