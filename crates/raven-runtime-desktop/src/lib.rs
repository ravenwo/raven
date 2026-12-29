#![cfg(any(windows, target_os = "macos", target_os = "linux"))]

mod accessories;
mod avatar_viewer;
mod backdrop;
mod badges;
mod backup;
mod builtins;
mod cache;
mod call_buttons;
mod call_idle;
#[cfg(windows)]
#[path = "compat/channel.rs"]
mod channel;
mod channel_gate;
mod channels;
mod clients;
mod codecs;
mod commands;
mod completions;
mod composer;
mod config;
mod context_menu;
mod counts;
#[cfg(any(x86_desktop, target_os = "macos"))]
mod ctrl_enter;
mod discord;
mod discord_pins;
#[cfg(any(windows, target_os = "linux"))]
mod discord_prompt;
#[cfg(any(windows, target_os = "linux"))]
mod discord_update;
mod discord_version;
#[cfg(any(windows, target_os = "linux"))]
#[path = "compat/distro.rs"]
mod distro;
mod diagnostics;
mod double_click;
mod edge_scroll;
mod elements;
mod emoji;
#[cfg(x86_desktop)]
mod favorite_media;
mod fetch;
mod floating_panels;
mod folder_icons;
mod forward;
mod frames;
mod gateway_send;
mod gif_menu;
#[cfg(any(x86_desktop, arm64_desktop))]
mod gif_paste;
mod gif_picker;
mod gpui;
#[cfg(any(x86_desktop, target_os = "macos"))]
mod gpui_actions;
mod gpui_font;
#[cfg(any(x86_desktop, target_os = "macos"))]
mod gpui_shortcuts;
mod gpui_theme;
mod headers;
mod health;
mod holds;
mod icons;
mod js;
#[cfg(target_os = "macos")]
mod krisp;
mod located;
mod looks;
pub mod mana_theme;
mod managed;
mod markup;
mod members;
mod message;
#[cfg(x86_desktop)]
mod message_fade;
mod modal;
mod notices;
mod observers;
mod onboarding;
mod os;
mod pending_delete;
mod reactions;
#[cfg(any(x86_desktop, target_os = "macos"))]
mod read_state;
mod ready;
mod recovery;
#[cfg(any(x86_desktop, target_os = "macos"))]
mod redraw;
#[cfg(windows)]
mod restart;
mod rich_presence;
mod roles;
mod rows;
mod selectable;
mod server_list;
mod server_tooltip;
mod settings;
mod shortcuts;
mod sidebar;
mod slider;
mod sound_volume;
mod spotify;
mod sticker;
mod stream;
mod super_reactions;
mod theme_catalog;
#[cfg(target_os = "linux")]
mod titlebar;
mod toolbar;
mod unread_badge;
mod user_link;
mod user_panel;
mod user_settings;
#[cfg(windows)]
#[path = "compat/version_info.rs"]
mod version_info;
mod views;
#[cfg(any(x86_desktop, target_os = "macos"))]
mod voice;
#[cfg(any(x86_desktop, arm64_desktop))]
mod voice_join;
#[cfg(all(target_os = "linux", x86_desktop))]
mod wheel;
#[cfg(all(target_os = "linux", x86_desktop))]
mod window_track;

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, LazyLock, Mutex, PoisonError},
    time::{Duration, Instant},
};

use raven_hook::image::Image;
use raven_runtime::{
    ButtonSpec, ButtonStyle, ChoiceSpec, Decoration, DiscordBuild, Error, FloatingPanelLook, Here,
    Holding, IconSpec, Look, LookError, MountSlot, Notice, PageControl, PageEvent, PageKind,
    PageNode, PageSpec, PanelSpec, Picker, Platform, Plugin, ShortcutSpec, Started, ThemeInfo,
    Tweak, UiRefusal, WasmAction, WasmCompletions, WasmDecorator, WasmGifAction, WasmTab,
    account::FrontAccount,
    discord::{Authorization, DiscordError},
    fetch::{FetchError, Request, Response},
    permissions::{Permission, Permissions},
    remote::{self, Done},
    store::{self, Rows, StoreError},
};
use raven_sigs::registry::GatewayRegistry;
use rquickjs::{Ctx, Object};

use crate::os::{DesktopOs, Os};
use crate::{call_idle::Timer, composer::buttons, counts::Count, holds::Hold};

struct Desktop;

static MOUNTED: LazyLock<Mutex<HashMap<u64, MountSlot>>> = LazyLock::new(Mutex::default);

static PAGES: LazyLock<Mutex<HashMap<u64, u64>>> = LazyLock::new(Mutex::default);

const fn panel_chrome(look: &FloatingPanelLook) -> floating_panels::Chrome {
    floating_panels::Chrome {
        drag_anywhere: look.drag_anywhere,
        minimizable: look.minimizable,
        closable: look.closable,
        max_height: look.max_height,
        width: look.width,
        min_width: look.min_width,
        max_width: look.max_width,
    }
}

fn page_header(id: u64, page: &PageSpec) -> Option<Arc<floating_panels::HeaderExtra>> {
    page.header.as_ref().map(|root| {
        Arc::new(floating_panels::HeaderExtra {
            root: root.clone(),
            on_event: Arc::new(move |event| raven_runtime::wasm_page_event(id, event)),
        })
    })
}

fn page_modal(id: u64, page: &PageSpec, footer: bool) -> modal::PageModalSpec {
    let mut root = page.root.clone();
    let mut sections = Vec::with_capacity(3);
    let main = root
        .children
        .last()
        .filter(|_| footer && page.dialog.is_none())
        .and_then(|last| match &last.kind {
            PageKind::Button {
                label,
                style: ButtonStyle::Primary,
                disabled: false,
                ..
            } => Some((last.key, label.clone())),
            _ => None,
        });
    if let Some((key, label)) = main {
        root.children.pop();
        sections.push(modal::ModalSection::Footer(vec![modal::ModalButton {
            label,
            icon: None,
            size: None,
            danger: false,
            primary: true,
            on_press: Arc::new(move || {
                raven_runtime::wasm_page_event(id, PageEvent::Pressed(key));
            }),
        }]));
    }
    if let Some(dialog) = &page.dialog {
        sections.push(modal::ModalSection::Dialog {
            subtitle: dialog.subtitle.clone(),
            size: dialog.size,
        });
        let mut buttons = Vec::new();
        if let Some(footer) = &dialog.footer {
            footer_buttons(id, footer, &mut buttons);
        }
        sections.push(modal::ModalSection::Footer(buttons));
    }
    sections.insert(
        0,
        modal::ModalSection::Tree {
            page: id,
            root,
            on_event: Arc::new(move |event| raven_runtime::wasm_page_event(id, event)),
        },
    );
    modal::PageModalSpec {
        title: page.title.clone(),
        sections,
        frames: Vec::new(),
    }
}

fn footer_buttons(id: u64, node: &PageNode, buttons: &mut Vec<modal::ModalButton>) {
    if let PageKind::Button {
        label,
        style,
        active,
        disabled,
        ..
    } = &node.kind
    {
        let (key, disabled) = (node.key, *disabled);
        buttons.push(modal::ModalButton {
            label: label.clone(),
            icon: None,
            size: None,
            danger: *style == ButtonStyle::Danger && !disabled,
            primary: (*style == ButtonStyle::Primary || *active) && !disabled,
            on_press: Arc::new(move || {
                if !disabled {
                    raven_runtime::wasm_page_event(id, PageEvent::Pressed(key));
                }
            }),
        });
    }
    for child in &node.children {
        footer_buttons(id, child, buttons);
    }
}

#[derive(serde::Deserialize)]
struct DialogRequest {
    title: Option<String>,
    message: Option<String>,
    text: Option<String>,
    monospace: Option<bool>,
    highlight: Option<bool>,
    options: Option<Vec<DialogItem>>,
}

#[derive(serde::Deserialize)]
#[serde(untagged)]
enum DialogItem {
    Label(String),
    Item {
        label: String,
        #[serde(default)]
        danger: bool,
    },
}

#[derive(serde::Serialize)]
struct DialogAnswer {
    index: i32,
}

#[derive(serde::Serialize)]
struct HealthReply {
    patches: Vec<health::Patch>,
    window_seen: bool,
    modal_rendered: bool,
    drawn_slots: Vec<MountSlot>,
}

pub(crate) const X86_CODE: bool = cfg!(target_arch = "x86_64");

unsafe fn typed<F: Copy>(hooked: Result<usize, raven_hook::Error>, what: &str) -> Option<F> {
    const { assert!(size_of::<F>() == size_of::<usize>()) };
    match hooked {
        Ok(orig) => Some(unsafe { std::mem::transmute_copy::<usize, F>(&orig) }),
        Err(err) => {
            log::warn!("{what}: {err}");
            None
        }
    }
}

pub(crate) unsafe fn hook<F: Copy>(
    image: &Image<'static>,
    target: usize,
    detour: usize,
    what: &str,
) -> Option<F> {
    unsafe { typed(image.hook_entry(target, detour), what) }
}

pub(crate) unsafe fn hook_call<F: Copy>(
    image: &Image<'static>,
    site: usize,
    detour: usize,
    what: &str,
) -> Option<F> {
    unsafe { typed(image.hook_call(site, &[], detour), what) }
}

pub(crate) unsafe fn hook_sret<F: Copy>(
    image: &Image<'static>,
    target: usize,
    detour: usize,
    what: &str,
) -> Option<F> {
    #[cfg(arm64_desktop)]
    let hooked = unsafe { image.hook_sret_entry(target, detour, None) };
    #[cfg(not(arm64_desktop))]
    let hooked = unsafe { image.hook_entry(target, detour) };
    unsafe { typed(hooked, what) }
}

pub(crate) fn sret_wrap(addr: usize) -> Result<usize, &'static str> {
    if X86_CODE {
        Ok(addr)
    } else {
        raven_hook::image::sret_caller(addr).ok_or("no memory for sret caller thunk")
    }
}

static PREPARED: Mutex<Option<(Image<'static>, &'static GatewayRegistry)>> = Mutex::new(None);

#[expect(
    clippy::too_many_lines,
    reason = "one line per feature, in install order"
)]
pub fn prepare(home: &Path) -> Result<(), Error> {
    use health::{critical, feature, require};

    raven_runtime::set_platform(&Desktop);
    let image = raven_runtime::target()?;
    located::load(&image, home);
    let ix = located::LazyIndex::new(&image);
    located::prefetch(&ix);
    critical("access_gate", open_access_gate(&image, &ix));
    open_gate_extras(&image, &ix);
    match config::read(home) {
        Some(config) if config.patch_build_expiry => {
            feature("build_expiry", || remove_build_expiry(&image, &ix));
        }
        Some(_) => {}
        None => {
            log::warn!("launcher.conf exists but cannot be read, leaving build expiry as shipped")
        }
    }
    settings::install(&image, &ix);
    critical(
        "gpui",
        require(gpui::located(), "GPUI builders did not decode"),
    );
    critical(
        "settings",
        require(
            settings::hooked(),
            "the User Settings section render is not hooked",
        ),
    );
    #[cfg(windows)]
    feature("restart", || restart::install(&image));
    #[cfg(windows)]
    modal::install_redraw(&ix);
    #[cfg(any(x86_desktop, target_os = "macos"))]
    feature("targeted_redraw", || redraw::install(&image, &ix));
    modal::install(&image, &ix);
    #[cfg(any(x86_desktop, target_os = "macos"))]
    feature("gpui_shortcuts", || gpui_shortcuts::install(&image, &ix));
    #[cfg(any(x86_desktop, target_os = "macos"))]
    feature("ctrl_enter", || ctrl_enter::install(&image, &ix));
    feature("modal_dismiss", || modal::install_dismiss(&ix));
    if X86_CODE {
        selectable::install(&ix);
        edge_scroll::install(&ix);
    }
    #[cfg(all(target_os = "linux", x86_desktop))]
    feature("window_track", || window_track::install(&ix));
    let modal = require(modal::hooked(), "Workspace::render_overlays is not hooked");
    health::record("notices", health::Kind::Feature, modal.clone());
    critical("modal", modal);
    feature("context_menu", || context_menu::install(&image, &ix));
    feature("gif_menu", || gif_menu::install(&image, &ix));
    feature("completions", || completions::install(&image, &ix));
    feature("double_click", || double_click::pane::install(&ix));
    feature("clients", || clients::install(&image, &ix));
    feature("user_settings", || user_settings::install(&ix));
    #[cfg(any(x86_desktop, target_os = "macos"))]
    feature("voice", || voice::install(&ix));
    #[cfg(any(x86_desktop, target_os = "macos"))]
    feature("mark_read", || read_state::install(&ix));
    #[cfg(any(x86_desktop, target_os = "macos"))]
    feature("gpui_actions", || gpui_actions::install(&ix));
    feature("builtin_commands", || builtins::install(&image, &ix));
    let header = X86_CODE.then(|| headers::locate(&image, &ix));
    feature("accessories", || accessories::install(&image, &ix));
    feature("profile_roles", || roles::install(&ix));
    feature("members", || members::install(&image, &ix));
    feature("channels", || channels::install(&image, &ix));
    if let Some(header) = header {
        feature("headers", || headers::install(&image, header));
    } else {
        #[cfg(arm64_desktop)]
        feature("headers", || headers::arm64::install(&image, &ix));
    }
    feature("unread_badge", || unread_badge::install(&image, &ix));
    feature("counts", || counts::install(&image, &ix));
    feature("server_tooltip", || server_tooltip::install(&image, &ix));
    feature("folder_icons", || folder_icons::install(&image, &ix));
    feature("server_list", || server_list::install(&image, &ix));
    feature("avatar_viewer", || avatar_viewer::install(&image, &ix));
    #[cfg(x86_desktop)]
    feature("favorite_media", || favorite_media::install(&image, &ix));
    feature("icons", || icons::install(&image, &ix));
    feature("composer", || composer::install(&ix));
    feature("composer_buttons", || {
        composer::buttons::install(&image, &ix)
    });
    feature("gif_picker", || gif_picker::install(&image, &ix));
    feature("user_panel", || user_panel::install(&image, &ix));
    if X86_CODE {
        views::install(&ix);
    }
    feature("spotify", || spotify::install(&ix));
    feature("sidebar", || sidebar::install(&image, &ix));
    feature("forward", || forward::install(&ix));
    feature("user_link", || user_link::install(&ix));
    feature("reactions", || reactions::install(&ix));
    feature("super_reactions", || super_reactions::install(&image, &ix));
    #[cfg(target_os = "linux")]
    feature("titlebar", || titlebar::install(&image, &ix));
    feature("toolbar", || toolbar::install(&image, &ix));
    feature("badges", || badges::install(&image, &ix));
    feature("emoji", || emoji::install(&image, &ix));
    feature("sticker", || sticker::install(&image, &ix));
    #[cfg(any(x86_desktop, arm64_desktop))]
    feature("gif_paste", || gif_paste::install(&image, &ix));
    #[cfg(any(x86_desktop, arm64_desktop))]
    feature("voice_join", || voice_join::install(&image, &ix));
    feature("stream", || stream::install(&image, &ix));
    feature("codecs", || codecs::install(&image, &ix));
    #[cfg(all(target_os = "linux", x86_desktop))]
    feature("wheel", || wheel::install(&image, &ix));
    #[cfg(x86_desktop)]
    feature("message_fade", || message_fade::install(&image, &ix));
    feature("call_buttons", || call_buttons::install(&image, &ix));
    feature("call_idle_dm", || call_idle::install_dm(&image, &ix));
    feature("call_idle_afk", || {
        call_idle::install_guild_afk(&image, &ix)
    });
    feature("sound_volume", || sound_volume::install(&image, &ix));
    feature("gpui_font", || gpui_font::install(&image, &ix));
    feature("mana_theme", || mana_theme::install(&image, &ix));
    feature("gpui_theme", || gpui_theme::install(&image, &ix));
    feature("element_rules", || elements::install(&image, &ix));
    feature("window_frames", || frames::install(&ix));
    feature("os_redraw", || Os::install(&image, &ix));
    #[cfg(target_os = "macos")]
    feature("krisp", || krisp::install(&image));
    #[cfg(target_os = "linux")]
    feature("shortcuts", || {
        if shortcuts::linux::install() {
            raven_ui_desktop::set_pointer_source(shortcuts::linux::pointer_now);
        }
    });
    let walked = located::get("registry::gateway", || {
        GatewayRegistry::locate(&image)
            .map(|walked| walked.entries().to_vec())
            .map_err(|err| err.to_string())
    });
    let registry = walked.map_or_else(
        |_| raven_runtime::hook(&image),
        |entries| raven_runtime::hook_walked(&image, GatewayRegistry::from_entries(entries)),
    );
    critical(
        "gateway",
        registry.as_ref().map(|_| ()).map_err(ToString::to_string),
    );
    if registry.is_ok() {
        feature("ready", || ready::install(&image, &ix));
        #[cfg(arm64_desktop)]
        feature("direct_calls", || route_direct_calls(&image));
        discord::install(&image, &ix);
        critical(
            "discord",
            require(discord::hooked(), "the HTTP transport is not hooked"),
        );
        feature("gateway_send", || gateway_send::install(&image, &ix));
        feature("dispatch_observers", || observers::install(&image, &ix));
        feature("optimistic_delete", || {
            accessories::install_optimistic_delete(&image, &ix);
        });
        feature("pending_delete", || pending_delete::install(&image, &ix));
    }
    feature("message", || message::install(&ix));
    health::log_summary();
    located::save();
    drop(ix);
    *PREPARED.lock().unwrap_or_else(PoisonError::into_inner) = Some((image, registry?));
    Ok(())
}

pub fn open_gate_only(home: &Path) -> Result<(), Error> {
    raven_runtime::set_platform(&Desktop);
    let image = raven_runtime::target()?;
    let ix = located::LazyIndex::new(&image);
    let _ = open_access_gate(&image, &ix);
    open_gate_extras(&image, &ix);
    match config::read(home) {
        Some(config) if config.patch_build_expiry => {
            remove_build_expiry(&image, &ix);
        }
        Some(_) => {}
        None => {
            log::warn!("launcher.conf exists but cannot be read, leaving build expiry as shipped")
        }
    }
    #[cfg(windows)]
    restart::install(&image);
    Ok(())
}

pub fn start(home: PathBuf, bundled: Vec<Plugin>) -> Result<Started, Error> {
    mana_theme::load_persisted(&home);
    raven_runtime::update::adopt_staged(&home, &home.join("plugins"));
    let prepared = PREPARED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take();
    if let Some((image, registry)) = prepared {
        return raven_runtime::start_hooked(&Desktop, image, registry, home, bundled);
    }
    let started = (|| {
        let image = raven_runtime::target()?;
        let registry = raven_runtime::hook(&image)?;
        let ix = located::LazyIndex::new(&image);
        discord::install(&image, &ix);
        gateway_send::install(&image, &ix);
        observers::install(&image, &ix);
        raven_runtime::start_hooked(&Desktop, image, registry, home, bundled)
    })();
    if started.is_err() && !health::snapshot().critical_failures().is_empty() {
        recovery::start();
    }
    started
}

fn open_access_gate(
    image: &Image<'static>,
    ix: &crate::located::LazyIndex<'_>,
) -> Result<(), String> {
    const ALLOWED: [u8; 3] = [0xB0, 0x02, 0xC3];

    let allowed = if X86_CODE {
        &ALLOWED[..]
    } else {
        &raven_sigs::locate::NO_GATE[..]
    };
    let access = located::ACCESS_GATE
        .get(ix)
        .inspect_err(|err| log::warn!("access gate: {err}, leaving it"))?;
    match unsafe { image.write_code(access, allowed) } {
        Ok(()) => {
            log::info!("access gate: open");
            Ok(())
        }
        Err(err) => {
            log::error!("access gate: {err}");
            Err(err.to_string())
        }
    }
}

fn open_gate_extras(image: &Image<'static>, ix: &located::LazyIndex<'_>) {
    health::feature("notification_gate", || close_enforced(image, ix));
    #[cfg(target_os = "macos")]
    if !X86_CODE {
        health::feature("webview_pages", || keep_pages_over_frame(image, ix));
    }
}

fn close_enforced(image: &Image<'static>, ix: &located::LazyIndex<'_>) {
    use raven_sigs::locate::{RETURN_FALSE, X86_RETURN_FALSE, apply_all};
    let answer: &[u8] = if X86_CODE {
        &X86_RETURN_FALSE
    } else {
        &RETURN_FALSE
    };
    let enforced = located::get("locate::access_enforced", || {
        raven_sigs::locate::access_enforced(ix).map(|func| func.start)
    });
    let written = enforced.map_or_else(
        |_| {
            located::get("locate::access_enforced_inline", || {
                raven_sigs::locate::access_enforced_inline(ix)
            })
            .map_err(|err| format!("{err}, message alerts stay off"))
            .and_then(|patches| {
                unsafe { apply_all(image, &patches, true) }.map_err(|err| err.to_string())
            })
        },
        |at| unsafe { image.write_code(at, answer) }.map_err(|err| err.to_string()),
    );
    match written {
        Ok(()) => log::info!("access gate: not enforced, message alerts are on"),
        Err(err) => log::warn!("access gate: {err}"),
    }
}

#[cfg(target_os = "macos")]
fn keep_pages_over_frame(image: &Image<'static>, ix: &located::LazyIndex<'_>) {
    use raven_sigs::locate::macos::PagesGate;

    let gate = match located::get("macos::pages_under_frame", || {
        raven_sigs::locate::macos::pages_under_frame(ix)
    }) {
        Ok(gate) => gate,
        Err(err) => {
            log::warn!("webview pages_under_frame: {err}, leaving it");
            return;
        }
    };
    let written = match &gate {
        PagesGate::Func(func) => unsafe {
            image.write_code(*func, &raven_sigs::locate::RETURN_FALSE)
        },
        PagesGate::Loads(loads) => loads.iter().try_for_each(|load| {
            let zero = (0x5280_0000_u32 | u32::from(load.reg)).to_le_bytes();
            unsafe { image.write_code(load.at, &zero) }
        }),
    };
    match written {
        Ok(()) => log::info!("webview: pages_under_frame disabled @ {gate:x?}"),
        Err(err) => log::error!("webview pages_under_frame: {err}"),
    }
}

#[cfg(arm64_desktop)]
fn route_direct_calls(image: &Image<'static>) {
    let detour = raven_runtime::gateway::entry_detour_with_fallback();
    let handlers = raven_runtime::gateway::handlers();
    let mut hooked = 0;
    for &handler in &handlers {
        match unsafe { image.hook_entry_with_fallback(handler, detour) } {
            Ok(trampoline) => {
                raven_runtime::gateway::call_handler_through(handler, trampoline);
                hooked += 1;
            }
            Err(err) => log::warn!("desktop: gateway handler {handler:#x} not hooked: {err}"),
        }
    }
    log::info!(
        "desktop: {hooked} of {} gateway handlers hooked for direct calls",
        handlers.len()
    );
}

fn remove_build_expiry(image: &Image<'static>, ix: &crate::located::LazyIndex<'_>) {
    let found = match located::BUILD_EXPIRY.get(ix) {
        Ok(found) => found,
        Err(err) => {
            log::warn!("build expiry: {err}, leaving it");
            return;
        }
    };
    let Some(never) = image.read(found.tail, found.len).map(<[u8]>::to_vec) else {
        log::warn!(
            "build expiry: the tail at {:#x} is not mapped, leaving it",
            found.tail
        );
        return;
    };
    match unsafe { image.write_code(found.state, &never) } {
        Ok(()) => log::info!("build expiry: off"),
        Err(err) => log::error!("build expiry: {err}"),
    }
}

impl Platform for Desktop {
    fn send(&self, request: &Request) -> Result<Response, FetchError> {
        fetch::send(request)
    }

    fn query(&self, database: &Path, sql: &str, args: &[String]) -> Result<Rows, StoreError> {
        raven_runtime::store::sqlite(database, sql, args)
    }

    fn discord(
        &self,
        method: &str,
        path: &str,
        headers: Vec<(String, String)>,
        body: Vec<u8>,
    ) -> Result<Response, DiscordError> {
        discord::send(method, path, headers, body)
    }

    fn authorize(&self, request: &Authorization) -> Result<String, DiscordError> {
        discord::authorize(request)
    }

    #[cfg(any(x86_desktop, target_os = "macos"))]
    fn mark_read(&self, guilds: &[u64]) -> Result<(), DiscordError> {
        read_state::mark_read(guilds)
    }

    fn set_game_activity(&self, shown: bool) -> Result<(), DiscordError> {
        user_settings::set_switch(user_settings::GAME_ACTIVITY, shown)
    }

    fn show_activity(
        &self,
        plugin: &str,
        application: u64,
        activity: &serde_json::Value,
    ) -> Result<(), raven_runtime::PresenceRefusal> {
        rich_presence::show(plugin, application, activity)
    }

    fn clear_activity(&self, plugin: &str) {
        rich_presence::clear(plugin);
    }

    fn set_account_switch(&self, key: &str, on: bool) -> Result<(), DiscordError> {
        user_settings::set_switch(key, on)
    }

    #[cfg(any(x86_desktop, target_os = "macos"))]
    fn voice(&self, action: raven_runtime::VoiceAction) -> Result<(), DiscordError> {
        voice::run(action)
    }

    fn front_account(&self) -> FrontAccount {
        let Some(state) = raven_runtime::state() else {
            return FrontAccount::NotReady;
        };
        raven_runtime::store::front_account(&state.files_dir())
            .and_then(|id| id.parse().ok())
            .map_or(FrontAccount::Untracked, FrontAccount::User)
    }

    fn mount_button(
        &self,
        _plugin: &str,
        slot: MountSlot,
        id: u64,
        button: &ButtonSpec,
    ) -> Result<(), UiRefusal> {
        let drawn = match slot {
            MountSlot::ComposerActions => buttons::hooked(),
            MountSlot::AccountActions => buttons::account_hooked(),
            MountSlot::HeaderActions => toolbar::ready(),
            MountSlot::ServerList => server_list::ready(),
            MountSlot::GifPicker => gif_picker::buttons_ready(),
        };
        if !drawn {
            return Err(UiRefusal::NotFoundInThisBuild);
        }
        MOUNTED
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(id, slot);
        self.update_button(id, button);
        Ok(())
    }

    fn update_button(&self, id: u64, button: &ButtonSpec) {
        const ACCENT: u32 = 0xFF58_65F2;
        const DIMMED: u32 = 0x3800_0000;

        let slot = MOUNTED
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&id)
            .copied();
        let label = button.label.clone();
        let danger = button.style == ButtonStyle::Danger;
        let tint = if danger {
            Some(mana_theme::color_to_argb(
                mana_theme::read_token("status-danger")
                    .unwrap_or_else(|| mana_theme::raven_palette().danger),
            ))
        } else {
            button.active.then_some(ACCENT)
        };
        let background = danger.then_some(DIMMED);
        match slot {
            Some(slot @ (MountSlot::ComposerActions | MountSlot::AccountActions)) => {
                let place = if slot == MountSlot::AccountActions {
                    buttons::Place::Account
                } else {
                    buttons::Place::Composer
                };
                let icon = button.icon.as_ref().and_then(icons::path);
                buttons::set(
                    place,
                    buttons::Button {
                        id,
                        label,
                        tint,
                        background,
                        icon,
                    },
                );
            }
            Some(MountSlot::HeaderActions) => {
                let name = match &button.icon {
                    Some(IconSpec::Mana(name)) => Some(name.as_str()),
                    Some(IconSpec::Svg(_) | IconSpec::Url(_)) | None => None,
                };
                let icon = context_menu::map_icon(name).or_else(|| context_menu::map_icon(None));
                if let Some(icon) = icon {
                    toolbar::set(id, icon, label, 0);
                }
            }
            Some(MountSlot::ServerList) => server_list::set(server_list::Button { id, label }),
            Some(MountSlot::GifPicker) => gif_picker::set_button(
                buttons::Button {
                    id,
                    label,
                    tint,
                    background,
                    icon: button.icon.as_ref().and_then(icons::path),
                },
                button.menu.clone(),
            ),
            None => {}
        }
    }

    fn unmount(&self, id: u64) {
        let slot = MOUNTED
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&id);
        match slot {
            Some(MountSlot::ComposerActions | MountSlot::AccountActions) => buttons::remove(&[id]),
            Some(MountSlot::HeaderActions) => toolbar::remove(id),
            Some(MountSlot::ServerList) => server_list::remove(&[id]),
            Some(MountSlot::GifPicker) => gif_picker::remove(id),
            None => folder_icons::remove(id),
        }
    }

    fn set_folder_icon(&self, id: u64, folder: u64, url: &str) -> Result<(), UiRefusal> {
        if folder_icons::set(id, folder, url) {
            Ok(())
        } else {
            Err(UiRefusal::NotFoundInThisBuild)
        }
    }

    fn add_shortcut(&self, id: u64, mut shortcut: ShortcutSpec) -> Result<(), UiRefusal> {
        shortcut.key = shortcuts::key_name(&shortcut.key).ok_or(UiRefusal::NotFoundInThisBuild)?;
        shortcuts::hold_wasm(id, shortcut);
        Ok(())
    }

    fn remove_shortcut(&self, id: u64) {
        shortcuts::release_wasm(id);
    }

    fn user_panels(&self) -> Result<(), UiRefusal> {
        if user_panel::hooked() {
            Ok(())
        } else {
            Err(UiRefusal::NotFoundInThisBuild)
        }
    }

    fn show_user_panel(&self, id: u64, panel: Option<&PanelSpec>) {
        let Some(panel) = panel else {
            user_panel::remove(&[id]);
            return;
        };
        user_panel::set(user_panel::Panel {
            id,
            image: panel.image.clone(),
            title: panel.title.clone(),
            subtitle: panel.subtitle.clone(),
            progress: panel
                .progress
                .as_ref()
                .map(|progress| user_panel::Progress {
                    value: progress.value,
                    start: progress.start.clone(),
                    end: progress.end.clone(),
                }),
            buttons: panel
                .buttons
                .iter()
                .map(|button| user_panel::Button {
                    id: button.id,
                    label: button.label.clone(),
                    icon: button.icon.as_ref().and_then(icons::path),
                    active: button.active,
                })
                .collect(),
        });
    }

    fn remove_user_panel(&self, id: u64) {
        user_panel::remove(&[id]);
    }

    fn open_floating_panel(
        &self,
        id: u64,
        page: &PageSpec,
        look: &FloatingPanelLook,
    ) -> Result<(), UiRefusal> {
        if !floating_panels::supported() {
            return Err(UiRefusal::NotFoundInThisBuild);
        }
        let dismissed: Arc<dyn Fn() + Send + Sync> =
            Arc::new(move || raven_runtime::wasm_page_event(id, PageEvent::Dismissed));
        floating_panels::open(
            id,
            "",
            page_modal(id, page, false),
            floating_panels::Look {
                at: look.at.unwrap_or((24.0, 80.0)),
                minimized: look.minimized,
                chrome: panel_chrome(look),
                header: page_header(id, page),
                on_close: Some(dismissed),
            },
        );
        Ok(())
    }

    fn set_floating_panel(&self, id: u64, look: &FloatingPanelLook) -> Result<(), UiRefusal> {
        if !floating_panels::restyle(id, panel_chrome(look), look.minimized, look.at) {
            return Err(UiRefusal::NotFoundInThisBuild);
        }
        Ok(())
    }

    fn open_page(&self, id: u64, page: &PageSpec) -> Result<(), UiRefusal> {
        if !modal::hooked() {
            return Err(UiRefusal::NotFoundInThisBuild);
        }
        let dismissed: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
            PAGES
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .remove(&id);
            modal::recycle_page_later(None, &[id]);
            raven_runtime::wasm_page_event(id, PageEvent::Dismissed);
        });
        let shown = modal::open_page_closing(page_modal(id, page, true), Some(dismissed));
        PAGES
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(id, shown);
        Ok(())
    }

    fn update_page(&self, id: u64, page: &PageSpec) {
        if floating_panels::holds(id) && floating_panels::update(id, page_modal(id, page, false)) {
            floating_panels::set_header(id, page_header(id, page));
        } else {
            let shown = PAGES
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .get(&id)
                .copied();
            if let Some(shown) = shown {
                modal::replace_page(shown, page_modal(id, page, true));
            }
        }
        modal::retire_sliders(id, Some(&page.root));
        modal::retire_sliders(modal::page_outside_modal(id), page.header.as_ref());
    }

    fn close_page(&self, id: u64) {
        if floating_panels::close(id) {
            return;
        }
        let shown = PAGES
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&id);
        if let Some(shown) = shown {
            modal::close_page(shown);
            modal::recycle_page_later(None, &[id]);
        }
    }

    fn take(&self, plugin: &str, tweak: Tweak) -> Result<Holding, UiRefusal> {
        tweak.check_desktop(self.host())?;

        let hold = match tweak {
            Tweak::HideFriendRequestCount => Hold::HiddenCount(Count::FriendRequests),
            Tweak::HideMessageRequestCount => Hold::HiddenCount(Count::MessageRequests),
            Tweak::KeepDmCalls => Hold::CallIdleOff(Timer::DmCall),
            Tweak::NoAfkMove => Hold::CallIdleOff(Timer::GuildAfk),
            Tweak::SaveAvatars => Hold::AvatarViewer,
            Tweak::FavoriteMedia => Hold::FavoriteMedia,
            Tweak::CollapseChannels => Hold::CollapsedChannels,
            Tweak::ExpandProfileRoles => Hold::ExpandRoles,
            Tweak::StayAfterForward => Hold::StayAfterForward,
            Tweak::OpenUnloadedUsers => Hold::OpenUnloadedUsers,
            Tweak::SuperReactions => Hold::SuperReactions,
            Tweak::SpotifyKeepPlayingInVoice => Hold::Spotify(spotify::Tweak::NoAutoPause),
            Tweak::SpotifyKeepActivityWhenIdle => Hold::Spotify(spotify::Tweak::IdleActivity),
            Tweak::UnlockStreamQuality => Hold::StreamQuality,
            Tweak::WheelLineHeight => Hold::WheelLineHeight,
            Tweak::NativeTitlebar => Hold::NativeTitlebar,
            Tweak::NoAnimationMessageFade => Hold::NoMessageFade,
            Tweak::CtrlEnterSend => Hold::CtrlEnterSend,
            Tweak::GifPaste => Hold::GifPaste,
            Tweak::QuickReactions(count) => Hold::QuickReactions(count),
            Tweak::StreamCodecs(options) => return raven_runtime::codecs::take(options),
            Tweak::SoundVolume(percent) => Hold::SoundVolume(percent),
            Tweak::NoHaptics => return Err(UiRefusal::NotOnThisPlatform),
            Tweak::NoF1 => Hold::NoF1,
        };
        holds::take(plugin, hold)
            .map(Holding::Tweak)
            .ok_or(UiRefusal::NotFoundInThisBuild)
    }

    fn hide(&self, plugin: &str, id: &str) -> Result<Holding, UiRefusal> {
        let hold = match id {
            "composer.gift" => Hold::HiddenGift,
            "dm.call" => Hold::HiddenCalls,
            _ => {
                let row = composer::Row::named(id).ok_or(UiRefusal::NotOnThisPlatform)?;
                Hold::HiddenRow(row)
            }
        };
        holds::take(plugin, hold)
            .map(Holding::Hidden)
            .ok_or(UiRefusal::NotFoundInThisBuild)
    }

    fn let_go(&self, holding: Holding) {
        match holding {
            Holding::StreamCodecs(id) => raven_runtime::codecs::release(id),
            Holding::Tweak(id) | Holding::Hidden(id) => holds::release(id),
        }
    }

    fn pickers(&self, picker: Picker, on: bool) {
        match picker {
            Picker::Emoji => emoji::unlock_wasm(on),
            Picker::Sticker => sticker::set_wasm(on),
        }
    }

    fn here(&self) -> Here {
        #[derive(serde::Deserialize)]
        struct Me {
            id: String,
        }

        #[derive(serde::Deserialize)]
        struct Selected {
            channel_id: String,
        }

        let Some(database) =
            raven_runtime::state().and_then(|state| store::database(&state.files_dir()).ok())
        else {
            return Here::default();
        };
        #[cfg(any(x86_desktop, arm64_desktop))]
        let drawn = composer::input::drawn_channel();
        #[cfg(not(any(x86_desktop, arm64_desktop)))]
        let drawn = None::<u64>;
        let meta = |key| store::meta(&database, key).ok().flatten();
        Here {
            channel: drawn.map(|channel| channel.to_string()).or_else(|| {
                meta("selected")
                    .and_then(|raw| serde_json::from_str::<Selected>(&raw).ok())
                    .map(|selected| selected.channel_id)
            }),
            guild: None,
            me: meta("me")
                .and_then(|raw| serde_json::from_str::<Me>(&raw).ok())
                .map(|me| me.id),
        }
    }

    #[cfg(any(x86_desktop, arm64_desktop))]
    fn insert_composer(&self, text: &str) -> Result<(), UiRefusal> {
        composer::input::insert(self, text)
    }

    fn double_taps(&self, on: bool) -> Result<(), UiRefusal> {
        double_click::set_wasm_active(on);
        Ok(())
    }

    fn voice_joins(&self, on: bool) -> Result<(), UiRefusal> {
        #[cfg(any(x86_desktop, arm64_desktop))]
        {
            if on && !voice_join::ready() {
                return Err(UiRefusal::NotFoundInThisBuild);
            }
            voice_join::set_wasm_active(on);
            Ok(())
        }
        #[cfg(not(any(x86_desktop, arm64_desktop)))]
        {
            let _ = on;
            Err(UiRefusal::NotOnThisPlatform)
        }
    }

    fn command_added(
        &self,
        command: &raven_runtime::WasmCommand,
    ) -> Result<(), raven_runtime::CommandRefusal> {
        commands::add_wasm(command)
    }

    fn command_removed(&self, id: u64) {
        commands::remove_wasm(id);
    }

    fn themes(&self) -> Result<Vec<ThemeInfo>, LookError> {
        if !gpui_theme::is_supported() {
            return Err(LookError::NotOnThisPlatform);
        }
        Ok(gpui_theme::list(&looks::themes_dir())
            .into_iter()
            .map(|theme| ThemeInfo {
                file: theme.file,
                name: theme.name,
                description: theme.description,
                author: theme.author,
            })
            .collect())
    }

    fn set_look(&self, id: u64, look: &Look) -> Result<(), LookError> {
        let owner = looks::Owner::Wasm(id);
        match look {
            Look::ThemeFile(file) => looks::apply_file(owner, file).map_err(LookError::Failed),
            Look::ThemeCss(css) => {
                if !gpui_theme::is_supported() {
                    return Err(LookError::NotOnThisPlatform);
                }
                looks::set_css(owner, css)
                    .then_some(())
                    .ok_or_else(|| LookError::Failed("the CSS sets no supported tokens".to_owned()))
            }
            Look::Fonts { main, mono } => {
                if !gpui_font::is_supported() {
                    return Err(LookError::NotOnThisPlatform);
                }
                looks::set_fonts(owner, main, mono);
                Ok(())
            }
        }
    }

    fn drop_look(&self, id: u64) {
        looks::release(&looks::Owner::Wasm(id));
    }

    fn open_themes_folder(&self) -> Result<(), LookError> {
        let dir = looks::themes_dir();
        std::thread::spawn(move || gpui_theme::open_dir(&dir));
        Ok(())
    }

    fn font_families(&self) -> Result<Vec<String>, LookError> {
        if !gpui_font::is_supported() {
            return Err(LookError::NotOnThisPlatform);
        }
        Ok(gpui_font::families())
    }

    fn restart(&self) -> Result<(), LookError> {
        recovery::restart().map_err(LookError::Failed)
    }

    fn drawn_message(&self, id: u64) -> Option<Arc<str>> {
        rows::json(id)
    }

    fn native_query(&self, what: &str) -> Option<String> {
        #[cfg(target_os = "linux")]
        if let Some(target) = what.strip_prefix("window-input:") {
            return shortcuts::linux::query_window_input(target);
        }
        match what {
            "draw-hooked" => Some(gpui_theme::draw_hooked().to_string()),
            "frames" => Some(frames::available().to_string()),
            _ => None,
        }
    }

    fn request_frames(&self) {
        Os::request_frames();
    }

    fn animate_frames(&self, on: bool) -> bool {
        frames::set_animating(on)
    }

    fn present_again(&self, pace_with_display: bool) {
        frames::present_again(pace_with_display);
    }

    fn copy(&self, text: &str) -> Result<(), UiRefusal> {
        raven_ui_desktop::copy(text).map_err(|err| {
            log::warn!("copy: {err}");
            UiRefusal::Failed
        })
    }

    fn open_url(&self, url: &str) -> Result<(), UiRefusal> {
        raven_ui_desktop::open_url(url).map_err(|err| {
            log::warn!("open {url}: {err}");
            UiRefusal::Failed
        })
    }

    fn init(&self, ctx: &Ctx<'_>) -> rquickjs::Result<()> {
        ctx.store_userdata(js::Desktop::default())
            .map_err(|err| rquickjs::Exception::throw_internal(ctx, &err.to_string()))?;
        Ok(())
    }

    fn api<'js>(
        &self,
        ctx: &Ctx<'js>,
        plugin: &str,
        permissions: &Permissions,
        api: &Object<'js>,
        messages: &Object<'js>,
    ) -> rquickjs::Result<()> {
        if permissions.allows(Permission::Native) {
            api.set("native", js::native::object(ctx)?)?;
        }
        js::ui::desktop_patch_api(ctx, plugin, api, messages)
    }

    fn unload(&self, ctx: &Ctx<'_>, plugin: &str) {
        js::unload(ctx, plugin);
    }

    fn deliver(&self, event: &str, data: &str, expires: Instant) {
        gateway_send::inject_raw(event, data, expires);
    }

    fn started(&self, _first_run: bool, _plugins: &[String]) {
        looks::follow_plugin_looks();
        let Some(state) = raven_runtime::state() else {
            return;
        };
        let _ = std::fs::create_dir_all(state.plugins_dir());
        raven_ui_desktop::start_tray(raven_ui_desktop::TrayConfig {
            plugins_dir: state.plugins_dir(),
            on_reload_all: Some(Arc::new(raven_runtime::reload_all)),
            on_check_updates: Some(Arc::new(raven_runtime::update::check_now)),
        });
        let ready_body = "Open User Settings -> Raven Settings to configure plugins and startup.";
        if raven_runtime::first_time("ready-notice", ready_body) {
            raven_ui_desktop::notify("Raven ready", Some(ready_body));
        }
        std::thread::spawn(discord_version::check);
        match raven_ui_desktop::claim_links() {
            Ok(()) | Err(raven_ui_desktop::Error::Unsupported) => {}
            Err(err) => log::info!("discord links stay with Discord: {err}"),
        }
        match raven_ui_desktop::claim_startup() {
            Ok(()) | Err(raven_ui_desktop::Error::Unsupported) => {}
            Err(err) => log::info!("discord startup stays with Discord: {err}"),
        }
        let _ = managed::applied();
        let config = config::load();
        if config.auto_update {
            std::thread::spawn(|| {
                raven_runtime::update::check_and_notify();
                recovery::refresh_launcher();
            });
        }
        if !health::snapshot().critical_failures().is_empty() {
            recovery::start();
        } else if !config.onboarded {
            onboarding::start();
        }
        #[cfg(windows)]
        let _ = std::thread::Builder::new()
            .name("raven-dpi-fix".to_owned())
            .spawn(|| {
                let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
                while !modal::window_seen() && std::time::Instant::now() < deadline {
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }
                if modal::window_seen() {
                    std::thread::sleep(std::time::Duration::from_millis(350));
                    os::fix_maximized_dpi();
                }
            });
    }

    fn plugins_changed(&self) {
        looks::follow_plugin_looks();
        backdrop::check_soon();
    }

    fn backdrop_changed(&self) {
        backdrop::changed();
    }

    fn refresh(&self) {
        settings::refresh();
    }

    fn toast(&self, message: &str) {
        raven_ui_desktop::toast(message);
    }

    fn banner(
        &self,
        plugin: &str,
        title: &str,
        body: Option<&str>,
        sticky: bool,
        picture: Option<raven_runtime::BannerPicture<'_>>,
    ) {
        let shown = notices::show(notices::Notice {
            source: plugin.to_owned(),
            title: title.to_owned(),
            body: body.map(str::to_owned),
            accent: None,
            duration: (!sticky).then_some(notices::DURATION),
            pressable: false,
            picture: picture.map(|picture| notices::Picture {
                url: picture.url.to_owned(),
                round: picture.round,
            }),
            actions: Vec::new(),
        });
        if shown.is_none() {
            raven_ui_desktop::notify(title, body);
        }
    }

    fn notify(&self, notice: Notice<'_>) {
        match notice {
            Notice::UpdateAvailable(update) => {
                static PENDING: Mutex<Option<(notices::Notice, String)>> = Mutex::new(None);
                let mut parts = Vec::new();
                if let Some(version) = &update.loader {
                    if let Some(why) = managed::kept(version)
                        && !loader_is_installed(version)
                    {
                        parts.push(format!("Raven {version} did not apply: {}", why.describe()));
                    } else {
                        let hint = if loader_is_installed(version) {
                            "restart to apply"
                        } else if recovery::installs_loader() {
                            "apply in Raven Settings"
                        } else {
                            "restart to update"
                        };
                        parts.push(format!("Raven {version} ({hint})"));
                    }
                }
                if !update.plugins.is_empty() {
                    parts.push(format!("plugins: {}", update.plugins.join(", ")));
                }
                let body = if parts.is_empty() {
                    "Open Settings -> Raven".to_owned()
                } else {
                    parts.join(" · ")
                };
                let actions = if update.loader.is_some() && update_is_staged(update) {
                    vec![notices::NoticeAction::new(
                        "Restart",
                        true,
                        restart_after_update,
                    )]
                } else if !update.plugins.is_empty()
                    || (update.loader.is_some() && recovery::installs_loader())
                {
                    vec![notices::NoticeAction::new(
                        "Update",
                        true,
                        raven_runtime::update::apply,
                    )]
                } else {
                    Vec::new()
                };
                let notice = notices::Notice {
                    duration: actions.is_empty().then_some(notices::DURATION),
                    actions,
                    ..notices::Notice::plain("Raven", "Raven update available", Some(&body))
                };
                let waiting = PENDING
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .replace((notice, body))
                    .is_some();
                if !waiting {
                    std::thread::spawn(|| {
                        notices::wait_ready(channel_gate::BANNER_WAIT);
                        let pending = PENDING
                            .lock()
                            .unwrap_or_else(PoisonError::into_inner)
                            .take();
                        if let Some((notice, body)) = pending
                            && notices::show(notice).is_none()
                        {
                            raven_ui_desktop::notify("Raven update available", Some(&body));
                        }
                    });
                }
            }
            Notice::PluginsUpdated(names) if !names.is_empty() => {
                let body = format!("Reloaded: {}", names.join(", "));
                raven_ui_desktop::notify("Plugins updated", Some(&body));
            }
            Notice::PluginsUpdated(_) => {}
        }
    }

    fn loader_updates(&self) -> raven_runtime::update::LoaderUpdates {
        managed::loader().updates()
    }

    fn discord_build(&self) -> Option<DiscordBuild> {
        discord_version::installed().map(|build| DiscordBuild {
            build,
            distro: discord_pins::KEY,
        })
    }

    fn update_loader(
        &self,
        slot: raven_runtime::update::Slot,
        version: &str,
        update: &raven_runtime::update::Update,
    ) {
        let msg = install_update(&slot, version, update).unwrap_or_else(|msg| {
            log::error!("loader update: {msg}");
            format!("Loader update failed: {msg}")
        });
        slot.finish(Some(msg.clone()));
        raven_ui_desktop::toast(&msg);
    }

    fn route(&self, request: &remote::Request) -> Option<remote::Reply> {
        match (request.method.as_str(), request.path.as_str()) {
            ("POST", "/ui/choose") => Some(dialog(&request.body, false)),
            ("POST", "/ui/sheet") => Some(dialog(&request.body, true)),
            ("GET", "/health") => Some(remote::ok_json(&HealthReply {
                patches: health::snapshot().patches,
                window_seen: modal::window_seen(),
                modal_rendered: modal::rendered(),
                drawn_slots: health::drawn_slots(),
            })),
            ("GET", "/themes/tokens") => {
                let names = remote::query_param(&request.query, "names").and_then(|raw| {
                    let list: Vec<String> = raw
                        .split(',')
                        .map(|part| part.trim().to_owned())
                        .filter(|part| !part.is_empty())
                        .collect();
                    (!list.is_empty()).then_some(list)
                });
                Some(remote::ok_json(&mana_theme::debug_tokens(names.as_deref())))
            }
            ("POST", "/themes/reload") => {
                #[derive(serde::Serialize)]
                struct ReloadReply {
                    reloaded: bool,
                    active: bool,
                }
                if mana_theme::is_supported() {
                    match mana_theme::reload_active() {
                        Ok(reloaded) => Some(remote::ok_json(&ReloadReply {
                            reloaded: reloaded.is_some(),
                            active: reloaded.unwrap_or(false),
                        })),
                        Err(err) => Some(remote::err("400 Bad Request", &err)),
                    }
                } else {
                    Some(remote::err(
                        "503 Service Unavailable",
                        "themes are not supported on this build",
                    ))
                }
            }
            (method @ ("GET" | "POST"), "/themes/quick-css") => {
                Some(quick_css_route(method, &request.body))
            }
            (m, p) if p.starts_with("/themes/elements") => elements_route(m, p, &request.body),
            (method @ ("GET" | "POST"), "/gpui/actions") => {
                Some(gpui_actions(method, &request.body))
            }
            #[cfg(all(target_os = "macos", debug_assertions))]
            ("GET", "/ui/screen") => Some(screen()),
            #[cfg(all(target_os = "macos", debug_assertions))]
            ("POST", "/ui/input") => Some(input(&request.body)),
            _ => None,
        }
    }

    fn routes(&self) -> &'static str {
        if cfg!(all(target_os = "macos", debug_assertions)) {
            ", POST /ui/{choose,sheet}, GET /health, GET /themes/tokens, \
          GET /themes/elements, POST /themes/elements, POST /themes/elements/light, \
          POST /themes/reload, GET /themes/quick-css, \
          POST /themes/quick-css, GET /gpui/actions, POST /gpui/actions, GET /ui/screen, \
          POST /ui/input"
        } else {
            ", POST /ui/{choose,sheet}, GET /health, GET /themes/tokens, \
          GET /themes/elements, POST /themes/elements, POST /themes/elements/light, \
          POST /themes/reload, GET /themes/quick-css, \
          POST /themes/quick-css, GET /gpui/actions, POST /gpui/actions"
        }
    }

    fn about(&self) -> Vec<(&'static str, String)> {
        let health = health::snapshot();
        let failed = health
            .critical_failures()
            .into_iter()
            .chain(health.feature_failures())
            .map(|patch| patch.name)
            .collect::<Vec<_>>();
        let patches = if failed.is_empty() {
            format!("all {} ok", health.patches.len())
        } else {
            format!(
                "{} of {} failed: {}",
                failed.len(),
                health.patches.len(),
                failed.join(", ")
            )
        };
        let info = vec![
            (
                "System",
                format!("{} ({})", Os::system(), std::env::consts::ARCH),
            ),
            (
                "Discord",
                discord_version::installed().unwrap_or_else(|| "unknown".to_owned()),
            ),
            ("Patches", patches),
        ];
        info
    }

    fn choose(
        &self,
        title: Option<&str>,
        message: Option<&str>,
        options: &[ChoiceSpec],
    ) -> Result<Option<u32>, UiRefusal> {
        let body = message.map(|text| modal::ModalSection::Text {
            title: None,
            text: text.to_owned(),
        });
        let items = options
            .iter()
            .map(|option| modal::ChoiceOption {
                label: option.label.clone(),
                danger: option.danger,
            })
            .collect();
        let title = title.unwrap_or("Raven").to_owned();
        let picked = modal::ask(title, body, items, Duration::from_secs(600));
        Ok(u32::try_from(picked).ok())
    }

    fn page_control(&self, control: PageControl) -> Result<(), UiRefusal> {
        let drawn = match control {
            PageControl::Segmented => gpui::hosted::has_segmented(),
            PageControl::Progress => gpui::hosted::has_progress(),
            PageControl::Slider => gpui::hosted::has_slider() && modal::has_entities(),
            PageControl::Range => modal::listens() && raven_ui_desktop::has_pointer(),
            PageControl::Radio => gpui::hosted::has_radio(),
            PageControl::Checkbox => gpui::hosted::has_checkbox(),
            PageControl::Badge => gpui::hosted::has_badge(),
        };
        if drawn && modal::hooked() && gpui::supports_push_any() {
            Ok(())
        } else {
            Err(UiRefusal::NotFoundInThisBuild)
        }
    }

    fn action_added(&self, action: &WasmAction) -> Result<(), UiRefusal> {
        if !context_menu::supports(action.target) {
            return Err(UiRefusal::NotOnThisPlatform);
        }
        context_menu::wasm_added(action);
        Ok(())
    }

    fn action_removed(&self, action: &WasmAction) {
        context_menu::wasm_removed(action.id);
    }

    fn gif_action_added(&self, action: &WasmGifAction) -> Result<(), UiRefusal> {
        gif_menu::added(action)
    }

    fn gif_action_removed(&self, action: &WasmGifAction) {
        gif_menu::removed(action.id);
    }

    fn completions_added(&self, rows: WasmCompletions) -> Result<(), UiRefusal> {
        completions::added(rows)
    }

    fn completions_removed(&self, id: u64) {
        completions::removed(id);
    }

    fn decorator_added(&self, decorator: &WasmDecorator) {
        redecorate(decorator.decoration, None);
    }

    fn decorator_removed(&self, decorator: &WasmDecorator) {
        redecorate(decorator.decoration, None);
    }

    fn tab_added(&self, tab: &WasmTab) -> Result<(), UiRefusal> {
        context_menu::tab_added(tab);
        Ok(())
    }

    fn tab_removed(&self, tab: &WasmTab) {
        context_menu::tab_removed(tab.id);
    }

    fn show_tab(
        &self,
        _tab: &WasmTab,
        _user: u64,
        id: u64,
        page: &PageSpec,
    ) -> Result<(), UiRefusal> {
        self.open_page(id, page)
    }

    fn redecorate(&self, decorator: &WasmDecorator, id: Option<u64>) {
        redecorate(decorator.decoration, id);
    }
}

fn redecorate(decoration: Decoration, id: Option<u64>) {
    match decoration {
        Decoration::MessageContent
        | Decoration::MessageHeader
        | Decoration::MessageContentMarkup
        | Decoration::MessageText => accessories::redecorate(id),
        Decoration::ServerTooltip => server_tooltip::redecorate(id),
        Decoration::ProfileSection => {}
        Decoration::MemberName
        | Decoration::AuthorName
        | Decoration::ChannelStart
        | Decoration::ChannelEnd => {
            if let Some(place) = members::Place::of(decoration) {
                place.decorations().redecorate(id);
            }
        }
    }
}

#[cfg(all(target_os = "macos", debug_assertions))]
fn screen() -> remote::Reply {
    raven_ui_desktop::input::screenshot().map_or_else(
        || remote::err("503 Service Unavailable", "no window to capture"),
        |png| ("200 OK", "image/png", png),
    )
}

#[cfg(all(target_os = "macos", debug_assertions))]
#[derive(serde::Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
enum Input {
    Click {
        x: f64,
        y: f64,
        #[serde(default)]
        count: u8,
        #[serde(default)]
        right: bool,
    },
    Scroll {
        x: f64,
        y: f64,
        #[serde(default)]
        dx: i32,
        dy: i32,
    },
    Text {
        text: String,
    },
    Key {
        key: KeyName,
        #[serde(default)]
        mods: Vec<Modifier>,
    },
}

#[cfg(all(target_os = "macos", debug_assertions))]
#[derive(Clone, Copy, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
enum Modifier {
    Shift,
    Control,
    Option,
    Command,
}

#[cfg(all(target_os = "macos", debug_assertions))]
#[derive(serde::Deserialize)]
#[serde(untagged)]
enum KeyName {
    Named(NamedKey),
    Char(char),
}

#[cfg(all(target_os = "macos", debug_assertions))]
#[derive(Clone, Copy, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
enum NamedKey {
    Return,
    Tab,
    Escape,
    Backspace,
    Delete,
    Left,
    Right,
    Down,
    Up,
    Home,
    End,
    PageUp,
    PageDown,
}

#[cfg(all(target_os = "macos", debug_assertions))]
fn input(body: &[u8]) -> remote::Reply {
    use raven_ui_desktop::input::{Key, modifier};
    let Ok(input) = serde_json::from_slice::<Input>(body) else {
        return remote::err(
            "400 Bad Request",
            "expected a click, scroll, text or key input",
        );
    };
    let done = match input {
        Input::Click { x, y, count, right } => raven_ui_desktop::input::click(x, y, count, right),
        Input::Scroll { x, y, dx, dy } => raven_ui_desktop::input::scroll(x, y, dx, dy),
        Input::Text { text } => raven_ui_desktop::input::type_text(&text),
        Input::Key { key, mods } => {
            let key = match key {
                KeyName::Char(char) => Key::Char(char),
                KeyName::Named(named) => match named {
                    NamedKey::Return => Key::Return,
                    NamedKey::Tab => Key::Tab,
                    NamedKey::Escape => Key::Escape,
                    NamedKey::Backspace => Key::Backspace,
                    NamedKey::Delete => Key::Delete,
                    NamedKey::Left => Key::Left,
                    NamedKey::Right => Key::Right,
                    NamedKey::Down => Key::Down,
                    NamedKey::Up => Key::Up,
                    NamedKey::Home => Key::Home,
                    NamedKey::End => Key::End,
                    NamedKey::PageUp => Key::PageUp,
                    NamedKey::PageDown => Key::PageDown,
                },
            };
            let flags = mods.into_iter().fold(0, |flags, held| {
                flags
                    | match held {
                        Modifier::Shift => modifier::SHIFT,
                        Modifier::Control => modifier::CONTROL,
                        Modifier::Option => modifier::OPTION,
                        Modifier::Command => modifier::COMMAND,
                    }
            });
            raven_ui_desktop::input::press(key, flags)
        }
    };
    if done {
        remote::ok_json(&Done::Started)
    } else {
        remote::err("503 Service Unavailable", "no window to send input to")
    }
}

#[cfg(any(x86_desktop, target_os = "macos"))]
fn gpui_actions(method: &str, body: &[u8]) -> remote::Reply {
    #[derive(serde::Deserialize)]
    struct Body {
        name: String,
    }
    #[derive(serde::Serialize)]
    struct Dispatched<'name> {
        dispatched: &'name str,
    }
    if method == "GET" {
        return remote::ok_json(&gpui_actions::names());
    }
    let Ok(Body { name }) = serde_json::from_slice::<Body>(body) else {
        return remote::err(
            "400 Bad Request",
            "expected JSON body {\"name\": \"namespace::Action\"}",
        );
    };
    if !gpui_actions::names().contains(&name.as_str()) {
        return remote::err(
            "404 Not Found",
            &format!("Discord has no unit action {name}"),
        );
    }
    match gpui_actions::dispatch(&name) {
        Ok(()) => remote::ok_json(&Dispatched { dispatched: &name }),
        Err(err) => remote::err("503 Service Unavailable", &err.to_string()),
    }
}

#[cfg(not(any(x86_desktop, target_os = "macos")))]
fn gpui_actions(_method: &str, _body: &[u8]) -> remote::Reply {
    remote::err(
        "503 Service Unavailable",
        "GPUI actions are not on this platform",
    )
}

fn quick_css_route(method: &str, body: &[u8]) -> remote::Reply {
    #[derive(serde::Serialize)]
    struct QuickCssReply {
        quick_css: String,
    }
    #[derive(serde::Deserialize)]
    struct QuickCssBody {
        css: String,
    }
    #[derive(serde::Serialize)]
    struct QuickCssSaved {
        saved: bool,
    }
    if method == "GET" {
        return remote::ok_json(&QuickCssReply {
            quick_css: mana_theme::quick_css(),
        });
    }
    if !mana_theme::is_supported() {
        return remote::err(
            "503 Service Unavailable",
            "themes are not supported on this build",
        );
    }
    let Ok(parsed) = serde_json::from_slice::<QuickCssBody>(body) else {
        return remote::err("400 Bad Request", "expected JSON body {\"css\": \"...\"}");
    };
    match mana_theme::set_quick_css(&parsed.css) {
        Ok(()) => remote::ok_json(&QuickCssSaved { saved: true }),
        Err(err) => remote::err("409 Conflict", &err),
    }
}

fn elements_route(method: &str, path: &str, body: &[u8]) -> Option<remote::Reply> {
    match (method, path) {
        ("GET", "/themes/elements") => Some(remote::ok_json(&elements::recorded())),
        ("POST", "/themes/elements") => Some(record_elements(body)),
        ("POST", "/themes/elements/light") => Some(light_elements(body)),
        _ => None,
    }
}

fn record_elements(body: &[u8]) -> remote::Reply {
    #[derive(serde::Deserialize)]
    struct RecordBody {
        record: bool,
        #[serde(default)]
        reset: bool,
    }
    let Ok(body) = serde_json::from_slice::<RecordBody>(body) else {
        return remote::err(
            "400 Bad Request",
            "expected JSON body {\"record\": true, \"reset\": false}",
        );
    };
    remote::ok_json(&elements::record(body.record, body.reset))
}

fn light_elements(body: &[u8]) -> remote::Reply {
    #[derive(serde::Deserialize)]
    struct LightBody {
        path: Option<Vec<String>>,
    }
    let Ok(body) = serde_json::from_slice::<LightBody>(body) else {
        return remote::err(
            "400 Bad Request",
            "expected JSON body {\"path\": [\"id\", ...] or null}",
        );
    };
    remote::ok_json(&elements::light(body.path))
}

fn dialog(body: &[u8], sheet: bool) -> remote::Reply {
    let Ok(request) = serde_json::from_slice::<DialogRequest>(body) else {
        return remote::err("400 Bad Request", "expected a JSON dialog request");
    };
    let options = request
        .options
        .unwrap_or_default()
        .into_iter()
        .map(|item| match item {
            DialogItem::Label(label) => modal::ChoiceOption {
                label,
                danger: false,
            },
            DialogItem::Item { label, danger } => modal::ChoiceOption { label, danger },
        })
        .collect::<Vec<_>>();
    let content = if sheet {
        request.text.map(|text| modal::ModalSection::Code {
            title: None,
            text,
            monospace: request.monospace.unwrap_or_default(),
            highlight: request.highlight.unwrap_or_default(),
        })
    } else {
        request
            .message
            .map(|text| modal::ModalSection::Text { title: None, text })
    };
    if content.is_none() && options.is_empty() {
        return remote::err(
            "400 Bad Request",
            if sheet {
                "a sheet needs text"
            } else {
                "a choose dialog needs a message or options"
            },
        );
    }
    let title = request.title.unwrap_or_else(|| "Raven".to_owned());
    let index = modal::ask(title, content, options, Duration::from_secs(120));
    remote::ok_json(&DialogAnswer { index })
}

static INSTALLED_UPDATE: Mutex<Option<InstalledUpdate>> = Mutex::new(None);

struct InstalledUpdate {
    version: String,
    staged: Option<raven_runtime::update::Update>,
}

impl InstalledUpdate {
    fn ready_for(&self, update: &raven_runtime::update::Update) -> bool {
        self.staged.as_ref().is_some_and(|staged| {
            staged.loader == update.loader
                && update.plugin_crcs.iter().all(|(name, crc)| {
                    staged.plugin_crcs.get(name) == Some(crc)
                        && staged.wasm.contains(name) == update.wasm.contains(name)
                })
        })
    }
}

fn loader_is_installed(version: &str) -> bool {
    INSTALLED_UPDATE
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_ref()
        .is_some_and(|installed| installed.version.as_str() >= version)
}

fn update_is_staged(update: &raven_runtime::update::Update) -> bool {
    INSTALLED_UPDATE
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_ref()
        .is_some_and(|installed| installed.ready_for(update))
}

fn restart_after_update() {
    let Some(slot) = raven_runtime::update::begin("Restarting Raven...") else {
        return;
    };
    std::thread::spawn(move || {
        if let Err(err) = recovery::restart() {
            let msg = format!("Couldn't restart Raven: {err}");
            slot.finish(Some(msg.clone()));
            raven_ui_desktop::toast(&msg);
        }
    });
}

fn install_update(
    slot: &raven_runtime::update::Slot,
    version: &str,
    update: &raven_runtime::update::Update,
) -> Result<String, String> {
    use raven_runtime::update;

    let ready = format!("Updated to Raven {version}. Restart Raven to apply.");
    if update_is_staged(update) {
        return Ok(ready);
    }
    if !loader_is_installed(version) {
        #[cfg(any(windows, target_os = "linux"))]
        discord_update::stage_for_loader(&|step| slot.step(step))?;
        slot.step(format!("Downloading Raven {version}..."));
        recovery::install_loader(version, update)?;
        *INSTALLED_UPDATE
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(InstalledUpdate {
            version: version.to_owned(),
            staged: None,
        });
    }

    slot.step("Staging plugin updates...");
    if let Some(installed) = INSTALLED_UPDATE
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_mut()
    {
        installed.staged = None;
    }
    let failed_plugins = update::stage_plugins(version, update);
    Ok(if failed_plugins.is_empty() {
        if let Some(installed) = INSTALLED_UPDATE
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_mut()
        {
            installed.staged = Some(update.clone());
        }
        ready
    } else {
        format!(
            "Updated loader to Raven {version}, but failed to stage {} plugin(s) ({}). Restart \
          Raven to apply.",
            failed_plugins.len(),
            failed_plugins.join("; ")
        )
    })
}

#[cfg(test)]
mod plugin_eval_tests {
    use super::*;

    #[test]
    fn all_bundled_plugins_evaluate_without_error() {
        let entries = [
            "MESSAGE_CREATE",
            "MESSAGE_UPDATE",
            "MESSAGE_DELETE",
            "MESSAGE_DELETE_BULK",
            "CHANNEL_CREATE",
            "CHANNEL_UPDATE",
            "PRESENCE_UPDATE",
            "VOICE_STATE_UPDATE",
            "GUILD_CREATE",
            "GUILD_DELETE",
            "RELATIONSHIP_REMOVE",
        ]
        .into_iter()
        .map(|name| raven_sigs::registry::GatewayEntry {
            name: name.to_owned(),
            slots: Vec::new(),
            handler: 0,
        })
        .collect();
        let home = std::env::temp_dir().join(format!("raven-plugin-eval-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let _ = std::fs::create_dir_all(&home);
        if raven_runtime::state().is_none() {
            let image = raven_runtime::target().expect("test executable image should resolve");
            let registry = raven_runtime::gateway::init_for_test(
                raven_sigs::registry::GatewayRegistry::from_entries(entries),
            );
            raven_runtime::start_hooked(&Desktop, image, registry, home.clone(), Vec::new())
                .expect("runtime should start");
        }
        let mut engine = raven_runtime::engine().expect("JS engine should be available");

        let plugins_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins");
        let mut entries = std::fs::read_dir(&plugins_dir)
            .expect("plugins directory should exist")
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| path.is_dir())
            .collect::<Vec<_>>();
        entries.sort();

        let mut failures = Vec::new();
        for dir in entries {
            let index = dir.join("index.js");
            if !index.is_file() {
                continue;
            }
            let name = dir
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("unknown");
            let source = std::fs::read_to_string(&index).expect("plugin index.js should read");
            if let Err(err) = engine.eval_plugin_for_test(name, &source) {
                failures.push(format!("{name}: {err}"));
            }
        }
        assert!(
            failures.is_empty(),
            "plugin evaluation failures:\n{}",
            failures.join("\n")
        );
    }
}
