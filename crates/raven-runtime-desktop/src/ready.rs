use std::{
    cell::Cell,
    sync::{Mutex, OnceLock, PoisonError},
};

use raven_hook::image::Image;
use raven_runtime::gateway;
use raven_sigs::locate::ready;

type HandlerFn = unsafe extern "C" fn(*mut u8, usize, usize, usize) -> *mut u8;
type SupplementalFn = unsafe extern "C" fn(*mut u8, *const u8, usize) -> *mut u8;
type SourceFn = unsafe fn(*const u8) -> (*const u8, usize);

const TEXT_MAX: usize = 2 * 1024 * 1024;
const KEPT: usize = 2;
const ENDS: usize = 64;

static HANDLER: OnceLock<HandlerFn> = OnceLock::new();
static SUPPLEMENTAL: OnceLock<SupplementalFn> = OnceLock::new();
static SOURCE: OnceLock<SourceFn> = OnceLock::new();
static REWRITTEN: Mutex<Vec<Rewrite>> = Mutex::new(Vec::new());
static SEEN: Mutex<Option<Text>> = Mutex::new(None);

thread_local! {
   static IN_HANDLER: Cell<bool> = const { Cell::new(false) };
}

#[derive(PartialEq, Eq)]
struct Text {
    at: (usize, usize),
    ends: Vec<u8>,
}

impl Text {
    fn of(text: &[u8]) -> Self {
        let ends = if text.len() <= 2 * ENDS {
            text.to_vec()
        } else {
            [&text[..ENDS], &text[text.len() - ENDS..]].concat()
        };
        Self {
            at: (text.as_ptr() as usize, text.len()),
            ends,
        }
    }
}

struct Rewrite {
    from: Text,
    json: String,
}

pub fn install(
    image: &Image<'static>,
    ix: &crate::located::LazyIndex<'_>,
) -> Option<&'static str> {
    install_supplemental(image, ix);
    let found = crate::located::get("ready::ready_source", || {
        let handler = gateway::original_handler("READY").ok_or("no READY handler")?;
        let parse = ready::ready_parse(ix, handler)?;
        if ready::text_absent(ix, &parse) {
            return Ok(None);
        }
        ready::ready_source(ix, ready::ready_text(ix, &parse)?).map(Some)
    });
    let source = match found {
        Ok(Some(source)) => source,
        Ok(None) => {
            log::info!("ready: session parses READY itself, READY hooks stay off");
            return Some("session parses READY itself");
        }
        Err(err) => {
            log::warn!("ready: {err}, READY hooks stay off");
            return None;
        }
    };
    let Some(original) = (unsafe {
        crate::hook::<SourceFn>(
            image,
            source.text,
            source_text as *const () as usize,
            "ready",
        )
    }) else {
        return None;
    };
    let _ = SOURCE.set(original);
    if let Some(original) = unsafe {
        crate::hook_sret::<HandlerFn>(
            image,
            source.handler,
            handler_ready as *const () as usize,
            "ready",
        )
    } {
        let _ = HANDLER.set(original);
        log::info!(
            "ready: hooked the handler @ {:#x} and the frame text @ {:#x}",
            source.handler,
            source.text
        );
    }
    None
}

fn swapped(ptr: *const u8, len: usize) -> Option<(*const u8, usize)> {
    REWRITTEN
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .rev()
        .find(|rewrite| {
            rewrite.from.at == (ptr as usize, len)
                && rewrite.from == Text::of(unsafe { std::slice::from_raw_parts(ptr, len) })
        })
        .map(|rewrite| (rewrite.json.as_ptr(), rewrite.json.len()))
}

fn rewrite(ptr: *const u8, len: usize) -> Option<(*const u8, usize)> {
    let event = gateway::event("READY")?;
    if ptr.is_null() || !gateway::listened(event) {
        return None;
    }
    let bytes = unsafe { std::slice::from_raw_parts(ptr, len) };
    let text = Text::of(bytes);
    {
        let mut seen = SEEN.lock().unwrap_or_else(PoisonError::into_inner);
        if seen.as_ref() == Some(&text) {
            return None;
        }
        *seen = Some(Text::of(bytes));
    }
    let original = std::str::from_utf8(bytes).ok()?;
    if len > TEXT_MAX {
        log::warn!("ready: READY of {} KB passes unrewritten", len / 1024);
        gateway::observe(event, original);
        return None;
    }
    let json = gateway::intercept(event, original)?;
    log::info!("ready: READY rewritten ({} KB)", len / 1024);
    let at = (json.as_ptr(), json.len());
    let mut kept = REWRITTEN.lock().unwrap_or_else(PoisonError::into_inner);
    kept.push(Rewrite { from: text, json });
    let stale = kept.len().saturating_sub(KEPT);
    kept.drain(..stale);
    drop(kept);
    Some(at)
}

extern "C" fn handler_ready(out: *mut u8, this: usize, cx: usize, rest: usize) -> *mut u8 {
    let original = *HANDLER.wait();
    let outer = IN_HANDLER.replace(true);
    let polled = unsafe { original(out, this, cx, rest) };
    IN_HANDLER.set(outer);
    polled
}

unsafe fn source_text(frame: *const u8) -> (*const u8, usize) {
    let original = *SOURCE.wait();
    let (ptr, len) = unsafe { original(frame) };
    swapped(ptr, len)
        .or_else(|| IN_HANDLER.get().then(|| rewrite(ptr, len)).flatten())
        .unwrap_or((ptr, len))
}

fn install_supplemental(image: &Image<'static>, ix: &crate::located::LazyIndex<'_>) {
    let found = crate::located::get("ready::supplemental_text", || {
        let handler = gateway::original_handler("READY_SUPPLEMENTAL")
            .ok_or("no READY_SUPPLEMENTAL handler")?;
        ready::supplemental_text(ix, handler)
    });
    let parse = match found {
        Ok(parse) => parse,
        Err(err) => {
            log::warn!("ready: {err}, friend presences stay unknown");
            return;
        }
    };
    if let Some(original) = unsafe {
        crate::hook_sret::<SupplementalFn>(
            image,
            parse,
            supplemental_parse as *const () as usize,
            "ready supplemental",
        )
    } {
        let _ = SUPPLEMENTAL.set(original);
        log::info!("ready: hooked READY_SUPPLEMENTAL's parse @ {parse:#x}");
    }
}

extern "C" fn supplemental_parse(out: *mut u8, ptr: *const u8, len: usize) -> *mut u8 {
    let original = *SUPPLEMENTAL.wait();
    if !ptr.is_null() {
        let text = unsafe { std::slice::from_raw_parts(ptr, len) };
        if let Ok(json) = std::str::from_utf8(text) {
            raven_runtime::presence::ready_supplemental(json);
            if let Some(event) = gateway::event("READY_SUPPLEMENTAL") {
                gateway::observe(event, json);
            }
        }
    }
    unsafe { original(out, ptr, len) }
}
