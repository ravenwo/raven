use std::{
    ffi::c_void,
    ptr,
    sync::{Mutex, OnceLock, mpsc},
    time::Duration,
};

use raven_runtime::discord::DiscordError;
use raven_sigs::locate::menu::MarkRead;

type HandlerFn = unsafe extern "C" fn(*const c_void, *const c_void, *const c_void, *mut c_void);

static HANDLER: OnceLock<(MarkRead, HandlerFn)> = OnceLock::new();

#[repr(C)]
struct Action {
    name: [u8; 24],
    guild: u64,
}

const MARK_GUILD_READ: [u8; 24] = *b"\x0fmark-guild-read\0\0\0\0\0\0\0\0";

type Context = [usize; 5];

static WORKSPACE: Mutex<Option<Context>> = Mutex::new(None);

const WAIT: Duration = Duration::from_secs(5);

const ACK: &str = "/read-states/ack-bulk";

const ACKED: Duration = Duration::from_secs(10);

pub fn install(ix: &crate::located::LazyIndex<'_>) {
    match crate::located::MARK_READ.get(ix) {
        Ok(found) => {
            let (MarkRead::Action(handler) | MarkRead::Row(handler)) = found;
            let call = unsafe { std::mem::transmute::<usize, HandlerFn>(handler) };
            let _ = HANDLER.set((found, call));
        }
        Err(err) => log::warn!("mark read: {err}"),
    }
}

pub unsafe fn observe_workspace(cx: *const c_void) {
    if cx.is_null() {
        return;
    }
    let context = unsafe { cx.cast::<Context>().read() };
    *WORKSPACE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(context);
}

pub fn mark_read(guilds: &[u64]) -> Result<(), DiscordError> {
    let (shape, handler) = *HANDLER.get().ok_or(DiscordError::NotInBuild {
        what: "the server menu's Mark As Read",
    })?;
    let guilds = guilds.to_vec();
    let acked = raven_runtime::discord::await_response("POST", ACK);
    let (done, ran) = mpsc::channel();
    let task = Box::new(move |app: *mut c_void| {
        let held = *WORKSPACE
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(mut context) = held else {
            let _ = done.send(Err(DiscordError::NoWindow));
            return;
        };
        context[0] = app.addr();
        if !unsafe { crate::redraw::is_entity_live(app, (&raw const context[1]).cast()) } {
            let _ = done.send(Err(DiscordError::NoWindow));
            return;
        }
        for &guild in &guilds {
            let action = Action {
                name: MARK_GUILD_READ,
                guild,
            };
            let target: *const c_void = match shape {
                MarkRead::Action(_) => (&raw const action).cast(),
                MarkRead::Row(_) => (&raw const guild).cast(),
            };
            unsafe { handler(target, ptr::null(), ptr::null(), (&raw mut context).cast()) };
        }
        let _ = done.send(Ok(()));
    });
    if !crate::redraw::with_app(task) {
        return Err(DiscordError::NoWindow);
    }
    ran.recv_timeout(WAIT)
        .map_err(|_| DiscordError::NoWindow)??;
    match acked.recv_timeout(ACKED) {
        Ok(status) if (200..300).contains(&status) => Ok(()),
        Ok(status) => Err(DiscordError::Network {
            path: ACK.to_owned(),
            message: format!("Discord answered {status}"),
        }),
        Err(_) => Err(DiscordError::NotSent { path: ACK }),
    }
}
