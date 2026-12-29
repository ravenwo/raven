//! Read-only SQL over Phoenix's cache, `<files>/store/<account>/cache.sqlite`.
//!
//! Every Phoenix shares the `(k TEXT PRIMARY KEY NOT NULL, v BLOB NOT NULL)
//! WITHOUT ROWID` schema, and the platform runs the query.

#[cfg(feature = "sqlite")]
use std::time::Duration;
use std::{
    env, fs,
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
};

#[cfg(feature = "sqlite")]
use rusqlite::{Connection, OpenFlags, config::DbConfig, params_from_iter, types::ValueRef};
use serde::{
    Serialize, Serializer,
    ser::{SerializeMap, SerializeSeq},
};

/// Keeps a careless `select *` from copying a whole message table into JS.
pub const ROW_LIMIT: usize = 10_000;

/// One column of one row.
#[derive(Serialize)]
#[serde(untagged)]
pub enum Cell {
    Null,
    Integer(i64),
    Float(f64),
    Text(String),
    Blob(Vec<u8>),
}

impl Cell {
    /// The text of a string column, or of a BLOB holding UTF-8, which is how
    /// Phoenix stores its JSON values.
    #[must_use]
    pub fn text(&self) -> Option<&str> {
        match self {
            Self::Text(text) => Some(text),
            Self::Blob(bytes) => str::from_utf8(bytes).ok(),
            Self::Null | Self::Integer(_) | Self::Float(_) => None,
        }
    }
}

/// A query result. Serializes as an array of objects keyed by column name.
pub struct Rows {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<Cell>>,
}

impl Rows {
    /// The `column` of the first row.
    #[must_use]
    pub fn first(&self, column: &str) -> Option<&Cell> {
        let at = self.columns.iter().position(|name| name == column)?;
        self.rows.first()?.get(at)
    }
}

impl Serialize for Rows {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        struct Row<'a>(&'a [String], &'a [Cell]);

        impl Serialize for Row<'_> {
            fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                let mut map = serializer.serialize_map(Some(self.0.len()))?;
                for (name, cell) in self.0.iter().zip(self.1) {
                    map.serialize_entry(name, cell)?;
                }
                map.end()
            }
        }

        let mut seq = serializer.serialize_seq(Some(self.rows.len()))?;
        for row in &self.rows {
            seq.serialize_element(&Row(&self.columns, row))?;
        }
        seq.end()
    }
}

#[derive(Debug, flub::Error)]
pub enum StoreError {
    #[error("no Phoenix store under {dir}")]
    Missing { dir: PathBuf },
    #[error("{message}")]
    Sql { message: String },
    #[error("phoenix has not started")]
    NotStarted,
    #[error(transparent)]
    Backend(Box<dyn std::error::Error + Send + Sync>),
}

/// The cache of the account Phoenix shows.
///
/// Desktop keeps every signed-in account syncing, so the newest write can be
/// any of them: it names the one in front in `session.json`. Otherwise, the
/// account written to last.
pub fn database(files: &Path) -> Result<PathBuf, StoreError> {
    database_with(files, &roaming_dirs(files))
}

fn database_with(files: &Path, roaming: &[PathBuf]) -> Result<PathBuf, StoreError> {
    let dir = files.join("store");
    if let Some(path) = front_account_in(files, roaming)
        .map(|id| dir.join(id).join("cache.sqlite"))
        .filter(|path| path.is_file())
    {
        return Ok(path);
    }
    fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|entry| entry.path().join("cache.sqlite"))
        .filter_map(|path| Some((fs::metadata(&path).ok()?.modified().ok()?, path)))
        .max()
        .map(|(_, path)| path)
        .ok_or(StoreError::Missing { dir })
}

/// Roaming data folders that belong to the Phoenix install at `files`.
///
/// Phoenix keeps its roaming data beside Electron Discord's, under the
/// channel's own folder: `%APPDATA%\discord\phoenix` for Stable, whose local
/// data is `%LOCALAPPDATA%\Discord\phoenix`. The standalone `DiscordPhoenix`
/// app keeps its own in `%APPDATA%\DiscordPhoenix`.
fn roaming_dirs(files: &Path) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    let mut push = |dir: PathBuf| {
        if !dirs.contains(&dir) {
            dirs.push(dir);
        }
    };
    if let Some(dir) = env::var_os("LIBDISCORD_ROAMING_DIR").filter(|dir| !dir.is_empty()) {
        push(PathBuf::from(dir));
    }
    if cfg!(windows)
        && let Some(appdata) = env::var_os("APPDATA").filter(|dir| !dir.is_empty())
    {
        let appdata = PathBuf::from(appdata);
        if let Some(channel) = files.parent().and_then(Path::file_name) {
            push(appdata.join(channel).join("phoenix"));
        }
        push(appdata.join("DiscordPhoenix"));
    }
    dirs
}

/// The account Desktop runs, `session.json`'s user.
///
/// Desktop starts with it and its switcher rewrites it. `desktop.main_account`
/// in the prefs is read only without one, since Desktop leaves it naming an
/// account it no longer runs, such as one whose token is gone.
///
/// Desktop on Windows moves `session.json` into its roaming folder, beside
/// `roaming_prefs.json`, and keeps a copy in the data root on a run that
/// can't, so the newer copy wins. Both are checked.
#[must_use]
pub fn front_account(files: &Path) -> Option<String> {
    front_account_in(files, &roaming_dirs(files))
}

fn front_account_in(files: &Path, roaming: &[PathBuf]) -> Option<String> {
    #[derive(serde::Deserialize)]
    struct Session {
        user_id: String,
    }

    #[derive(serde::Deserialize)]
    struct Prefs {
        #[serde(rename = "desktop.main_account")]
        main_account: Option<String>,
    }

    let roots = std::iter::once(files.to_path_buf()).chain(roaming.iter().cloned());
    let session = roots
        .clone()
        .filter_map(|dir| {
            let path = dir.join("session.json");
            let written = fs::metadata(&path).ok()?.modified().ok()?;
            let session = serde_json::from_slice::<Session>(&fs::read(&path).ok()?).ok()?;
            Some((written, session.user_id))
        })
        .max()
        .map(|(_, id)| id);
    let main = || {
        roots
            .flat_map(|dir| {
                ["device_prefs.json", "roaming_prefs.json"].map(|name| dir.join(name))
            })
            .filter_map(|path| {
                let written = fs::metadata(&path).ok()?.modified().ok()?;
                let prefs = serde_json::from_slice::<Prefs>(&fs::read(&path).ok()?).ok()?;
                prefs.main_account.filter(|id| !id.is_empty()).map(|id| (written, id))
            })
            .max()
            .map(|(_, id)| id)
    };
    // An id, never a path.
    session
        .or_else(main)
        .filter(|id| !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_digit()))
}

/// The JSON in row `key` of Phoenix's `meta` table, like `me` or `selected`.
pub fn meta(database: &Path, key: &str) -> Result<Option<String>, StoreError> {
    let rows = query(
        database,
        "SELECT v FROM meta WHERE k = ?",
        &[key.to_owned()],
    )?;
    Ok(rows.first("v").and_then(Cell::text).map(str::to_owned))
}

/// The signed-in user, the `id` of the store's `me` row. It is read once per
/// account database, since a query from a plugin costs 20 to 30 ms on a phone.
#[must_use]
pub fn current_user(files: &Path) -> Option<u64> {
    #[derive(serde::Deserialize)]
    struct Me {
        id: serde_json::Value,
    }

    static KNOWN: Mutex<Option<(PathBuf, u64)>> = Mutex::new(None);
    let database = database(files).ok()?;
    let known = KNOWN
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_ref()
        .filter(|(path, _)| *path == database)
        .map(|&(_, id)| id);
    if known.is_some() {
        return known;
    }
    let id = match serde_json::from_str::<Me>(&meta(&database, "me").ok()??)
        .ok()?
        .id
    {
        serde_json::Value::String(text) => text.parse().ok()?,
        other => other.as_u64()?,
    };
    *KNOWN.lock().unwrap_or_else(PoisonError::into_inner) = Some((database, id));
    Some(id)
}

/// The guild `channel` is in, from the `<guild>:<channel>` key Phoenix keeps
/// it under, where DMs have guild 0.
#[must_use]
pub fn channel_guild(files: &Path, channel: u64) -> Option<u64> {
    let rows = query(
        &database(files).ok()?,
        "SELECT k FROM channels WHERE k LIKE ? LIMIT 1",
        &[format!("%:{channel:0>20}")],
    )
    .ok()?;
    let guild = rows.first("k")?.text()?.split_once(':')?.0.parse().ok()?;
    (guild != 0).then_some(guild)
}

/// `channel`'s type as Discord numbers it, from the channel Phoenix keeps.
#[must_use]
pub fn channel_type(files: &Path, channel: u64) -> Option<u16> {
    #[derive(serde::Deserialize)]
    struct Channel {
        #[serde(rename = "type")]
        kind: u16,
    }
    let rows = query(
        &database(files).ok()?,
        "SELECT v FROM channels WHERE k LIKE ? LIMIT 1",
        &[format!("%:{channel:0>20}")],
    )
    .ok()?;
    serde_json::from_str::<Channel>(rows.first("v")?.text()?)
        .ok()
        .map(|channel| channel.kind)
}

/// Message `id`, from the `<channel>:<message>` key Phoenix keeps it under.
#[must_use]
pub fn message(files: &Path, id: u64) -> Option<serde_json::Value> {
    let rows = query(
        &database(files).ok()?,
        "SELECT v FROM messages WHERE k LIKE ? LIMIT 1",
        &[format!("%:{id:020}")],
    )
    .ok()?;
    serde_json::from_str(rows.first("v")?.text()?).ok()
}

/// Runs `sql` with `args` bound to its `?`s.
pub fn query(database: &Path, sql: &str, args: &[String]) -> Result<Rows, StoreError> {
    crate::platform()
        .ok_or(StoreError::NotStarted)?
        .query(database, sql, args)
}

/// Opens Phoenix's database read-only beside Phoenix's own connection.
///
/// On Linux and iOS, file locks belong to the process, so this second SQLite
/// inside Phoenix's process would take Phoenix's WAL locks as free, reset the
/// shared `-shm` index Phoenix has mapped (a `SIGBUS` in Phoenix's database
/// thread on Linux), and drop Phoenix's locks on close. The `unix-none` VFS
/// takes no locks, and in exclusive mode SQLite indexes the WAL in its own
/// memory and never opens `-shm`. `immutable` would skip the WAL too, which
/// holds every table of a new account until Phoenix's first checkpoint.
#[cfg(feature = "sqlite")]
fn open(database: &Path) -> rusqlite::Result<Connection> {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    if cfg!(windows) {
        return Connection::open_with_flags(database, flags);
    }
    let path = database
        .to_string_lossy()
        .replace('%', "%25")
        .replace('?', "%3f")
        .replace('#', "%23");
    let conn = Connection::open_with_flags(
        format!("file:{path}?vfs=unix-none"),
        flags | OpenFlags::SQLITE_OPEN_URI,
    )?;

    conn.set_db_config(DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, true)?;
    conn.query_row("PRAGMA locking_mode = EXCLUSIVE", [], |_| Ok(()))?;
    Ok(conn)
}

/// [`query`] over a bundled SQLite, for platforms that have no SQLite of their
/// own to reach.
#[cfg(feature = "sqlite")]
pub fn sqlite(database: &Path, sql: &str, args: &[String]) -> Result<Rows, StoreError> {
    let conn = open(database)?;
    let _ = conn.busy_timeout(Duration::from_secs(3));
    let mut stmt = conn.prepare(sql)?;
    let columns = stmt.column_names().map(str::to_owned).collect::<Vec<_>>();
    let col_count = columns.len();

    let mut cursor = stmt.query(params_from_iter(args.iter().map(String::as_str)))?;
    let mut rows = Vec::new();
    while rows.len() < ROW_LIMIT
        && let Some(row) = cursor.next()?
    {
        let mut cells = Vec::with_capacity(col_count);
        for index in 0..col_count {
            let cell = match row.get_ref(index)? {
                ValueRef::Null => Cell::Null,
                ValueRef::Integer(value) => Cell::Integer(value),
                ValueRef::Real(value) => Cell::Float(value),
                ValueRef::Text(bytes) => Cell::Text(String::from_utf8_lossy(bytes).into_owned()),
                ValueRef::Blob(bytes) => Cell::Blob(bytes.to_vec()),
            };
            cells.push(cell);
        }
        rows.push(cells);
    }
    Ok(Rows { columns, rows })
}

#[cfg(feature = "sqlite")]
impl From<rusqlite::Error> for StoreError {
    fn from(err: rusqlite::Error) -> Self {
        Self::Sql {
            message: err.to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, SystemTime};

    use super::*;

    #[test]
    fn database_prefers_the_account_in_front() {
        let files = std::env::temp_dir().join(format!("phoenix-store-{}", std::process::id()));
        let _ = fs::remove_dir_all(&files);
        let cache = |id: &str, age: u64| {
            let dir = files.join("store").join(id);
            fs::create_dir_all(&dir).unwrap();
            let file = fs::File::create(dir.join("cache.sqlite")).unwrap();
            file.set_modified(SystemTime::now() - Duration::from_secs(age))
                .unwrap();
            dir.join("cache.sqlite")
        };
        let front = cache("1", 60);
        let newest = cache("2", 0);
        cache("3", 120);
        assert_eq!(database_with(&files, &[]).unwrap(), newest);
        let prefs = |main: &str| {
            fs::write(
                files.join("device_prefs.json"),
                format!(r#"{{"desktop.main_account":"{main}","other":1}}"#),
            )
            .unwrap();
        };
        prefs("1");
        assert_eq!(database_with(&files, &[]).unwrap(), front);
        for unusable in ["4", "../2", ""] {
            prefs(unusable);
            assert_eq!(database_with(&files, &[]).unwrap(), newest);
        }
        prefs("3");
        fs::write(
            files.join("session.json"),
            r#"{"user_id":"1","server_time_ms":1}"#,
        )
        .unwrap();
        assert_eq!(database_with(&files, &[]).unwrap(), front);
        fs::remove_dir_all(&files).unwrap();
    }

    #[test]
    fn roaming_session_names_the_front_account() {
        let root = std::env::temp_dir().join(format!("phoenix-roaming-store-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let files = root.join("local").join("phoenix");
        let roaming = root.join("roaming").join("phoenix");
        fs::create_dir_all(files.join("store").join("1")).unwrap();
        fs::create_dir_all(files.join("store").join("2")).unwrap();
        fs::create_dir_all(&roaming).unwrap();
        let front = files.join("store").join("1").join("cache.sqlite");
        fs::File::create(&front).unwrap().set_modified(SystemTime::now() - Duration::from_secs(60)).unwrap();
        let newest = files.join("store").join("2").join("cache.sqlite");
        fs::File::create(&newest).unwrap();
        // Phoenix keeps the front account in its roaming folder, not the local data root.
        fs::write(
            roaming.join("session.json"),
            r#"{"user_id":"1","qos":{"user_id":"1"}}"#,
        )
        .unwrap();
        let dirs = [roaming.clone()];
        assert_eq!(front_account_in(&files, &dirs).as_deref(), Some("1"));
        assert_eq!(database_with(&files, &dirs).unwrap(), front);
        // Without a session, the main account in the roaming prefs is used.
        fs::remove_file(roaming.join("session.json")).unwrap();
        fs::write(
            roaming.join("roaming_prefs.json"),
            r#"{"desktop.main_account":"1","libdiscord.other":1}"#,
        )
        .unwrap();
        assert_eq!(database_with(&files, &dirs).unwrap(), front);
        fs::remove_dir_all(&root).unwrap();
    }
}
