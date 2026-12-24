//! Discord's own Stable, PTB and Canary installs on Windows, shared by the
//! launcher, `crates/raven-loader` and `crates/raven-runtime-desktop` (which include this
//! file), so all three pick the same install and the same Raven home.
//!
//! Discord's updater unpacks each build into `<root>\phoenix-<version>` beside
//! `<root>\Update.exe`, and Phoenix keeps that install's data in
//! `<root>\phoenix` (it sets `LIBDISCORD_DATA_DIR` there when unset).

use std::path::{Path, PathBuf};

/// Prefix of the build folders Discord's updater unpacks.
const BUILD_PREFIX: &str = "phoenix-";

/// Discord's Windows channel install folders under `%LOCALAPPDATA%`: Stable,
/// PTB and Canary each keep their `phoenix-<version>` builds beside
/// `Update.exe`. Only the launcher lists them; the loader and runtime reach
/// their install through [`data_dir`].
#[allow(dead_code)]
pub const CHANNELS: &[&str] = &["Discord", "DiscordPTB", "DiscordCanary"];

/// The standalone Discord Phoenix app under `%LOCALAPPDATA%`, with its
/// executable in `app\Discord.exe` and its data beside it.
#[allow(dead_code)]
pub const STANDALONE: &str = "DiscordPhoenix";

/// The version in a build folder's name, `phoenix-2.0.101223`.
pub fn build_version(name: &str) -> Option<Vec<u32>> {
    name.strip_prefix(BUILD_PREFIX)?
        .split('.')
        .map(|part| part.parse().ok())
        .collect()
}

/// The channel install holding `build` when Discord's updater manages it.
/// The versioned name and the updater beside it mark one, so a lone folder
/// named like a build is not one.
pub fn root(build: &Path) -> Option<&Path> {
    build_version(build.file_name()?.to_str()?)?;
    build
        .parent()
        .filter(|root| root.join("Update.exe").is_file())
}

/// Phoenix's data folder for `build`, the parent of Raven's home.
pub fn data_dir(build: &Path) -> Option<PathBuf> {
    root(build).map(|root| root.join("phoenix"))
}
