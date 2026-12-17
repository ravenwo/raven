//! The Updater tab's Discord row: downloads the Discord build that
//! `web/discord.json` pins for this OS (`distros`), with its progress. The
//! package is Discord's own, checked against the pinned size and SHA-256 and
//! unpacked beside Discord, and the launcher puts it in place on the next
//! start: on Windows into Discord's folder (`crates/raven-launcher`), on
//! Linux in place of the folder `scripts/install-discord.sh` made
//! (`scripts/raven-linux.sh`), the only Linux install that can be updated in
//! place. The launchers keep their loader while Discord is older than the pin,
//! so with updates on a start downloads the pin by itself
//! ([`offer_on_start`]), an in-app loader update stages it first
//! ([`stage_for_loader`]), and the restart installs Discord and the new loader
//! together.

use std::{
    fs::{self, File},
    io::{BufWriter, Write as _},
    path::{Path, PathBuf},
    sync::{
        Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use raven_runtime::{fetch, update::Channel};
use sha2::{Digest as _, Sha256};

use crate::{
    discord_pins::{self, parts},
    distro::{MAX_SIZE, hex},
};

/// Discord's Phoenix manifest platform parameter for this OS.
const PLATFORM: &str = if cfg!(windows) { "win" } else { "linux" };
/// The marker `scripts/install-discord.sh` leaves in the folder it installed,
/// holding the version. A staged Linux build carries one too.
#[cfg(target_os = "linux")]
const STAMP: &str = ".install-discord";
/// Discord's Phoenix manifest arch parameter for this OS.
const ARCH: &str = if cfg!(target_arch = "aarch64") {
    "arm64"
} else {
    "x64"
};
/// Directory and label file for a developer-picked manifest install that
/// bypasses the launcher's downgrade guard (`crates/raven-launcher`).
const MANUAL: &str = "manual";
const MANUAL_LABEL: &str = "manual.label";
/// Under [`fetch::LIMIT`], which caps one response.
const CHUNK: u64 = 4 << 20;
const RETRIES: u32 = 3;
const RETRY_WAIT: Duration = Duration::from_secs(2);

/// A package from Discord's updater, and the version or label shown to the
/// user.
#[derive(Clone)]
pub struct Distro {
    pub version: String,
    pub label: String,
    url: String,
    sha256: Option<String>,
    pub size: u64,
    manual: bool,
    /// The update channel this build is staged for, which is switched to only
    /// once it is ready (`channel_gate`).
    switch: Option<Channel>,
}

impl Distro {
    /// `pin` as a download, staged for switching to `switch` when given.
    #[must_use]
    pub fn pinned(pin: discord_pins::Pin, switch: Option<Channel>) -> Self {
        Self {
            label: format!("Discord {}", pin.version),
            version: pin.version,
            url: pin.url,
            sha256: Some(pin.sha256),
            size: pin.size,
            manual: false,
            switch,
        }
    }

    /// `pin` staged in the launcher's `manual` slot, which installs it even
    /// over a newer Discord.
    #[must_use]
    pub fn replacing(pin: discord_pins::Pin) -> Self {
        Self {
            manual: true,
            ..Self::pinned(pin, None)
        }
    }
}

#[derive(Clone, Default)]
pub enum State {
    #[default]
    Unchecked,
    Checking,
    /// Discord is the pinned build or newer, or nothing is pinned for it.
    Current,
    /// Discord isn't in a folder `scripts/install-discord.sh` made, so it
    /// can't be replaced (an `AppImage` is read-only).
    #[cfg(target_os = "linux")]
    Unmanaged,
    /// Discord's own installer put this Discord in a channel folder, whose
    /// builds its updater replaces and the launcher never installs into.
    #[cfg(windows)]
    ChannelInstall,
    Available(Distro),
    Downloading {
        distro: Distro,
        done: u64,
        started: Instant,
    },
    Unpacking(Distro),
    /// Unpacked and waiting for the launcher.
    Ready(String),
    Failed(String),
}

/// Tells the launchers that this loader downloads the pin by itself
/// ([`offer_on_start`]), so they may keep it while Discord is older than the
/// pin. An older loader asks only once, so a launcher holding it after that
/// answer would never update Raven again.
#[used]
static FETCHES_DISCORD: &str = "raven-fetches-discord;";

static STATE: Mutex<State> = Mutex::new(State::Unchecked);
static CANCEL: AtomicBool = AtomicBool::new(false);

fn lock() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(PoisonError::into_inner)
}

fn set(state: State) {
    crate::discord_prompt::changed(&state);
    *lock() = state;
    raven_runtime::refresh_settings();
}

#[must_use]
pub fn state() -> State {
    lock().clone()
}

/// Whether a check, download, or unpack is currently running.
#[must_use]
pub fn busy() -> bool {
    matches!(
        *lock(),
        State::Checking | State::Downloading { .. } | State::Unpacking(_)
    )
}

/// Reads the pinned build, a few hundred bytes, unless a check or download
/// is running.
pub fn check() {
    {
        let mut state = lock();
        if matches!(
            *state,
            State::Checking | State::Downloading { .. } | State::Unpacking(_)
        ) {
            return;
        }
        *state = State::Checking;
    }
    thread::spawn(|| set(pinned().unwrap_or_else(State::Failed)));
}

/// Checks on this thread at startup. When Discord is older than the pin,
/// downloads it with updates on, since the launcher holds the newer loader
/// back until it is staged, and otherwise offers it once per pinned build.
/// True when it is downloadable, so no other notice needs to point at it.
pub fn offer_on_start() -> bool {
    let Some(state) = check_here() else {
        return true;
    };
    match state {
        State::Available(distro) if crate::config::load().auto_update => {
            crate::discord_prompt::fetch(distro);
            true
        }
        State::Available(distro) => {
            crate::discord_prompt::offer(&distro);
            true
        }
        State::Ready(_) => true,
        _ => false,
    }
}

/// Checks on this thread, `None` when a check or download is running.
pub fn check_here() -> Option<State> {
    {
        let mut state = lock();
        if matches!(
            *state,
            State::Checking | State::Downloading { .. } | State::Unpacking(_)
        ) {
            return None;
        }
        *state = State::Checking;
    }
    let state = pinned().unwrap_or_else(State::Failed);
    set(state.clone());
    Some(state)
}

fn pinned() -> Result<State, String> {
    #[cfg(target_os = "linux")]
    if managed_root().is_none() {
        return Ok(State::Unmanaged);
    }
    #[cfg(windows)]
    if channel_install() {
        // `describe` reads the pins this keeps to say whether the build is
        // tested. Without them the row still says who updates Discord.
        if let Err(err) = discord_pins::fetch() {
            log::warn!("discord pins: {err}");
        }
        return Ok(State::ChannelInstall);
    }
    let dir = staging()?;
    if dir.join(MANUAL).is_dir() {
        let label = fs::read_to_string(dir.join(MANUAL_LABEL))
            .ok()
            .map(|text| text.trim().to_owned())
            .filter(|text| !text.is_empty())
            .unwrap_or_else(|| "Custom Discord build".to_owned());
        return Ok(State::Ready(label));
    }
    let Some(pinned_distro) = discord_pins::fetch()?.pin else {
        return Ok(State::Current);
    };
    let pinned =
        parts(&pinned_distro.version).ok_or("discord.json has no valid Discord version")?;
    let installed = crate::discord_version::installed().and_then(|version| parts(&version));
    if installed.is_some_and(|installed| installed >= pinned) {
        return Ok(State::Current);
    }
    if dir.join(&pinned_distro.version).is_dir() {
        return Ok(State::Ready(format!("Discord {}", pinned_distro.version)));
    }
    Ok(State::Available(Distro::pinned(pinned_distro, None)))
}

/// Whether Raven can download Discord here: on Linux only into a folder
/// `scripts/install-discord.sh` made.
#[must_use]
pub fn can_download() -> bool {
    staging().is_ok()
}

/// Whether `version` is unpacked and waiting for the launcher.
#[must_use]
pub fn is_staged(version: &str) -> bool {
    parts(version).is_some() && staging().is_ok_and(|dir| dir.join(version).is_dir())
}

/// Removes the pinned builds waiting for the launcher, leaving a developer's
/// `manual` one, so a channel switched away from doesn't install the build
/// it needed. Rechecks the row afterwards.
pub fn discard_staged() {
    let Ok(dir) = staging() else {
        return;
    };
    for entry in fs::read_dir(&dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| parts(name).is_some())
        {
            log::info!("discord update: discarding {}", path.display());
            let _ = fs::remove_dir_all(&path);
        }
    }
    if !busy() {
        *lock() = State::Unchecked;
        raven_runtime::refresh_settings();
    }
}

/// Downloads and unpacks the build the last check found.
pub fn download() {
    if let State::Available(distro) = state() {
        download_distro(distro);
    }
}

/// Downloads and unpacks `distro`, false when a check or download is
/// running.
pub fn download_distro(distro: Distro) -> bool {
    if !claim(&distro) {
        return false;
    }
    thread::spawn(move || {
        let _ = run(distro);
    });
    true
}

/// Brings the pinned build in before an in-app loader update installs the
/// loader that needs it, waiting for a download already running. The
/// launcher would hold that loader back otherwise, but this one is installed
/// in place. Blocks, so it runs on the update's thread.
pub fn stage_for_loader(step: &dyn Fn(String)) -> Result<(), String> {
    while busy() {
        step("Waiting for the Discord download...".to_owned());
        thread::sleep(Duration::from_millis(500));
    }
    let Some(State::Available(distro)) = check_here() else {
        // Current, staged, or unknown, which the launcher doesn't hold for
        // either.
        return Ok(());
    };
    step(format!(
        "Downloading Discord {} ({:.0} MB)...",
        distro.version,
        mb(distro.size)
    ));
    if !claim(&distro) {
        return Err("a Discord download started meanwhile, try again once it's done".to_owned());
    }
    let version = distro.version.clone();
    run(distro).map_err(|err| format!("downloading Discord {version}: {err}"))
}

/// Marks `distro` as downloading, false when a check or download is running.
fn claim(distro: &Distro) -> bool {
    {
        let mut state = lock();
        if matches!(
            *state,
            State::Checking | State::Downloading { .. } | State::Unpacking(_)
        ) {
            return false;
        }
        *state = State::Downloading {
            distro: distro.clone(),
            done: 0,
            started: Instant::now(),
        };
    }
    CANCEL.store(false, Ordering::Relaxed);
    raven_runtime::refresh_settings();
    true
}

/// Downloads and unpacks a claimed `distro` on this thread.
fn run(distro: Distro) -> Result<(), String> {
    let result = stage(&distro);
    let canceled = CANCEL.load(Ordering::Relaxed);
    if let Some(channel) = distro.switch {
        crate::channel_gate::staged(channel, &distro.version, &result, canceled);
    }
    set(match result.clone() {
        // A switch that couldn't be saved discarded the build.
        Ok(()) if distro.switch.is_some() && !is_staged(&distro.version) => {
            pinned().unwrap_or_else(State::Failed)
        }
        Ok(()) => State::Ready(distro.label),
        Err(_) if canceled && distro.switch.is_some() => pinned().unwrap_or_else(State::Failed),
        Err(_) if canceled => State::Available(distro),
        Err(err) => {
            log::warn!("discord update: {err}");
            State::Failed(err)
        }
    });
    result
}

fn allowed_url(url: &str) -> bool {
    // A test server `discord.json` was taken from serves its packages too.
    if let Some(origin) = discord_pins::local_origin()
        && let Some(path) = url.strip_prefix(&origin)
    {
        return path.starts_with("/distro/phoenix/");
    }
    crate::distro::allowed_url(url)
}

pub fn cancel() {
    CANCEL.store(true, Ordering::Relaxed);
}

/// Restarts Discord through the launcher, which installs the staged build
/// while Discord is closed.
pub fn restart() {
    // An older launcher would start Discord without installing it.
    crate::recovery::refresh_launcher();
    if let Err(err) = crate::recovery::restart() {
        raven_ui_desktop::toast(&format!("Couldn't restart Discord: {err}"));
    }
}

/// Whether this Discord runs from a build of a Stable, PTB or Canary install,
/// which the launcher starts but leaves to Discord's updater.
#[cfg(windows)]
#[must_use]
pub fn channel_install() -> bool {
    std::env::current_exe()
        .is_ok_and(|exe| exe.parent().and_then(crate::channel::data_dir).is_some())
}

/// Where the launcher looks for staged builds.
#[cfg(windows)]
fn staging() -> Result<PathBuf, String> {
    if channel_install() {
        return Err("Discord's own updater picks this install's builds".to_owned());
    }
    std::env::var_os("LOCALAPPDATA")
        .filter(|dir| !dir.is_empty())
        .map(|dir| PathBuf::from(dir).join("Raven").join("discord"))
        .ok_or_else(|| "LOCALAPPDATA is unset".to_owned())
}

/// Beside the folder `scripts/install-discord.sh` made, on its filesystem, so
/// the launcher's swap is two renames.
#[cfg(target_os = "linux")]
fn staging() -> Result<PathBuf, String> {
    let root = managed_root()
        .ok_or("Raven can only update a Discord installed with install-discord.sh")?;
    let mut dir = root.into_os_string();
    dir.push(".update");
    Ok(PathBuf::from(dir))
}

/// The folder `scripts/install-discord.sh` installed this Discord in, found by
/// its marker above the running executable.
#[cfg(target_os = "linux")]
#[must_use]
pub fn managed_root() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    exe.ancestors()
        .skip(1)
        .take(3)
        .find(|dir| dir.join(STAMP).is_file())
        .map(Path::to_path_buf)
}

/// The version in the managed folder's marker.
#[cfg(target_os = "linux")]
#[must_use]
pub fn managed_version() -> Option<String> {
    let text = fs::read_to_string(managed_root()?.join(STAMP)).ok()?;
    Some(text.trim().to_owned()).filter(|version| !version.is_empty())
}

fn stage(distro: &Distro) -> Result<(), String> {
    if !allowed_url(&distro.url) || distro.size == 0 || distro.size > MAX_SIZE {
        return Err("Discord package URL or size is invalid".to_owned());
    }
    // Another OS's package unpacks fine and would replace this Discord with
    // files it can't run.
    if !distro.url.contains(&format!("/{PLATFORM}/{ARCH}/")) {
        return Err(format!("{} isn't a build for this computer", distro.label));
    }
    let dir = staging()?;
    fs::create_dir_all(&dir).map_err(|err| format!("{}: {err}", dir.display()))?;
    let stem = if distro.manual {
        MANUAL
    } else {
        distro.version.as_str()
    };
    let package = dir.join(format!("{stem}.distro"));
    let partial = dir.join(format!("{stem}.partial"));
    let ready = dir.join(stem);
    let label_file = dir.join(MANUAL_LABEL);
    // Interrupted runs now, older staged builds only once this one is ready,
    // so a canceled download keeps the build staged before it.
    let clear = |keep: &dyn Fn(&Path) -> bool| {
        for entry in fs::read_dir(&dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if !keep(&path) {
                let _ = fs::remove_dir_all(&path).or_else(|_| fs::remove_file(&path));
            }
        }
    };
    clear(&|path| {
        (path.is_dir() && path.extension().is_none_or(|ext| ext != "partial")) || path == label_file
    });
    let staged = (|| {
        fetch_package(distro, &package)?;
        set(State::Unpacking(distro.clone()));
        unpack(&package, &partial)?;
        // The launcher only swaps in a folder carrying the marker, and
        // install-discord.sh reads the version from it.
        #[cfg(target_os = "linux")]
        fs::write(partial.join(STAMP), format!("{}\n", distro.version))
            .map_err(|err| err.to_string())?;
        let _ = fs::remove_dir_all(&ready);
        fs::rename(&partial, &ready).map_err(|err| err.to_string())
    })();
    let _ = fs::remove_file(&package);
    if staged.is_err() {
        let _ = fs::remove_dir_all(&partial);
    } else if distro.manual {
        let _ = fs::write(&label_file, &distro.label);
        clear(&|path| path == ready || path == label_file);
    } else {
        clear(&|path| path == ready);
    }
    staged
}

/// Downloads the package to `to` in ranges, each within one response's
/// limit, and checks it against the expected hash when one is known.
fn fetch_package(distro: &Distro, to: &Path) -> Result<(), String> {
    let mut file = BufWriter::new(File::create(to).map_err(|err| err.to_string())?);
    let mut hash = Sha256::new();
    let mut done = 0;
    let started = Instant::now();
    while done < distro.size {
        if CANCEL.load(Ordering::Relaxed) {
            return Err("canceled".to_owned());
        }
        let range = format!("bytes={done}-{}", (done + CHUNK).min(distro.size) - 1);
        let mut tries = 1..=RETRIES;
        let chunk = loop {
            match fetch::get_with(&distro.url, vec![("Range".to_owned(), range.clone())]) {
                Err(fetch::FetchError::Platform { message, .. }) if tries.next().is_some() => {
                    log::warn!("discord update: at {done}: {message}, retrying");
                    thread::sleep(RETRY_WAIT);
                }
                result => break result,
            }
        }
        .map_err(|err| format!("Discord's package didn't download: {err}"))?;
        let len = chunk.len() as u64;
        if len == 0 || done + len > distro.size {
            return Err(format!("Discord's server sent {len} bytes at {done}"));
        }
        hash.update(&chunk);
        file.write_all(&chunk).map_err(|err| err.to_string())?;
        done += len;
        set(State::Downloading {
            distro: distro.clone(),
            done,
            started,
        });
    }
    file.flush().map_err(|err| err.to_string())?;
    if let Some(expected) = &distro.sha256
        && !hex(&hash.finalize()).eq_ignore_ascii_case(expected)
    {
        return Err("Discord's package doesn't match the expected SHA-256 hash".to_owned());
    }
    Ok(())
}

fn unpack(package: &Path, to: &Path) -> Result<(), String> {
    File::open(package)
        .and_then(|file| crate::distro::unpack(file, to))
        .map_err(|err| format!("unpacking Discord's package: {err}"))
}

/// The row's line, and the fraction downloaded while it downloads.
#[must_use]
pub fn describe(state: &State) -> (String, Option<f32>) {
    let installed = crate::discord_version::installed();
    let summary = discord_pins::last()
        .unwrap_or_default()
        .summary(installed.as_deref());
    let installed = installed.unwrap_or_else(|| "?".to_owned());
    match state {
      State::Unchecked | State::Checking => {
         (
            "Checking for the Discord build Raven supports...".to_owned(),
            None,
         )
      },
      State::Current if summary.is_empty() => (format!("Discord {installed} is up to date."), None),
      State::Current => (summary, None),
      #[cfg(target_os = "linux")]
      State::Unmanaged => {
         (
            format!(
               "{summary} Start Discord through the Raven launcher to keep the supported Phoenix build selected. An AppImage \
                can't be updated in place."
            )
            .trim_start()
            .to_owned(),
            None,
         )
      },
      #[cfg(windows)]
      State::ChannelInstall => {
         (
            format!(
               "{summary} Discord's own updater picks this install's builds, so Raven can't \
                keep it on one it has tested."
            )
               .trim_start()
               .to_owned(),
            None,
         )
      },
      State::Available(distro) => {
         (
            format!(
               "{summary} Discord {} is a {:.0} MB download.",
               distro.version,
               mb(distro.size)
            )
            .trim_start()
            .to_owned(),
            None,
         )
      },
      State::Downloading {
         distro,
         done,
         started,
      } => {
         let secs = started.elapsed().as_secs_f64().max(0.1);
         #[expect(clippy::cast_possible_truncation, reason = "a fraction in 0..=1")]
         let fraction = (mb(*done) / mb(distro.size).max(f64::EPSILON)) as f32;
         (
            format!(
               "Downloading {}: {:.1} of {:.1} MB ({:.1} MB/s)",
               distro.label,
               mb(*done),
               mb(distro.size),
               mb(*done) / secs
            ),
            Some(fraction),
         )
      },
      State::Unpacking(distro) => {
         (
            format!("Checked. Unpacking {}...", distro.label),
            Some(1.0),
         )
      },
      State::Ready(label) => {
         (
            format!("{label} is downloaded. Restart Discord to install it."),
            None,
         )
      },
      State::Failed(err) => (format!("Discord update failed: {err}"), None),
   }
}

/// `bytes` in MB, for showing.
#[must_use]
pub fn mb(bytes: u64) -> f64 {
    #[expect(
        clippy::cast_precision_loss,
        reason = "a few hundred MB, shown rounded"
    )]
    let bytes = bytes as f64;
    bytes / 1_048_576.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn orders_versions() {
        assert!(parts("0.1.0.2383") < parts("0.1.0.2498"));
        assert_eq!(parts("0.1.0.2498.partial"), None);
    }
}
