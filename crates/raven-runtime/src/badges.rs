//! Remote dynamic badge assignment synchronization and local cache.

use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::{LazyLock, OnceLock, RwLock, atomic::{AtomicBool, Ordering}},
    thread,
    time::Duration,
};

use serde::{Deserialize, Serialize};

use crate::atomic_file;

const DEFAULT_REMOTE_URL: &str =
    "https://raw.githubusercontent.com/ravenwo/raven/main/badges.json";
const REMOTE_URL_ENV: &str = "RAVEN_BADGES_URL";
const CACHE_FILE: &str = "remote-badges.json";
const REFRESH_INTERVAL: Duration = Duration::from_secs(300);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum BadgeKind {
    Founder,
    Staff,
    Supporter,
}

impl BadgeKind {
    #[must_use]
    pub fn parse(id: &str) -> Option<Self> {
        match id.trim().to_ascii_lowercase().as_str() {
            "founder" => Some(Self::Founder),
            "staff" => Some(Self::Staff),
            "supporter" => Some(Self::Supporter),
            _ => None,
        }
    }

    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Founder => "founder",
            Self::Staff => "staff",
            Self::Supporter => "supporter",
        }
    }

    #[must_use]
    pub const fn profile_id(self) -> &'static str {
        match self {
            Self::Founder => "raven_founder",
            Self::Staff => "raven_staff",
            Self::Supporter => "raven_supporter",
        }
    }

    #[must_use]
    pub const fn directory_id(self) -> u64 {
        match self {
            Self::Founder => 900_001,
            Self::Staff => 900_002,
            Self::Supporter => 900_003,
        }
    }

    #[must_use]
    pub const fn title(self) -> &'static str {
        match self {
            Self::Founder => "Raven Founder",
            Self::Staff => "Raven Staff",
            Self::Supporter => "Raven Supporter",
        }
    }

    #[must_use]
    pub const fn description(self) -> &'static str {
        match self {
            Self::Founder => "Creator of Raven Client",
            Self::Staff => "Raven Client Staff",
            Self::Supporter => "Raven Client Supporter",
        }
    }

    #[must_use]
    pub const fn icon_name(self) -> &'static str {
        match self {
            Self::Founder => "phx_r_founder_v4",
            Self::Staff => "phx_r_staff_v4",
            Self::Supporter => "phx_r_supporter_v4",
        }
    }

    #[must_use]
    pub const fn icon_url(self) -> &'static str {
        match self {
            Self::Founder => "https://cdn.discordapp.com/badge-icons/phx_r_founder_v4.png",
            Self::Staff => "https://cdn.discordapp.com/badge-icons/phx_r_staff_v4.png",
            Self::Supporter => "https://cdn.discordapp.com/badge-icons/phx_r_supporter_v4.png",
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
struct RemoteBadgeEntry {
    user_id: String,
    badge_id: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
struct RemoteBadgeConfig {
    version: u32,
    #[serde(default)]
    updated_at: Option<String>,
    badges: Vec<RemoteBadgeEntry>,
}

type AssignmentMap = HashMap<String, Vec<BadgeKind>>;

static CACHE: LazyLock<RwLock<AssignmentMap>> = LazyLock::new(|| RwLock::new(HashMap::new()));
static SYNC_STARTED: AtomicBool = AtomicBool::new(false);
static CACHE_PATH: OnceLock<PathBuf> = OnceLock::new();

fn valid_snowflake(id: &str) -> bool {
    (15..=22).contains(&id.len())
        && id.bytes().all(|b| b.is_ascii_digit())
        && id.parse::<u64>().is_ok_and(|n| n > 0)
}

fn parse_assignments(bytes: &[u8]) -> Result<AssignmentMap, String> {
    let config: RemoteBadgeConfig =
        serde_json::from_slice(bytes).map_err(|err| format!("invalid remote badge JSON: {err}"))?;
    if config.version != 1 {
        return Err(format!("unsupported remote badge config version {}", config.version));
    }
    let mut map: AssignmentMap = HashMap::new();
    for entry in config.badges {
        let user_id = entry.user_id.trim();
        if !valid_snowflake(user_id) {
            continue;
        }
        let Some(kind) = BadgeKind::parse(&entry.badge_id) else {
            continue;
        };
        let list = map.entry(user_id.to_owned()).or_default();
        if !list.contains(&kind) {
            list.push(kind);
        }
    }
    Ok(map)
}

fn configured_url() -> Option<String> {
    let raw = std::env::var(REMOTE_URL_ENV).unwrap_or_else(|_| DEFAULT_REMOTE_URL.to_owned());
    let trimmed = raw.trim();
    if trimmed.starts_with("https://") {
        Some(trimmed.to_owned())
    } else {
        log::warn!("remote badges: refusing non-HTTPS URL");
        None
    }
}

fn apply_map(next: AssignmentMap) -> bool {
    let mut guard = CACHE
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if *guard == next {
        return false;
    }
    *guard = next;
    true
}

pub(crate) fn start_sync(home: &Path) {
    let cache_path = home.join(CACHE_FILE);
    let _ = CACHE_PATH.set(cache_path.clone());
    if let Ok(bytes) = fs::read(&cache_path) {
        match parse_assignments(&bytes) {
            Ok(map) => {
                apply_map(map);
            }
            Err(err) => log::warn!("remote badges cache ignored: {err}"),
        }
    }
    if SYNC_STARTED.swap(true, Ordering::AcqRel) {
        return;
    }
    let _ = thread::Builder::new()
        .name("raven-badge-sync".to_owned())
        .spawn(move || loop {
            if let Some(url) = configured_url() {
                sync_once(&url, &cache_path);
            }
            thread::sleep(REFRESH_INTERVAL);
        });
}

fn sync_once(url: &str, cache_path: &Path) {
    let Ok(bytes) = crate::fetch::get(url) else {
        return;
    };
    let Ok(map) = parse_assignments(&bytes) else {
        return;
    };
    if apply_map(map) {
        let _ = atomic_file::replace(cache_path, &bytes);
    }
}

#[must_use]
pub fn for_user(user_id: &str) -> Vec<BadgeKind> {
    CACHE
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(user_id)
        .cloned()
        .unwrap_or_default()
}

fn parse_user_route(bare_path: &str) -> Option<(&str, bool)> {
    if bare_path == "/users/@me/profile" {
        return Some(("@me", true));
    }
    let rest = bare_path.strip_prefix("/users/")?;
    if let Some(id) = rest.strip_suffix("/profile")
        && valid_snowflake(id)
    {
        return Some((id, true));
    }
    if let Some(id) = rest.strip_suffix("/badges")
        && valid_snowflake(id)
    {
        return Some((id, false));
    }
    None
}

#[must_use]
pub fn should_intercept_response(method: &str, bare_path: &str) -> bool {
    if !method.eq_ignore_ascii_case("GET") {
        return false;
    }
    let Some((target, _)) = parse_user_route(bare_path) else {
        return false;
    };
    if target == "@me" {
        return !CACHE
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_empty();
    }
    CACHE
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .contains_key(target)
}

#[must_use]
pub fn inject_into_response(bare_path: &str, status: i32, body: Vec<u8>) -> (i32, Vec<u8>) {
    let Some((target, is_profile)) = parse_user_route(bare_path) else {
        return (status, body);
    };

    if is_profile {
        if !(200..300).contains(&status) {
            return (status, body);
        }
        let Ok(mut data) = serde_json::from_slice::<serde_json::Value>(&body) else {
            return (status, body);
        };
        let resolved_id = if target == "@me" {
            data.get("user")
                .and_then(|user| user.get("id"))
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned)
        } else {
            Some(target.to_owned())
        };
        let Some(user_id) = resolved_id else {
            return (status, body);
        };
        let assigned = for_user(&user_id);
        if assigned.is_empty() {
            return (status, body);
        }
        let Some(obj) = data.as_object_mut() else {
            return (status, body);
        };
        let mut next: Vec<serde_json::Value> = assigned
            .iter()
            .map(|kind| {
                serde_json::json!({
                    "id": kind.profile_id(),
                    "description": kind.title(),
                    "icon": kind.icon_name(),
                    "simple_icon_url": kind.icon_url(),
                })
            })
            .collect();
        if let Some(existing) = obj.get("badges").and_then(serde_json::Value::as_array) {
            next.extend(
                existing
                    .iter()
                    .filter(|entry| {
                        let existing_id = entry.get("id").and_then(serde_json::Value::as_str);
                        !assigned
                            .iter()
                            .any(|kind| Some(kind.profile_id()) == existing_id)
                    })
                    .cloned(),
            );
        }
        obj.insert("badges".to_owned(), serde_json::Value::Array(next));
        return serde_json::to_vec(&data).map_or((status, body), |bytes| (status, bytes));
    }

    let assigned = for_user(target);
    if assigned.is_empty() || (status != 404 && !(200..300).contains(&status)) {
        return (status, body);
    }
    let mut data = if status == 404 || body.iter().all(u8::is_ascii_whitespace) {
        serde_json::json!({})
    } else {
        let Ok(parsed) = serde_json::from_slice::<serde_json::Value>(&body) else {
            return (status, body);
        };
        parsed
    };
    let Some(obj) = data.as_object_mut() else {
        return (status, body);
    };
    let mut next: Vec<serde_json::Value> = assigned
        .iter()
        .map(|kind| {
            serde_json::json!({
                "badge_id": kind.directory_id(),
                "name": kind.title(),
                "description": kind.description(),
                "rarity": 5,
                "simple_icon_url": kind.icon_url(),
                "simple_icon_raster_url": kind.icon_url(),
                "complex_icon_static_url": kind.icon_url(),
                "is_earnable": true,
                "owned": true,
                "hidden": false,
                "info_label": "Raven",
            })
        })
        .collect();
    if let Some(existing) = obj.get("badges").and_then(serde_json::Value::as_array) {
        next.extend(
            existing
                .iter()
                .filter(|entry| {
                    let existing_id = entry.get("badge_id").and_then(serde_json::Value::as_u64);
                    !assigned
                        .iter()
                        .any(|kind| Some(kind.directory_id()) == existing_id)
                })
                .cloned(),
        );
    }
    obj.insert("badges".to_owned(), serde_json::Value::Array(next));
    let next_status = if status == 404 { 200 } else { status };
    serde_json::to_vec(&data).map_or((status, body), |bytes| (next_status, bytes))
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    static TEST_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn parses_valid_config_and_rejects_invalid_entries() {
        let raw = br#"{
            "version": 1,
            "updated_at": "2026-12-17T12:00:00Z",
            "badges": [
                {"user_id": "123456789012345678", "badge_id": "founder"},
                {"user_id": "123456789012345678", "badge_id": "staff"},
                {"user_id": "123456789012345678", "badge_id": "founder"},
                {"user_id": "not-an-id", "badge_id": "supporter"},
                {"user_id": "987654321098765432", "badge_id": "unknown"}
            ]
        }"#;
        let parsed = parse_assignments(raw).expect("valid config should parse");
        assert_eq!(
            parsed.get("123456789012345678"),
            Some(&vec![BadgeKind::Founder, BadgeKind::Staff])
        );
        assert!(!parsed.contains_key("not-an-id"));
        assert!(!parsed.contains_key("987654321098765432"));
    }

    #[test]
    fn invalid_json_does_not_overwrite_valid_cache() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let valid = br#"{"version":1,"badges":[{"user_id":"123456789012345678","badge_id":"supporter"}]}"#;
        apply_map(parse_assignments(valid).unwrap());
        assert!(parse_assignments(br#"{broken json"#).is_err());
        assert!(parse_assignments(br#"{"version":99,"badges":[]}"#).is_err());
        assert_eq!(for_user("123456789012345678"), vec![BadgeKind::Supporter]);
    }

    #[test]
    fn injects_and_updates_profile_badges_without_duplicates() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let v1 = br#"{"version":1,"badges":[{"user_id":"123456789012345678","badge_id":"founder"}]}"#;
        apply_map(parse_assignments(v1).unwrap());
        assert!(should_intercept_response("GET", "/users/123456789012345678/profile"));
        assert!(!should_intercept_response("GET", "/users/999999999999999999/profile"));

        let body = br#"{"user":{"id":"123456789012345678"},"badges":[{"id":"staff","description":"Discord Staff"}]}"#.to_vec();
        let (status, out) = inject_into_response("/users/123456789012345678/profile", 200, body);
        assert_eq!(status, 200);
        let json: serde_json::Value = serde_json::from_slice(&out).unwrap();
        let badges = json["badges"].as_array().unwrap();
        assert_eq!(badges.len(), 2);
        assert_eq!(badges[0]["id"], "raven_founder");
        assert_eq!(badges[1]["id"], "staff");

        // Removing the user removes their remote badge.
        let v2 = br#"{"version":1,"badges":[]}"#;
        apply_map(parse_assignments(v2).unwrap());
        assert!(!should_intercept_response("GET", "/users/123456789012345678/profile"));
    }
}
