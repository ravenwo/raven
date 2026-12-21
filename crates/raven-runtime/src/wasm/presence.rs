//! The `presence` grant's host side: turns a guest's activity into Discord's
//! activity JSON and hands it to the platform's local rich presence endpoint.

use serde_json::{Map, Value as Json};
use wasmtime::component::{Accessor, HasSelf};

use crate::{
    PresenceRefusal,
    permissions::Permission,
    wasm::{
        Guest,
        bindings::raven::plugin::presence::{self, Activity, ActivityKind, PresenceError},
        imports::owner,
        session::{detach, off_thread},
    },
};

const ACTIVITY_TEXT_MAX: usize = 128;
const BUTTON_LABEL_MAX: usize = 32;
const BUTTON_URL_MAX: usize = 512;
const BUTTONS_MAX: usize = 2;

/// A field Discord accepts, trimmed and shortened, or `None` when empty.
/// Discord drops fields under two characters, so a one-character field gets a
/// trailing space.
fn clipped(text: Option<String>, max: usize) -> Option<String> {
    let text = text?;
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    let mut text = text.to_owned();
    if let Some((cut, _)) = text.char_indices().nth(max) {
        text.truncate(cut);
    }
    if text.chars().count() < 2 {
        text.push(' ');
    }
    Some(text)
}

/// The `SET_ACTIVITY` activity object for `activity`, in the shape Discord's
/// RPC endpoint reads.
#[must_use]
pub fn activity_json(activity: Activity) -> Json {
    let mut out = Map::new();
    out.insert(
        "type".to_owned(),
        Json::from(match activity.kind {
            ActivityKind::Playing => 0,
            ActivityKind::Listening => 2,
            ActivityKind::Watching => 3,
            ActivityKind::Competing => 5,
        }),
    );
    for (key, value) in [("details", activity.details), ("state", activity.state)] {
        if let Some(text) = clipped(value, ACTIVITY_TEXT_MAX) {
            out.insert(key.to_owned(), Json::from(text));
        }
    }
    let mut timestamps = Map::new();
    if let Some(start) = activity.started_at.filter(|&at| at > 0) {
        timestamps.insert("start".to_owned(), Json::from(start));
    }
    if let Some(end) = activity.ends_at.filter(|&at| at > 0) {
        timestamps.insert("end".to_owned(), Json::from(end));
    }
    if !timestamps.is_empty() {
        out.insert("timestamps".to_owned(), Json::Object(timestamps));
    }
    let mut assets = Map::new();
    for (key, value) in [
        ("large_image", activity.large_image),
        ("large_text", activity.large_text),
        ("small_image", activity.small_image),
        ("small_text", activity.small_text),
    ] {
        if let Some(text) = clipped(value, ACTIVITY_TEXT_MAX * 2) {
            assets.insert(key.to_owned(), Json::from(text));
        }
    }
    if !assets.is_empty() {
        out.insert("assets".to_owned(), Json::Object(assets));
    }
    let buttons = activity
        .buttons
        .into_iter()
        .filter(|button| {
            button.url.len() <= BUTTON_URL_MAX
                && (button.url.starts_with("https://") || button.url.starts_with("http://"))
        })
        .filter_map(|button| {
            let label = clipped(Some(button.label), BUTTON_LABEL_MAX)?;
            Some(serde_json::json!({ "label": label, "url": button.url }))
        })
        .take(BUTTONS_MAX)
        .collect::<Vec<_>>();
    if !buttons.is_empty() {
        out.insert("buttons".to_owned(), Json::Array(buttons));
    }
    out.insert("instance".to_owned(), Json::Bool(false));
    Json::Object(out)
}

impl presence::Host for Guest {}

impl<T: Send> presence::HostWithStore<T> for HasSelf<Guest> {
    async fn show_activity(
        accessor: &Accessor<T, Self>,
        application: u64,
        activity: Activity,
    ) -> Result<(), PresenceError> {
        let plugin = owner(accessor);
        if !plugin.permissions.allows(Permission::Presence) {
            return Err(PresenceError::Refused);
        }
        if application == 0 {
            return Err(PresenceError::BadApplication);
        }
        let activity = activity_json(activity);
        let name = plugin.name.clone();
        off_thread(&plugin, move || {
            let platform = crate::platform().ok_or(PresenceRefusal::NotOnThisPlatform)?;
            platform.show_activity(&name, application, &activity)
        })
        .await
        .ok_or(PresenceError::Failed)?
        .map_err(|refusal| match refusal {
            PresenceRefusal::NotOnThisPlatform => PresenceError::NotOnThisPlatform,
            PresenceRefusal::NoRichPresence => PresenceError::NoRichPresence,
            PresenceRefusal::BadApplication => PresenceError::BadApplication,
            PresenceRefusal::Refused => PresenceError::Refused,
            PresenceRefusal::Failed => PresenceError::Failed,
        })
    }

    async fn clear_activity(accessor: &Accessor<T, Self>) {
        let plugin = owner(accessor);
        let name = plugin.name.clone();
        off_thread(&plugin, move || {
            if let Some(platform) = crate::platform() {
                platform.clear_activity(&name);
            }
        })
        .await;
    }
}

/// Clears the activity a plugin that stopped, trapped or reloaded was showing.
pub(crate) fn plugin_stopped(plugin: &str) {
    let Some(platform) = crate::platform() else {
        return;
    };
    let plugin = plugin.to_owned();
    detach(move || platform.clear_activity(&plugin));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn activity() -> Activity {
        Activity {
            kind: ActivityKind::Playing,
            details: Some("  Building Raven  ".to_owned()),
            state: Some("x".to_owned()),
            started_at: Some(1000),
            ends_at: None,
            large_image: Some("cover".to_owned()),
            large_text: None,
            small_image: None,
            small_text: None,
            buttons: vec![
                presence::ActivityButton {
                    label: "Site".to_owned(),
                    url: "https://example.com".to_owned(),
                },
                presence::ActivityButton {
                    label: "Bad".to_owned(),
                    url: "file:///C:/secret".to_owned(),
                },
            ],
        }
    }

    #[test]
    fn activity_is_shaped_for_discord_rpc() {
        let json = activity_json(activity());
        assert_eq!(json["type"], 0);
        assert_eq!(json["details"], "Building Raven");
        assert_eq!(json["state"], "x ");
        assert_eq!(json["timestamps"]["start"], 1000);
        assert_eq!(json["assets"]["large_image"], "cover");
        assert_eq!(json["buttons"].as_array().unwrap().len(), 1);
        assert_eq!(json["buttons"][0]["label"], "Site");
        assert_eq!(json["instance"], false);
    }

    #[test]
    fn activity_kinds_match_discord_types() {
        let kinds = [
            (ActivityKind::Playing, 0),
            (ActivityKind::Listening, 2),
            (ActivityKind::Watching, 3),
            (ActivityKind::Competing, 5),
        ];
        for (kind, expected) in kinds {
            let mut a = activity();
            a.kind = kind;
            assert_eq!(activity_json(a)["type"], expected);
        }
    }
}
