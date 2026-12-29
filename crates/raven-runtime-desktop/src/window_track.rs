use std::{
    ffi::c_void,
    sync::{
        Mutex, OnceLock, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
};

use raven_sigs::locate::scroll::MouseMove;

use crate::gpui::{RawDiv, RcFnVtbl};

static MOVES: OnceLock<MouseMove> = OnceLock::new();

static WINDOW: Mutex<Option<(f32, f32)>> = Mutex::new(None);

static WINDOW_VTBL: RcFnVtbl = RcFnVtbl::zst(on_window_move as *const c_void);

pub fn install(ix: &crate::located::LazyIndex<'_>) {
    if !crate::modal::has_interactivity() {
        log::warn!("window: no div interactivity in this build, the window's size stays unknown");
        return;
    }
    match crate::located::get("scroll::mouse_move", || {
        raven_sigs::locate::scroll::mouse_move(ix)
    }) {
        Ok(moves) => {
            let _ = MOVES.set(moves);
        }
        Err(err) => log::warn!("window: {err}, the window's size stays unknown"),
    }
}

pub fn size() -> Option<(f32, f32)> {
    *WINDOW.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn track(div: &mut RawDiv) {
    let Some(moves) = MOVES.get().copied() else {
        return;
    };
    let Some(interactivity) = crate::modal::interactivity(div) else {
        return;
    };
    let listeners = unsafe { interactivity.add(moves.listeners) };
    if !holds_listeners(listeners) {
        static WARNED: AtomicBool = AtomicBool::new(false);
        if !WARNED.swap(true, Ordering::Relaxed) {
            log::warn!(
                "window: the overlay's listeners are not a vector, the window is not tracked"
            );
        }
        return;
    }
    let data = std::ptr::without_provenance_mut::<u8>(1);
    unsafe {
        crate::gpui::push_listener(
            moves.push,
            listeners.cast::<c_void>(),
            data,
            &raw const WINDOW_VTBL,
        );
    }
}

fn holds_listeners(vec: *const u8) -> bool {
    let held = unsafe { vec.cast::<crate::discord::RawVec>().read_unaligned() };
    held.len <= held.cap
        && held
            .cap
            .checked_mul(2 * size_of::<usize>())
            .is_some_and(|bytes| isize::try_from(bytes).is_ok())
        && !held.ptr.is_null()
        && held.ptr.addr().is_multiple_of(align_of::<usize>())
}

unsafe fn on_window_move(
    _data: *const u8,
    _event: *const u8,
    _phase: u8,
    hitbox: *const c_void,
    _window: *const c_void,
    _app: *mut u8,
) {
    let _ = std::panic::catch_unwind(|| {
        let Some(moves) = MOVES.get().copied() else {
            return;
        };
        let [left, top, width, height] = unsafe {
            hitbox
                .cast::<u8>()
                .add(moves.hitbox_bounds)
                .cast::<[f32; 4]>()
                .read_unaligned()
        };
        let size = (left + width, top + height);
        if !(size.0.is_finite() && size.1.is_finite() && size.0 > 0.0 && size.1 > 0.0) {
            return;
        }
        let was = WINDOW
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .replace(size);
        if was != Some(size) {
            crate::modal::refresh_overlays();
        }
    });
}
