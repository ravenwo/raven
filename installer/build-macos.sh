#!/usr/bin/env bash
# Builds Raven's macOS release artifacts on a Mac:
#
#   Raven.dmg                          disk image with the installer and payload
#   raven-macos.sh                     installer / launcher updater (release asset)
#   libraven_loader-macos-arm64.dylib  loader for Apple silicon
#   libraven_loader-macos-x86_64.dylib loader for Intel Macs
#
# Usage: installer/build-macos.sh [--bundle-name macos-universal] [--out <dir>] [--skip-build]
#
# Without --out the artifacts go to
# outputs/Raven-preview/<bundle-name>-dmg-<timestamp>/.
#
# The loader is built for both macOS targets, ad-hoc signed, and packed with
# the wasm plugins, raven-macos.sh, the Liquid Glass theme, a README and the
# license into an installer payload. hdiutil wraps the payload in Raven.dmg.

set -euo pipefail

bundle_name="macos-universal"
out_dir=""
skip_build=0

while [[ $# -gt 0 ]]; do
    case "$1" in
        --bundle-name)
            bundle_name="${2:?--bundle-name needs a value}"
            shift 2
            ;;
        --out)
            out_dir="${2:?--out needs a folder}"
            shift 2
            ;;
        --skip-build)
            skip_build=1
            shift
            ;;
        -h | --help)
            sed -n '2,18p' "$0"
            exit 0
            ;;
        *)
            echo "build-macos.sh: unknown option: $1" >&2
            exit 2
            ;;
    esac
done

[[ "$(uname -s)" == "Darwin" ]] || {
    echo "Raven's macOS build runs on macOS only." >&2
    exit 1
}

for tool in cargo rustup hdiutil codesign; do
    command -v "$tool" >/dev/null 2>&1 || {
        echo "build-macos.sh: $tool is required (install Rust with rustup and Xcode Command Line Tools)." >&2
        exit 1
    }
done

repository="$(cd "$(dirname "$0")/.." && pwd)"
cd "$repository"

version="$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -n 1)"
if [[ -z "$version" ]]; then
    echo "build-macos.sh: Cargo.toml has no workspace version." >&2
    exit 1
fi

plugins="$(pwd)/plugins-wasm"
if [[ ! -f "$plugins/Cargo.toml" ]]; then
    echo "Fetching the Raven plugins submodule..."
    git -C "$repository" submodule update --init --recursive
fi
if [[ ! -f "$plugins/Cargo.toml" ]]; then
    echo "build-macos.sh: plugins-wasm is missing. Run: git submodule update --init --recursive" >&2
    exit 1
fi

if [[ "$skip_build" -eq 0 ]]; then
    rustup target add aarch64-apple-darwin x86_64-apple-darwin
    echo "Building raven_loader.dylib for Apple silicon..."
    cargo build --release -p raven-loader --target aarch64-apple-darwin
    echo "Building raven_loader.dylib for Intel..."
    cargo build --release -p raven-loader --target x86_64-apple-darwin
    echo "Building the plugin packer..."
    cargo build --release -p raven-plugin-pack
fi

stage="$(mktemp -d "${TMPDIR:-/tmp}/raven-macos.XXXXXX")"
trap 'rm -rf "$stage"' EXIT
payload="$stage/payload"
mkdir -p "$payload/plugins" "$payload/themes"

loader_arm="$repository/target/aarch64-apple-darwin/release/libraven_loader.dylib"
loader_intel="$repository/target/x86_64-apple-darwin/release/libraven_loader.dylib"
for built in "$loader_arm" "$loader_intel"; do
    [[ -f "$built" ]] || {
        echo "build-macos.sh: missing $built (run without --skip-build)." >&2
        exit 1
    }
done

cp "$loader_arm" "$payload/libraven_loader-macos-arm64.dylib"
cp "$loader_intel" "$payload/libraven_loader-macos-x86_64.dylib"

# The packer builds the bundled wasm plugins the loader reads at start.
wasm_dirs=()
for dir in "$plugins"/*/; do
    name="$(basename "$dir")"
    [[ "$name" == "target" || "$name" == "out" ]] && continue
    [[ -f "$dir/Cargo.toml" ]] && wasm_dirs+=("plugins-wasm/$name")
done
if [[ "${#wasm_dirs[@]}" -gt 0 ]]; then
    echo "Building ${#wasm_dirs[@]} wasm plugins..."
    "$repository/target/release/raven-plugin-pack" "${wasm_dirs[@]}" --out "$payload/plugins"
fi

# Installer script with this release's version.
sed "s/@RAVEN_VERSION@/$version/g" "installer/macos/raven-macos.sh" > "$payload/raven-macos.sh"
chmod 755 "$payload/raven-macos.sh"
printf '%s\n' "$version" > "$payload/version"
cp "themes/liquid-glass.theme.css" "$payload/themes/liquid-glass.theme.css"

# Double-click entry point on the disk image.
cat > "$payload/Install Raven.command" <<'COMMAND'
#!/bin/sh
# Double-click to install or update Raven for Discord Phoenix.
cd "$(dirname "$0")" || exit 1
exec ./raven-macos.sh "$@"
COMMAND
chmod 755 "$payload/Install Raven.command"

cp "installer/macos/README.txt" "$payload/README.txt"
cp "LICENSE" "$payload/LICENSE"

# Sign the payload copies ad hoc, so the copies in Raven.dmg are ready to load.
for dylib in "$payload"/libraven_loader-macos-*.dylib; do
    codesign --force --sign - "$dylib"
done

if [[ -z "$out_dir" ]]; then
    stamp="$(date +%Y%m%d-%H%M%S)"
    out_dir="$repository/outputs/Raven-preview/$bundle_name-dmg-$stamp"
fi
mkdir -p "$out_dir"

# Disk image: the payload folder becomes the volume's contents.
image_root="$stage/image"
mkdir -p "$image_root"
cp -R "$payload"/. "$image_root/"
rm -f "$out_dir/Raven.dmg"
hdiutil create \
    -volname "Raven" \
    -srcfolder "$image_root" \
    -fs HFS+ \
    -format UDZO \
    -ov \
    "$out_dir/Raven.dmg"

# Release assets beside the disk image, with the names the runtime expects.
cp "$payload/raven-macos.sh" "$out_dir/raven-macos.sh"
cp "$payload/libraven_loader-macos-arm64.dylib" "$out_dir/libraven_loader-macos-arm64.dylib"
cp "$payload/libraven_loader-macos-x86_64.dylib" "$out_dir/libraven_loader-macos-x86_64.dylib"
cp "themes/liquid-glass.theme.css" "$out_dir/liquid-glass.theme.css"

echo "Raven $version for macOS:"
echo "  disk image:    $out_dir/Raven.dmg"
echo "  release files: $out_dir/raven-macos.sh, libraven_loader-macos-arm64.dylib, libraven_loader-macos-x86_64.dylib, liquid-glass.theme.css"
