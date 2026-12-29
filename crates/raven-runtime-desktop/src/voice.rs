use std::{
    ffi::c_void,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::Duration,
};

use raven_runtime::{VoiceAction, discord::DiscordError};
use raven_sigs::locate::voice_controls::{LEAVE_LABEL, VoiceControls};

static CONTROLS: OnceLock<VoiceControls> = OnceLock::new();

const SOURCE: u8 = 8;
const WAIT: Duration = Duration::from_secs(5);

pub fn install(ix: &crate::located::LazyIndex<'_>) {
    match crate::located::VOICE_CONTROLS.get(ix) {
        Ok(found) => drop(CONTROLS.set(found)),
        Err(err) => log::warn!("voice controls: {err}"),
    }
}

pub fn run(action: VoiceAction) -> Result<(), DiscordError> {
    let found = *CONTROLS.get().ok_or(DiscordError::NotInBuild {
        what: "the voice controls",
    })?;
    let claimed = Arc::new(AtomicBool::new(false));
    let (done, ran) = mpsc::channel();
    let started = Arc::clone(&claimed);
    let task = Box::new(move |app: *mut c_void| {
        if started.swap(true, Ordering::AcqRel) {
            return;
        }
        unsafe {
            match action {
                VoiceAction::ToggleMute | VoiceAction::ToggleDeafen => {
                    let entry = if action == VoiceAction::ToggleMute {
                        found.toggle_mute
                    } else {
                        found.toggle_deafen
                    };
                    let toggle: extern "C" fn(u8, *mut c_void) = std::mem::transmute(entry);
                    toggle(SOURCE, app);
                }
                VoiceAction::Leave => {
                    let leave: extern "C" fn(*mut c_void, *const u8, usize) =
                        std::mem::transmute(found.leave);
                    leave(app, LEAVE_LABEL.as_ptr(), LEAVE_LABEL.len());
                }
            }
        }
        let _ = done.send(());
    });
    if !crate::redraw::with_app(task) {
        return Err(DiscordError::NoWindow);
    }
    match ran.recv_timeout(WAIT) {
        Ok(()) => Ok(()),
        Err(_) if claimed.swap(true, Ordering::AcqRel) => {
            ran.recv().map_err(|_| DiscordError::NoWindow)
        }
        Err(_) => Err(DiscordError::NoWindow),
    }
}
