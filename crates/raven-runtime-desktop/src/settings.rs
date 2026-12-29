use std::{
    cell::Cell,
    ffi::{CStr, c_void},
    ptr,
    sync::{
        OnceLock,
        atomic::{AtomicBool, AtomicU8, AtomicU16, AtomicUsize, Ordering},
    },
};

use raven_hook::image::Image;
use raven_sigs::{
    Found,
    index::Isa,
    locate::{settings as locate, vec_push::VecPush},
};

use crate::gpui::{self, RawAnyElement, RcFnVtbl, Scratch, SharedString, Tab, VecPusher};

static PHOENIX_PAGE: AtomicU8 = AtomicU8::new(0);

fn phoenix_page() -> u8 {
    PHOENIX_PAGE.load(Ordering::Acquire)
}

const MAX_ENTRY: usize = 0x200;
const MAX_CLOSURE: usize = 0x40;

const SECTION_KEY: &CStr = c"RAVEN_SETTINGS_SECTION";
const SECTION_TEXT: &CStr = c"Raven Settings";

type RenderFn = unsafe extern "C" fn(
    sret: *mut RawAnyElement,
    host_state: *mut c_void,
    host_data: *mut c_void,
    host_vtable: *const c_void,
    window: *mut c_void,
    cx: *mut c_void,
) -> *mut RawAnyElement;

type PackedRenderFn = unsafe extern "C" fn(
    sret: *mut RawAnyElement,
    span: u32,
    args: *const PackedArgs,
) -> *mut RawAnyElement;

#[repr(C)]
struct PackedArgs {
    host_state: *mut c_void,
    host_data: *mut c_void,
    host_vtable: *const c_void,
    window: *mut c_void,
    cx: *mut c_void,
}

#[derive(Clone, Copy)]
enum OrigSection {
    Direct(RenderFn),
    Packed(PackedRenderFn),
}

type SidebarFn = unsafe extern "C" fn(
    sret: *mut RawAnyElement,
    host_state: *mut c_void,
    host_data: *mut c_void,
    window: *mut c_void,
    cx: *mut c_void,
) -> *mut RawAnyElement;

const SIDEBAR_ARGS: usize = 5;

type PageChangedFn = unsafe extern "C" fn(*mut c_void, *mut c_void) -> usize;

type SetterFn = unsafe extern "C" fn(state: *mut c_void, page: u8, cx: *mut c_void);

type SelectFn = unsafe extern "C" fn(*mut c_void, usize, *mut c_void, usize) -> usize;

type SelectedFn = unsafe extern "C" fn(u8) -> u8;

type NameFn = unsafe extern "C" fn(sret: *mut c_void, page: u8) -> *mut c_void;

type TranslateFn = unsafe extern "C" fn(
    sret: *mut c_void,
    key: *const u8,
    key_len: usize,
    hash: u64,
    default: *const Untranslated,
) -> *mut c_void;

#[repr(C)]
struct Untranslated {
    text: *const u8,
    len: usize,
    one: usize,
    zero: usize,
}

type HeaderFn = unsafe extern "C" fn(*mut c_void, usize, usize, usize, usize) -> *mut c_void;

struct Title {
    name: NameFn,
    translate: TranslateFn,
}

const UNTITLED: u16 = 0x100;

const NO_PAGE: u8 = u8::MAX;

struct SelectedCall {
    at: usize,
    call: u32,
    rewritten: AtomicBool,
}

impl SelectedCall {
    const UNSELECTED: u32 = 0x5280_0000 | ((NO_PAGE as u32) << 5);

    fn show(&self, open: bool) {
        if self.rewritten.swap(open, Ordering::AcqRel) == open {
            return;
        }
        let Some(state) = raven_runtime::state() else {
            return;
        };
        let word = if open { Self::UNSELECTED } else { self.call };
        if let Err(err) = unsafe { state.image.write_code(self.at, &word.to_le_bytes()) } {
            log::warn!("desktop settings: selected-page call rewrite failed: {err}");
        }
    }
}

type PushFn = unsafe extern "C" fn(*mut c_void, *mut u8);

type RowFn = unsafe extern "C" fn(
    out: *mut u8,
    id: *const u8,
    id_len: usize,
    label: *const SharedString,
    icon: u16,
    selected: bool,
    danger: bool,
    closure: *const u8,
) -> *mut u8;

struct Rows {
    row: RowFn,
    click_vtable: usize,
    click_offset: usize,
    icon: u16,
    click: RcFnVtbl,
    group: Option<Group>,
}

#[repr(C)]
struct Heading {
    kind: usize,
    key: *const u8,
    key_len: usize,
    text: *const u8,
    text_len: usize,
    hash: u64,
}

type HeadingFn = unsafe extern "C" fn(*mut u8, *const Heading) -> *mut u8;
static ORIG_HEADING: OnceLock<HeadingFn> = OnceLock::new();

thread_local! {
   static AFTER_EXPERIENCE: Cell<bool> = const { Cell::new(false) };
   static NEXT_CATEGORY: Cell<*mut u8> = const { Cell::new(ptr::null_mut()) };
   static SELECTING: Cell<bool> = const { Cell::new(false) };
}

struct Group {
    heading: HeadingFn,
    after: usize,
    kind: usize,
    separator: u32,
    icons: [u16; 5],
    clicks: [RcFnVtbl; 5],
    inline: Option<(VecPusher, isize)>,
}

pub fn has_sidebar_pages() -> bool {
    MODE.get() == Some(&Mode::Entry) && ROWS.get().is_some_and(|rows| rows.group.is_some())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Entry,
    TakeOver,
}

static MODE: OnceLock<Mode> = OnceLock::new();
static OPEN: AtomicBool = AtomicBool::new(false);
static ORIG_SECTION: OnceLock<OrigSection> = OnceLock::new();
static ORIG_PUSH: OnceLock<PushFn> = OnceLock::new();
static ORIG_SIDEBAR: OnceLock<SidebarFn> = OnceLock::new();
static ORIG_SELECTED: OnceLock<SelectedFn> = OnceLock::new();
static TITLE: OnceLock<Title> = OnceLock::new();
static ORIG_HEADER: OnceLock<HeaderFn> = OnceLock::new();
static TITLE_PAGE: AtomicU16 = AtomicU16::new(UNTITLED);
static UNSELECT: AtomicBool = AtomicBool::new(false);
static SELECTED_CALL: OnceLock<SelectedCall> = OnceLock::new();
static ROWS: OnceLock<Rows> = OnceLock::new();
static ORIG_PAGE_CHANGED: OnceLock<PageChangedFn> = OnceLock::new();
static SETTER: OnceLock<SetterFn> = OnceLock::new();
static ORIG_SELECT: OnceLock<SelectFn> = OnceLock::new();
static PENDING: AtomicBool = AtomicBool::new(false);
static PAGE_OFFSET: AtomicUsize = AtomicUsize::new(0);
static HEADER_STATE_ARG: AtomicUsize = AtomicUsize::new(0);
static HEADER_TAKES_PAGE: AtomicBool = AtomicBool::new(false);

pub fn hooked() -> bool {
    ORIG_SECTION.get().is_some()
}

pub fn install(image: &Image<'static>, ix: &crate::located::LazyIndex<'_>) {
    if !patch_page_visibility(image, ix) || !gpui::locate(ix) {
        return;
    }
    gpui::locate_select(ix);
    gpui::hosted::locate(ix);
    let Some(page_offset) = hook_section(
        image,
        crate::located::get("locate::settings_section", || locate::settings_section(ix)),
    ) else {
        return;
    };
    if install_entry(image, ix, page_offset) {
        let _ = MODE.set(Mode::Entry);
        log::info!(
            "desktop settings: Raven has its own entry, page {} stays Phoenix",
            phoenix_page()
        );
    } else {
        relabel(image, ix);
    }
}

fn found<T>(result: Found<T>) -> Option<T> {
    result
        .map_err(|err| log::warn!("desktop settings: {err}"))
        .ok()
}

fn relabel(image: &Image<'static>, ix: &crate::located::LazyIndex<'_>) {
    const NAME: &[u8] = b"Raven  ";
    const SUFFIX: &[u8] = b"RAVEN__";
    const _: () = assert!(NAME.len() == b"Phoenix".len());
    const _: () = assert!(SUFFIX.len() == b"PHOENIX".len());

    let Some(label) = found(crate::located::get("locate::settings_label", || {
        locate::settings_label(ix)
    })) else {
        return;
    };
    let written = unsafe {
        image
            .write_code(label.name, NAME)
            .and_then(|()| image.write_code(label.suffix, SUFFIX))
    };
    match written {
        Ok(()) => {
            let _ = MODE.set(Mode::TakeOver);
            log::info!("desktop settings: page {} is Raven", phoenix_page());
        }
        Err(err) => log::warn!("desktop settings: relabel failed: {err}"),
    }
}

fn patch_page_visibility(image: &Image<'static>, ix: &crate::located::LazyIndex<'_>) -> bool {
    let guards = crate::located::get("locate::settings_visibility", || {
        locate::settings_visibility(ix)
    });
    if guards.is_err()
        && let Ok(tree) = crate::located::get("locate::settings_visibility_tree", || {
            locate::settings_visibility_tree(ix)
        })
    {
        return show_tree_page(image, &tree);
    }
    let Some(guards) = found(guards) else {
        return false;
    };
    for guard in guards {
        PHOENIX_PAGE.store(guard.page(), Ordering::Release);
        let written = if let Isa::X86_64 { .. } = Isa::HOST {
            unsafe { image.write_code(guard.imm8(), &[guard.span - 1]) }
        } else {
            let Some(cmp) = image.read_u32(guard.cmp) else {
                log::warn!(
                    "desktop settings: visibility guard {:#x} unmapped",
                    guard.cmp
                );
                continue;
            };
            let lowered = guard.lowered(cmp).to_le_bytes();
            unsafe { image.write_code(guard.cmp, &lowered) }
        };
        match written {
            Ok(()) => {
                log::info!(
                    "desktop settings: page {} visible @ {:#x}",
                    guard.page(),
                    guard.cmp
                );
            }
            Err(err) => log::warn!("desktop settings: visibility patch failed: {err}"),
        }
    }
    true
}

fn show_tree_page(image: &Image<'static>, tree: &locate::VisibilityTree) -> bool {
    PHOENIX_PAGE.store(tree.page, Ordering::Release);
    match unsafe { raven_sigs::locate::apply_all(image, &tree.patches, true) } {
        Ok(()) => log::info!("desktop settings: page {} visible", tree.page),
        Err(err) => log::warn!("desktop settings: visibility patch failed: {err}"),
    }
    true
}

fn hook_section(image: &Image<'static>, section: Found<locate::Section>) -> Option<usize> {
    const FAILED: &str = "desktop settings: section hook failed";
    let section = found(section)?;
    let orig = unsafe {
        match section.args {
            locate::SectionArgs::Direct => crate::hook_sret::<RenderFn>(
                image,
                section.func,
                section_detour as *const () as usize,
                FAILED,
            )
            .map(OrigSection::Direct),
            locate::SectionArgs::Packed => crate::hook_sret::<PackedRenderFn>(
                image,
                section.func,
                packed_section_detour as *const () as usize,
                FAILED,
            )
            .map(OrigSection::Packed),
        }
    }?;
    let _ = ORIG_SECTION.set(orig);
    PAGE_OFFSET.store(section.page_offset, Ordering::Release);
    log::info!(
        "desktop settings: hooked section render @ {:#x} (page offset {:#x})",
        section.func,
        section.page_offset
    );
    Some(section.page_offset)
}

fn sidebar_group(
    image: &Image<'static>,
    ix: &crate::located::LazyIndex<'_>,
    rows: &locate::SidebarRows,
    size: usize,
    align: usize,
) -> Option<Group> {
    let group = found(crate::located::get(
        "locate::settings_sidebar_group",
        || locate::settings_sidebar_group(ix, rows),
    ))?;
    found(ix.hookable(group.heading))?;
    let heading = unsafe {
        crate::hook_sret::<HeadingFn>(
            image,
            group.heading,
            heading_detour as *const () as usize,
            "desktop settings: category hook failed",
        )
    }?;
    let _ = ORIG_HEADING.set(heading);
    let callbacks = [
        page_clicked::<0> as *const c_void,
        page_clicked::<1> as *const c_void,
        page_clicked::<2> as *const c_void,
        page_clicked::<3> as *const c_void,
        page_clicked::<4> as *const c_void,
    ];
    Some(Group {
        heading,
        after: group.after,
        kind: group.kind,
        separator: group.separator,
        icons: group.icons,
        clicks: callbacks.map(|callback| RcFnVtbl::sized(callback, size, align)),
        inline: group
            .list
            .map(|list| (unsafe { VecPusher::new(rows.push) }, list)),
    })
}

fn install_entry(
    image: &Image<'static>,
    ix: &crate::located::LazyIndex<'_>,
    page_offset: usize,
) -> bool {
    let (Some(rows), Some(changed)) = (
        found(crate::located::get("locate::settings_sidebar_rows", || {
            locate::settings_sidebar_rows(ix, page_offset)
        })),
        found(crate::located::get("locate::settings_page_changed", || {
            locate::settings_page_changed(ix, page_offset)
        })),
    ) else {
        return false;
    };
    if rows.push.size() > MAX_ENTRY {
        log::warn!(
            "desktop settings: sidebar entries are {:#x} bytes",
            rows.push.size()
        );
        return false;
    }
    let (Some(size), Some(align)) = (
        image.read_usize(rows.click_vtable + 8),
        image.read_usize(rows.click_vtable + 16),
    ) else {
        log::warn!("desktop settings: Log Out's click unmapped");
        return false;
    };
    if size > MAX_CLOSURE {
        log::warn!("desktop settings: Log Out's click captures {size:#x} bytes");
        return false;
    }
    let push = match rows.push {
        VecPush::Function { push, .. } => found(ix.hookable(push)).map(|_| Some(push)),
        VecPush::Inline { .. } => Some(None),
    };
    let (Some(push), Some(_), Some(row), Some(pages)) = (
        push,
        found(ix.hookable(changed)),
        found(crate::sret_wrap(rows.row).map_err(str::to_owned)),
        found(crate::located::get("locate::settings_page_select", || {
            locate::settings_page_select(ix, page_offset, changed)
        })),
    ) else {
        return false;
    };
    let _ = SETTER.set(unsafe { std::mem::transmute::<usize, SetterFn>(pages.setter) });
    let group = sidebar_group(image, ix, &rows, size, align);
    if push.is_none() && group.as_ref().is_none_or(|group| group.inline.is_none()) {
        log::warn!(
            "desktop settings: the sidebar inlines its push and its categories don't decode"
        );
        return false;
    }
    let _ = ROWS.set(Rows {
        row: unsafe { std::mem::transmute::<usize, RowFn>(row) },
        click_vtable: rows.click_vtable,
        click_offset: rows.click_offset,
        icon: rows.gear,
        click: RcFnVtbl::sized(entry_clicked as *const c_void, size, align),
        group,
    });
    let Some(orig) = (unsafe {
        crate::hook::<PageChangedFn>(
            image,
            changed,
            page_changed_detour as *const () as usize,
            "desktop settings: page-changed hook failed",
        )
    }) else {
        return false;
    };
    let _ = ORIG_PAGE_CHANGED.set(orig);
    hook_select(image, ix, pages.select);
    if let Some(push) = push {
        let Some(orig) = (unsafe {
            crate::hook::<PushFn>(
                image,
                push,
                push_detour as *const () as usize,
                "desktop settings: sidebar push hook failed",
            )
        }) else {
            return false;
        };
        let _ = ORIG_PUSH.set(orig);
    }
    log::info!(
        "desktop settings: sidebar push {:x?}, page changes @ {changed:#x}",
        rows.push
    );
    if !hook_unselect(image, ix, &rows) {
        log::warn!("desktop settings: the active page stays selected beside Raven");
    } else if !hook_title(image, ix, page_offset) {
        log::warn!("desktop settings: the active page's title stays beside Raven");
    }
    true
}

fn hook_select(image: &Image<'static>, ix: &crate::located::LazyIndex<'_>, select: usize) {
    if found(ix.hookable(select)).is_none() {
        log::warn!("desktop settings: page 24's own row stays under Raven");
        return;
    }
    if let Some(orig) = unsafe {
        crate::hook::<SelectFn>(
            image,
            select,
            select_detour as *const () as usize,
            "desktop settings: row select hook failed",
        )
    } {
        let _ = ORIG_SELECT.set(orig);
    }
}

fn hook_title(
    image: &Image<'static>,
    ix: &crate::located::LazyIndex<'_>,
    page_offset: usize,
) -> bool {
    let Some(title) = found(crate::located::get("locate::settings_title", || {
        locate::settings_title(ix, page_offset)
    })) else {
        return false;
    };
    let Some(translate) = found(crate::sret_wrap(title.translate).map_err(str::to_owned)) else {
        return false;
    };
    let translate = unsafe { std::mem::transmute::<usize, TranslateFn>(translate) };
    let name = if let Isa::X86_64 { .. } = Isa::HOST {
        unsafe {
            crate::hook_call::<NameFn>(
                image,
                title.call,
                title_call_detour as *const () as usize,
                "desktop settings: title call hook failed",
            )
        }
    } else {
        hook_header(image, ix, &title)
    };
    name.is_some_and(|name| TITLE.set(Title { name, translate }).is_ok())
}

fn hook_header(
    image: &Image<'static>,
    ix: &crate::located::LazyIndex<'_>,
    title: &locate::SettingsTitle,
) -> Option<NameFn> {
    found(ix.hookable(title.name))?;
    found(ix.hookable(title.header))?;
    let name = unsafe {
        crate::hook_sret::<NameFn>(
            image,
            title.name,
            name_detour as *const () as usize,
            "desktop settings: page-name hook failed",
        )
    }?;
    let header = unsafe {
        crate::hook_sret::<HeaderFn>(
            image,
            title.header,
            header_detour as *const () as usize,
            "desktop settings: header hook failed",
        )
    }?;
    HEADER_STATE_ARG.store(title.state_arg, Ordering::Release);
    HEADER_TAKES_PAGE.store(title.takes_page, Ordering::Release);
    let _ = ORIG_HEADER.set(header);
    Some(name)
}

fn raven_title(sret: *mut c_void, title: &Title) -> *mut c_void {
    const HASH: u64 = 0x5355_4E42_4952_4400;
    let tab = gpui::selected_tab();
    let key = tab.id();
    let name = tab.title();

    let default = Untranslated {
        text: name.as_ptr(),
        len: name.len(),
        one: 1,
        zero: 0,
    };
    unsafe {
        (title.translate)(
            sret,
            key.as_ptr(),
            key.len(),
            HASH + tab as u64,
            &raw const default,
        )
    }
}

unsafe extern "C" fn title_call_detour(sret: *mut c_void, page: u8) -> *mut c_void {
    let Some(title) = TITLE.get() else {
        return sret;
    };
    if OPEN.load(Ordering::Acquire) {
        return raven_title(sret, title);
    }
    unsafe { (title.name)(sret, page) }
}

unsafe extern "C" fn name_detour(sret: *mut c_void, page: u8) -> *mut c_void {
    let Some(title) = TITLE.get() else {
        return sret;
    };
    if u16::from(page) == TITLE_PAGE.load(Ordering::Acquire) {
        return raven_title(sret, title);
    }
    unsafe { (title.name)(sret, page) }
}

unsafe extern "C" fn header_detour(
    sret: *mut c_void,
    a0: usize,
    a1: usize,
    a2: usize,
    a3: usize,
) -> *mut c_void {
    let Some(orig) = ORIG_HEADER.get().copied() else {
        return sret;
    };
    let arg = [a0, a1, a2, a3]
        .get(HEADER_STATE_ARG.load(Ordering::Acquire))
        .copied();
    if OPEN.load(Ordering::Acquire)
        && let Some(arg) = arg
    {
        let page = if HEADER_TAKES_PAGE.load(Ordering::Acquire) {
            Some(arg.to_le_bytes()[0])
        } else {
            let state = ptr::with_exposed_provenance_mut::<u8>(arg);
            (!state.is_null()).then(|| unsafe { *state.add(PAGE_OFFSET.load(Ordering::Acquire)) })
        };
        if let Some(page) = page {
            TITLE_PAGE.store(u16::from(page), Ordering::Release);
        }
    }
    let out = unsafe { orig(sret, a0, a1, a2, a3) };
    TITLE_PAGE.store(UNTITLED, Ordering::Release);
    out
}

fn hook_unselect(
    image: &Image<'static>,
    ix: &crate::located::LazyIndex<'_>,
    rows: &locate::SidebarRows,
) -> bool {
    let Some(_) = found(ix.hookable(rows.sidebar)) else {
        return false;
    };
    if let Some(args) = rows.sidebar_args.filter(|&args| args > SIDEBAR_ARGS) {
        log::warn!("desktop settings: the sidebar takes {args} arguments");
        return false;
    }
    if !hook_selected(image, ix, rows) {
        return false;
    }
    let Some(orig) = (unsafe {
        crate::hook_sret::<SidebarFn>(
            image,
            rows.sidebar,
            sidebar_detour as *const () as usize,
            "desktop settings: sidebar hook failed",
        )
    }) else {
        return false;
    };
    let _ = ORIG_SIDEBAR.set(orig);
    true
}

fn hook_selected(
    image: &Image<'static>,
    ix: &crate::located::LazyIndex<'_>,
    rows: &locate::SidebarRows,
) -> bool {
    const BL: (u32, u32) = (0xFC00_0000, 0x9400_0000);

    let detour = selected_detour as *const () as usize;
    let orig = match (ix.hookable(rows.selected), rows.selected_via, Isa::HOST) {
        (Ok(_), ..) => {
            unsafe {
                crate::hook::<SelectedFn>(
                    image,
                    rows.selected,
                    detour,
                    "desktop settings: selected-page hook failed",
                )
            }
        }
        (Err(_), Some(slot), _) => {
            unsafe { image.swap_words(&[(slot, detour)]) }
                .map_err(|err| log::warn!("desktop settings: selected-page swap failed: {err}"))
                .ok()
                .and_then(|old| old.first().copied())
                .map(|old| unsafe { std::mem::transmute::<usize, SelectedFn>(old) })
        }
        (Err(_), None, Isa::Aarch64) => {
            let Some(call) = image
                .read_u32(rows.selected_call)
                .filter(|&word| word & BL.0 == BL.1)
            else {
                log::warn!(
                    "desktop settings: {:#x} is no call of the selected-page map",
                    rows.selected_call
                );
                return false;
            };
            let _ = SELECTED_CALL.set(SelectedCall {
                at: rows.selected_call,
                call,
                rewritten: AtomicBool::new(false),
            });
            return true;
        }
        (Err(err), ..) => {
            log::warn!("desktop settings: {err}");
            None
        }
    };
    orig.is_some_and(|orig| ORIG_SELECTED.set(orig).is_ok())
}

unsafe extern "C" fn sidebar_detour(
    sret: *mut RawAnyElement,
    host_state: *mut c_void,
    host_data: *mut c_void,
    window: *mut c_void,
    cx: *mut c_void,
) -> *mut RawAnyElement {
    #[cfg(any(x86_desktop, target_os = "macos"))]
    unsafe {
        crate::redraw::capture(crate::redraw::Target::Settings, window)
    };
    let Some(orig) = ORIG_SIDEBAR.get().copied() else {
        return sret;
    };
    AFTER_EXPERIENCE.set(false);
    NEXT_CATEGORY.set(ptr::null_mut());
    if PENDING.swap(false, Ordering::AcqRel) {
        select_phoenix(host_state, cx);
    }
    let open = OPEN.load(Ordering::Acquire);
    if let Some(call) = SELECTED_CALL.get() {
        call.show(open);
    }
    UNSELECT.store(open, Ordering::Release);
    let out = unsafe { orig(sret, host_state, host_data, window, cx) };
    UNSELECT.store(false, Ordering::Release);
    out
}

unsafe extern "C" fn selected_detour(page: u8) -> u8 {
    if UNSELECT.load(Ordering::Acquire) {
        return NO_PAGE;
    }
    let Some(orig) = ORIG_SELECTED.get().copied() else {
        return page;
    };
    unsafe { orig(page) }
}

fn select_phoenix(state: *mut c_void, cx: *mut c_void) {
    let Some(setter) = SETTER.get().copied() else {
        return;
    };
    if state.is_null() || cx.is_null() {
        return;
    }
    let page = unsafe { *state.cast::<u8>().add(PAGE_OFFSET.load(Ordering::Acquire)) };
    if page == phoenix_page() {
        return;
    }
    SELECTING.set(true);
    unsafe { setter(state, phoenix_page(), cx) };
    SELECTING.set(false);
}

unsafe extern "C" fn select_detour(
    state: *mut c_void,
    page: usize,
    cx: *mut c_void,
    spare: usize,
) -> usize {
    PENDING.store(false, Ordering::Release);
    if OPEN.swap(false, Ordering::AcqRel) {
        refresh();
        raven_runtime::offer_pending_restart();
    }
    let Some(orig) = ORIG_SELECT.get().copied() else {
        return 0;
    };
    unsafe { orig(state, page, cx, spare) }
}

unsafe extern "C" fn page_changed_detour(state: *mut c_void, cx: *mut c_void) -> usize {
    if !SELECTING.get() && OPEN.swap(false, Ordering::AcqRel) {
        raven_runtime::offer_pending_restart();
    }
    let Some(orig) = ORIG_PAGE_CHANGED.get().copied() else {
        return 0;
    };
    unsafe { orig(state, cx) }
}

unsafe extern "C" fn heading_detour(out: *mut u8, heading: *const Heading) -> *mut u8 {
    let Some(orig) = ORIG_HEADING.get() else {
        return out;
    };
    let result = unsafe { orig(out, heading) };
    if let Some(rows) = ROWS.get()
        && let Some(group) = &rows.group
    {
        if heading as usize == group.after {
            AFTER_EXPERIENCE.set(true);
        } else if AFTER_EXPERIENCE.replace(false) {
            match group.inline {
                Some((push, list)) => {
                    let list = out.wrapping_offset(list).cast::<c_void>();
                    let _ = std::panic::catch_unwind(|| push_raven(push, list, rows));
                }
                None => NEXT_CATEGORY.set(out),
            }
        }
    }
    result
}

unsafe extern "C" fn push_detour(list: *mut c_void, entry: *mut u8) {
    let Some(orig) = ORIG_PUSH.get().copied() else {
        return;
    };
    if let Some(rows) = ROWS.get() {
        let insert = if rows.group.is_some() {
            let next = NEXT_CATEGORY.get() == entry;
            if next {
                NEXT_CATEGORY.set(ptr::null_mut());
            }
            next
        } else {
            (unsafe {
                entry
                    .add(rows.click_offset)
                    .cast::<usize>()
                    .read_unaligned()
            }) == rows.click_vtable
        };
        if insert {
            let _ = std::panic::catch_unwind(|| push_raven(VecPusher::Function(orig), list, rows));
        }
    }
    unsafe { orig(list, entry) };
}

fn push_raven(push: VecPusher, list: *mut c_void, rows: &Rows) {
    if let Some(group) = &rows.group {
        let mut entry = Scratch::<MAX_ENTRY>::zeroed();
        let heading = Heading {
            kind: group.kind,
            key: SECTION_KEY.as_ptr().cast(),
            key_len: SECTION_KEY.count_bytes(),
            text: SECTION_TEXT.as_ptr().cast(),
            text_len: SECTION_TEXT.count_bytes(),
            hash: 0x5355_4E42_4752_4F55,
        };
        unsafe {
            (group.heading)(entry.as_mut_ptr(), &raw const heading);
            push.push(list, entry.as_mut_ptr());
        }
        for ((tab, icon), click) in Tab::ALL.into_iter().zip(group.icons).zip(&group.clicks) {
            push_page(push, list, rows, tab, icon, click);
        }
        let mut separator = Scratch::<MAX_ENTRY>::zeroed();
        separator.put(0, group.separator);
        unsafe { push.push(list, separator.as_mut_ptr()) };
    } else {
        push_page(push, list, rows, Tab::General, rows.icon, &rows.click);
    }
}

fn push_page(
    push: VecPusher,
    list: *mut c_void,
    rows: &Rows,
    tab: Tab,
    icon: u16,
    click: &RcFnVtbl,
) {
    let id = tab.id();
    let mut entry = Scratch::<MAX_ENTRY>::zeroed();
    let closure = Scratch::<MAX_CLOSURE>::zeroed();
    let label = SharedString::from_static(tab.title());
    let open =
        OPEN.load(Ordering::Acquire) && (rows.group.is_none() || gpui::selected_tab() == tab);
    unsafe {
        (rows.row)(
            entry.as_mut_ptr(),
            id.as_ptr(),
            id.len(),
            &raw const label,
            icon,
            open,
            false,
            closure.as_ptr(),
        );
        entry.put(rows.click_offset, ptr::from_ref(click));
        push.push(list, entry.as_mut_ptr());
    }
}

unsafe extern "C" fn page_clicked<const PAGE: usize>(
    _self: *const u64,
    _event: *const c_void,
    _window: *mut c_void,
    _app: *mut c_void,
) {
    gpui::select_tab(Tab::ALL[PAGE]);
    open();
    crate::modal::force_redraw();
}

unsafe extern "C" fn entry_clicked(
    _self: *const u64,
    _event: *const c_void,
    _window: *mut c_void,
    _app: *mut c_void,
) {
    open();
}

fn open() {
    PENDING.store(true, Ordering::Release);
    OPEN.store(true, Ordering::Release);
    refresh();
}

pub fn refresh() {
    #[cfg(any(x86_desktop, target_os = "macos"))]
    crate::redraw::invalidate_or_fallback(&[crate::redraw::Target::Settings]);
    #[cfg(not(any(x86_desktop, target_os = "macos")))]
    crate::modal::force_redraw();
}

unsafe extern "C" fn section_detour(
    sret: *mut RawAnyElement,
    host_state: *mut c_void,
    host_data: *mut c_void,
    host_vtable: *const c_void,
    window: *mut c_void,
    cx: *mut c_void,
) -> *mut RawAnyElement {
    if unsafe { render_section(sret, host_state, window, cx) } {
        return sret;
    }
    let Some(OrigSection::Direct(orig)) = ORIG_SECTION.get().copied() else {
        return sret;
    };
    unsafe { orig(sret, host_state, host_data, host_vtable, window, cx) }
}

unsafe extern "C" fn packed_section_detour(
    sret: *mut RawAnyElement,
    span: u32,
    args: *const PackedArgs,
) -> *mut RawAnyElement {
    if !args.is_null() {
        let PackedArgs {
            host_state,
            window,
            cx,
            ..
        } = unsafe { &*args };
        if unsafe { render_section(sret, *host_state, *window, *cx) } {
            return sret;
        }
    }
    let Some(OrigSection::Packed(orig)) = ORIG_SECTION.get().copied() else {
        return sret;
    };
    unsafe { orig(sret, span, args) }
}

unsafe fn render_section(
    sret: *mut RawAnyElement,
    host_state: *mut c_void,
    window: *mut c_void,
    cx: *mut c_void,
) -> bool {
    let app = if cx.is_null() {
        ptr::null_mut()
    } else {
        unsafe { *(cx.cast::<*mut c_void>()) }
    };
    #[cfg(any(x86_desktop, target_os = "macos"))]
    unsafe {
        crate::redraw::observe_app(app);
        crate::redraw::capture(crate::redraw::Target::Settings, window);
    }
    if !app.is_null() {
        unsafe { crate::mana_theme::flush_pending(app) };
    }
    if !host_state.is_null() && !sret.is_null() {
        let offset = PAGE_OFFSET.load(Ordering::Acquire);
        let page = unsafe { *host_state.cast::<u8>().add(offset) };
        let show = match MODE.get().copied() {
            Some(Mode::Entry) => OPEN.load(Ordering::Acquire),
            Some(Mode::TakeOver) => page == phoenix_page(),
            None => false,
        };
        if show {
            return std::panic::catch_unwind(|| gpui::render_raven_page(sret, window, app))
                .unwrap_or(false);
        }
    }
    false
}
