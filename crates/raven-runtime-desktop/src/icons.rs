//! Raven and plugin icons for Desktop Phoenix.
//!
//! GPUI's `svg().path(path)` loads its bytes through Discord's asset loader
//! and fills the shape with the element's text color. Plugins hand the runtime
//! SVG sources are filed under `raven/icons/`; Raven's bundled badge image is
//! filed under `raven/badges/`. The hooked loader returns the bytes in a `Vec`
//! from Discord's allocator, which Discord frees when it is done.

use std::{
    collections::HashMap,
    sync::{LazyLock, OnceLock, PoisonError, RwLock},
};

use raven_hook::image::Image;
use raven_runtime::IconSpec;
use raven_sigs::locate::svg::asset_load;

use crate::gpui;

/// What the loader returns: `Vec<u8>` as `{cap, ptr, len}`, or `NOT_FOUND` in
/// the first word.
#[repr(C)]
struct Loaded {
    cap: usize,
    ptr: *mut u8,
    len: usize,
}

type AssetLoadFn = unsafe extern "C" fn(*mut Loaded, *const u8, usize) -> *mut Loaded;

const PREFIX: &str = "raven/icons/";
pub const CREATOR_BADGE_URI: &str = "raven/badges/raven-founder.png";
const CREATOR_BADGE: &[u8] = include_bytes!("../../../assets/raven-founder-badge.png");
/// Plenty for an icon; anything larger is not drawn.
const MAX_SVG: usize = 64 * 1024;
const MAX_ICONS: usize = 1024;

static ORIG_LOAD: OnceLock<AssetLoadFn> = OnceLock::new();
/// SVG source by asset path.
type Assets = HashMap<&'static str, Box<[u8]>>;

static ASSETS: LazyLock<RwLock<Assets>> = LazyLock::new(|| RwLock::new(HashMap::new()));

/// Whether plugin icons can be loaded and drawn.
pub fn ready() -> bool {
    ORIG_LOAD.get().is_some() && gpui::svg_ready()
}

/// Files `svg` under a path named for its contents and returns the path, or
/// nothing when icons cannot be drawn or the source is unusable.
pub fn register(svg: &str) -> Option<&'static str> {
    if !ready() || svg.is_empty() || svg.len() > MAX_SVG || !svg.contains("<svg") {
        return None;
    }
    let path = format!("{PREFIX}{:016x}.svg", fnv1a(svg.as_bytes()));
    let mut assets = ASSETS.write().unwrap_or_else(PoisonError::into_inner);
    if let Some((&known, _)) = assets.get_key_value(path.as_str()) {
        return Some(known);
    }
    if assets.len() >= MAX_ICONS {
        return None;
    }
    let path = gpui::intern_str(&path);
    assets.insert(path, svg.as_bytes().into());
    drop(assets);
    Some(path)
}

/// The asset path GPUI's `svg()` draws `icon` from: a plugin's SVG source
/// filed by [`register`], or one of Discord's own `icons/<Name>.svg` Mana
/// icons. URL icons have none.
pub fn path(icon: &IconSpec) -> Option<&'static str> {
    match icon {
        IconSpec::Svg(svg) => register(svg),
        IconSpec::Mana(name) => {
            let name = crate::context_menu::mana_name(name)?;
            ready().then(|| gpui::intern_str(&format!("icons/{name}.svg")))
        }
        IconSpec::Url(_) => None,
    }
}

fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xCBF2_9CE4_8422_2325, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01B3)
    })
}

/// Hooks Discord's asset loader during [`crate::prepare`], once
/// [`gpui::locate_svg`] found the `Svg` builders.
pub fn install(image: &Image<'static>, ix: &crate::located::LazyIndex<'_>) {
    if !gpui::svg_ready() {
        return;
    }
    gpui::locate_img(ix);
    let found = crate::located::get("svg::asset_load", || asset_load(ix));
    let load = match found {
        Ok(load) => load,
        Err(err) => {
            log::warn!("desktop icons: {err}, icons fall back to text");
            return;
        }
    };
    // SAFETY: runs from `prepare` before Discord threads execute; `load_detour`
    // has the loader's `(sret, path ptr, path len)` signature (adapted via
    // `sret_callee`/`sret_caller` on arm64).
    if let Some(orig) = unsafe {
        crate::hook_sret::<AssetLoadFn>(
            image,
            load,
            load_detour as *const () as usize,
            "desktop icons: asset loader hook failed",
        )
    } {
        let _ = ORIG_LOAD.set(orig);
        ASSETS
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(CREATOR_BADGE_URI, CREATOR_BADGE.into());
        log::info!("desktop icons: hooked the asset loader @ {load:#x}");
    }
}

unsafe extern "C" fn load_detour(sret: *mut Loaded, path: *const u8, len: usize) -> *mut Loaded {
    if !path.is_null() && len > PREFIX.len() && len < 128 && !sret.is_null() {
        // SAFETY: the loader's path, `len` bytes of UTF-8.
        let bytes = unsafe { std::slice::from_raw_parts(path, len) };
        if (bytes.starts_with(PREFIX.as_bytes()) || bytes == CREATOR_BADGE_URI.as_bytes())
            && let Ok(path) = std::str::from_utf8(bytes)
            && let Some(owned) = copy_asset(path)
        {
            // SAFETY: `sret` is the loader's result slot.
            unsafe { sret.write(owned) };
            return sret;
        }
    }
    let Some(orig) = ORIG_LOAD.get().copied() else {
        return sret;
    };
    // SAFETY: forwards the loader's arguments.
    unsafe { orig(sret, path, len) }
}

/// The image at `path` in a fresh `Vec` from Discord's allocator.
fn copy_asset(path: &str) -> Option<Loaded> {
    let asset = ASSETS
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .get(path)?
        .clone();
    let ptr = gpui::host_alloc(asset.len().max(1), 1)?;
    // SAFETY: `ptr` holds `asset.len()` fresh bytes.
    unsafe { std::ptr::copy_nonoverlapping(asset.as_ptr(), ptr, asset.len()) };
    Some(Loaded {
        cap: asset.len(),
        ptr,
        len: asset.len(),
    })
}
