use std::{
    ffi::c_void,
    mem,
    ptr::{self, NonNull},
    sync::{
        Mutex, MutexGuard, OnceLock, PoisonError,
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    time::Duration,
};

use raven_runtime::discord::DiscordError;
use raven_sigs::locate::gpui_action::Actions;

type DispatchFn = unsafe extern "C" fn(
    window: *mut c_void,
    data: *mut c_void,
    vtable: *const c_void,
    app: *mut c_void,
);

static ACTIONS: OnceLock<(Actions, DispatchFn)> = OnceLock::new();

struct Pending {
    id: u64,
    vtable: usize,
    done: mpsc::Sender<()>,
}

static PENDING: Mutex<Vec<Pending>> = Mutex::new(Vec::new());
static NEXT: AtomicU64 = AtomicU64::new(0);

const WAIT: Duration = Duration::from_secs(5);
const NUDGE: Duration = Duration::from_millis(500);

pub fn install(ix: &crate::located::LazyIndex<'_>) {
    match crate::located::GPUI_ACTIONS.get(ix) {
        Ok(found) => {
            let dispatch = unsafe { mem::transmute::<usize, DispatchFn>(found.dispatch) };
            log::info!("gpui actions: {found}");
            let _ = ACTIONS.set((found, dispatch));
        }
        Err(err) => log::warn!("gpui actions: {err}"),
    }
}

pub fn names() -> Vec<&'static str> {
    ACTIONS.get().map_or_else(Vec::new, |(actions, _)| {
        actions
            .units
            .iter()
            .map(|unit| unit.name.as_str())
            .collect()
    })
}

fn pending() -> MutexGuard<'static, Vec<Pending>> {
    PENDING.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn dispatch(name: &str) -> Result<(), DiscordError> {
    let (actions, _) = ACTIONS.get().ok_or(DiscordError::NotInBuild {
        what: "GPUI's action dispatch",
    })?;
    let vtable = actions
        .unit(name)
        .ok_or(DiscordError::NotInBuild {
            what: "a unit action by that name",
        })?
        .vtable;
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let (done, taken) = mpsc::channel();
    pending().push(Pending { id, vtable, done });
    let asked = crate::redraw::invalidate(&[crate::redraw::Target::Overlays]);
    if asked && taken.recv_timeout(NUDGE).is_ok() {
        return Ok(());
    }
    crate::accessories::invalidate_discord_windows();
    if taken.recv_timeout(WAIT).is_ok() {
        return Ok(());
    }
    pending().retain(|waiting| waiting.id != id);
    Err(DiscordError::NoWindow)
}

pub unsafe fn deliver(window: *mut c_void, app: *mut c_void) {
    let Some(&(_, dispatch)) = ACTIONS.get() else {
        return;
    };
    if window.is_null() || app.is_null() {
        return;
    }
    let waiting = mem::take(&mut *pending());
    for Pending { vtable, done, .. } in waiting {
        unsafe {
            dispatch(
                window,
                NonNull::<u8>::dangling().as_ptr().cast(),
                ptr::with_exposed_provenance(vtable),
                app,
            );
        }
        let _ = done.send(());
    }
}
