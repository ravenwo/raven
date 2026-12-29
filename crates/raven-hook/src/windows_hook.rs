use std::{
    collections::HashSet,
    ffi::c_void,
    ptr::NonNull,
    sync::{
        Mutex, OnceLock, PoisonError,
        atomic::{AtomicPtr, Ordering},
    },
};

use retour::RawDetour;

use crate::{Error, Hook};

pub struct WindowsHook {
    detour: Option<RawDetour>,
    target: usize,
    original: NonNull<c_void>,
}

unsafe impl Send for WindowsHook {}
unsafe impl Sync for WindowsHook {}

static TARGETS: OnceLock<Mutex<HashSet<usize>>> = OnceLock::new();

fn targets() -> std::sync::MutexGuard<'static, HashSet<usize>> {
    TARGETS
        .get_or_init(|| Mutex::new(HashSet::new()))
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
}

impl WindowsHook {
    pub unsafe fn attach_into(
        target: NonNull<c_void>,
        detour: NonNull<c_void>,
        slot: &'static AtomicPtr<c_void>,
    ) -> Result<Self, Error> {
        unsafe { Self::attach_inner(target, detour, Some(slot)) }
    }

    unsafe fn attach_inner(
        target: NonNull<c_void>,
        detour: NonNull<c_void>,
        slot: Option<&'static AtomicPtr<c_void>>,
    ) -> Result<Self, Error> {
        let address = target.addr().get();
        if !targets().insert(address) {
            return Err(Error::Attach {
                backend: "retour",
                target: address,
                message: "Raven already has a hook at this function".to_owned(),
            });
        }

        let raw = match unsafe {
            RawDetour::new(target.as_ptr() as *const (), detour.as_ptr() as *const ())
        } {
            Ok(raw) => raw,
            Err(error) => {
                targets().remove(&address);
                return Err(Error::Attach {
                    backend: "retour",
                    target: address,
                    message: format!("could not prepare trampoline: {error:?}"),
                });
            }
        };
        let Some(original) = NonNull::new(raw.trampoline() as *const () as *mut c_void) else {
            targets().remove(&address);
            return Err(Error::Attach {
                backend: "retour",
                target: address,
                message: "the trampoline address was null".to_owned(),
            });
        };
        if let Some(slot) = slot {
            slot.store(original.as_ptr(), Ordering::Release);
        }
        if let Err(error) = unsafe { raw.enable() } {
            targets().remove(&address);
            return Err(Error::Attach {
                backend: "retour",
                target: address,
                message: format!("could not enable detour: {error:?}"),
            });
        }
        Ok(Self {
            detour: Some(raw),
            target: address,
            original,
        })
    }
}

impl Hook for WindowsHook {
    unsafe fn attach(target: NonNull<c_void>, detour: NonNull<c_void>) -> Result<Self, Error> {
        unsafe { Self::attach_inner(target, detour, None) }
    }

    fn original(&self) -> NonNull<c_void> {
        self.original
    }

    unsafe fn detach(mut self) -> Result<(), Error> {
        let Some(detour) = self.detour.take() else {
            return Ok(());
        };
        if let Err(error) = unsafe { detour.disable() } {
            self.detour = Some(detour);
            return Err(Error::Detach {
                backend: "retour",
                target: self.target,
                message: format!("could not disable detour: {error:?}"),
            });
        }
        targets().remove(&self.target);
        Ok(())
    }
}

impl Drop for WindowsHook {
    fn drop(&mut self) {
        if let Some(detour) = self.detour.take() {
            std::mem::forget(detour);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{
        ffi::c_void,
        ptr::NonNull,
        sync::atomic::{AtomicPtr, Ordering},
    };

    use crate::Hook;

    use super::WindowsHook;

    static ORIGINAL: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());

    #[inline(never)]
    extern "system" fn target() -> usize {
        5
    }

    #[inline(never)]
    extern "system" fn replacement() -> usize {
        let address = ORIGINAL.load(Ordering::Acquire);
        let original: unsafe extern "system" fn() -> usize =
            unsafe { std::mem::transmute(address) };
        (unsafe { original() }) + 2
    }

    #[test]
    fn trampoline_is_ready_before_the_detour_runs_and_detach_restores_target() {
        let target_address = target as *const () as *mut c_void;
        let call_target: unsafe extern "system" fn() -> usize =
            unsafe { std::mem::transmute(target_address) };
        let target = NonNull::new(target_address).unwrap();
        let replacement = NonNull::new(replacement as *const () as *mut c_void).unwrap();
        let hook = unsafe { WindowsHook::attach_into(target, replacement, &ORIGINAL) }
            .expect("install local inline hook");
        let observed = unsafe { call_target() };
        unsafe { hook.detach() }.expect("restore original function");
        let restored = unsafe { call_target() };
        assert_eq!(observed, 7);
        assert_eq!(restored, 5);
    }
}
