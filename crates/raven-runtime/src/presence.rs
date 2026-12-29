use std::{
    collections::HashMap,
    sync::{Mutex, PoisonError},
};

use serde::Deserialize;

static FRIENDS: Mutex<Option<HashMap<u64, bool>>> = Mutex::new(None);

#[derive(Deserialize)]
struct Supplemental {
    merged_presences: Merged,
}

#[derive(Deserialize)]
struct Merged {
    #[serde(default)]
    friends: Vec<FriendPresence>,
}

#[derive(Deserialize)]
struct FriendPresence {
    user_id: String,
    status: String,
}

#[derive(Deserialize)]
struct PresenceUpdate {
    user: User,
    status: String,
    guild_id: Option<String>,
}

#[derive(Deserialize)]
struct User {
    id: String,
}

fn online(status: &str) -> bool {
    status != "offline" && status != "invisible"
}

fn friends() -> std::sync::MutexGuard<'static, Option<HashMap<u64, bool>>> {
    FRIENDS.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn ready_supplemental(json: &str) {
    let supplemental = match serde_json::from_str::<Supplemental>(json) {
        Ok(supplemental) => supplemental,
        Err(err) => {
            log::warn!("presence: READY_SUPPLEMENTAL does not parse: {err}");
            return;
        }
    };
    let statuses = supplemental
        .merged_presences
        .friends
        .iter()
        .filter_map(|presence| Some((presence.user_id.parse().ok()?, online(&presence.status))))
        .collect();
    *friends() = Some(statuses);
}

pub fn presence_update(json: &str) {
    if json.contains("\"guild_id\":\"") {
        return;
    }
    let Ok(update) = serde_json::from_str::<PresenceUpdate>(json) else {
        return;
    };
    let (None, Ok(id)) = (update.guild_id, update.user.id.parse()) else {
        return;
    };
    if let Some(statuses) = friends().as_mut() {
        statuses.insert(id, online(&update.status));
    }
}

#[must_use]
pub fn online_friends() -> Option<u32> {
    friends().as_ref().map(|statuses| {
        u32::try_from(statuses.values().filter(|&&online| online).count()).unwrap_or(u32::MAX)
    })
}
