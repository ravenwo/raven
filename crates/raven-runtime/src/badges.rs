use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::{
        Condvar, LazyLock, Mutex, OnceLock, RwLock,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};

use crate::atomic_file;

const BADGES_URL: &str = "https://raw.githubusercontent.com/ravenwo/badges/main/badges.json";
const COMMITS_ATOM_URL: &str = "https://github.com/ravenwo/badges/commits/main.atom";
const RAW_BADGES_BASE: &str = "https://raw.githubusercontent.com/ravenwo/badges/";
const CACHE_FILE: &str = "remote-badges.json";
const REFRESH_INTERVAL: Duration = Duration::from_secs(300);
const VIEW_REFRESH_GAP: Duration = Duration::from_secs(2);
const FAILED_RETRY: Duration = Duration::from_secs(30);
const VIEW_WAIT: Duration = Duration::from_secs(2);

pub const FOUNDER_BADGE_URL: &str =
    "https://raw.githubusercontent.com/ravenwo/badges/main/assets/raven-founder-badge.png";
pub const STAFF_BADGE_URL: &str =
    "https://raw.githubusercontent.com/ravenwo/badges/main/assets/raven-staff-badge.png";
pub const SUPPORTER_BADGE_URL: &str =
    "https://raw.githubusercontent.com/ravenwo/badges/main/assets/raven-supporter-badge.png";
pub const CONTRIBUTOR_BADGE_URL: &str =
    "https://raw.githubusercontent.com/ravenwo/badges/main/assets/raven-contributor-badge.png";

#[must_use]
pub fn custom_badge_url(uri: &str) -> Option<&'static str> {
    if uri.contains("/badge-icons/phx_r_founder") {
        Some(FOUNDER_BADGE_URL)
    } else if uri.contains("/badge-icons/phx_r_staff") {
        Some(STAFF_BADGE_URL)
    } else if uri.contains("/badge-icons/phx_r_supporter") {
        Some(SUPPORTER_BADGE_URL)
    } else if uri.contains("/badge-icons/phx_r_contributor") {
        Some(CONTRIBUTOR_BADGE_URL)
    } else {
        None
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum BadgeKind {
    Founder,
    Staff,
    Supporter,
    Contributor,
}

impl BadgeKind {
    #[must_use]
    pub fn parse(id: &str) -> Option<Self> {
        match id.trim().to_ascii_lowercase().as_str() {
            "founder" => Some(Self::Founder),
            "staff" => Some(Self::Staff),
            "supporter" => Some(Self::Supporter),
            "contributor" => Some(Self::Contributor),
            _ => None,
        }
    }

    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Founder => "founder",
            Self::Staff => "staff",
            Self::Supporter => "supporter",
            Self::Contributor => "contributor",
        }
    }

    #[must_use]
    pub const fn profile_id(self) -> &'static str {
        match self {
            Self::Founder => "raven_founder",
            Self::Staff => "raven_staff",
            Self::Supporter => "raven_supporter",
            Self::Contributor => "raven_contributor",
        }
    }

    #[must_use]
    pub const fn directory_id(self) -> u64 {
        match self {
            Self::Founder => 900_001,
            Self::Staff => 900_002,
            Self::Supporter => 900_003,
            Self::Contributor => 900_004,
        }
    }

    #[must_use]
    pub const fn title(self) -> &'static str {
        match self {
            Self::Founder => "Raven Founder",
            Self::Staff => "Raven Staff",
            Self::Supporter => "Raven Supporter",
            Self::Contributor => "Raven Contributor",
        }
    }

    #[must_use]
    pub const fn description(self) -> &'static str {
        match self {
            Self::Founder => "This badge is given to the people that take care of Raven.",
            Self::Staff => "This badge is given to the people that help run Raven.",
            Self::Supporter => "This badge is given to the people that support Raven.",
            Self::Contributor => "This badge is given to the people that contribute to Raven.",
        }
    }

    #[must_use]
    pub const fn icon_name(self) -> &'static str {
        match self {
            Self::Founder => "phx_r_founder_v4",
            Self::Staff => "phx_r_staff_v4",
            Self::Supporter => "phx_r_supporter_v4",
            Self::Contributor => "phx_r_contributor_v4",
        }
    }

    #[must_use]
    pub const fn icon_url(self) -> &'static str {
        match self {
            Self::Founder => "https://cdn.discordapp.com/badge-icons/phx_r_founder_v4.png",
            Self::Staff => "https://cdn.discordapp.com/badge-icons/phx_r_staff_v4.png",
            Self::Supporter => "https://cdn.discordapp.com/badge-icons/phx_r_supporter_v4.png",
            Self::Contributor => {
                "https://cdn.discordapp.com/badge-icons/phx_r_contributor_v4.png"
            }
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
struct RemoteBadgeEntry {
    user_id: String,
    badge_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    obtained_at: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
struct RemoteBadgeConfig {
    version: u32,
    #[serde(default)]
    updated_at: Option<String>,
    badges: Vec<RemoteBadgeEntry>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Assignment {
    kind: BadgeKind,
    obtained_at: Option<String>,
}

type AssignmentMap = HashMap<String, Vec<Assignment>>;

static CACHE: LazyLock<RwLock<AssignmentMap>> = LazyLock::new(|| RwLock::new(HashMap::new()));
static SYNC_STARTED: AtomicBool = AtomicBool::new(false);
static CACHE_PATH: OnceLock<PathBuf> = OnceLock::new();

#[derive(Default)]
struct SyncState {
    attempt_started: Option<Instant>,
    next_refresh: Option<Instant>,
    sha: Option<String>,
    requested: bool,
    in_flight: bool,
    completed: u64,
}

static SYNC_STATE: LazyLock<(Mutex<SyncState>, Condvar)> =
    LazyLock::new(|| (Mutex::new(SyncState::default()), Condvar::new()));

fn lock_state() -> std::sync::MutexGuard<'static, SyncState> {
    SYNC_STATE
        .0
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn raw_url(sha: &str) -> String {
    format!("{RAW_BADGES_BASE}{sha}/badges.json")
}

fn latest_commit_sha(atom: &str) -> Option<&str> {
    const MARKER: &str = "Grit::Commit/";
    let start = atom.find(MARKER)? + MARKER.len();
    let sha = atom.get(start..start + 40)?;
    let hex = sha
        .bytes()
        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    hex.then_some(sha)
}

fn valid_snowflake(id: &str) -> bool {
    (15..=22).contains(&id.len())
        && id.bytes().all(|b| b.is_ascii_digit())
        && id.parse::<u64>().is_ok_and(|n| n > 0)
}

fn valid_obtained_at(value: &str) -> bool {
    let bytes = value.as_bytes();
    (10..=40).contains(&bytes.len())
        && bytes[..4].iter().all(u8::is_ascii_digit)
        && bytes[4] == b'-'
        && bytes[5..7].iter().all(u8::is_ascii_digit)
        && bytes[7] == b'-'
        && bytes[8..10].iter().all(u8::is_ascii_digit)
}

fn clean_obtained_at(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|value| valid_obtained_at(value))
        .map(str::to_owned)
}

fn parse_assignments(bytes: &[u8]) -> Result<AssignmentMap, String> {
    let config: RemoteBadgeConfig =
        serde_json::from_slice(bytes).map_err(|err| format!("invalid remote badge JSON: {err}"))?;
    if config.version != 1 {
        return Err(format!("unsupported remote badge config version {}", config.version));
    }
    let fallback = clean_obtained_at(config.updated_at.as_deref());
    let mut map: AssignmentMap = HashMap::new();
    for entry in config.badges {
        let user_id = entry.user_id.trim();
        if !valid_snowflake(user_id) {
            continue;
        }
        let Some(kind) = BadgeKind::parse(&entry.badge_id) else {
            continue;
        };
        let obtained_at =
            clean_obtained_at(entry.obtained_at.as_deref()).or_else(|| fallback.clone());
        let list = map.entry(user_id.to_owned()).or_default();
        if !list.iter().any(|badge| badge.kind == kind) {
            list.push(Assignment { kind, obtained_at });
        }
    }
    Ok(map)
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
    match thread::Builder::new()
        .name("raven-badge-sync".to_owned())
        .spawn(move || sync_loop(cache_path))
    {
        Ok(_) => {
            lock_state().requested = true;
            SYNC_STATE.1.notify_all();
        }
        Err(err) => {
            log::error!("badge sync thread failed to start: {err}");
            SYNC_STARTED.store(false, Ordering::Release);
        }
    }
}

fn sync_loop(cache_path: PathBuf) {
    let (_, ready) = &*SYNC_STATE;
    loop {
        let mut state = lock_state();
        if !state.requested {
            let (guard, timeout) = ready
                .wait_timeout(state, REFRESH_INTERVAL)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            state = guard;
            if !state.requested && !timeout.timed_out() {
                continue;
            }
        }
        begin_cycle(&mut state);
        drop(state);
        let ok = sync_once(&cache_path);
        let mut state = lock_state();
        finish_cycle(&mut state, ok);
        drop(state);
        ready.notify_all();
    }
}

fn begin_cycle(state: &mut SyncState) {
    state.requested = false;
    state.in_flight = true;
    state.attempt_started = Some(Instant::now());
}

fn finish_cycle(state: &mut SyncState, ok: bool) {
    state.in_flight = false;
    state.attempt_started = None;
    state.next_refresh = Some(Instant::now() + if ok { VIEW_REFRESH_GAP } else { FAILED_RETRY });
    state.completed += 1;
}

fn sync_once(cache_path: &Path) -> bool {
    let headers = vec![
        ("User-Agent".to_owned(), "Raven".to_owned()),
        ("Accept".to_owned(), "application/atom+xml".to_owned()),
    ];
    let atom = crate::fetch::get_with(COMMITS_ATOM_URL, headers)
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok());
    let Some(sha) = atom.as_deref().and_then(latest_commit_sha).map(str::to_owned) else {
        return match crate::fetch::get(BADGES_URL) {
            Ok(bytes) => apply_payload(&bytes, cache_path, None),
            Err(_) => false,
        };
    };
    if lock_state().sha.as_deref() == Some(sha.as_str()) {
        return true;
    }
    match crate::fetch::get(&raw_url(&sha)) {
        Ok(bytes) => apply_payload(&bytes, cache_path, Some(&sha)),
        Err(_) => false,
    }
}

fn apply_payload(bytes: &[u8], cache_path: &Path, sha: Option<&str>) -> bool {
    let Ok(map) = parse_assignments(bytes) else {
        return false;
    };
    if apply_map(map) {
        let _ = atomic_file::replace(cache_path, bytes);
    }
    if let Some(sha) = sha {
        lock_state().sha = Some(sha.to_owned());
    }
    true
}

fn refresh_due(state: &SyncState) -> bool {
    !state.in_flight
        && !state.requested
        && state.next_refresh.is_none_or(|at| Instant::now() >= at)
}

fn request_refresh() {
    if !SYNC_STARTED.load(Ordering::Acquire) {
        return;
    }
    let (_, ready) = &*SYNC_STATE;
    let mut state = lock_state();
    if !refresh_due(&state) {
        return;
    }
    state.requested = true;
    ready.notify_all();
}

fn wait_for_refresh(timeout: Duration) {
    let (_, ready) = &*SYNC_STATE;
    let mut state = lock_state();
    if !state.in_flight && !state.requested {
        return;
    }
    if state.in_flight
        && state
            .attempt_started
            .is_some_and(|started| started.elapsed() >= timeout)
    {
        return;
    }
    let target = state.completed + 1;
    let deadline = Instant::now() + timeout;
    while state.completed < target {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            break;
        }
        let (guard, _) = ready
            .wait_timeout(state, remaining)
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state = guard;
    }
}

fn assignments_for(user_id: &str) -> Vec<Assignment> {
    CACHE
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(user_id)
        .cloned()
        .unwrap_or_default()
}

#[must_use]
pub fn for_user(user_id: &str) -> Vec<BadgeKind> {
    assignments_for(user_id)
        .into_iter()
        .map(|badge| badge.kind)
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RouteKind {
    Profile,
    Badges,
}

fn parse_user_route(bare_path: &str) -> Option<(&str, RouteKind)> {
    if bare_path == "/users/@me/profile" {
        return Some(("@me", RouteKind::Profile));
    }
    if bare_path == "/users/@me/badges" {
        return Some(("@me", RouteKind::Badges));
    }
    let rest = bare_path.strip_prefix("/users/")?;
    if let Some(id) = rest.strip_suffix("/profile")
        && valid_snowflake(id)
    {
        return Some((id, RouteKind::Profile));
    }
    if let Some(id) = rest.strip_suffix("/badges")
        && valid_snowflake(id)
    {
        return Some((id, RouteKind::Badges));
    }
    None
}

fn own_user() -> Option<String> {
    crate::account::current_user().map(|id| id.to_string())
}

fn resolve_user<'a>(target: &'a str, own: Option<&'a str>) -> Option<&'a str> {
    if target == "@me" { own } else { Some(target) }
}

fn view_route(method: &str, bare_path: &str) -> bool {
    method.eq_ignore_ascii_case("GET") && parse_user_route(bare_path).is_some()
}

#[must_use]
pub fn watch_profile_route(method: &str, bare_path: &str) -> bool {
    if !view_route(method, bare_path) {
        return false;
    }
    request_refresh();
    true
}

#[must_use]
pub fn inject_profile_route(
    method: &str,
    bare_path: &str,
    status: i32,
    body: Vec<u8>,
) -> (i32, Vec<u8>) {
    if !view_route(method, bare_path) {
        return (status, body);
    }
    wait_for_refresh(VIEW_WAIT);
    let own = match parse_user_route(bare_path) {
        Some(("@me", RouteKind::Badges)) => own_user(),
        _ => None,
    };
    inject_response(bare_path, status, body, own.as_deref())
}

fn inject_response(
    bare_path: &str,
    status: i32,
    body: Vec<u8>,
    own: Option<&str>,
) -> (i32, Vec<u8>) {
    let Some((target, kind)) = parse_user_route(bare_path) else {
        return (status, body);
    };
    match kind {
        RouteKind::Profile => inject_profile(target, status, body),
        RouteKind::Badges => match resolve_user(target, own) {
            Some(user_id) => inject_badges(user_id, status, body),
            None => (status, body),
        },
    }
}

fn inject_profile(target: &str, status: i32, body: Vec<u8>) -> (i32, Vec<u8>) {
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
    serde_json::to_vec(&data).map_or((status, body), |bytes| (status, bytes))
}

fn inject_badges(user_id: &str, status: i32, body: Vec<u8>) -> (i32, Vec<u8>) {
    let assigned = assignments_for(user_id);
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
        .map(|badge| {
            let kind = badge.kind;
            let mut entry = serde_json::json!({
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
                "tiers": [],
            });
            if let Some(obtained_at) = &badge.obtained_at {
                entry["obtained_at"] = serde_json::Value::String(obtained_at.clone());
            }
            entry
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
                        .any(|badge| Some(badge.kind.directory_id()) == existing_id)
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

    fn reset_sync() {
        let (lock, _) = &*SYNC_STATE;
        let mut state = lock.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        *state = SyncState::default();
    }

    #[test]
    fn custom_badge_icons_resolve_to_the_repository_art() {
        let _ = (
            FOUNDER_BADGE_URL,
            STAFF_BADGE_URL,
            SUPPORTER_BADGE_URL,
            CONTRIBUTOR_BADGE_URL,
        );
        for (kind, marker, file) in [
            (BadgeKind::Founder, "phx_r_founder_v4", "raven-founder-badge.png"),
            (BadgeKind::Staff, "phx_r_staff_v4", "raven-staff-badge.png"),
            (BadgeKind::Supporter, "phx_r_supporter_v4", "raven-supporter-badge.png"),
            (
                BadgeKind::Contributor,
                "phx_r_contributor_v4",
                "raven-contributor-badge.png",
            ),
        ] {
            let cdn = format!("https://cdn.discordapp.com/badge-icons/{marker}.png");
            assert_eq!(kind.icon_url(), cdn);
            let raw = custom_badge_url(&cdn).expect("custom badge URL");
            assert!(raw.starts_with("https://raw.githubusercontent.com/ravenwo/badges/main/assets/"));
            assert!(raw.ends_with(file));
            assert_eq!(custom_badge_url(&format!("{cdn}?size=64")), Some(raw));
        }
        assert_eq!(
            custom_badge_url("https://cdn.discordapp.com/badge-icons/phx_u_6162.png"),
            None
        );
        assert_eq!(
            custom_badge_url("https://cdn.discordapp.com/badge-icons/discord.png"),
            None
        );
    }

    #[test]
    fn badge_data_comes_only_from_the_badges_repository() {
        assert_eq!(
            BADGES_URL,
            "https://raw.githubusercontent.com/ravenwo/badges/main/badges.json"
        );
        for url in [
            FOUNDER_BADGE_URL,
            STAFF_BADGE_URL,
            SUPPORTER_BADGE_URL,
            CONTRIBUTOR_BADGE_URL,
        ] {
            assert!(url.starts_with("https://raw.githubusercontent.com/ravenwo/badges/main/assets/"));
            assert!(url.ends_with(".png"));
        }
    }

    #[test]
    fn parses_the_contributor_badge() {
        let raw = br#"{
            "version": 1,
            "updated_at": "2027-01-02T00:00:00Z",
            "badges": [
                {"user_id": "1082686076491137115", "badge_id": "contributor"}
            ]
        }"#;
        let parsed = parse_assignments(raw).expect("valid config should parse");
        let list = parsed.get("1082686076491137115").unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].kind, BadgeKind::Contributor);
        assert_eq!(list[0].kind.title(), "Raven Contributor");
        assert_eq!(list[0].kind.directory_id(), 900_004);
        assert_eq!(list[0].kind.profile_id(), "raven_contributor");
        assert_eq!(list[0].kind.icon_name(), "phx_r_contributor_v4");
        assert_eq!(list[0].obtained_at.as_deref(), Some("2027-01-02T00:00:00Z"));
    }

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
        let list = parsed.get("123456789012345678").unwrap();
        assert_eq!(
            list.iter().map(|badge| badge.kind).collect::<Vec<_>>(),
            vec![BadgeKind::Founder, BadgeKind::Staff]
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
        reset_sync();
        let v1 = br#"{"version":1,"badges":[{"user_id":"123456789012345678","badge_id":"founder"}]}"#;
        apply_map(parse_assignments(v1).unwrap());

        let body = br#"{"user":{"id":"123456789012345678"},"badges":[{"id":"staff","description":"Discord Staff"}]}"#.to_vec();
        let (status, out) =
            inject_profile_route("GET", "/users/123456789012345678/profile", 200, body.clone());
        assert_eq!(status, 200);
        let json: serde_json::Value = serde_json::from_slice(&out).unwrap();
        let badges = json["badges"].as_array().unwrap();
        assert_eq!(badges.len(), 2);
        assert_eq!(badges[0]["id"], "raven_founder");
        assert_eq!(badges[1]["id"], "staff");

        let other = br#"{"user":{"id":"999999999999999999"},"badges":[]}"#.to_vec();
        let (_, out) =
            inject_profile_route("GET", "/users/999999999999999999/profile", 200, other.clone());
        assert_eq!(out, other);

        let v2 = br#"{"version":1,"badges":[]}"#;
        apply_map(parse_assignments(v2).unwrap());
        let (_, out) = inject_profile_route("GET", "/users/123456789012345678/profile", 200, body.clone());
        assert_eq!(out, body);
    }

    #[test]
    fn parses_obtained_dates_with_updated_at_as_fallback() {
        let raw = br#"{
            "version": 1,
            "updated_at": "2026-12-20T00:00:00Z",
            "badges": [
                {"user_id": "123456789012345678", "badge_id": "founder", "obtained_at": "2026-12-19T08:30:00Z"},
                {"user_id": "123456789012345678", "badge_id": "staff"},
                {"user_id": "123456789012345678", "badge_id": "supporter", "obtained_at": "last week"}
            ]
        }"#;
        let parsed = parse_assignments(raw).expect("valid config should parse");
        let list = parsed.get("123456789012345678").unwrap();
        assert_eq!(list[0].obtained_at.as_deref(), Some("2026-12-19T08:30:00Z"));
        assert_eq!(list[1].obtained_at.as_deref(), Some("2026-12-20T00:00:00Z"));
        assert_eq!(list[2].obtained_at.as_deref(), Some("2026-12-20T00:00:00Z"));

        let bare = br#"{"version":1,"badges":[{"user_id":"123456789012345678","badge_id":"staff"}]}"#;
        let parsed = parse_assignments(bare).unwrap();
        assert_eq!(parsed.get("123456789012345678").unwrap()[0].obtained_at, None);
    }

    #[test]
    fn own_badges_window_gets_the_injected_entries() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let raw = br#"{"version":1,"badges":[{"user_id":"123456789012345678","badge_id":"founder","obtained_at":"2026-12-19T08:30:00Z"}]}"#;
        apply_map(parse_assignments(raw).unwrap());
        reset_sync();

        assert!(watch_profile_route("GET", "/users/@me/badges"));
        assert!(watch_profile_route("GET", "/users/123456789012345678/badges"));
        assert!(!watch_profile_route("POST", "/users/@me/badges"));
        assert!(!watch_profile_route("GET", "/users/@me/badges/settings"));

        let (status, out) = inject_response(
            "/users/@me/badges",
            404,
            Vec::new(),
            Some("123456789012345678"),
        );
        assert_eq!(status, 200);
        let json: serde_json::Value = serde_json::from_slice(&out).unwrap();
        let badges = json["badges"].as_array().unwrap();
        assert_eq!(badges.len(), 1);
        assert_eq!(badges[0]["name"], "Raven Founder");
        assert_eq!(
            badges[0]["description"],
            "This badge is given to the people that take care of Raven."
        );
        assert_eq!(badges[0]["obtained_at"], "2026-12-19T08:30:00Z");

        let (status, out) = inject_response(
            "/users/@me/badges",
            404,
            Vec::new(),
            Some("999999999999999999"),
        );
        assert_eq!(status, 404);
        assert!(out.is_empty());
    }

    #[test]
    fn parses_own_badge_directory_route() {
        assert_eq!(parse_user_route("/users/@me/profile"), Some(("@me", RouteKind::Profile)));
        assert_eq!(parse_user_route("/users/@me/badges"), Some(("@me", RouteKind::Badges)));
        assert_eq!(
            parse_user_route("/users/123456789012345678/badges"),
            Some(("123456789012345678", RouteKind::Badges))
        );
        assert_eq!(parse_user_route("/users/@me/relationships"), None);
        assert_eq!(parse_user_route("/users/@me/badges/settings"), None);
    }

    #[test]
    fn injects_directory_badges_with_description_and_unlocked_date() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        reset_sync();
        let raw = br#"{
            "version": 1,
            "updated_at": "2026-12-20T00:00:00Z",
            "badges": [
                {"user_id": "123456789012345678", "badge_id": "founder", "obtained_at": "2026-12-19T08:30:00Z"},
                {"user_id": "123456789012345678", "badge_id": "supporter"}
            ]
        }"#;
        apply_map(parse_assignments(raw).unwrap());

        let (status, out) =
            inject_profile_route("GET", "/users/123456789012345678/badges", 404, Vec::new());
        assert_eq!(status, 200);
        let json: serde_json::Value = serde_json::from_slice(&out).unwrap();
        let badges = json["badges"].as_array().unwrap();
        assert_eq!(badges.len(), 2);
        assert_eq!(badges[0]["badge_id"], 900_001);
        assert_eq!(badges[0]["name"], "Raven Founder");
        assert_eq!(
            badges[0]["description"],
            "This badge is given to the people that take care of Raven."
        );
        assert_eq!(badges[0]["obtained_at"], "2026-12-19T08:30:00Z");
        assert_eq!(badges[0]["info_label"], "Raven");
        assert_eq!(badges[0]["tiers"], serde_json::json!([]));
        assert_eq!(badges[0]["owned"], true);
        assert_eq!(badges[1]["badge_id"], 900_003);
        assert_eq!(
            badges[1]["description"],
            "This badge is given to the people that support Raven."
        );
        assert_eq!(badges[1]["obtained_at"], "2026-12-20T00:00:00Z");

        let body = br#"{"badges":[{"badge_id":900001,"name":"Old"},{"badge_id":7,"name":"Discord"}]}"#.to_vec();
        let (status, out) =
            inject_profile_route("GET", "/users/123456789012345678/badges", 200, body);
        assert_eq!(status, 200);
        let json: serde_json::Value = serde_json::from_slice(&out).unwrap();
        let badges = json["badges"].as_array().unwrap();
        assert_eq!(badges.len(), 3);
        assert_eq!(badges[0]["badge_id"], 900_001);
        assert_eq!(badges[2]["badge_id"], 7);
    }

    #[test]
    fn profile_views_trigger_a_badge_refresh() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        reset_sync();
        for (method, route) in [
            ("GET", "/users/123456789012345678/profile"),
            ("GET", "/users/123456789012345678/badges"),
            ("GET", "/users/@me/profile"),
            ("GET", "/users/@me/badges"),
        ] {
            assert!(watch_profile_route(method, route), "{method} {route}");
        }
        for (method, route) in [
            ("POST", "/users/123456789012345678/profile"),
            ("GET", "/users/123456789012345678/relationships"),
            ("GET", "/channels/123456789012345678/messages"),
            ("GET", "/users/not-an-id/profile"),
        ] {
            assert!(!watch_profile_route(method, route), "{method} {route}");
        }
    }

    #[test]
    fn finds_the_latest_commit_and_pins_the_fetch_to_it() {
        let atom = r#"<feed><entry><id>tag:github.com,2008:Grit::Commit/3540ed8b969bca73e1118d58e1ea09f22fcb154f</id></entry><entry><id>tag:github.com,2008:Grit::Commit/a32e462eda597f0f28d36579ddc4238a93e2bcb9</id></entry></feed>"#;
        let sha = latest_commit_sha(atom).expect("commit sha");
        assert_eq!(sha, "3540ed8b969bca73e1118d58e1ea09f22fcb154f");
        assert_eq!(
            raw_url(sha),
            "https://raw.githubusercontent.com/ravenwo/badges/3540ed8b969bca73e1118d58e1ea09f22fcb154f/badges.json"
        );
        assert!(COMMITS_ATOM_URL.ends_with("/ravenwo/badges/commits/main.atom"));
        assert!(BADGES_URL.ends_with("/ravenwo/badges/main/badges.json"));
        assert_eq!(latest_commit_sha("no commits here"), None);
        assert_eq!(latest_commit_sha("Grit::Commit/nothex"), None);
        assert_eq!(
            latest_commit_sha("Grit::Commit/0123456789abcdef0123456789abcdef012345678"),
            Some("0123456789abcdef0123456789abcdef01234567")
        );
    }

    #[test]
    fn refresh_requests_are_spaced_out() {
        let mut state = SyncState::default();
        assert!(refresh_due(&state));
        state.next_refresh = Some(Instant::now() + VIEW_REFRESH_GAP);
        assert!(!refresh_due(&state));
        state.next_refresh = Some(Instant::now() - Duration::from_millis(1));
        assert!(refresh_due(&state));
        state.requested = true;
        assert!(!refresh_due(&state));
        state.requested = false;
        state.in_flight = true;
        assert!(!refresh_due(&state));
    }

    #[test]
    fn sync_cycles_debounce_and_back_off() {
        let mut state = SyncState::default();
        state.requested = true;
        begin_cycle(&mut state);
        assert!(state.in_flight);
        assert!(!state.requested);
        assert!(!refresh_due(&state));
        state.attempt_started = Some(Instant::now() - Duration::from_secs(5));
        finish_cycle(&mut state, true);
        assert!(!state.in_flight);
        assert_eq!(state.completed, 1);
        assert!(
            !refresh_due(&state),
            "a slow successful fetch still waits before the next refresh"
        );
        state.next_refresh = Some(Instant::now() - Duration::from_millis(1));
        assert!(refresh_due(&state));

        begin_cycle(&mut state);
        finish_cycle(&mut state, false);
        assert_eq!(state.completed, 2);
        assert!(!refresh_due(&state), "a failed fetch backs off");
        let left = state
            .next_refresh
            .unwrap()
            .saturating_duration_since(Instant::now());
        assert!(left > FAILED_RETRY - Duration::from_secs(5), "{left:?}");
        state.next_refresh = Some(Instant::now() - Duration::from_millis(1));
        assert!(refresh_due(&state));
    }

    #[test]
    fn profile_views_wait_for_a_fresh_badge_sync() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        reset_sync();
        let old = br#"{"version":1,"badges":[{"user_id":"123456789012345678","badge_id":"founder"}]}"#;
        apply_map(parse_assignments(old).unwrap());
        {
            let (lock, _) = &*SYNC_STATE;
            let mut state = lock.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            state.in_flight = true;
            state.attempt_started = Some(Instant::now());
        }
        let worker = thread::spawn(|| {
            thread::sleep(Duration::from_millis(80));
            let fresh = br#"{"version":1,"badges":[{"user_id":"123456789012345678","badge_id":"contributor"}]}"#;
            apply_map(parse_assignments(fresh).unwrap());
            let (_, ready) = &*SYNC_STATE;
            let mut state = lock_state();
            finish_cycle(&mut state, true);
            drop(state);
            ready.notify_all();
        });
        let started = Instant::now();
        let body = br#"{"user":{"id":"123456789012345678"},"badges":[]}"#.to_vec();
        let (_, out) = inject_profile_route("GET", "/users/123456789012345678/profile", 200, body);
        let waited = started.elapsed();
        worker.join().unwrap();
        assert!(waited >= Duration::from_millis(60), "waited {waited:?}");
        assert!(
            waited < VIEW_WAIT + Duration::from_millis(500),
            "waited {waited:?}"
        );
        let json: serde_json::Value = serde_json::from_slice(&out).unwrap();
        assert_eq!(json["badges"][0]["id"], "raven_contributor");
        reset_sync();
    }

    #[test]
    fn slow_badge_sync_does_not_stall_profile_views() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        reset_sync();
        let raw = br#"{"version":1,"badges":[{"user_id":"123456789012345678","badge_id":"founder"}]}"#;
        apply_map(parse_assignments(raw).unwrap());
        {
            let (lock, _) = &*SYNC_STATE;
            let mut state = lock.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            state.in_flight = true;
            state.attempt_started = Some(Instant::now() - VIEW_WAIT);
        }
        let body = br#"{"user":{"id":"123456789012345678"},"badges":[]}"#.to_vec();
        let started = Instant::now();
        let (_, out) = inject_profile_route("GET", "/users/123456789012345678/profile", 200, body);
        assert!(
            started.elapsed() < Duration::from_millis(500),
            "waited {:?}",
            started.elapsed()
        );
        let json: serde_json::Value = serde_json::from_slice(&out).unwrap();
        assert_eq!(json["badges"][0]["id"], "raven_founder");
        reset_sync();
    }
}
