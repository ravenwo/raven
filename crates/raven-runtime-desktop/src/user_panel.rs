use std::{
    cell::{Cell, RefCell},
    ffi::c_void,
    panic::{self, AssertUnwindSafe},
    ptr,
    sync::{Mutex, OnceLock, PoisonError, mpsc},
};

use raven_hook::image::Image;
use raven_sigs::locate::user_panel::{Anchor, MOST_ARGS};

use crate::{
    accessories,
    gpui::{
        RawDiv, RcFnVtbl, W_FULL, gpui_px, gpui_rems, h_row, image_any, push_any, push_div,
        raw_div, str_to_any, style_div, svg_any, text_block, v_stack,
    },
    js, mana_theme, modal,
};

static ANCHOR: OnceLock<Anchor> = OnceLock::new();
static APP_ARG: OnceLock<usize> = OnceLock::new();

pub struct Button {
    pub id: u64,
    pub label: String,
    pub icon: Option<&'static str>,
    pub active: bool,
}

pub struct Progress {
    pub value: f32,
    pub start: String,
    pub end: String,
}

pub struct Panel {
    pub id: u64,
    pub image: Option<String>,
    pub title: String,
    pub subtitle: String,
    pub progress: Option<Progress>,
    pub buttons: Vec<Button>,
}

static PANELS: Mutex<Vec<Panel>> = Mutex::new(Vec::new());

type RenderFn =
    unsafe extern "C" fn(usize, usize, usize, usize, usize, usize, usize, usize) -> usize;

static ORIG: OnceLock<RenderFn> = OnceLock::new();

type WrapFn = unsafe extern "C" fn(usize, *mut u8, usize) -> usize;

static WRAP: OnceLock<WrapFn> = OnceLock::new();
#[cfg(arm64_desktop)]
static WRAP_RETURN: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

thread_local! {
   static IN_PANEL: Cell<bool> = const { Cell::new(false) };
   static CARDS: RefCell<Vec<RawDiv>> = const { RefCell::new(Vec::new()) };
}

const ICON_REMS: f32 = 1.25;
const CURSOR_POINTING_HAND: u8 = 5;
const ALIGN_CENTER: u8 = 4;
const POSITION_ABSOLUTE: u8 = 1;
const OVERFLOW_HIDDEN: u8 = 2;
const DISPLAY_NONE: u8 = 3;
const WHITE_SPACE_NOWRAP: u8 = 1;
const FRAME_PX: f32 = 17.0;
const TEXT_PX: f32 = 38.0;
const TITLE_LINE_PX: f32 = 20.0;
const SUBTITLE_LINE_PX: f32 = 18.0;
const GAP_PX: f32 = 6.0;
const PROGRESS_PX: f32 = 24.0;
const BAR_PX: f32 = 4.0;
const BUTTONS_PX: f32 = 28.0;
const IMAGE_GAP_PX: f32 = 8.0;
const IMAGE_RADIUS_PX: f32 = 4.0;

fn height(panel: &Panel) -> f32 {
    let extra =
        |text: &str| f32::from(u16::try_from(text.matches('\n').count()).unwrap_or(u16::MAX));
    let mut px = extra(&panel.subtitle).mul_add(
        SUBTITLE_LINE_PX,
        extra(&panel.title).mul_add(TITLE_LINE_PX, FRAME_PX + TEXT_PX),
    );
    if panel.progress.is_some() {
        px += GAP_PX + PROGRESS_PX;
    }
    if !panel.buttons.is_empty() {
        px += GAP_PX + BUTTONS_PX;
    }
    px
}

pub fn install(image: &Image<'static>, ix: &crate::located::LazyIndex<'_>) {
    if !crate::composer::buttons::ids_hooked() {
        log::warn!("user panel: Div::id is not hooked, plugin panels stay off");
        return;
    }
    if !crate::gpui::supports_push_any() {
        log::warn!("user panel: Div::child for elements was not found, plugin panels stay off");
        return;
    }
    let found = match crate::located::get("user_panel::user_panels", || {
        raven_sigs::locate::user_panel::user_panels(ix)
    }) {
        Ok(found) => found,
        Err(err) => {
            log::warn!("user panel: {err}, plugin panels stay off");
            return;
        }
    };
    if found.args > MOST_ARGS {
        log::warn!(
            "user panel: the render takes {} arguments, plugin panels stay off",
            found.args
        );
        return;
    }
    let _ = ANCHOR.set(found.anchor);
    let _ = APP_ARG.set(found.args - 1);
    #[cfg(not(arm64_desktop))]
    let wrap = unsafe { image.hook_call(found.wrap, &[], wrap_detour as *const () as usize) };
    #[cfg(arm64_desktop)]
    let wrap =
        unsafe { image.hook_sret_entry(found.wrapper, wrap_detour as *const () as usize, Some(3)) };
    let wrap = match wrap {
        Ok(target) => target,
        Err(err) => {
            log::warn!("user panel: wrap call: {err}, plugin panels stay off");
            return;
        }
    };
    #[cfg(arm64_desktop)]
    WRAP_RETURN.store(found.wrap + 4, std::sync::atomic::Ordering::Release);
    let _ = WRAP.set(unsafe { std::mem::transmute::<usize, WrapFn>(wrap) });
    let Some(orig) = (unsafe {
        crate::hook_sret::<RenderFn>(
            image,
            found.render,
            detour as *const () as usize,
            "user panel",
        )
    }) else {
        return;
    };
    let _ = ORIG.set(orig);
    log::info!("user panel: hooked the render @ {:#x}", found.render);
}

unsafe extern "C" fn detour(
    a0: usize,
    a1: usize,
    a2: usize,
    a3: usize,
    a4: usize,
    a5: usize,
    a6: usize,
    a7: usize,
) -> usize {
    let orig = *ORIG.get().expect("the detour only runs once ORIG is set");
    let app = [a0, a1, a2, a3, a4, a5, a6, a7][*APP_ARG.get().expect("set before the hook")];
    let outer = IN_PANEL.replace(true);
    let cards = CARDS.take();
    let out = crate::gpui::with_app(ptr::with_exposed_provenance_mut(app), || unsafe {
        orig(a0, a1, a2, a3, a4, a5, a6, a7)
    });
    IN_PANEL.set(outer);
    if !CARDS.replace(cards).is_empty() {
        log::warn!("user panel: the render returned before its wrap call");
    }
    out
}

unsafe extern "C" fn wrap_detour(slot: usize, stack: *mut u8, rc: usize, ret: usize) -> usize {
    let wrap = *WRAP.get().expect("the detour only runs once WRAP is set");
    #[cfg(arm64_desktop)]
    let ours = ret == WRAP_RETURN.load(std::sync::atomic::Ordering::Acquire);
    #[cfg(not(arm64_desktop))]
    let ours = {
        let _ = ret;
        true
    };
    if ours && crate::sidebar::collapsed() && !stack.is_null() {
        unsafe {
            let mut div = stack.cast::<RawDiv>().read_unaligned();
            style_div(&mut div, |s| s.set(s.at.display, DISPLAY_NONE));
            stack.cast::<RawDiv>().write_unaligned(div);
        }
    }
    let cards = if ours { CARDS.take() } else { Vec::new() };
    if !cards.is_empty() && !stack.is_null() {
        unsafe {
            let div = cards
                .into_iter()
                .fold(stack.cast::<RawDiv>().read_unaligned(), push_div);
            stack.cast::<RawDiv>().write_unaligned(div);
        }
    }
    unsafe { wrap(slot, stack, rc) }
}

pub fn hooked() -> bool {
    ORIG.get().is_some()
}

pub fn inside() -> bool {
    IN_PANEL.get()
}

pub fn is_anchor(id: &[u8]) -> bool {
    ANCHOR.get().is_some_and(|anchor| anchor.id() == id)
}

pub fn set(panel: Panel) {
    let mut panels = PANELS.lock().unwrap_or_else(PoisonError::into_inner);
    match panels.binary_search_by_key(&panel.id, |known| known.id) {
        Ok(at) => panels[at] = panel,
        Err(at) => panels.insert(at, panel),
    }
    drop(panels);
    accessories::invalidate_discord_windows();
}

pub fn remove(ids: &[u64]) {
    let mut panels = PANELS.lock().unwrap_or_else(PoisonError::into_inner);
    let before = panels.len();
    panels.retain(|panel| !ids.contains(&panel.id));
    if panels.len() != before {
        drop(panels);
        accessories::invalidate_discord_windows();
    }
}

pub fn join(stack: *mut RawDiv) {
    let _ = panic::catch_unwind(AssertUnwindSafe(|| {
        let panels = PANELS.lock().unwrap_or_else(PoisonError::into_inner);
        let mut top = 0.0;
        let mut room = Vec::new();
        let mut cards = Vec::new();
        for panel in panels.iter() {
            let px = height(panel);
            if let Some(card) = card(panel, top, px) {
                room.push(px);
                cards.push(card);
                top += px;
            }
        }
        drop(panels);
        if cards.is_empty() {
            return;
        }
        let mut div = unsafe { ptr::read(stack) };
        for px in room {
            if let Some(spacer) = spacer(px) {
                div = push_div(div, spacer);
            }
        }
        unsafe { ptr::write(stack, div) };
        CARDS.with_borrow_mut(|held| held.extend(cards));
    }));
}

fn spacer(px: f32) -> Option<RawDiv> {
    let mut spacer = raw_div()?;
    style_div(&mut spacer, |s| {
        s.length(s.at.size[0], W_FULL);
        s.length(s.at.size[1], gpui_px(px));
        s.float(s.at.flex_shrink, 0.0);
    });
    Some(spacer)
}

fn card(panel: &Panel, top: f32, px: f32) -> Option<RawDiv> {
    let palette = mana_theme::raven_palette();
    let line = mana_theme::color_to_hsla(palette.border, None);
    let icon = mana_theme::color_to_hsla(palette.icon, None);
    let accent = mana_theme::color_to_hsla(palette.accent, None);
    let muted = mana_theme::color_to_hsla(palette.text_muted, None);
    let mut card = v_stack(GAP_PX)?;
    style_div(&mut card, |s| {
        s.set(s.at.position, POSITION_ABSOLUTE);
        s.length(s.at.inset[0], gpui_px(top));
        s.length(s.at.inset[1], gpui_px(0.0));
        s.length(s.at.inset[3], gpui_px(0.0));
        s.length(s.at.size[1], gpui_px(px));
        s.set(s.at.overflow_x, OVERFLOW_HIDDEN);
        s.set(s.at.white_space, WHITE_SPACE_NOWRAP);
        s.lengths(&s.at.padding, gpui_px(8.0));
        s.length(s.at.border_widths[2], gpui_px(1.0));
        s.hsla(s.at.border_color, line);
    });
    card = push_div(card, heading(panel)?);
    if let Some(progress) = &panel.progress {
        card = push_div(card, progress_bar(progress, line, accent, muted)?);
    }
    if !panel.buttons.is_empty() {
        let mut row = h_row(0.0, true)?;
        style_div(&mut row, |s| {
            s.length(s.at.size[0], W_FULL);
            s.set(s.at.align_items, ALIGN_CENTER);
        });
        for button in &panel.buttons {
            let color = if button.active { accent } else { icon };
            if let Some(cell) = button_cell(button, color) {
                row = push_div(row, cell);
            }
        }
        card = push_div(card, row);
    }
    Some(card)
}

fn heading(panel: &Panel) -> Option<RawDiv> {
    let text = text_block(&panel.title, &panel.subtitle)?;
    let Some(url) = &panel.image else {
        return Some(text);
    };
    let mut row = h_row(IMAGE_GAP_PX, false)?;
    style_div(&mut row, |s| s.length(s.at.size[0], W_FULL));
    if let Some(mut image) = image_any(url, TEXT_PX, TEXT_PX, 0.0) {
        let mut frame = raw_div()?;
        style_div(&mut frame, |s| {
            s.length(s.at.size[0], gpui_px(TEXT_PX));
            s.length(s.at.size[1], gpui_px(TEXT_PX));
            s.float(s.at.flex_shrink, 0.0);
            s.set(s.at.overflow_x, OVERFLOW_HIDDEN);
            s.lengths(&s.at.corner_radii, gpui_px(IMAGE_RADIUS_PX));
        });
        push_any(&mut frame, &mut image);
        row = push_div(row, frame);
    }
    Some(push_div(row, text))
}

fn progress_bar(
    progress: &Progress,
    track: [f32; 4],
    fill: [f32; 4],
    muted: [f32; 4],
) -> Option<RawDiv> {
    let mut part = v_stack(4.0)?;
    style_div(&mut part, |s| {
        s.length(s.at.size[0], W_FULL);
        s.length(s.at.size[1], gpui_px(PROGRESS_PX));
    });
    let mut bar = raw_div()?;
    style_div(&mut bar, |s| {
        s.length(s.at.size[0], W_FULL);
        s.length(s.at.size[1], gpui_px(BAR_PX));
        s.lengths(&s.at.corner_radii, gpui_px(BAR_PX / 2.0));
        s.solid_background(track);
    });
    let mut filled = raw_div()?;
    style_div(&mut filled, |s| {
        s.length(
            s.at.size[0],
            crate::gpui::fraction(progress.value.clamp(0.0, 1.0)),
        );
        s.length(s.at.size[1], gpui_px(BAR_PX));
        s.lengths(&s.at.corner_radii, gpui_px(BAR_PX / 2.0));
        s.solid_background(fill);
    });
    bar = push_div(bar, filled);
    part = push_div(part, bar);
    let mut times = h_row(0.0, true)?;
    style_div(&mut times, |s| s.length(s.at.size[0], W_FULL));
    for text in [&progress.start, &progress.end] {
        let mut label = raw_div()?;
        style_div(&mut label, |s| {
            s.length(s.at.font_size, gpui_px(12.0));
            s.length(s.at.line_height, gpui_px(16.0));
            s.hsla(s.at.text_color, muted);
        });
        let mut text = str_to_any(text)?;
        push_any(&mut label, &mut text);
        times = push_div(times, label);
    }
    Some(push_div(part, times))
}

fn button_cell(button: &Button, color: [f32; 4]) -> Option<RawDiv> {
    let mut cell = h_row(0.0, false)?;
    style_div(&mut cell, |s| {
        s.set(s.at.mouse_cursor, CURSOR_POINTING_HAND);
        s.lengths(&s.at.padding, gpui_px(4.0));
    });
    if let Some(mut icon) = button
        .icon
        .and_then(|path| svg_any(path, gpui_rems(ICON_REMS), color))
    {
        push_any(&mut cell, &mut icon);
    } else {
        let mut label = raw_div()?;
        style_div(&mut label, |s| {
            s.length(s.at.font_size, gpui_px(13.0));
            s.length(s.at.line_height, gpui_px(18.0));
            s.hsla(s.at.text_color, color);
        });
        let mut text = str_to_any(&button.label)?;
        push_any(&mut label, &mut text);
        cell = push_div(cell, label);
    }
    modal::listen_mouse_down(&mut cell, button.id as *mut u8, &MOUSE_VTBL);
    Some(cell)
}

static MOUSE_VTBL: RcFnVtbl = RcFnVtbl {
    drop_in_place: noop_drop as *const c_void,
    size: 0,
    align: 1,
    call_once: mouse_press as *const c_void,
    call_mut: mouse_press as *const c_void,
    call: mouse_press as *const c_void,
    extra: ptr::null(),
};

const unsafe extern "C" fn noop_drop(_data: *mut u8) {}

unsafe fn mouse_press(
    data: *const u8,
    _event: *mut u8,
    phase: u8,
    hitbox: *const c_void,
    window: *const c_void,
    _app: *mut u8,
) {
    let _ = panic::catch_unwind(|| {
        if phase == modal::PHASE_BUBBLE && modal::hovered(hitbox, window) {
            press(data as u64);
        }
    });
}

fn press(id: u64) {
    static WORKER: OnceLock<mpsc::Sender<u64>> = OnceLock::new();
    let worker = WORKER.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<u64>();
        let _ = std::thread::Builder::new()
            .name("raven-user-panel".to_owned())
            .spawn(move || {
                while let Ok(id) = rx.recv() {
                    if id & raven_runtime::wasm::OWNED != 0 {
                        raven_runtime::wasm_button_pressed(id);
                    } else if let Some(engine) = raven_runtime::engine() {
                        js::ui::press_user_panel_button(&engine, id);
                    }
                }
            });
        tx
    });
    let _ = worker.send(id);
}
