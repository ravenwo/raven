use std::{
    ffi::c_void,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
};

use raven_runtime::{PageEvent, PageNode, PanelHeight, PanelWidth};

use crate::{
    gpui::{self, RawDiv, RcFnVtbl, argb_to_hsla, gpui_px},
    modal::PageModalSpec,
};

const WIDTH: f32 = 340.0;
const PADDING: f32 = 12.0;
const MINIMIZED_WIDTH: f32 = 180.0;
const KEEP_VISIBLE: f32 = 48.0;
const TITLEBAR: f32 = 35.0;
const HEADER_LINE: f32 = 20.0;
const BODY_GAP: f32 = 10.0;
const BORDER: f32 = 1.0;
const MIN_CARD: f32 = 120.0;
const POSITION_ABSOLUTE: u8 = 1;
const ALIGN_CENTER: u8 = 4;

struct FloatingPanel {
    id: u64,
    owner: String,
    spec: PageModalSpec,
    at: (f32, f32),
    minimized: bool,
    chrome: Chrome,
    header: Option<Arc<HeaderExtra>>,
    on_close: Option<Arc<dyn Fn() + Send + Sync>>,
}

pub struct HeaderExtra {
    pub root: PageNode,
    pub on_event: Arc<dyn Fn(PageEvent) + Send + Sync>,
}

struct Drawn {
    id: u64,
    spec: PageModalSpec,
    at: (f32, f32),
    minimized: bool,
    chrome: Chrome,
    header: Option<Arc<HeaderExtra>>,
}

struct Drag {
    panel: u64,
    grab: (f32, f32),
    from: (f32, f32),
}

static FLOATING_PANELS: Mutex<Vec<FloatingPanel>> = Mutex::new(Vec::new());
static DRAG: Mutex<Option<Drag>> = Mutex::new(None);
static CONTROL_PRESS: AtomicBool = AtomicBool::new(false);

fn body_id(id: u64) -> String {
    format!("raven-panel-{id}")
}

pub fn any() -> bool {
    !panels().is_empty()
}

fn panels() -> MutexGuard<'static, Vec<FloatingPanel>> {
    FLOATING_PANELS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
}

fn drag() -> MutexGuard<'static, Option<Drag>> {
    DRAG.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn leave_press_to_control(div: &mut RawDiv) {
    if any() {
        crate::modal::listen_mouse_down(div, std::ptr::dangling_mut::<u8>(), &CONTROL_VTBL);
    }
}

fn control_pressed() -> bool {
    CONTROL_PRESS.load(Ordering::Relaxed)
}

fn clear_control_press() {
    CONTROL_PRESS.store(false, Ordering::Relaxed);
}

#[derive(Clone, Copy)]
pub struct Chrome {
    pub drag_anywhere: bool,
    pub minimizable: bool,
    pub closable: bool,
    pub max_height: PanelHeight,
    pub width: PanelWidth,
    pub min_width: Option<f32>,
    pub max_width: Option<f32>,
}

impl Default for Chrome {
    fn default() -> Self {
        Self {
            drag_anywhere: false,
            minimizable: true,
            closable: true,
            max_height: PanelHeight::Standard,
            width: PanelWidth::Standard,
            min_width: None,
            max_width: None,
        }
    }
}

pub struct Look {
    pub at: (f32, f32),
    pub minimized: bool,
    pub chrome: Chrome,
    pub header: Option<Arc<HeaderExtra>>,
    pub on_close: Option<Arc<dyn Fn() + Send + Sync>>,
}

fn default_max_height() -> f32 {
    window_height().map_or(520.0, |height| height * 0.52)
}

pub fn open(id: u64, owner: &str, spec: PageModalSpec, look: Look) {
    panels().push(FloatingPanel {
        id,
        owner: owner.to_owned(),
        spec,
        at: look.at,
        minimized: look.minimized,
        chrome: look.chrome,
        header: look.header,
        on_close: look.on_close,
    });
    crate::modal::refresh_overlays();
}

fn with_panel<R>(id: u64, change: impl FnOnce(&mut FloatingPanel) -> R) -> Option<R> {
    let changed = panels().iter_mut().find(|panel| panel.id == id).map(change);
    if changed.is_some() {
        crate::modal::refresh_overlays();
    }
    changed
}

fn read_panel<R>(id: u64, read: impl FnOnce(&FloatingPanel) -> R) -> Option<R> {
    panels().iter().find(|panel| panel.id == id).map(read)
}

pub fn update(id: u64, spec: PageModalSpec) -> bool {
    with_panel(id, |panel| panel.spec = spec).is_some()
}

pub fn set_header(id: u64, header: Option<Arc<HeaderExtra>>) -> bool {
    with_panel(id, |panel| panel.header = header).is_some()
}

pub fn set_chrome(id: u64, chrome: Chrome) -> bool {
    with_panel(id, |panel| panel.chrome = chrome).is_some()
}

pub fn restyle(id: u64, chrome: Chrome, minimized: bool, at: Option<(f32, f32)>) -> bool {
    with_panel(id, |panel| {
        panel.chrome = chrome;
        panel.minimized = minimized;
        if let Some(at) = at.filter(|at| at.0.is_finite() && at.1.is_finite()) {
            panel.at = at;
        }
    })
    .is_some()
}

pub fn chrome(id: u64) -> Option<Chrome> {
    read_panel(id, |panel| panel.chrome)
}

pub fn set_minimized(id: u64, minimized: bool) -> bool {
    with_panel(id, |panel| panel.minimized = minimized).is_some()
}

pub fn move_to(id: u64, at: (f32, f32)) -> bool {
    at.0.is_finite() && at.1.is_finite() && with_panel(id, |panel| panel.at = at).is_some()
}

pub fn close(id: u64) -> bool {
    let mut panels = panels();
    let Some(at) = panels.iter().position(|panel| panel.id == id) else {
        return false;
    };
    let panel = panels.remove(at);
    drop(panels);
    drag().take_if(|drag| drag.panel == id);
    recycle(id, panel.owner.is_empty());
    crate::modal::refresh_overlays();
    true
}

fn recycle(id: u64, wasm: bool) {
    let header = crate::modal::page_outside_modal(id);
    let nodes: &[u64] = if wasm { &[id, header] } else { &[header] };
    crate::modal::recycle_fields((!wasm).then_some(id), nodes);
    for &page in nodes {
        crate::modal::recycle_sliders(page);
    }
    crate::modal::forget_selects(&[id, header]);
    crate::modal::forget_panel_actions(id);
}

pub fn close_owner(owner: &str) {
    let mut panels = panels();
    let gone: Vec<u64> = panels
        .iter()
        .filter(|panel| panel.owner == owner)
        .map(|panel| panel.id)
        .collect();
    panels.retain(|panel| panel.owner != owner);
    drop(panels);
    if !gone.is_empty() {
        drag().take_if(|drag| gone.contains(&drag.panel));
        for id in gone {
            recycle(id, owner.is_empty());
        }
        crate::modal::refresh_overlays();
    }
}

fn held_width(panel: &FloatingPanel) -> f32 {
    if panel.minimized {
        return MINIMIZED_WIDTH;
    }
    let drawn = match panel.chrome.width {
        PanelWidth::Standard => Some(WIDTH),
        PanelWidth::Fixed(px) => Some(px),
        PanelWidth::Fit => panel.chrome.min_width,
    };
    drawn
        .map_or(KEEP_VISIBLE, |px| bounded_width(&panel.chrome, px))
        .max(KEEP_VISIBLE)
}

fn bounded_width(chrome: &Chrome, px: f32) -> f32 {
    let px = chrome.min_width.map_or(px, |min| px.max(min));
    chrome.max_width.map_or(px, |max| px.min(max))
}

fn clamp(at: (f32, f32), panel: &FloatingPanel) -> (f32, f32) {
    let (width, height) = window_size().unwrap_or((f32::MAX, f32::MAX));
    let below = if panel.minimized {
        KEEP_VISIBLE
    } else {
        MIN_CARD
    };
    (
        at.0.max(0.0).min((width - held_width(panel)).max(0.0)),
        at.1.clamp(TITLEBAR, (height - below).max(TITLEBAR)),
    )
}

fn window_size() -> Option<(f32, f32)> {
    let asked = raven_ui_desktop::window_size();
    #[cfg(all(target_os = "linux", x86_desktop))]
    let asked = asked.or_else(crate::window_track::size);
    asked
}

fn window_height() -> Option<f32> {
    window_size().map(|(_, height)| height)
}

fn card_cap(panel: &Drawn) -> Option<f32> {
    window_height().map(|height| (height - panel.at.1).max(0.0))
}

fn body_cap(panel: &Drawn) -> f32 {
    match panel.chrome.max_height {
        PanelHeight::Fit => window_height().unwrap_or(f32::MAX),
        PanelHeight::Standard => default_max_height(),
        PanelHeight::Fixed(px) => px,
    }
}

fn body_width(panel: &Drawn) -> crate::modal::BodyWidth {
    let inner = |px: f32| (bounded_width(&panel.chrome, px) - PADDING - PADDING).max(1.0);
    match panel.chrome.width {
        PanelWidth::Standard => crate::modal::BodyWidth::Known(inner(WIDTH)),
        PanelWidth::Fixed(px) => crate::modal::BodyWidth::Known(inner(px)),
        PanelWidth::Fit => crate::modal::BodyWidth::Fitted(inner(WIDTH)),
    }
}

fn step_drag() -> bool {
    let mut drag = drag();
    let Some(live) = drag.as_ref() else {
        return false;
    };
    let pointer = raven_ui_desktop::pointer();
    let held = pointer.is_some_and(|at| at.primary_down);
    let (panel, from) = (live.panel, live.from);
    let to = pointer.map(|at| (from.0 + at.x - live.grab.0, from.1 + at.y - live.grab.1));
    if !held {
        *drag = None;
    }
    drop(drag);
    let mut panels = panels();
    let Some(found) = panels.iter_mut().find(|found| found.id == panel) else {
        drop(panels);
        *self::drag() = None;
        return false;
    };
    if let Some(to) = to {
        found.at = clamp(to, found);
    }
    if held {
        return true;
    }
    let at = found.at;
    drop(panels);
    if at != from {
        crate::modal::page_work(move || crate::js::ui::moved_floating_panel(panel, at.0, at.1));
    }
    false
}

pub fn dragging() -> bool {
    drag().is_some()
}

pub fn supported() -> bool {
    crate::modal::hooked() && crate::gpui::supports_accessories()
}

pub fn title(id: u64) -> Option<String> {
    read_panel(id, |panel| panel.spec.title.clone())
}

pub fn holds(id: u64) -> bool {
    read_panel(id, |_| ()).is_some()
}

pub fn cancel_drag() {
    *drag() = None;
}

fn begin_drag(panel: u64) {
    if crate::slider::sliding() {
        return;
    }
    if control_pressed() {
        return;
    }
    let Some(pointer) = raven_ui_desktop::pointer() else {
        return;
    };
    let mut held = panels();
    let Some(found) = held.iter_mut().find(|found| found.id == panel) else {
        return;
    };
    found.at = clamp(found.at, found);
    let from = found.at;
    drop(held);
    *drag() = Some(Drag {
        panel,
        grab: (pointer.x, pointer.y),
        from,
    });
    crate::modal::refresh_overlays();
}

fn toggle_minimized(panel: u64) {
    let mut panels = panels();
    let Some(found) = panels.iter_mut().find(|found| found.id == panel) else {
        return;
    };
    found.minimized = !found.minimized;
    let now = found.minimized;
    drop(panels);
    crate::modal::refresh_overlays();
    crate::modal::page_work(move || crate::js::ui::minimized_floating_panel(panel, now));
}

pub unsafe fn build(window: *mut c_void, app: *mut c_void) -> Option<RawDiv> {
    let dragging = step_drag();
    let drawn: Vec<Drawn> = panels()
        .iter()
        .map(|panel| {
            Drawn {
                id: panel.id,
                spec: panel.spec.clone(),
                at: clamp(panel.at, panel),
                minimized: panel.minimized,
                chrome: panel.chrome,
                header: panel.header.clone(),
            }
        })
        .collect();
    crate::modal::retain_panel_actions(&drawn.iter().map(|panel| panel.id).collect::<Vec<u64>>());
    if drawn.is_empty() {
        return None;
    }
    let mut stack = gpui::raw_div()?;
    gpui::style_div(&mut stack, |s| {
        s.set(s.at.position, POSITION_ABSOLUTE);
        s.lengths(&s.at.inset, gpui_px(0.0));
    });
    #[cfg(all(target_os = "linux", x86_desktop))]
    crate::window_track::track(&mut stack);
    for panel in drawn {
        crate::modal::begin_panel_actions(panel.id);
        if let Some(card) = unsafe { panel_card(&panel, window, app) }
            && let Some(frame) = place(card, panel.at)
        {
            stack = gpui::push_div(stack, frame);
        }
    }
    if dragging {
        crate::modal::schedule_next_frame(window, app);
    }
    Some(stack)
}

fn place(card: RawDiv, at: (f32, f32)) -> Option<RawDiv> {
    let mut frame = gpui::raw_div()?;
    gpui::style_div(&mut frame, |s| {
        s.set(s.at.position, POSITION_ABSOLUTE);
        s.length(s.at.inset[0], gpui_px(at.1.max(0.0)));
        s.length(s.at.inset[3], gpui_px(at.0.max(0.0)));
    });
    Some(gpui::push_div(frame, card))
}

unsafe fn panel_card(panel: &Drawn, window: *mut c_void, app: *mut c_void) -> Option<RawDiv> {
    let (id, minimized) = (panel.id, panel.minimized);
    let spec = &panel.spec;
    let pal = crate::mana_theme::raven_palette();
    let mut card = gpui::v_stack(if minimized { 0.0 } else { BODY_GAP })?;
    gpui::style_div(&mut card, |s| {
        s.float(s.at.flex_shrink, 0.0);
        if let Some(px) = card_cap(panel).filter(|_| !minimized) {
            s.length(s.at.max_size[1], gpui_px(px));
        }
        if minimized {
            s.length(s.at.min_size[0], gpui_px(MINIMIZED_WIDTH));
        } else {
            match panel.chrome.width {
                PanelWidth::Standard => s.length(s.at.size[0], gpui_px(WIDTH)),
                PanelWidth::Fixed(px) => s.length(s.at.size[0], gpui_px(px)),
                PanelWidth::Fit => (),
            }
            if let Some(px) = panel.chrome.min_width {
                s.length(s.at.min_size[0], gpui_px(px));
            }
            if let Some(px) = panel.chrome.max_width {
                s.length(s.at.max_size[0], gpui_px(px));
            }
        }
        s.lengths(
            &s.at.padding,
            gpui_px(if minimized { 8.0 } else { PADDING }),
        );
        s.lengths(&s.at.corner_radii, gpui_px(8.0));
        s.lengths(&s.at.border_widths, gpui_px(BORDER));
        s.hsla(
            s.at.border_color,
            crate::mana_theme::color_to_hsla(pal.border, Some(0.5)),
        );
        s.solid_background(crate::mana_theme::color_to_hsla(pal.bg_code, Some(0.98)));
    });
    crate::modal::swallow_presses(&mut card);
    let listening = if panel.chrome.drag_anywhere {
        crate::modal::listen_mouse_down(&mut card, id as *mut u8, &DRAG_VTBL)
    } else {
        true
    };
    if !(listening && crate::modal::listen_mouse_down(&mut card, id as *mut u8, &RAISE_VTBL)) {
        log::warn!("desktop panels: the card takes no presses, so it neither drags nor raises");
    }
    let muted = crate::mana_theme::color_to_argb(pal.text_muted);
    let title = crate::mana_theme::color_to_hsla(pal.text, None);
    let head = unsafe { header(panel, &spec.title, muted, title, window, app) }?;
    card = gpui::push_div(card, head);
    if !minimized {
        let page = crate::modal::page_outside_modal(id);
        let body =
            unsafe { crate::modal::draw_page_body(spec, page, body_width(panel), window, app)? };
        let mut body = crate::modal::scrollable(body, &body_id(id), body_cap(panel));
        gpui::style_div(&mut body, |s| {
            s.length(s.at.min_size[1], gpui_px(0.0));
            s.float(s.at.flex_shrink, 1.0);
        });
        card = gpui::push_div(card, body);
    }
    Some(card)
}

unsafe fn header(
    panel: &Drawn,
    title: &str,
    muted: u32,
    title_color: [f32; 4],
    window: *mut c_void,
    app: *mut c_void,
) -> Option<RawDiv> {
    let id = panel.id;
    let mut row = gpui::h_row(12.0, true)?;
    gpui::style_div(&mut row, |s| {
        s.set(s.at.align_items, ALIGN_CENTER);
        s.float(s.at.flex_shrink, 0.0);
    });
    let heading = gpui::text_line(title, title_color, 14.0, Some(600.0))?;
    row = gpui::push_div(row, heading);
    let mut controls = gpui::h_row(4.0, false)?;
    gpui::style_div(&mut controls, |s| s.set(s.at.align_items, ALIGN_CENTER));
    if let Some(extra) = &panel.header {
        let drawn = unsafe {
            crate::modal::draw_page_nodes(
                &extra.root,
                crate::modal::page_outside_modal(id),
                &extra.on_event,
                body_width(panel),
                window,
                app,
            )
        };
        if let Some(div) = drawn {
            controls = gpui::push_div(controls, div);
        }
    }
    if panel.chrome.minimizable {
        let glyph = if panel.minimized {
            "\u{25a1}"
        } else {
            "\u{2013}"
        };
        controls = gpui::push_div(controls, control(glyph, muted, id, &MINIMIZE_VTBL)?);
    }
    if panel.chrome.closable {
        controls = gpui::push_div(controls, control("\u{d7}", muted, id, &CLOSE_VTBL)?);
    }
    row = gpui::push_div(row, controls);
    crate::modal::listen_mouse_down(&mut row, id as *mut u8, &DRAG_VTBL).then_some(row)
}

fn control(glyph: &str, argb: u32, id: u64, vtbl: &'static RcFnVtbl) -> Option<RawDiv> {
    let mut div = gpui::raw_div()?;
    gpui::style_div(&mut div, |s| {
        s.length(s.at.font_size, gpui_px(16.0));
        s.length(s.at.line_height, gpui_px(HEADER_LINE));
        s.hsla(s.at.text_color, argb_to_hsla(argb));
        s.lengths(&[s.at.padding[1], s.at.padding[3]], gpui_px(4.0));
    });
    gpui::pointing(&mut div);
    let mut any = gpui::str_to_any(glyph)?;
    if !gpui::push_any(&mut div, &mut any) {
        return None;
    }
    crate::modal::listen_mouse_down(&mut div, id as *mut u8, vtbl).then_some(div)
}

static CONTROL_VTBL: RcFnVtbl = RcFnVtbl::zst(control_press as *const c_void);
static RAISE_VTBL: RcFnVtbl = RcFnVtbl::zst(raise_press as *const c_void);
static DRAG_VTBL: RcFnVtbl = RcFnVtbl::zst(drag_press as *const c_void);
static CLOSE_VTBL: RcFnVtbl = RcFnVtbl::zst(close_press as *const c_void);
static MINIMIZE_VTBL: RcFnVtbl = RcFnVtbl::zst(minimize_press as *const c_void);

unsafe fn control_press(
    _data: *const u8,
    _event: *mut u8,
    phase: u8,
    hitbox: *const c_void,
    window: *const c_void,
    _app: *mut u8,
) {
    let _ = std::panic::catch_unwind(|| {
        if phase == crate::modal::PHASE_CAPTURE {
            clear_control_press();
        } else if crate::modal::hovered(hitbox, window) {
            CONTROL_PRESS.store(true, Ordering::Relaxed);
        }
    });
}

unsafe fn drag_press(
    data: *const u8,
    _event: *mut u8,
    phase: u8,
    hitbox: *const c_void,
    window: *const c_void,
    _app: *mut u8,
) {
    let _ = std::panic::catch_unwind(|| {
        if phase == crate::modal::PHASE_CAPTURE {
            clear_control_press();
        } else if crate::modal::hovered(hitbox, window) {
            begin_drag(data as u64);
        }
    });
}

unsafe fn raise_press(
    data: *const u8,
    _event: *mut u8,
    phase: u8,
    hitbox: *const c_void,
    window: *const c_void,
    _app: *mut u8,
) {
    let _ = std::panic::catch_unwind(|| {
        if phase != crate::modal::PHASE_BUBBLE || !crate::modal::hovered(hitbox, window) {
            return;
        }
        let id = data as u64;
        let mut panels = panels();
        let Some(at) = panels.iter().position(|panel| panel.id == id) else {
            return;
        };
        if at + 1 == panels.len() {
            return;
        }
        let panel = panels.remove(at);
        panels.push(panel);
        drop(panels);
        crate::modal::refresh_overlays();
    });
}

unsafe fn close_press(
    data: *const u8,
    _event: *mut u8,
    phase: u8,
    hitbox: *const c_void,
    window: *const c_void,
    _app: *mut u8,
) {
    let _ = std::panic::catch_unwind(|| {
        if phase == crate::modal::PHASE_BUBBLE && crate::modal::hovered(hitbox, window) {
            let id = data as u64;
            let on_close = read_panel(id, |panel| panel.on_close.clone()).flatten();
            if !close(id) {
                return;
            }
            crate::modal::page_work(move || {
                if let Some(on_close) = on_close {
                    on_close();
                }
                crate::js::ui::closed_floating_panel(id);
            });
        }
    });
}

unsafe fn minimize_press(
    data: *const u8,
    _event: *mut u8,
    phase: u8,
    hitbox: *const c_void,
    window: *const c_void,
    _app: *mut u8,
) {
    let _ = std::panic::catch_unwind(|| {
        if phase == crate::modal::PHASE_BUBBLE && crate::modal::hovered(hitbox, window) {
            CONTROL_PRESS.store(true, Ordering::Relaxed);
            toggle_minimized(data as u64);
        }
    });
}
