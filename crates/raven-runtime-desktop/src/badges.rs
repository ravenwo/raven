use std::{
    ffi::c_void,
    io::{Read as _, Write as _},
    net::TcpListener,
    panic::{self, AssertUnwindSafe},
    slice, str,
    sync::OnceLock,
    thread,
};

use raven_hook::image::Image;
use raven_sigs::locate;

use crate::gpui;

const MARKER: &str = "/badge-icons/phx_u_";
const FOUNDER_MARKER: &str = "/badge-icons/phx_r_founder";
const STAFF_MARKER: &str = "/badge-icons/phx_r_staff";
const SUPPORTER_MARKER: &str = "/badge-icons/phx_r_supporter";
const CONTRIBUTOR_MARKER: &str = "/badge-icons/phx_r_contributor";

const FOUNDER_BADGE_PNG: &[u8] = include_bytes!("../../../assets/raven-founder-badge.png");
const STAFF_BADGE_PNG: &[u8] = include_bytes!("../../../assets/raven-staff-badge.png");
const SUPPORTER_BADGE_PNG: &[u8] = include_bytes!("../../../assets/raven-supporter-badge.png");
const CONTRIBUTOR_BADGE_PNG: &[u8] = include_bytes!("../../../assets/raven-contributor-badge.png");

fn badge_asset_port() -> Option<u16> {
    static PORT: OnceLock<Option<u16>> = OnceLock::new();
    *PORT.get_or_init(|| {
        let listener = TcpListener::bind(("127.0.0.1", 0)).ok()?;
        let port = listener.local_addr().ok()?.port();
        let _ = thread::Builder::new()
            .name("raven-badge-asset".to_owned())
            .spawn(move || {
                for stream in listener.incoming().flatten() {
                    let mut stream = stream;
                    let mut buf = [0u8; 512];
                    let read = stream.read(&mut buf).unwrap_or(0);
                    let req = str::from_utf8(&buf[..read]).unwrap_or("");
                    let body = if req.contains("/raven-staff-badge.png") {
                        STAFF_BADGE_PNG
                    } else if req.contains("/raven-supporter-badge.png") {
                        SUPPORTER_BADGE_PNG
                    } else if req.contains("/raven-contributor-badge.png") {
                        CONTRIBUTOR_BADGE_PNG
                    } else {
                        FOUNDER_BADGE_PNG
                    };
                    let header = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: {}\r\nCache-Control: public, max-age=86400\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = stream.write_all(header.as_bytes());
                    let _ = stream.write_all(body);
                    let _ = stream.flush();
                }
            });
        Some(port)
    })
}

fn raven_badge_url(file_name: &str) -> Option<String> {
    badge_asset_port().map(|port| format!("http://127.0.0.1:{port}/{file_name}"))
}

#[repr(C)]
#[derive(Clone, Copy)]
struct RawPinnedFuture {
    data: *mut c_void,
    vtable: *const c_void,
}

type MediaFetchFn =
    unsafe fn(*const c_void, *const u8, usize, usize, usize, usize, usize) -> RawPinnedFuture;

static ORIG_MEDIA_FETCH: OnceLock<MediaFetchFn> = OnceLock::new();

pub fn install(image: &Image<'static>, ix: &crate::located::LazyIndex<'_>) {
    let func = match crate::located::get("locate::media_fetch", || {
        locate::media_fetch(ix).map(|func| func.start)
    }) {
        Ok(func) => func,
        Err(err) => {
            log::warn!("desktop badges: {err}, custom badge icons disabled");
            return;
        }
    };
    let trampoline =
        match unsafe { image.hook_entry(func, media_fetch_detour as *const () as usize) } {
            Ok(trampoline) => trampoline,
            Err(err) => {
                log::warn!("desktop badges: media_fetch hook failed: {err}");
                return;
            }
        };
    let orig = unsafe { std::mem::transmute::<usize, MediaFetchFn>(trampoline) };
    let _ = ORIG_MEDIA_FETCH.set(orig);
    log::info!("desktop badges: hooked libdiscord_media::fetch @ {func:#x}");
}

fn decode_hex_url(hex: &str) -> Option<String> {
    if hex.is_empty() || !hex.len().is_multiple_of(2) {
        return None;
    }
    let mut bytes = Vec::with_capacity(hex.len() / 2);
    for pair in hex.as_bytes().as_chunks::<2>().0 {
        let hi = (pair[0] as char).to_digit(16)?;
        let lo = (pair[1] as char).to_digit(16)?;
        bytes.push(u8::try_from((hi << 4) | lo).ok()?);
    }
    let url = String::from_utf8(bytes).ok()?;
    url.starts_with("https://").then_some(url)
}

fn unwrap_badge_url(url: &str) -> Option<String> {
    if url.contains(FOUNDER_MARKER) {
        return raven_badge_url("raven-founder-badge.png");
    }
    if url.contains(STAFF_MARKER) {
        return raven_badge_url("raven-staff-badge.png");
    }
    if url.contains(SUPPORTER_MARKER) {
        return raven_badge_url("raven-supporter-badge.png");
    }
    if url.contains(CONTRIBUTOR_MARKER) {
        return raven_badge_url("raven-contributor-badge.png");
    }
    let pos = url.find(MARKER)?;
    let rest = &url[pos + MARKER.len()..];
    let hex = rest.split(['.', '?', '#']).next().unwrap_or(rest);
    decode_hex_url(hex)
}

unsafe fn media_fetch_detour(
    this: *const c_void,
    url_ptr: *const u8,
    url_len: usize,
    max_bytes: usize,
    extra0: usize,
    extra1: usize,
    extra2: usize,
) -> RawPinnedFuture {
    let orig = ORIG_MEDIA_FETCH
        .get()
        .copied()
        .expect("media_fetch_detour only runs after install");

    let rewritten = if !url_ptr.is_null() && url_len > MARKER.len() && url_len <= 8192 {
        panic::catch_unwind(AssertUnwindSafe(|| {
            let bytes = unsafe { slice::from_raw_parts(url_ptr, url_len) };
            let url = str::from_utf8(bytes).ok()?;
            let decoded = unwrap_badge_url(url)?;
            Some(gpui::intern_str(&decoded))
        }))
        .ok()
        .flatten()
    } else {
        None
    };

    if let Some(real_url) = rewritten {
        return unsafe {
            orig(
                this,
                real_url.as_ptr(),
                real_url.len(),
                max_bytes,
                extra0,
                extra1,
                extra2,
            )
        };
    }
    unsafe { orig(this, url_ptr, url_len, max_bytes, extra0, extra1, extra2) }
}

#[cfg(test)]
mod tests {
    use std::fmt::Write;

    use super::*;

    #[test]
    fn unwraps_valid_https_badge_urls() {
        let real = "https://badges.equicord.org/icon.png";
        let hex = real.bytes().fold(String::new(), |mut hex, b| {
            let _ = write!(hex, "{b:02x}");
            hex
        });
        let wrapped = format!("https://cdn.discordapp.com/badge-icons/phx_u_{hex}.png?size=64");
        assert_eq!(unwrap_badge_url(&wrapped).as_deref(), Some(real));
    }

    #[test]
    fn rejects_non_https_or_malformed_badge_urls() {
        let http = "http://example.com/a.png";
        let hex = http.bytes().fold(String::new(), |mut hex, b| {
            let _ = write!(hex, "{b:02x}");
            hex
        });
        let wrapped = format!("https://cdn.discordapp.com/badge-icons/phx_u_{hex}.png");
        assert_eq!(unwrap_badge_url(&wrapped), None);
        assert_eq!(
            unwrap_badge_url("https://cdn.discordapp.com/badge-icons/phx_u_zz.png"),
            None
        );
        assert_eq!(
            unwrap_badge_url("https://cdn.discordapp.com/badge-icons/normal.png"),
            None
        );
    }

    #[test]
    fn unwraps_founder_badge_to_loopback_png() {
        for (marker, file) in [
            ("phx_r_founder", "raven-founder-badge.png"),
            ("phx_r_staff", "raven-staff-badge.png"),
            ("phx_r_supporter", "raven-supporter-badge.png"),
            ("phx_r_contributor", "raven-contributor-badge.png"),
        ] {
            let resolved =
                unwrap_badge_url(&format!("https://cdn.discordapp.com/badge-icons/{marker}.png"))
                    .expect("raven badge should resolve to loopback URL");
            assert!(resolved.starts_with("http://127.0.0.1:"));
            assert!(resolved.ends_with(file));
        }
    }
}
