use std::{
    ffi::c_void,
    sync::{
        LazyLock, OnceLock, RwLock,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc,
    },
};

use raven_hook::image::Image;
use raven_runtime::Decoration;
use raven_sigs::locate::{
    Frame,
    rows::{self, DmRow, MemberName, MemberRow, Recipient},
};

#[cfg(any(x86_desktop, target_os = "macos"))]
use crate::redraw::{self, Target};
use crate::{
    accessories::{RenderedAccessory, Side, render_now},
    cache::{BoundedCache, batch},
    gpui,
};
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
use raven_hook::arm64 as member_hook;
#[cfg(x86_desktop)]
use raven_hook::x86 as member_hook;

type NameChildFn = unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void) -> *mut c_void;

#[derive(PartialEq, Eq)]
enum CacheEntry {
    Pending,
    Partial(Vec<RenderedAccessory>),
    Ready(Vec<RenderedAccessory>),
}

const MAX_CACHE_ENTRIES: usize = 8192;
pub const MIN_SNOWFLAKE: u64 = 1 << 40;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Members,
    Headers,
    Channels,
}

impl Place {
    pub fn redraw(self) {
        match self {
            Self::Members => {
                #[cfg(any(x86_desktop, target_os = "macos"))]
                if redraw::has_target(Target::Members) {
                    redraw::invalidate_or_fallback(&[Target::Members, Target::Dms]);
                } else {
                    let _ = redraw::invalidate(&[Target::Dms]);
                    crate::accessories::invalidate_discord_windows();
                }
                #[cfg(not(any(x86_desktop, target_os = "macos")))]
                crate::accessories::invalidate_discord_windows();
            }
            Self::Headers => crate::accessories::redraw(),
            Self::Channels => crate::channels::redraw_soon(),
        }
    }

    const fn wasm(self) -> &'static [(Decoration, Side)] {
        match self {
            Self::Members => &[(Decoration::MemberName, Side::Start)],
            Self::Headers => &[(Decoration::AuthorName, Side::Start)],
            Self::Channels => &[
                (Decoration::ChannelStart, Side::Start),
                (Decoration::ChannelEnd, Side::End),
            ],
        }
    }

    pub const fn of(decoration: Decoration) -> Option<Self> {
        match decoration {
            Decoration::MemberName => Some(Self::Members),
            Decoration::AuthorName => Some(Self::Headers),
            Decoration::ChannelStart | Decoration::ChannelEnd => Some(Self::Channels),
            Decoration::MessageContent
            | Decoration::MessageContentMarkup
            | Decoration::MessageHeader
            | Decoration::MessageText
            | Decoration::ServerTooltip
            | Decoration::ProfileSection => None,
        }
    }

    pub const fn decorations(self) -> &'static Decorations {
        match self {
            Self::Members => &MEMBERS,
            Self::Headers => &HEADERS,
            Self::Channels => &CHANNELS,
        }
    }
}

pub struct Decorations {
    place: Place,
    active: AtomicUsize,
    cache: LazyLock<RwLock<BoundedCache<CacheEntry>>>,
    worker: OnceLock<mpsc::Sender<u64>>,
    slow: AtomicBool,
}

pub static MEMBERS: Decorations = Decorations::new(Place::Members);
pub static HEADERS: Decorations = Decorations::new(Place::Headers);
pub static CHANNELS: Decorations = Decorations::new(Place::Channels);

impl Decorations {
    const fn new(place: Place) -> Self {
        Self {
            place,
            active: AtomicUsize::new(0),
            cache: LazyLock::new(|| RwLock::new(BoundedCache::new(MAX_CACHE_ENTRIES))),
            worker: OnceLock::new(),
            slow: AtomicBool::new(false),
        }
    }

    pub fn active(&self) -> bool {
        self.active.load(Ordering::Relaxed) > 0 || self.wasm_active()
    }

    fn wasm_active(&self) -> bool {
        self.place
            .wasm()
            .iter()
            .any(|&(decoration, _)| raven_runtime::wasm_decorates(decoration))
    }

    pub fn redecorate(&'static self, id: Option<u64>) {
        if self.active() {
            self.ensure_worker();
        }
        if let Ok(mut map) = self.cache.write() {
            match id {
                Some(id) => map.remove(id),
                None => map.clear(),
            }
        }
        self.place.redraw();
    }

    pub fn set_active_count(&'static self, count: usize) {
        self.active.store(count, Ordering::Release);
        if count > 0 {
            self.ensure_worker();
        }
    }

    pub fn clear_cache(&self) {
        self.slow.store(false, Ordering::Relaxed);
        if let Ok(mut map) = self.cache.write() {
            map.clear();
        }
    }

    pub fn set_rendered(&'static self, user_id: u64, items: Vec<RenderedAccessory>) {
        if self.store_js(user_id, items) {
            self.place.redraw();
        }
    }

    fn store_js(&'static self, user_id: u64, mut items: Vec<RenderedAccessory>) -> bool {
        items.sort_by_key(|a| a.priority);
        let wasm_after = self.wasm_active();
        let entry = if wasm_after {
            CacheEntry::Partial(items)
        } else {
            CacheEntry::Ready(items)
        };
        let changed = self.cache.write().is_ok_and(|mut map| {
            let same = map.get(user_id) == Some(&entry);
            map.insert(user_id, entry);
            !same
        });
        if wasm_after {
            let _ = self.ensure_worker().send(user_id);
        }
        changed
    }

    fn ensure_worker(&'static self) -> &'static mpsc::Sender<u64> {
        self.worker.get_or_init(|| {
            let (tx, rx) = mpsc::channel::<u64>();
            let name = match self.place {
                Place::Members => "raven-members",
                Place::Headers => "raven-headers",
                Place::Channels => "raven-channels",
            };
            let _ = std::thread::Builder::new()
                .name(name.to_owned())
                .spawn(move || {
                    while let Ok(id) = rx.recv() {
                        const FLUSH_EVERY: usize = 16;
                        let mut drawn_since_flush = 0usize;
                        for uid in batch(id, &rx) {
                            if !self.active() {
                                break;
                            }
                            let Some((revision, partial)) =
                                self.cache.read().ok().and_then(|map| {
                                    let partial = match map.get(uid)? {
                                        CacheEntry::Pending => false,
                                        CacheEntry::Partial(_) => true,
                                        CacheEntry::Ready(_) => return None,
                                    };
                                    Some((map.revision(uid)?, partial))
                                })
                            else {
                                continue;
                            };
                            let mut items = if partial {
                                Vec::new()
                            } else {
                                raven_runtime::engine().map_or_default(|engine| {
                                    crate::js::ui::render_decorations(&engine, self.place, uid)
                                })
                            };
                            for &(decoration, side) in self.place.wasm() {
                                items.extend(
                                    raven_runtime::wasm_decorate(decoration, uid)
                                        .into_iter()
                                        .map(|rendered| {
                                            RenderedAccessory::from_wasm(&rendered, side)
                                        }),
                                );
                            }
                            let drawn = !items.is_empty();
                            let published = self.cache.write().is_ok_and(|mut map| {
                                let mut items = match map.get(uid) {
                                    Some(CacheEntry::Partial(js)) => {
                                        js.iter().cloned().chain(items).collect()
                                    }
                                    _ => items,
                                };
                                items.sort_by_key(|a| a.priority);
                                map.replace_at(uid, revision, CacheEntry::Ready(items))
                                    .is_some()
                            });
                            if published && drawn {
                                drawn_since_flush += 1;
                                if drawn_since_flush >= FLUSH_EVERY {
                                    drawn_since_flush = 0;
                                    self.place.redraw();
                                }
                            }
                        }
                        if drawn_since_flush > 0 {
                            self.place.redraw();
                        }
                    }
                });
            tx
        })
    }

    pub fn lookup(&'static self, user_id: u64) -> Option<Vec<RenderedAccessory>> {
        if let Ok(map) = self.cache.read()
            && let Some(entry) = map.get(user_id)
        {
            return match entry {
                CacheEntry::Ready(items) | CacheEntry::Partial(items) if !items.is_empty() => {
                    Some(items.clone())
                }
                _ => None,
            };
        }
        let queue = self.cache.write().is_ok_and(|mut map| {
            if map.contains_key(user_id) {
                return false;
            }
            map.insert(user_id, CacheEntry::Pending);
            true
        });
        if !queue {
            return None;
        }
        let mut items = if self.active.load(Ordering::Relaxed) > 0 {
            let Some(items) = render_now(&self.slow, |engine| {
                crate::js::ui::render_decorations(engine, self.place, user_id)
            }) else {
                let _ = self.ensure_worker().send(user_id);
                return None;
            };
            items
        } else {
            Vec::new()
        };
        if self.wasm_active() && !self.slow.load(Ordering::Relaxed) {
            let started = std::time::Instant::now();
            let mut wasm_items = Vec::new();
            let mut complete = true;
            for &(decoration, side) in self.place.wasm() {
                let Some(rendered) = raven_runtime::wasm_try_decorate(decoration, user_id) else {
                    complete = false;
                    break;
                };
                wasm_items.extend(
                    rendered
                        .into_iter()
                        .map(|entry| RenderedAccessory::from_wasm(&entry, side)),
                );
            }
            if started.elapsed() > crate::accessories::INLINE_BUDGET
                && !self.slow.swap(true, Ordering::Relaxed)
            {
                log::warn!(
                    "desktop decorations: inline wasm render took {:?}, moving to worker",
                    started.elapsed()
                );
            }
            if complete {
                items.extend(wasm_items);
                items.sort_by_key(|a| a.priority);
                if let Ok(mut map) = self.cache.write() {
                    map.insert(user_id, CacheEntry::Ready(items.clone()));
                }
                return (!items.is_empty()).then_some(items);
            }
        }
        items.sort_by_key(|a| a.priority);
        self.store_js(user_id, items.clone());
        (!items.is_empty()).then_some(items)
    }
}

static ORIG_NAME_CHILD: OnceLock<NameChildFn> = OnceLock::new();
static CLOSURE_SLOT: AtomicUsize = AtomicUsize::new(ENV_IS_FRAME);
const ENV_IS_FRAME: usize = usize::MAX;
static ENV_USER_ID: AtomicUsize = AtomicUsize::new(0);

pub fn install(image: &Image<'static>, ix: &crate::located::LazyIndex<'_>) {
    let member = crate::located::get("rows::member_row", || rows::member_row(ix));
    #[cfg(arm64_desktop)]
    if let Ok(MemberRow {
        func,
        name: MemberName::Builder {
            stack_args, adds, ..
        },
        ..
    }) = &member
    {
        arm64::install_builder(image, *func, *stack_args, adds);
    }
    #[cfg(x86_desktop)]
    if let Ok(MemberRow {
        func,
        name:
            MemberName::Builder {
                sites,
                stack_args,
                adds,
            },
        ..
    }) = &member
    {
        install_builder(image, *func, sites, *stack_args, adds);
    }
    if !gpui::supports_accessories() {
        log::warn!("desktop members: GPUI text/push primitives unavailable, skipping");
        return;
    }
    gpui::locate_svg(ix);
    let dm = crate::located::DM_ROW.get(ix);
    #[cfg(any(x86_desktop, target_os = "macos"))]
    if redraw::available()
        && let Ok(row) = &member
        && let Some(window) = row.window
    {
        install_member_capture(image, row.func, window);
    }
    #[cfg(x86_desktop)]
    if let Ok(MemberRow {
        func,
        name: MemberName::Calls { .. },
        ..
    }) = &member
    {
        match crate::located::get("rows::node_row", || rows::node_row(ix, *func)) {
            Ok(row) => install_node_row(image, row),
            Err(err) => log::warn!("desktop members: {err}, skipping plain rows"),
        }
    }
    match member {
        Ok(MemberRow {
            name:
                MemberName::Calls {
                    sites,
                    frame,
                    closure_slot,
                    env,
                },
            ..
        }) => install_name(image, &sites, frame, closure_slot, env),
        #[cfg(arm64_desktop)]
        Ok(MemberRow {
            name: MemberName::Closure { closure, env },
            ..
        }) => arm64::install_member(image, closure, env),
        Ok(MemberRow {
            name: MemberName::Builder { .. },
            ..
        }) => {}
        #[cfg(not(arm64_desktop))]
        Ok(_) => log::warn!("desktop members: the member row hooks no name calls, skipping"),
        Err(err) => log::warn!("desktop members: {err}, skipping"),
    }
    match dm {
        Ok(DmRow {
            site,
            some,
            user,
            recipient: Recipient::Frame(frame),
            window,
            ..
        }) => install_dm(image, site, frame, some, user, window),
        #[cfg(arm64_desktop)]
        Ok(
            row @ DmRow {
                recipient: Recipient::Props { child },
                ..
            },
        ) => arm64::install_dm(image, &row, child),
        #[cfg(not(arm64_desktop))]
        Ok(_) => log::warn!("desktop members: the DM row hooks no name call, skipping the DM list"),
        Err(err) => log::warn!("desktop members: {err}, skipping the DM list"),
    }
}

#[cfg(any(x86_desktop, target_os = "macos"))]
fn install_member_capture(image: &Image<'static>, func: usize, window: usize) {
    static HOOK: OnceLock<raven_hook::Observed> = OnceLock::new();
    match unsafe { member_hook::observe(image, func, capture_member, window) } {
        Ok(hook) => {
            let _ = HOOK.set(hook);
        }
        Err(err) => log::warn!("desktop members: member view capture failed: {err}"),
    }
}

#[cfg(any(x86_desktop, target_os = "macos"))]
extern "C" fn capture_member(slot: usize, regs: &member_hook::Regs) {
    #[cfg(x86_desktop)]
    let window = {
        #[cfg(windows)]
        let (args, first_stack) = (regs.args(), 0x28);
        #[cfg(not(windows))]
        let (args, first_stack) = (
            [regs.rdi, regs.rsi, regs.rdx, regs.rcx, regs.r8, regs.r9],
            8,
        );
        args.get(slot).copied().unwrap_or_else(|| {
            let offset = first_stack + (slot - args.len()) * size_of::<u64>();
            let entry = std::ptr::from_ref(regs)
                .cast::<u8>()
                .wrapping_add(std::mem::offset_of!(member_hook::Regs, ret));
            unsafe { entry.wrapping_add(offset).cast::<u64>().read_unaligned() }
        })
    };
    #[cfg(target_arch = "aarch64")]
    let Some(window) = regs.x.get(slot).copied() else {
        return;
    };
    let Ok(window) = usize::try_from(window) else {
        return;
    };
    unsafe {
        redraw::capture(
            Target::Members,
            std::ptr::with_exposed_provenance_mut(window),
        );
    }
}

fn callee_at(image: &Image<'_>, site: usize) -> Option<usize> {
    let code = image.read(site, 6).or_else(|| image.read(site, 5))?;
    raven_hook::x86::call_target(image, code, site).map(|(_, callee)| callee)
}

static ORIG_DM_CHILD: OnceLock<NameChildFn> = OnceLock::new();
static DM_SOME: AtomicUsize = AtomicUsize::new(0);
static DM_USER: AtomicUsize = AtomicUsize::new(0);
#[cfg(x86_desktop)]
static DM_WINDOW: OnceLock<usize> = OnceLock::new();

fn install_dm(
    image: &Image<'static>,
    site: usize,
    frame: Frame,
    some: usize,
    user: usize,
    window: Option<usize>,
) {
    let Some(target) = callee_at(image, site) else {
        return;
    };
    DM_SOME.store(some, Ordering::Release);
    DM_USER.store(user, Ordering::Release);
    #[cfg(x86_desktop)]
    if let Some(window) = window {
        let _ = DM_WINDOW.set(window);
    }
    #[cfg(not(x86_desktop))]
    let _ = window;
    let _ = ORIG_DM_CHILD.set(unsafe { std::mem::transmute::<usize, NameChildFn>(target) });
    let island = frame.island(raven_hook::x86::Abi::of(image).arg(3));
    match unsafe { image.hook_call(site, &island, dm_child_detour as *const () as usize) } {
        Ok(_) => log::info!("desktop members: hooked the DM name @ {site:#x}"),
        Err(err) => log::warn!("desktop members: DM name hook failed: {err}"),
    }
}

unsafe extern "C" fn dm_child_detour(
    out: *mut c_void,
    div: *mut c_void,
    child: *mut c_void,
    frame: *const u8,
) -> *mut c_void {
    let Some(orig) = ORIG_DM_CHILD.get().copied() else {
        return out;
    };
    let row = unsafe { orig(out, div, child) };
    #[cfg(x86_desktop)]
    if let Some(&slot) = DM_WINDOW.get()
        && !frame.is_null()
    {
        unsafe {
            let window = frame.add(slot).cast::<*mut c_void>().read_unaligned();
            redraw::capture(Target::Dms, window);
        }
    }
    if !MEMBERS.active() || row.is_null() || frame.is_null() {
        return row;
    }
    let user_id = unsafe {
        let slot = |at: &AtomicUsize| {
            frame
                .add(at.load(Ordering::Relaxed))
                .cast::<u64>()
                .read_unaligned()
        };
        if slot(&DM_SOME) == 0 {
            return row;
        }
        slot(&DM_USER)
    };
    decorate(row, user_id, DM_LEAD);
    row
}

const ICON_SIZE: f32 = gpui::icon_px(gpui::NAME_PIECE_PX);

const DM_LEAD: f32 = 4.0;

fn install_name(
    image: &Image<'static>,
    sites: &[usize],
    frame: Frame,
    closure_slot: Option<usize>,
    env: usize,
) {
    CLOSURE_SLOT.store(closure_slot.unwrap_or(ENV_IS_FRAME), Ordering::Release);
    ENV_USER_ID.store(env, Ordering::Release);
    let island = frame.island(raven_hook::x86::Abi::of(image).arg(3));
    for &site in sites {
        let Some(target) = callee_at(image, site) else {
            continue;
        };
        let _ = ORIG_NAME_CHILD.set(unsafe { std::mem::transmute::<usize, NameChildFn>(target) });
        match unsafe { image.hook_call(site, &island, name_child_detour as *const () as usize) } {
            Ok(_) => log::info!("desktop members: hooked the member name @ {site:#x}"),
            Err(err) => log::warn!("desktop members: member name hook failed: {err}"),
        }
    }
}

#[cfg(x86_desktop)]
type BuilderFn =
    unsafe extern "C" fn(u64, usize, usize, usize, usize, usize, usize, usize) -> *mut c_void;

#[cfg(x86_desktop)]
static ORIG_BUILDER: OnceLock<BuilderFn> = OnceLock::new();
#[cfg(x86_desktop)]
type AddNameFn = unsafe extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void;
#[cfg(x86_desktop)]
const ADDS: usize = 4;
#[cfg(x86_desktop)]
static ORIG_ADDS: [OnceLock<AddNameFn>; ADDS] = [const { OnceLock::new() }; ADDS];

#[cfg(x86_desktop)]
std::thread_local! {
   static BUILT_FOR: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

#[cfg(x86_desktop)]
fn install_builder(
    image: &Image<'static>,
    builder: usize,
    sites: &[usize],
    stack_args: usize,
    adds: &[usize],
) {
    let registers = raven_hook::x86::Abi::of(image).arg_regs().len();
    if registers + stack_args > 8 {
        log::warn!(
            "desktop members: the member name builder reads {stack_args} stack arguments, skipping"
        );
        return;
    }
    if adds.len() > ADDS {
        log::warn!("desktop members: {} member name adds, skipping", adds.len());
        return;
    }
    let _ = ORIG_BUILDER.set(unsafe { std::mem::transmute::<usize, BuilderFn>(builder) });
    for &site in sites {
        match unsafe { image.hook_call(site, &[], builder_detour as *const () as usize) } {
            Ok(target) if target == builder => {
                log::info!("desktop members: hooked the member name builder @ {site:#x}");
            }
            Ok(target) => log::warn!("desktop members: {site:#x} called {target:#x}"),
            Err(err) => log::warn!("desktop members: member name builder hook failed: {err}"),
        }
    }
    let detours: [usize; ADDS] = [
        add_name_detour::<0> as *const () as usize,
        add_name_detour::<1> as *const () as usize,
        add_name_detour::<2> as *const () as usize,
        add_name_detour::<3> as *const () as usize,
    ];
    for ((&site, detour), orig) in adds.iter().zip(detours).zip(&ORIG_ADDS) {
        let Some(target) = callee_at(image, site) else {
            continue;
        };
        let _ = orig.set(unsafe { std::mem::transmute::<usize, AddNameFn>(target) });
        match unsafe { image.hook_call(site, &[], detour) } {
            Ok(_) => log::info!("desktop members: hooked the member name add @ {site:#x}"),
            Err(err) => log::warn!("desktop members: member name add hook failed: {err}"),
        }
    }
}

#[cfg(x86_desktop)]
static ORIG_NODE_ADD: OnceLock<AddNameFn> = OnceLock::new();
#[cfg(x86_desktop)]
static NODE_USER_ID: AtomicUsize = AtomicUsize::new(0);

#[cfg(x86_desktop)]
fn install_node_row(image: &Image<'static>, row: rows::NodeRow) {
    let Some(target) = callee_at(image, row.add) else {
        return;
    };
    NODE_USER_ID.store(row.id, Ordering::Release);
    let _ = ORIG_NODE_ADD.set(unsafe { std::mem::transmute::<usize, AddNameFn>(target) });
    let island = row.frame.island(raven_hook::x86::Abi::of(image).arg(2));
    match unsafe { image.hook_call(row.add, &island, node_add_detour as *const () as usize) } {
        Ok(_) => log::info!(
            "desktop members: hooked the plain member name add @ {:#x}",
            row.add
        ),
        Err(err) => log::warn!("desktop members: plain member name hook failed: {err}"),
    }
}

#[cfg(x86_desktop)]
unsafe extern "C" fn node_add_detour(
    row: *mut c_void,
    name: *mut c_void,
    frame: *const u8,
) -> *mut c_void {
    let Some(orig) = ORIG_NODE_ADD.get() else {
        return row;
    };
    let row = unsafe { orig(row, name) };
    if row.is_null() || frame.is_null() || !MEMBERS.active() {
        return row;
    }
    let user_id = unsafe {
        frame
            .add(NODE_USER_ID.load(Ordering::Relaxed))
            .cast::<u64>()
            .read_unaligned()
    };
    if user_id < MIN_SNOWFLAKE {
        return row;
    }
    match std::panic::catch_unwind(|| MEMBERS.lookup(user_id)) {
        Ok(Some(drawn)) => crate::headers::append_to_node(row, drawn, ICON_SIZE),
        _ => row,
    }
}

#[cfg(x86_desktop)]
unsafe extern "C" fn add_name_detour<const SITE: usize>(
    row: *mut c_void,
    parts: *mut c_void,
) -> *mut c_void {
    let Some(orig) = ORIG_ADDS[SITE].get() else {
        return row;
    };
    let row = unsafe { orig(row, parts) };
    let user_id = BUILT_FOR.replace(0);
    if user_id < MIN_SNOWFLAKE || row.is_null() || !MEMBERS.active() {
        return row;
    }
    match std::panic::catch_unwind(|| MEMBERS.lookup(user_id)) {
        Ok(Some(drawn)) => crate::headers::append_to_node(row, drawn, ICON_SIZE),
        _ => row,
    }
}

#[cfg(x86_desktop)]
unsafe extern "C" fn builder_detour(
    user_id: u64,
    a1: usize,
    a2: usize,
    a3: usize,
    a4: usize,
    a5: usize,
    a6: usize,
    a7: usize,
) -> *mut c_void {
    let Some(orig) = ORIG_BUILDER.get() else {
        return std::ptr::null_mut();
    };
    BUILT_FOR.set(user_id);
    unsafe { orig(user_id, a1, a2, a3, a4, a5, a6, a7) }
}

unsafe extern "C" fn name_child_detour(
    out: *mut c_void,
    div: *mut c_void,
    child: *mut c_void,
    frame: *const u8,
) -> *mut c_void {
    let Some(orig) = ORIG_NAME_CHILD.get().copied() else {
        return out;
    };
    let row = unsafe { orig(out, div, child) };
    if !MEMBERS.active() || row.is_null() || frame.is_null() {
        return row;
    }
    let user_id = unsafe {
        let env = match CLOSURE_SLOT.load(Ordering::Relaxed) {
            ENV_IS_FRAME => frame,
            slot => frame.add(slot).cast::<*const u8>().read_unaligned(),
        };
        if env.is_null() {
            return row;
        }
        let id = env
            .add(ENV_USER_ID.load(Ordering::Relaxed))
            .cast::<*const u64>()
            .read_unaligned();
        if id.is_null() {
            return row;
        }
        id.read_unaligned()
    };
    decorate(row, user_id, 0.0);
    row
}

fn decorate(row: *mut c_void, user_id: u64, lead: f32) {
    if user_id < MIN_SNOWFLAKE {
        return;
    }
    if let Some(lines) = lines_for(user_id) {
        let _ = std::panic::catch_unwind(|| gpui::append_pieces(row, &lines, lead));
    }
}

fn lines_for(user_id: u64) -> Option<Vec<gpui::Piece>> {
    let lines = MEMBERS
        .lookup(user_id)?
        .iter()
        .filter(|item| !item.text.is_empty() || !item.icons.is_empty())
        .map(RenderedAccessory::piece)
        .collect::<Vec<_>>();
    (!lines.is_empty()).then_some(lines)
}

#[cfg(arm64_desktop)]
mod arm64 {
    use std::cell::Cell;

    use super::{
        AtomicUsize, DM_LEAD, DmRow, Image, MEMBERS, MIN_SNOWFLAKE, NameChildFn, OnceLock,
        Ordering, c_void, decorate,
    };

    type DmRowFn = unsafe extern "C" fn(
        *mut c_void,
        *mut c_void,
        *const u8,
        *mut c_void,
        *mut c_void,
    ) -> *mut c_void;

    static ORIG_MEMBER_NAME: OnceLock<NameChildFn> = OnceLock::new();
    static MEMBER_ENV_USER_ID: AtomicUsize = AtomicUsize::new(0);

    static ORIG_DM_ROW: OnceLock<DmRowFn> = OnceLock::new();
    static ORIG_DIV_CHILD_ANY: OnceLock<NameChildFn> = OnceLock::new();
    static DM_NAME_RETURN: AtomicUsize = AtomicUsize::new(0);
    static DM_PROPS_SOME: AtomicUsize = AtomicUsize::new(0);
    static DM_PROPS_USER: AtomicUsize = AtomicUsize::new(0);

    thread_local! {
       static ACTIVE_DM_USER: Cell<u64> = const { Cell::new(0) };
       static BUILT_FOR: Cell<u64> = const { Cell::new(0) };
    }

    type BuilderFn = unsafe extern "C" fn(
        u64,
        usize,
        usize,
        usize,
        usize,
        usize,
        usize,
        usize,
        f64,
        f64,
        f64,
        f64,
        f64,
        f64,
        f64,
        f64,
    ) -> *mut c_void;
    type AddNameFn = unsafe extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void;
    const ADDS: usize = 4;

    static ORIG_BUILDER: OnceLock<BuilderFn> = OnceLock::new();
    static ORIG_ADDS: [OnceLock<AddNameFn>; ADDS] = [const { OnceLock::new() }; ADDS];

    pub fn install_builder(
        image: &Image<'static>,
        builder: usize,
        stack_args: usize,
        adds: &[usize],
    ) {
        if stack_args > 0 {
            log::warn!(
                "desktop members: the member name builder reads {stack_args} stack arguments, skipping"
            );
            return;
        }
        let mut targets = adds
            .iter()
            .filter_map(|&site| {
                let word = u32::from_le_bytes(image.read(site, 4)?.try_into().ok()?);
                match raven_hook::arm64::decode(word, site) {
                    raven_hook::arm64::Insn::Bl { target } => Some(target),
                    _ => None,
                }
            })
            .collect::<Vec<_>>();
        targets.sort_unstable();
        targets.dedup();
        if targets.is_empty() || targets.len() > ADDS {
            log::warn!(
                "desktop members: {} member name add targets, skipping",
                targets.len()
            );
            return;
        }
        let Some(orig) = (unsafe {
            crate::hook::<BuilderFn>(
                image,
                builder,
                builder_detour as *const () as usize,
                "desktop members: member name builder hook failed",
            )
        }) else {
            return;
        };
        let _ = ORIG_BUILDER.set(orig);
        log::info!("desktop members: hooked the member name builder @ {builder:#x}");
        let detours: [usize; ADDS] = [
            add_name_detour::<0> as *const () as usize,
            add_name_detour::<1> as *const () as usize,
            add_name_detour::<2> as *const () as usize,
            add_name_detour::<3> as *const () as usize,
        ];
        for ((target, detour), slot) in targets.into_iter().zip(detours).zip(&ORIG_ADDS) {
            if let Some(orig) = unsafe {
                crate::hook::<AddNameFn>(
                    image,
                    target,
                    detour,
                    "desktop members: member name add hook failed",
                )
            } {
                let _ = slot.set(orig);
                log::info!("desktop members: hooked the member name add @ {target:#x}");
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    unsafe extern "C" fn builder_detour(
        user_id: u64,
        a1: usize,
        a2: usize,
        a3: usize,
        a4: usize,
        a5: usize,
        a6: usize,
        a7: usize,
        f0: f64,
        f1: f64,
        f2: f64,
        f3: f64,
        f4: f64,
        f5: f64,
        f6: f64,
        f7: f64,
    ) -> *mut c_void {
        let Some(orig) = ORIG_BUILDER.get() else {
            return std::ptr::null_mut();
        };
        BUILT_FOR.set(user_id);
        unsafe {
            orig(
                user_id, a1, a2, a3, a4, a5, a6, a7, f0, f1, f2, f3, f4, f5, f6, f7,
            )
        }
    }

    unsafe extern "C" fn add_name_detour<const SITE: usize>(
        row: *mut c_void,
        parts: *mut c_void,
    ) -> *mut c_void {
        let Some(orig) = ORIG_ADDS[SITE].get() else {
            return row;
        };
        let row = unsafe { orig(row, parts) };
        let user_id = BUILT_FOR.replace(0);
        if user_id < MIN_SNOWFLAKE || row.is_null() || !MEMBERS.active() {
            return row;
        }
        match std::panic::catch_unwind(|| MEMBERS.lookup(user_id)) {
            Ok(Some(drawn)) => crate::headers::arm64::append_to_node(row, drawn, super::ICON_SIZE),
            _ => row,
        }
    }

    pub fn install_member(image: &Image<'static>, closure: usize, env_user_id: usize) {
        MEMBER_ENV_USER_ID.store(env_user_id, Ordering::Release);
        if let Some(orig) = unsafe {
            crate::hook_sret::<NameChildFn>(
                image,
                closure,
                member_name_detour as *const () as usize,
                "desktop members: member name hook failed",
            )
        } {
            let _ = ORIG_MEMBER_NAME.set(orig);
            log::info!(
                "desktop members: hooked member name closure @ {closure:#x} (env +{env_user_id:#x})"
            );
        }
    }

    pub fn install_dm(image: &Image<'static>, row: &DmRow, child: usize) {
        DM_PROPS_SOME.store(row.some, Ordering::Release);
        DM_PROPS_USER.store(row.user, Ordering::Release);
        DM_NAME_RETURN.store(row.site + 4, Ordering::Release);
        let hooked = unsafe {
            let Some(orig_row) = crate::hook_sret::<DmRowFn>(
                image,
                row.func,
                dm_row_detour as *const () as usize,
                "desktop members: DM row hook failed",
            ) else {
                return;
            };
            let _ = ORIG_DM_ROW.set(orig_row);
            match image.hook_sret_entry(child, div_child_any_detour as *const () as usize, Some(3))
            {
                Ok(orig) => {
                    let _ = ORIG_DIV_CHILD_ANY.set(std::mem::transmute::<usize, NameChildFn>(orig));
                    true
                }
                Err(err) => {
                    log::warn!("desktop members: DM child hook failed: {err}");
                    false
                }
            }
        };
        if hooked {
            log::info!(
                "desktop members: hooked DM row @ {:#x} (name @ {:#x}, child {child:#x})",
                row.func,
                row.site
            );
        }
    }

    unsafe extern "C" fn member_name_detour(
        out: *mut c_void,
        row: *mut c_void,
        env: *mut c_void,
    ) -> *mut c_void {
        let Some(orig) = ORIG_MEMBER_NAME.get().copied() else {
            return out;
        };
        let result = unsafe { orig(out, row, env) };
        if !MEMBERS.active() || result.is_null() || env.is_null() {
            return result;
        }
        let user_id = unsafe {
            let id_ptr = env
                .cast::<u8>()
                .add(MEMBER_ENV_USER_ID.load(Ordering::Relaxed))
                .cast::<*const u64>()
                .read_unaligned();
            if id_ptr.is_null() {
                return result;
            }
            id_ptr.read_unaligned()
        };
        decorate(result, user_id, 0.0);
        result
    }

    unsafe extern "C" fn dm_row_detour(
        out: *mut c_void,
        a0: *mut c_void,
        props: *const u8,
        a2: *mut c_void,
        a3: *mut c_void,
    ) -> *mut c_void {
        let Some(orig) = ORIG_DM_ROW.get().copied() else {
            return out;
        };
        #[cfg(target_os = "macos")]
        if !a3.is_null() && crate::redraw::available() {
            unsafe {
                let app = a3.cast::<*mut c_void>().read();
                crate::redraw::observe_app(app);
                crate::redraw::capture(crate::redraw::Target::Dms, a2);
            }
        }
        let user_id = if MEMBERS.active() && !props.is_null() {
            unsafe {
                let some = props
                    .add(DM_PROPS_SOME.load(Ordering::Relaxed))
                    .cast::<u64>()
                    .read_unaligned();
                if some != 0 {
                    props
                        .add(DM_PROPS_USER.load(Ordering::Relaxed))
                        .cast::<u64>()
                        .read_unaligned()
                } else {
                    0
                }
            }
        } else {
            0
        };
        let prev_user = ACTIVE_DM_USER.replace(user_id);
        let res = unsafe { orig(out, a0, props, a2, a3) };
        ACTIVE_DM_USER.set(prev_user);
        res
    }

    unsafe extern "C" fn div_child_any_detour(
        out: *mut c_void,
        div: *mut c_void,
        child: *mut c_void,
        ret: usize,
    ) -> *mut c_void {
        let Some(orig) = ORIG_DIV_CHILD_ANY.get().copied() else {
            return out;
        };
        let row = unsafe { orig(out, div, child) };
        let user_id = ACTIVE_DM_USER.get();
        if ret == DM_NAME_RETURN.load(Ordering::Relaxed) && user_id != 0 && !row.is_null() {
            decorate(row, user_id, DM_LEAD);
        }
        row
    }
}
