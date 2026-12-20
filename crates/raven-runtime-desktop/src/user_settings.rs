//! Discord's own user settings update,
//! [`raven_sigs::locate::settings::user_settings_set`], used to turn the
//! account's switches on and off locally instead of sending a raw
//! settings-proto request.

use std::{ffi::c_void, sync::OnceLock};

use base64::{Engine, engine::general_purpose::STANDARD};
use raven_runtime::discord::DiscordError;
use serde::Deserialize;

/// `status.show_current_game`'s dotted key in Discord's settings handler.
pub const GAME_ACTIVITY: &str = "status.show_current_game";

/// The tagged value Discord's settings handler takes for a bool setting.
const BOOL_TAG: u64 = 0x8000_0000_0000_0001;

/// The handler's return buffer, a `Result` Discord writes in its first word.
/// Its error enum uses discriminants 0..=0x20, so `Ok(())` is the niche value
/// `0xFFFFFFFF`.
const RESULT_SIZE: usize = 0x80;

const PROTO_PATH: &str = "/users/@me/settings-proto/1";
const VERSIONS_FIELD: u64 = 1;
const DATA_VERSION_FIELD: u64 = 3;
const STATUS_FIELD: u64 = 11;
const SHOW_GAME_FIELD: u64 = 3;

#[derive(Deserialize)]
struct ProtoAnswer {
    #[serde(default)]
    settings: String,
    #[serde(default)]
    out_of_date: bool,
}

struct Field<'a> {
    number: u64,
    wire: u64,
    raw: &'a [u8],
    data: &'a [u8],
}

/// A bool setting value as Discord's `ops/settings.rs` handler reads it.
#[repr(C)]
struct BoolValue {
    tag: u64,
    value: u64,
}

/// The located setter, callable x86-style through an arm64 `sret` thunk.
static SETTER: OnceLock<usize> = OnceLock::new();

type SetFn = unsafe extern "C" fn(
    out: *mut u8,
    client: *const c_void,
    key: *const u8,
    key_len: usize,
    value: *const BoolValue,
) -> *mut u8;

pub fn install(ix: &crate::located::LazyIndex<'_>) {
    match crate::located::USER_SETTINGS_SET.get(ix) {
        Ok(func) => match crate::sret_wrap(func) {
            Ok(call) => {
                let _ = SETTER.set(call);
            }
            Err(err) => log::info!("user settings set: {err}; disabled on this build"),
        },
        Err(err) => log::info!("user settings set: {err}; disabled on this build"),
    }
}

/// Turns switch `key` on or off for the account in front through Discord's
/// own settings update, which validates the setting, updates local state and
/// schedules Discord's settings save. A key that names no switch is refused.
pub fn set_switch(key: &str, on: bool) -> Result<(), DiscordError> {
    let Some(&setter) = SETTER.get() else {
        return if key == GAME_ACTIVITY {
            set_game_activity(on)
        } else {
            Err(DiscordError::NotInBuild {
                what: "Discord's user settings setter",
            })
        };
    };
    let client = crate::clients::for_front().ok_or(DiscordError::NoSession)?;
    let handle = client;
    let value = BoolValue {
        tag: BOOL_TAG,
        value: u64::from(on),
    };
    let mut out = [0u8; RESULT_SIZE];
    // SAFETY: `setter` is the located `ops/settings.rs` handler, wrapped as
    // x86-style sret on arm64; `handle` is one of the client `Arc`s kept alive
    // by `clients`, passed as the one-word `&Client` handle Discord's callers
    // use; and `key` and `value` outlive the call.
    let _ = unsafe {
        std::mem::transmute::<usize, SetFn>(setter)(
            out.as_mut_ptr(),
            (&raw const handle).cast(),
            key.as_ptr(),
            key.len(),
            &raw const value,
        )
    };
    let status = u32::from_ne_bytes([out[0], out[1], out[2], out[3]]);
    if status == u32::MAX {
        Ok(())
    } else {
        Err(DiscordError::SettingRefused {
            setting: key.to_owned(),
        })
    }
}

fn failed(message: String) -> DiscordError {
    DiscordError::Network {
        path: PROTO_PATH.to_owned(),
        message,
    }
}

fn unexpected(status: i32) -> DiscordError {
    failed(format!("unexpected answer, status {status}"))
}

fn invalid_settings() -> DiscordError {
    failed("could not read the settings answer".to_owned())
}

fn set_game_activity(shown: bool) -> Result<(), DiscordError> {
    for _ in 0..2 {
        let answer = crate::discord::send("GET", PROTO_PATH, Vec::new(), Vec::new())?;
        if !(200..300).contains(&answer.status) {
            return Err(unexpected(answer.status));
        }
        let current: ProtoAnswer =
            serde_json::from_slice(&answer.body).map_err(|_| invalid_settings())?;
        let bytes = STANDARD
            .decode(current.settings)
            .map_err(|_| invalid_settings())?;
        let status = match last_message(&bytes, STATUS_FIELD) {
            Some(status) => edit_status(status, shown).ok_or_else(invalid_settings)?,
            None => edit_status(&[], shown).ok_or_else(invalid_settings)?,
        };
        let mut partial = Vec::new();
        put_message(&mut partial, STATUS_FIELD, &status);
        let settings = STANDARD.encode(&partial);
        let mut body = serde_json::json!({ "settings": settings });
        if let Some(version) = data_version(&bytes) {
            body["required_data_version"] = version.into();
        }
        let headers = vec![
            ("Content-Type".to_owned(), "application/json".to_owned()),
        ];
        let answer = crate::discord::send(
            "PATCH",
            PROTO_PATH,
            headers,
            body.to_string().into_bytes(),
        )?;
        if !(200..300).contains(&answer.status) {
            return Err(unexpected(answer.status));
        }
        let reply: ProtoAnswer =
            serde_json::from_slice(&answer.body).map_err(|_| invalid_settings())?;
        if reply.out_of_date {
            continue;
        }
        return Ok(());
    }
    Err(failed("settings stayed out of date".to_owned()))
}

fn data_version(settings: &[u8]) -> Option<u64> {
    let versions = last_message(settings, VERSIONS_FIELD)?;
    fields(versions)?.into_iter().find_map(|field| {
        (field.number == DATA_VERSION_FIELD && field.wire == 0)
            .then(|| read_varint(field.data))
            .flatten()
    })
}

fn edit_status(current: &[u8], shown: bool) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    for field in fields(current)? {
        if field.number != SHOW_GAME_FIELD || field.wire != 2 {
            out.extend_from_slice(field.raw);
        }
    }
    let mut wrapper = Vec::new();
    if shown {
        put_varint(&mut wrapper, 1 << 3);
        put_varint(&mut wrapper, 1);
    }
    put_message(&mut out, SHOW_GAME_FIELD, &wrapper);
    Some(out)
}

fn last_message<'a>(buf: &'a [u8], number: u64) -> Option<&'a [u8]> {
    fields(buf)?
        .into_iter()
        .filter(|field| field.number == number && field.wire == 2)
        .last()
        .map(|field| field.data)
}

fn fields(buf: &[u8]) -> Option<Vec<Field<'_>>> {
    let mut at = 0;
    let mut out = Vec::new();
    while at < buf.len() {
        let start = at;
        let tag = read_varint(&buf[at..])?;
        at += encoded_len(tag);
        let (number, wire) = (tag >> 3, tag & 7);
        let value = match wire {
            0 => {
                let value = at;
                let number = read_varint(&buf[at..])?;
                at += encoded_len(number);
                value
            }
            1 => {
                let value = at;
                at = at.checked_add(8).filter(|&end| end <= buf.len())?;
                value
            }
            2 => {
                let len = read_varint(&buf[at..])?;
                at += encoded_len(len);
                let value = at;
                let len = usize::try_from(len).ok()?;
                at = at.checked_add(len).filter(|&end| end <= buf.len())?;
                value
            }
            5 => {
                let value = at;
                at = at.checked_add(4).filter(|&end| end <= buf.len())?;
                value
            }
            _ => return None,
        };
        out.push(Field {
            number,
            wire,
            raw: &buf[start..at],
            data: &buf[value..at],
        });
    }
    Some(out)
}

fn read_varint(buf: &[u8]) -> Option<u64> {
    let mut value = 0u64;
    for (index, byte) in buf.iter().enumerate().take(10) {
        value |= u64::from(byte & 0x7f) << (index * 7);
        if byte & 0x80 == 0 {
            return Some(value);
        }
    }
    None
}

fn encoded_len(mut value: u64) -> usize {
    let mut len = 1;
    while value >= 0x80 {
        value >>= 7;
        len += 1;
    }
    len
}

fn put_varint(out: &mut Vec<u8>, mut value: u64) {
    while value >= 0x80 {
        out.push((value as u8) | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}

fn put_message(out: &mut Vec<u8>, number: u64, data: &[u8]) {
    put_varint(out, (number << 3) | 2);
    put_varint(out, data.len() as u64);
    out.extend_from_slice(data);
}
