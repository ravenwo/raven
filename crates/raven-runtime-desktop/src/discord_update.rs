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

const PLATFORM: &str = if cfg!(windows) { "win" } else { "linux" };
#[cfg(target_os = "linux")]
const STAMP: &str = ".install-discord";
const ARCH: &str = if cfg!(target_arch = "aarch64") {
    "arm64"
} else {
    "x64"
};
const MANUAL: &str = "manual";
const MANUAL_LABEL: &str = "manual.label";
const CHUNK: u64 = 4 << 20;
const RETRIES: u32 = 3;
const RETRY_WAIT: Duration = Duration::from_secs(2);

#[derive(Clone)]
pub struct Distro {
    pub version: String,
    pub label: String,
    url: String,
    sha256: Option<String>,
    pub size: u64,
    manual: bool,
    switch: Option<Channel>,
}

impl Distro {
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
    Current,
    #[cfg(target_os = "linux")]
    Unmanaged,
    #[cfg(windows)]
    ChannelInstall,
    Available(Distro),
    Downloading {
        distro: Distro,
        done: u64,
        started: Instant,
    },
    Unpacking(Distro),
    Ready(String),
    Failed(String),
}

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

#[must_use]
pub fn busy() -> bool {
    matches!(
        *lock(),
        State::Checking | State::Downloading { .. } | State::Unpacking(_)
    )
}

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

#[must_use]
pub fn can_download() -> bool {
    staging().is_ok()
}

#[must_use]
pub fn is_staged(version: &str) -> bool {
    parts(version).is_some() && staging().is_ok_and(|dir| dir.join(version).is_dir())
}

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

pub fn download() {
    if let State::Available(distro) = state() {
        download_distro(distro);
    }
}

pub fn download_distro(distro: Distro) -> bool {
    if !claim(&distro) {
        return false;
    }
    thread::spawn(move || {
        let _ = run(distro);
    });
    true
}

pub fn stage_for_loader(step: &dyn Fn(String)) -> Result<(), String> {
    while busy() {
        step("Waiting for the Discord download...".to_owned());
        thread::sleep(Duration::from_millis(500));
    }
    let Some(State::Available(distro)) = check_here() else {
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

fn run(distro: Distro) -> Result<(), String> {
    let result = stage(&distro);
    let canceled = CANCEL.load(Ordering::Relaxed);
    if let Some(channel) = distro.switch {
        crate::channel_gate::staged(channel, &distro.version, &result, canceled);
    }
    set(match result.clone() {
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

pub fn restart() {
    crate::recovery::refresh_launcher();
    if let Err(err) = crate::recovery::restart() {
        raven_ui_desktop::toast(&format!("Couldn't restart Discord: {err}"));
    }
}

#[cfg(windows)]
#[must_use]
pub fn channel_install() -> bool {
    std::env::current_exe()
        .is_ok_and(|exe| exe.parent().and_then(crate::channel::data_dir).is_some())
}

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

#[cfg(target_os = "linux")]
fn staging() -> Result<PathBuf, String> {
    let root = managed_root()
        .ok_or("Raven can only update a Discord installed with install-discord.sh")?;
    let mut dir = root.into_os_string();
    dir.push(".update");
    Ok(PathBuf::from(dir))
}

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
