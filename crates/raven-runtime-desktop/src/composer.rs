use std::sync::{
    Mutex, OnceLock, PoisonError,
    atomic::{AtomicU8, Ordering},
};

use raven_sigs::locate::{CodePatch, apply_all, composer::composer_gift};

#[cfg(any(x86_desktop, arm64_desktop))]
pub mod input;

static GIFT: OnceLock<CodePatch> = OnceLock::new();
static HIDERS: Mutex<usize> = Mutex::new(0);

pub fn install(ix: &crate::located::LazyIndex<'_>) {
    match crate::located::get("composer::composer_gift", || composer_gift(ix)) {
        Ok(patch) => {
            let _ = GIFT.set(patch);
        }
        Err(err) => log::warn!("composer gift: {err}, the gift button stays"),
    }
}

pub fn hide_gift(hide: bool) -> bool {
    let (Some(patch), Some(state)) = (GIFT.get(), raven_runtime::state()) else {
        return false;
    };
    let mut hiders = HIDERS.lock().unwrap_or_else(PoisonError::into_inner);
    let next = if hide {
        *hiders + 1
    } else {
        hiders.saturating_sub(1)
    };
    if (*hiders > 0) != (next > 0) {
        let written = unsafe { apply_all(&state.image, std::slice::from_ref(patch), hide) };
        if let Err(err) = written {
            log::error!("composer gift: {err}");
            return false;
        }
    }
    *hiders = next;
    true
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Row {
    Nitro,
    Shop,
    Quests,
}

impl Row {
    const ALL: [Self; 3] = [Self::Nitro, Self::Shop, Self::Quests];

    pub fn named(name: &str) -> Option<Self> {
        match name {
            "dm.nitro" => Some(Self::Nitro),
            "dm.shop" => Some(Self::Shop),
            "dm.quests" => Some(Self::Quests),
            _ => None,
        }
    }

    const fn ids(self) -> &'static [&'static [u8]] {
        match self {
            Self::Nitro => &[b"dm-nitro-row"],
            Self::Shop => &[b"dm-shop-row", b"dm-shop-row-item"],
            Self::Quests => &[b"dm-quests"],
        }
    }

    const fn bit(self) -> u8 {
        1 << self as u8
    }
}

static HIDDEN_ROWS: AtomicU8 = AtomicU8::new(0);

pub fn hide_rows(rows: impl Iterator<Item = Row>) {
    let bits = rows.fold(0, |bits, row| bits | row.bit());
    if HIDDEN_ROWS.swap(bits, Ordering::AcqRel) != bits {
        crate::accessories::invalidate_discord_windows();
    }
}

fn row_hidden(id: &[u8]) -> bool {
    let bits = HIDDEN_ROWS.load(Ordering::Acquire);
    bits != 0
        && Row::ALL
            .into_iter()
            .any(|row| bits & row.bit() != 0 && row.ids().contains(&id))
}

pub mod buttons {
    use std::{
        cell::Cell,
        ffi::c_void,
        panic::{self, AssertUnwindSafe},
        ptr,
        sync::{
            Mutex, OnceLock, PoisonError,
            atomic::{AtomicBool, Ordering},
            mpsc,
        },
    };

    use raven_hook::image::Image;
    use raven_sigs::locate::{
        clickable,
        clickable::IdArg,
        composer,
        user_panel::{self, AccountActions},
    };

    use crate::{
        accessories, gpui,
        gpui::{
            BtnSize, BtnVariant, ElementIdBuf, RawAnyElement, RawDiv, RcFnVtbl, W_FULL,
            build_raw_button, flex, gpui_px, gpui_rems, h_row, push_any, push_div, push_raw_button,
            raw_div, str_to_any, style_div, svg_any, write_any,
        },
        js, modal,
    };
    use raven_runtime::wasm::{OWNED, imports};

    pub struct Button {
        pub id: u64,
        pub label: String,
        pub tint: Option<u32>,
        pub background: Option<u32>,
        pub icon: Option<&'static str>,
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    pub enum Place {
        Composer,
        Account,
    }

    static BUTTONS: Mutex<Vec<Button>> = Mutex::new(Vec::new());
    static ACCOUNT: Mutex<Vec<Button>> = Mutex::new(Vec::new());

    fn list(place: Place) -> &'static Mutex<Vec<Button>> {
        match place {
            Place::Composer => &BUTTONS,
            Place::Account => &ACCOUNT,
        }
    }

    type RenderFn = unsafe extern "C" fn(usize, usize, usize, usize, usize) -> RawAnyElement;

    static ORIG: OnceLock<RenderFn> = OnceLock::new();

    pub fn set(place: Place, button: Button) {
        let mut buttons = list(place).lock().unwrap_or_else(PoisonError::into_inner);
        match buttons.iter_mut().find(|known| known.id == button.id) {
            Some(known) => *known = button,
            None => buttons.push(button),
        }
        drop(buttons);
        match place {
            Place::Composer => invalidate_composers(),
            Place::Account => accessories::invalidate_discord_windows(),
        }
    }

    pub fn hooked() -> bool {
        ORIG.get().is_some()
    }

    pub fn account_hooked() -> bool {
        ACCOUNT_NODE_HOOKED.load(Ordering::Acquire)
            || (ACCOUNT_DIV_ID.load(Ordering::Acquire)
                && ORIG_ID.get().is_some()
                && crate::user_panel::hooked())
    }

    pub fn remove(ids: &[u64]) {
        let [composer_changed, account_changed] = [Place::Composer, Place::Account].map(|place| {
            let mut buttons = list(place).lock().unwrap_or_else(PoisonError::into_inner);
            let before = buttons.len();
            buttons.retain(|button| !ids.contains(&button.id));
            buttons.len() != before
        });
        if account_changed {
            accessories::invalidate_discord_windows();
        } else if composer_changed {
            invalidate_composers();
        }
    }

    pub(super) fn invalidate_composers() {
        accessories::invalidate_discord_windows();
    }

    pub fn install(image: &Image<'static>, ix: &crate::located::LazyIndex<'_>) {
        let func = match crate::located::get("composer::composer_buttons", || {
            composer::composer_buttons(ix)
        }) {
            Ok(func) => func,
            Err(err) => {
                log::warn!("composer buttons: {err}, plugin buttons stay off");
                return;
            }
        };
        let Some(orig) = (unsafe {
            crate::hook::<RenderFn>(
                image,
                func,
                detour as *const () as usize,
                "composer buttons: hook failed",
            )
        }) else {
            return;
        };
        let _ = ORIG.set(orig);
        log::info!("composer buttons: hooked the button row @ {func:#x}");
        let emoji = crate::located::get("composer::composer_emoji", || {
            composer::composer_emoji(ix, func)
        });
        match emoji {
            Ok(Some(emoji)) => install_emoji(image, emoji),
            Ok(None) => {}
            Err(err) => log::warn!("composer buttons: {err}, plugin buttons stay off"),
        }
        install_ids(image);
        install_account(image, ix);
        #[cfg(any(x86_desktop, arm64_desktop))]
        if ids_hooked() {
            super::input::install(image, ix);
        }
        install_tooltips(ix);
    }

    type ChildNodeFn = unsafe extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void;
    type NodeNewFn = unsafe extern "C" fn() -> *mut c_void;
    type NodeComponentFn = unsafe extern "C" fn(
        *mut u8,
        *const u8,
        usize,
        *mut gpui::RcInner,
        *const RcFnVtbl,
        *mut c_void,
    ) -> *mut u8;
    type NodePushFn = unsafe extern "C" fn(*mut c_void, *mut u8) -> *mut c_void;

    struct AccountNodeFns {
        node_new: NodeNewFn,
        component: NodeComponentFn,
        push: NodePushFn,
    }

    const ACCOUNT_NODE_CAP: usize = 0x400;
    const ACCOUNT_NODE_KEY: &str = "raven-account-actions";

    static ACCOUNT_DIV_ID: AtomicBool = AtomicBool::new(false);
    static ACCOUNT_NODE_HOOKED: AtomicBool = AtomicBool::new(false);
    static ACCOUNT_NODE_FNS: OnceLock<AccountNodeFns> = OnceLock::new();
    static ORIG_ACCOUNT_CHILD: OnceLock<ChildNodeFn> = OnceLock::new();

    #[cfg(arm64_desktop)]
    type PairFn =
        unsafe extern "C" fn(usize, usize, usize, usize, usize, usize, usize, usize) -> *mut c_void;

    #[cfg(arm64_desktop)]
    static ORIG_ACCOUNT_PAIR: OnceLock<PairFn> = OnceLock::new();

    #[cfg(arm64_desktop)]
    thread_local! {
       static LAST_INPUT_PAIR: Cell<usize> = const { Cell::new(0) };
    }

    fn install_account(image: &Image<'static>, ix: &crate::located::LazyIndex<'_>) {
        let found = match crate::located::get("user_panel::account_actions", || {
            user_panel::account_actions(ix)
        }) {
            Ok(found) => found,
            Err(err) => {
                log::warn!("account buttons: {err}, account row buttons stay off");
                return;
            }
        };
        let AccountActions::Node {
            pair,
            append,
            child_node,
            component,
        } = found
        else {
            ACCOUNT_DIV_ID.store(true, Ordering::Release);
            return;
        };
        let ctor = match crate::sret_wrap(component.component) {
            Ok(ctor) => ctor,
            Err(err) => {
                log::warn!("account buttons: {err}, account row buttons stay off");
                return;
            }
        };
        let fns = unsafe {
            AccountNodeFns {
                node_new: std::mem::transmute::<usize, NodeNewFn>(component.node_new),
                component: std::mem::transmute::<usize, NodeComponentFn>(ctor),
                push: std::mem::transmute::<usize, NodePushFn>(component.push),
            }
        };
        let _ = ACCOUNT_NODE_FNS.set(fns);

        #[cfg(not(arm64_desktop))]
        {
            let _ = (pair, child_node);
            if let Some(orig) = unsafe {
                crate::hook_call::<ChildNodeFn>(
                    image,
                    append,
                    account_append_detour as *const () as usize,
                    "account buttons: append hook failed",
                )
            } {
                let _ = ORIG_ACCOUNT_CHILD.set(orig);
                ACCOUNT_NODE_HOOKED.store(true, Ordering::Release);
                log::info!("account buttons: hooked actions row append @ {append:#x}");
            }
        }

        #[cfg(arm64_desktop)]
        {
            let _ = append;
            let Some(orig_pair) = (unsafe {
                crate::hook::<PairFn>(
                    image,
                    pair,
                    account_pair_detour as *const () as usize,
                    "account buttons: pair hook failed",
                )
            }) else {
                return;
            };
            let _ = ORIG_ACCOUNT_PAIR.set(orig_pair);
            if child_node == crate::headers::arm64::child_node_addr() {
                ACCOUNT_NODE_HOOKED.store(true, Ordering::Release);
                log::info!("account buttons: hooked pair @ {pair:#x} (sharing header child_node)");
            } else if let Some(orig_child) = unsafe {
                crate::hook::<ChildNodeFn>(
                    image,
                    child_node,
                    arm64_account_child_detour as *const () as usize,
                    "account buttons: child_node hook failed",
                )
            } {
                let _ = ORIG_ACCOUNT_CHILD.set(orig_child);
                ACCOUNT_NODE_HOOKED.store(true, Ordering::Release);
                log::info!(
                    "account buttons: hooked pair @ {pair:#x} and child_node @ {child_node:#x}"
                );
            }
        }
    }

    #[cfg(not(arm64_desktop))]
    unsafe extern "C" fn account_append_detour(
        row: *mut c_void,
        input_pair: *mut c_void,
    ) -> *mut c_void {
        let orig = *ORIG_ACCOUNT_CHILD.wait();
        let row = push_account_node(row);
        unsafe { orig(row, input_pair) }
    }

    #[cfg(arm64_desktop)]
    #[allow(clippy::too_many_arguments)]
    unsafe extern "C" fn account_pair_detour(
        a0: usize,
        a1: usize,
        a2: usize,
        a3: usize,
        a4: usize,
        a5: usize,
        a6: usize,
        a7: usize,
    ) -> *mut c_void {
        let orig = *ORIG_ACCOUNT_PAIR.wait();
        let ret = unsafe { orig(a0, a1, a2, a3, a4, a5, a6, a7) };
        if a0 & 1 == 0 && !ret.is_null() {
            LAST_INPUT_PAIR.set(ret as usize);
        }
        ret
    }

    #[cfg(arm64_desktop)]
    unsafe extern "C" fn arm64_account_child_detour(
        node: *mut c_void,
        child: *mut c_void,
    ) -> *mut c_void {
        let orig = *ORIG_ACCOUNT_CHILD.wait();
        let node = arm64_before_child_node(node, child);
        unsafe { orig(node, child) }
    }

    #[cfg(arm64_desktop)]
    pub fn arm64_before_child_node(node: *mut c_void, child: *mut c_void) -> *mut c_void {
        let last = LAST_INPUT_PAIR.get();
        if last != 0 && child as usize == last {
            LAST_INPUT_PAIR.set(0);
            return push_account_node(node);
        }
        node
    }

    fn push_account_node(node: *mut c_void) -> *mut c_void {
        if node.is_null() || !gpui::located() {
            return node;
        }
        let empty = ACCOUNT
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_empty();
        if empty {
            return node;
        }
        let Some(fns) = ACCOUNT_NODE_FNS.get() else {
            return node;
        };
        let Some(rc) = gpui::alloc_rc_u64(1) else {
            return node;
        };
        let mut element = gpui::Scratch::<ACCOUNT_NODE_CAP>::zeroed();
        unsafe {
            let fallback = (fns.node_new)();
            (fns.component)(
                element.as_mut_ptr(),
                ACCOUNT_NODE_KEY.as_ptr(),
                ACCOUNT_NODE_KEY.len(),
                rc,
                &raw const ACCOUNT_NODE_VTBL,
                fallback,
            );
            (fns.push)(node, element.as_mut_ptr())
        }
    }

    static ACCOUNT_NODE_VTBL: RcFnVtbl = RcFnVtbl {
        drop_in_place: noop_drop as *const c_void,
        ..RcFnVtbl::for_u64(call_account_node as *const c_void)
    };

    fn render_account_element(app: usize) -> Option<RawAnyElement> {
        let element = panic::catch_unwind(AssertUnwindSafe(|| {
            gpui::with_app(ptr::with_exposed_provenance_mut(app), || {
                let row = build_account_row(false)?;
                gpui::div_any(row)
            })
        }))
        .ok()
        .flatten();
        element.or_else(|| gpui::div_any(raw_div()?))
    }

    #[cfg(not(arm64_desktop))]
    unsafe extern "C" fn call_account_node(
        out: *mut RawAnyElement,
        _data: *const u64,
        _window: usize,
        app: usize,
    ) -> *mut RawAnyElement {
        if let Some(element) = render_account_element(app) {
            unsafe { out.write(element) };
        }
        out
    }

    #[cfg(arm64_desktop)]
    unsafe extern "C" fn call_account_node(
        _data: *const u64,
        _window: usize,
        app: usize,
    ) -> RawAnyElement {
        render_account_element(app).unwrap_or_else(RawAnyElement::zeroed)
    }

    static ORIG_EMOJI: OnceLock<RenderFn> = OnceLock::new();

    fn install_emoji(image: &Image<'static>, func: usize) {
        if let Some(orig) = unsafe {
            crate::hook::<RenderFn>(
                image,
                func,
                emoji_detour as *const () as usize,
                "composer buttons: emoji button hook failed",
            )
        } {
            let _ = ORIG_EMOJI.set(orig);
            log::info!("composer buttons: hooked the emoji button @ {func:#x}");
        }
    }

    unsafe extern "C" fn emoji_detour(
        a0: usize,
        a1: usize,
        a2: usize,
        a3: usize,
        a4: usize,
    ) -> RawAnyElement {
        let orig = *ORIG_EMOJI
            .get()
            .expect("the detour only runs once ORIG_EMOJI is set");
        let in_bar = IN_BAR.replace(true);
        let out = unsafe { orig(a0, a1, a2, a3, a4) };
        IN_BAR.set(in_bar);
        out
    }

    type DivIdFn = unsafe extern "C" fn(*mut RawDiv, *mut RawDiv, *const u8, usize) -> *mut RawDiv;

    static ORIG_ID: OnceLock<DivIdFn> = OnceLock::new();

    thread_local! {
       static IN_BAR: Cell<bool> = const { Cell::new(false) };
    }

    const ANCHOR: &[u8] = b"emoji-tooltip";
    const ACCOUNT_ANCHOR: &[u8] = b"account-input-pair";
    const ACCOUNT_PAD_REMS: f32 = 0.375;
    const ACCOUNT_GAP_REMS: f32 = 0.5;
    pub const ICON_REMS: f32 = 1.25;
    const GAP_REMS: f32 = 1.25;
    const EMOJI_GAP_REMS: f32 = 0.875;
    const LEAD_REMS: f32 = 0.375;
    const CURSOR_POINTING_HAND: u8 = 5;

    fn install_ids(image: &Image<'static>) {
        let addr = crate::modal::DIV_ID.load(Ordering::Acquire);
        if addr == 0 {
            return;
        }
        if let Some(orig) = unsafe {
            crate::hook_sret::<DivIdFn>(
                image,
                addr,
                id_detour as *const () as usize,
                "composer buttons: Div::id hook failed",
            )
        } {
            let _ = ORIG_ID.set(orig);
        }
    }

    unsafe extern "C" fn id_detour(
        out: *mut RawDiv,
        div: *mut RawDiv,
        id: *const u8,
        len: usize,
    ) -> *mut RawDiv {
        const DISPLAY_NONE: u8 = 3;
        let orig = *ORIG_ID
            .get()
            .expect("the detour only runs once ORIG_ID is set");
        let out = unsafe { orig(out, div, id, len) };
        if out.is_null() || id.is_null() {
            return out;
        }
        let id = unsafe { std::slice::from_raw_parts(id, len) };
        if super::row_hidden(id) {
            style_div(unsafe { &mut *out }, |s| s.set(s.at.display, DISPLAY_NONE));
        }
        let in_bar = IN_BAR.get();
        let in_panel = crate::user_panel::inside();
        #[cfg(any(x86_desktop, arm64_desktop))]
        let in_box = in_bar || super::input::in_field();
        #[cfg(any(x86_desktop, arm64_desktop))]
        if in_box && id == b"composer-field" {
            super::input::FIELD_DRAWN.set(true);
        }
        #[cfg(any(x86_desktop, target_os = "macos"))]
        if in_box && id == b"autocomplete-listbox" {
            super::input::LIST_DRAWN.set(true);
        }
        if in_bar && id == ANCHOR {
            let _ = panic::catch_unwind(AssertUnwindSafe(|| join(out)));
        } else if in_panel && crate::user_panel::is_anchor(id) {
            crate::user_panel::join(out);
        } else if in_panel && id == ACCOUNT_ANCHOR {
            let _ = panic::catch_unwind(AssertUnwindSafe(|| join_account(out)));
        }
        out
    }

    pub fn ids_hooked() -> bool {
        ORIG_ID.get().is_some()
    }

    fn join(wrapper: *mut RawDiv) {
        const ALIGN_CENTER: u8 = 4;
        let buttons = BUTTONS.lock().unwrap_or_else(PoisonError::into_inner);
        if buttons.is_empty() {
            return;
        }
        let div = unsafe { ptr::read(wrapper) };
        let Some(mut div) = flex(div) else {
            return;
        };
        style_div(&mut div, |s| {
            s.lengths(&s.at.gap, gpui_rems(EMOJI_GAP_REMS));
            s.set(s.at.align_items, ALIGN_CENTER);
        });
        let Some(mut ours) = h_row(0.0, false) else {
            return;
        };
        style_div(&mut ours, |s| {
            s.lengths(&s.at.gap, gpui_rems(GAP_REMS));
            s.length(s.at.padding[3], gpui_rems(LEAD_REMS));
        });
        for button in buttons.iter() {
            if let Some(cell) = icon_button(button, 0.0) {
                ours = push_cell(ours, cell, button, "raven-composer");
            }
        }
        drop(buttons);
        div = push_div(div, ours);
        unsafe { ptr::write(wrapper, div) };
        crate::health::slot_drawn(raven_runtime::MountSlot::ComposerActions);
    }

    fn build_account_row(pad_right: bool) -> Option<RawDiv> {
        const ALIGN_CENTER: u8 = 4;
        let buttons = ACCOUNT.lock().unwrap_or_else(PoisonError::into_inner);
        if buttons.is_empty() {
            return None;
        }
        let mut ours = h_row(0.0, false)?;
        style_div(&mut ours, |s| {
            s.lengths(&s.at.gap, gpui_rems(ACCOUNT_GAP_REMS));
            s.set(s.at.align_items, ALIGN_CENTER);
            if pad_right {
                s.length(s.at.padding[1], gpui_rems(ACCOUNT_GAP_REMS));
            }
        });
        for button in buttons.iter() {
            if let Some(cell) = icon_button(button, ACCOUNT_PAD_REMS) {
                ours = push_cell(ours, cell, button, "raven-account");
            }
        }
        drop(buttons);
        crate::health::slot_drawn(raven_runtime::MountSlot::AccountActions);
        Some(ours)
    }

    fn join_account(pair: *mut RawDiv) {
        let Some(ours) = build_account_row(true) else {
            return;
        };
        let div = unsafe { ptr::read(pair) };
        unsafe { ptr::write(pair, push_div(div, ours)) };
    }

    fn push_cell(mut row: RawDiv, cell: RawDiv, button: &Button, prefix: &str) -> RawDiv {
        match CLICKABLE.get() {
            Some(found) => {
                push_any(&mut row, &mut tooltipped(cell, button, found, prefix));
                row
            }
            None => push_div(row, cell),
        }
    }

    static CLICKABLE: OnceLock<clickable::Clickable> = OnceLock::new();
    const CLICKABLE_CAP: usize = 0x400;
    const TOOLTIP_ABOVE: u8 = 0;

    fn install_tooltips(ix: &crate::located::LazyIndex<'_>) {
        let found = crate::located::get("clickable::clickable", || clickable::clickable(ix))
            .and_then(callable)
            .and_then(|found| {
                let div = gpui::layout().map(|layout| layout.div.size);
                let id_fits = match found.id {
                    IdArg::Str => true,
                    IdArg::Element(id) => {
                        id.name + size_of::<gpui::SharedString>() <= size_of::<ElementIdBuf>()
                    }
                };
                if !id_fits {
                    return Err(format!(
                        "Clickable takes an ElementId laid out as {:x?}",
                        found.id
                    ));
                }
                if found.size > CLICKABLE_CAP
                    || found.inner + found.inner_size > found.size
                    || div != Some(found.inner_size)
                {
                    return Err(format!(
                        "Clickable is {:#x} bytes with a {:#x}-byte Div, not {div:x?}",
                        found.size, found.inner_size
                    ));
                }
                Ok(found)
            });
        match found {
            Ok(found) => {
                let _ = CLICKABLE.set(found);
            }
            Err(err) => log::warn!("composer buttons: {err}, buttons have no tooltips"),
        }
    }

    fn callable(found: clickable::Clickable) -> Result<clickable::Clickable, String> {
        if crate::X86_CODE {
            return Ok(found);
        }
        let thunk = |func: usize| {
            raven_hook::image::sret_caller(func)
                .ok_or_else(|| format!("no memory for a Clickable thunk to {func:#x}"))
        };
        Ok(clickable::Clickable {
            new: thunk(found.new)?,
            into_any: thunk(found.into_any)?,
            ..found
        })
    }

    fn tooltipped(
        cell: RawDiv,
        button: &Button,
        found: &clickable::Clickable,
        prefix: &str,
    ) -> RawAnyElement {
        type NewFn =
            unsafe extern "C" fn(*mut u8, *const u8, usize, *mut gpui::SharedString) -> *mut u8;
        type NewByIdFn =
            unsafe extern "C" fn(*mut u8, *mut ElementIdBuf, *mut gpui::SharedString) -> *mut u8;
        type IntoAnyFn = unsafe extern "C" fn(*mut RawAnyElement, *mut u8) -> *mut RawAnyElement;
        let mut inner = std::mem::MaybeUninit::<RawAnyElement>::uninit();
        write_any(cell, inner.as_mut_ptr());
        let id = gpui::intern_str(&format!("{prefix}-{}", button.id));
        let mut label = gpui::SharedString::from_str(&button.label);
        let mut built = gpui::Scratch::<CLICKABLE_CAP>::zeroed();
        let mut out = std::mem::MaybeUninit::<RawAnyElement>::uninit();
        unsafe {
            let mut inner = inner.assume_init();
            let into_any = std::mem::transmute::<usize, IntoAnyFn>(found.into_any);
            match found.id {
                IdArg::Str => {
                    let new = std::mem::transmute::<usize, NewFn>(found.new);
                    new(built.as_mut_ptr(), id.as_ptr(), id.len(), &raw mut label);
                }
                IdArg::Element(layout) => {
                    let new = std::mem::transmute::<usize, NewByIdFn>(found.new);
                    let mut element = ElementIdBuf::zeroed();
                    element.put(layout.tag_at, layout.tag);
                    element.put(layout.key, 0u64);
                    element.put(layout.name, gpui::SharedString::from_static(id));
                    new(built.as_mut_ptr(), &raw mut element, &raw mut label);
                }
            }
            let at = built.as_mut_ptr().add(found.inner);
            let mut div = RawDiv::zeroed();
            ptr::copy_nonoverlapping(at, div.as_mut_ptr(), found.inner_size);
            push_any(&mut div, &mut inner);
            ptr::copy_nonoverlapping(div.as_mut_ptr(), at, found.inner_size);
            built.put(found.tooltip, TOOLTIP_ABOVE);
            into_any(out.as_mut_ptr(), built.as_mut_ptr());
            out.assume_init()
        }
    }
    pub fn element(button: &Button) -> Option<RawAnyElement> {
        let cell = icon_button(button, 0.0)?;
        match CLICKABLE.get() {
            Some(found) => Some(tooltipped(cell, button, found, "raven-gif")),
            None => gpui::div_any(cell),
        }
    }

    fn icon_button(button: &Button, pad_rems: f32) -> Option<RawDiv> {
        let color = button.tint.map_or_else(
            || crate::mana_theme::color_to_hsla(crate::mana_theme::raven_palette().icon, None),
            gpui::argb_to_hsla,
        );
        let mut cell = h_row(0.0, false)?;
        style_div(&mut cell, |s| {
            s.set(s.at.mouse_cursor, CURSOR_POINTING_HAND);
            if pad_rems > 0.0 {
                s.lengths(&s.at.padding, gpui_rems(pad_rems));
            }
            if let Some(background) = button.background {
                s.solid_background(gpui::argb_to_hsla(background));
                s.lengths(&s.at.corner_radii, gpui_rems(0.5));
            }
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
                let id = data as u64;
                #[cfg(any(x86_desktop, target_os = "macos"))]
                if crate::gif_picker::holds(id) {
                    crate::gpui_shortcuts::press_after_input(b"g");
                }
                let _ = worker().send(id);
            }
        });
    }

    unsafe extern "C" fn detour(
        a0: usize,
        a1: usize,
        a2: usize,
        a3: usize,
        a4: usize,
    ) -> RawAnyElement {
        let orig = *ORIG.get().expect("the detour only runs once ORIG is set");
        let in_bar = IN_BAR.replace(true);
        #[cfg(any(x86_desktop, arm64_desktop))]
        let previous_field = super::input::FIELD_DRAWN.replace(false);
        #[cfg(any(x86_desktop, target_os = "macos"))]
        let previous_list = super::input::LIST_DRAWN.replace(false);
        #[cfg(any(x86_desktop, target_os = "macos"))]
        unsafe {
            observe_app([a0, a1, a2, a3, a4]);
        }
        let mut out = unsafe { orig(a0, a1, a2, a3, a4) };
        IN_BAR.set(in_bar);
        #[cfg(any(x86_desktop, arm64_desktop))]
        if super::input::FIELD_DRAWN.replace(previous_field) && super::input::bar_draws_field() {
            unsafe { super::input::apply(a0, a1, a3, a4) };
        }
        #[cfg(any(x86_desktop, target_os = "macos"))]
        super::input::LIST_DRAWN.set(previous_list);
        let _ = panic::catch_unwind(AssertUnwindSafe(|| decorate(&raw mut out)));
        out
    }

    #[cfg(any(x86_desktop, target_os = "macos"))]
    unsafe fn observe_app(args: [usize; 5]) {
        let Some(&cx) = crate::redraw::composer_window()
            .and_then(|slot| args.get(slot + 1))
            .filter(|&&cx| cx != 0)
        else {
            return;
        };
        unsafe {
            crate::redraw::observe_app(ptr::with_exposed_provenance::<*mut c_void>(cx).read());
        }
    }

    fn decorate(sret: *mut RawAnyElement) {
        if ORIG_ID.get().is_some() {
            return;
        }
        let buttons = BUTTONS.lock().unwrap_or_else(PoisonError::into_inner);
        if buttons.is_empty() {
            return;
        }
        let Some(mut row) = h_row(4.0, false) else {
            return;
        };
        for button in buttons.iter() {
            let variant = if button.tint.is_some() {
                BtnVariant::Primary
            } else {
                BtnVariant::Secondary
            };
            let id = format!("raven-composer-{}", button.id);
            if let Some(built) = build_raw_button(
                &id,
                &button.label,
                variant,
                BtnSize::Small,
                &raw const PRESS_VTBL,
                button.id,
            ) {
                row = push_raw_button(row, built);
            }
        }
        drop(buttons);
        let Some(mut bar) = raw_div() else {
            return;
        };
        style_div(&mut row, |style| style.length(style.at.size[0], W_FULL));
        style_div(&mut bar, |style| {
            style.length(style.at.size[0], W_FULL);
            style.length(style.at.min_size[0], gpui_px(0.0));
            style.float(style.at.flex_shrink, 1.0);
        });
        let mut orig = unsafe { ptr::read(sret) };
        if !push_any(&mut bar, &mut orig) {
            unsafe { ptr::write(sret, orig) };
            return;
        }
        write_any(push_div(row, bar), sret);
        crate::health::slot_drawn(raven_runtime::MountSlot::ComposerActions);
    }

    static PRESS_VTBL: RcFnVtbl = RcFnVtbl {
        drop_in_place: ptr::null(),
        size: size_of::<u64>(),
        align: align_of::<u64>(),
        call_once: press as *const c_void,
        call_mut: press as *const c_void,
        call: press as *const c_void,
        extra: ptr::null(),
    };

    unsafe extern "C" fn press(
        id: *const u64,
        _event: *const c_void,
        _window: *mut c_void,
        _app: *mut c_void,
    ) {
        if id.is_null() {
            return;
        }
        let id = unsafe { *id };
        let _ = worker().send(id);
    }

    fn worker() -> &'static mpsc::Sender<u64> {
        static WORKER: OnceLock<mpsc::Sender<u64>> = OnceLock::new();
        WORKER.get_or_init(|| {
            let (tx, rx) = mpsc::channel::<u64>();
            let _ = std::thread::Builder::new()
                .name("raven-composer".to_owned())
                .spawn(move || {
                    while let Ok(id) = rx.recv() {
                        if id & OWNED != 0 {
                            imports::pressed(id);
                        } else if let Some(engine) = raven_runtime::engine() {
                            js::ui::press_composer_button(&engine, id);
                        }
                    }
                });
            tx
        })
    }
}
