use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

const FORMAT: &str = "raven-profile";
const VERSION: u32 = 1;
const MAX_FILES: usize = 400;
const MAX_FILE_BYTES: usize = 512 * 1024;
const MAX_TOTAL_BYTES: usize = 4 * 1024 * 1024;
const MAX_BUNDLE_BYTES: usize = 16 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
struct Profile {
    format: String,
    version: u32,
    created: u64,
    files: BTreeMap<String, String>,
}

#[must_use]
pub fn app_dir() -> Option<PathBuf> {
    if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").map(|dir| PathBuf::from(dir).join("Raven"))
    } else if cfg!(target_os = "macos") {
        std::env::var_os("HOME")
            .map(|dir| PathBuf::from(dir).join("Library/Application Support/Raven"))
    } else {
        std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|dir| PathBuf::from(dir).join(".local/share")))
            .map(|dir| dir.join("raven"))
    }
}

#[must_use]
pub fn backups_dir() -> Option<PathBuf> {
    app_dir().map(|dir| dir.join("backups"))
}

#[must_use]
pub fn diagnostics_dir() -> Option<PathBuf> {
    app_dir().map(|dir| dir.join("diagnostics"))
}

fn safe_file_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 120
        && name != "."
        && name != ".."
        && !name.starts_with('.')
        && !name
            .chars()
            .any(|c| c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|'))
}

fn managed_key(key: &str) -> bool {
    if matches!(key, "plugins.json" | "themes.json") {
        return true;
    }
    if let Some(name) = key.strip_prefix("storage/") {
        return safe_file_name(name) && name.ends_with(".json");
    }
    if let Some(name) = key.strip_prefix("themes/") {
        return safe_file_name(name)
            && (name.ends_with(".theme.css") || name.ends_with(".theme.json"));
    }
    if let Some(name) = key.strip_prefix("plugins/") {
        return safe_file_name(name) && name.ends_with(".js");
    }
    false
}

fn add_file(files: &mut BTreeMap<String, String>, home: &Path, key: &str, total: &mut usize) {
    if files.len() >= MAX_FILES || *total >= MAX_TOTAL_BYTES {
        return;
    }
    let path = home.join(key);
    let Ok(metadata) = fs::symlink_metadata(&path) else {
        return;
    };
    if !metadata.file_type().is_file() || metadata.len() > MAX_FILE_BYTES as u64 {
        return;
    }
    if let Ok(text) = fs::read_to_string(path)
        && !text.is_empty()
        && *total + text.len() <= MAX_TOTAL_BYTES
    {
        *total += text.len();
        files.insert(key.to_owned(), text);
    }
}

fn collect(home: &Path) -> BTreeMap<String, String> {
    let mut files = BTreeMap::new();
    let mut total = 0_usize;
    for key in ["plugins.json", "themes.json"] {
        add_file(&mut files, home, key, &mut total);
    }
    for (dir, allowed) in [
        ("storage", &["json"][..]),
        ("themes", &["theme.css", "theme.json"][..]),
        ("plugins", &["js"][..]),
    ] {
        let Ok(entries) = fs::read_dir(home.join(dir)) else {
            continue;
        };
        let mut names: Vec<String> = entries
            .flatten()
            .filter_map(|entry| entry.file_name().into_string().ok())
            .filter(|name| safe_file_name(name) && allowed.iter().any(|end| name.ends_with(end)))
            .collect();
        names.sort();
        for name in names {
            add_file(&mut files, home, &format!("{dir}/{name}"), &mut total);
        }
    }
    files
}

fn temp_path(path: &Path) -> PathBuf {
    let name = path
        .file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
    path.with_file_name(format!(".{name}.raven-tmp"))
}

fn write_private(path: &Path, text: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|err| format!("{}: {err}", parent.display()))?;
    }
    let temp = temp_path(path);
    fs::write(&temp, text).map_err(|err| format!("{}: {err}", temp.display()))?;
    if let Err(err) = fs::rename(&temp, path) {
        let _ = fs::remove_file(&temp);
        return Err(format!("{}: {err}", path.display()));
    }
    Ok(())
}

pub fn export_profile(home: &Path, dir: &Path, now: u64) -> Result<PathBuf, String> {
    let files = collect(home);
    let profile = Profile {
        format: FORMAT.to_owned(),
        version: VERSION,
        created: now,
        files,
    };
    let json = serde_json::to_string_pretty(&profile).map_err(|err| err.to_string())?;
    if json.len() > MAX_BUNDLE_BYTES {
        return Err("Your profile is too large to save as one backup".to_owned());
    }
    let path = dir.join(format!("raven-profile-{now}.json"));
    write_private(&path, &json)?;
    Ok(path)
}

fn validate(profile: Profile) -> Result<BTreeMap<String, String>, String> {
    if profile.format != FORMAT {
        return Err("This file is not a Raven profile backup".to_owned());
    }
    if profile.version > VERSION {
        return Err("This profile backup needs a newer version of Raven".to_owned());
    }
    if profile.files.len() > MAX_FILES {
        return Err("This profile backup has too many files".to_owned());
    }
    let mut total = 0_usize;
    for (key, text) in &profile.files {
        if !managed_key(key) {
            return Err(format!("This profile backup includes an unsupported file: {key}"));
        }
        if text.len() > MAX_FILE_BYTES {
            return Err(format!("{key} is too large to restore"));
        }
        total += text.len();
    }
    if total > MAX_TOTAL_BYTES {
        return Err("This profile backup is too large to restore".to_owned());
    }
    for key in ["plugins.json", "themes.json"] {
        if let Some(text) = profile.files.get(key) {
            let value = serde_json::from_str::<serde_json::Value>(text)
                .map_err(|_| format!("{key} in this backup is not valid JSON"))?;
            if !value.is_object() {
                return Err(format!("{key} in this backup is not a Raven settings object"));
            }
        }
    }
    Ok(profile.files)
}

fn clear_managed(home: &Path) {
    for dir in ["storage", "themes", "plugins"] {
        let Ok(entries) = fs::read_dir(home.join(dir)) else {
            continue;
        };
        let names: Vec<String> = entries
            .flatten()
            .filter_map(|entry| entry.file_name().into_string().ok())
            .collect();
        for name in names {
            let key = format!("{dir}/{name}");
            if managed_key(&key) {
                let _ = fs::remove_file(home.join(key));
            }
        }
    }
}

fn rollback(home: &Path, previous: &BTreeMap<String, String>) {
    clear_managed(home);
    for (key, text) in previous {
        if let Err(err) = write_private(&home.join(key), text) {
            log::error!("raven profile: rollback of {key} failed: {err}");
        }
    }
}

pub fn import_profile(
    home: &Path,
    file: &Path,
    backups: Option<&Path>,
    now: u64,
) -> Result<usize, String> {
    let metadata = fs::metadata(file).map_err(|err| format!("{}: {err}", file.display()))?;
    if metadata.len() > MAX_BUNDLE_BYTES as u64 {
        return Err("This profile backup is too large".to_owned());
    }
    let raw = fs::read_to_string(file).map_err(|err| format!("{}: {err}", file.display()))?;
    let profile: Profile =
        serde_json::from_str(&raw).map_err(|_| "This file is not a Raven profile backup".to_owned())?;
    let files = validate(profile)?;
    if let Some(dir) = backups
        && let Err(err) = export_profile(home, dir, now)
    {
        log::warn!("raven profile: automatic backup failed: {err}");
    }
    let previous = collect(home);
    let mut staged = Vec::new();
    for (key, text) in &files {
        let path = home.join(key);
        let temp = temp_path(&path);
        let written = path
            .parent()
            .map_or(Ok(()), fs::create_dir_all)
            .and_then(|()| fs::write(&temp, text));
        if let Err(err) = written {
            for (_, staged_path) in &staged {
                let _ = fs::remove_file(staged_path);
            }
            let _ = fs::remove_file(&temp);
            return Err(format!("{}: {err}", temp.display()));
        }
        staged.push((key.clone(), temp));
    }
    clear_managed(home);
    for (index, (key, temp)) in staged.iter().enumerate() {
        if let Err(err) = fs::rename(temp, home.join(key)) {
            for (_, rest) in &staged[index..] {
                let _ = fs::remove_file(rest);
            }
            rollback(home, &previous);
            return Err(format!("{key}: {err}. The previous profile was restored."));
        }
    }
    Ok(files.len())
}

#[cfg(test)]
mod tests {
    use std::{
        fs,
        path::PathBuf,
        time::{SystemTime, UNIX_EPOCH},
    };

    use super::{export_profile, import_profile};

    fn scratch(name: &str) -> PathBuf {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |time| time.as_nanos());
        let dir = std::env::temp_dir().join(format!("raven-backup-{name}-{stamp}"));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn export_then_restore_replaces_profile_files() {
        let root = scratch("roundtrip");
        let home = root.join("home");
        let backups = root.join("backups");
        let restored = root.join("restored");
        fs::create_dir_all(home.join("storage")).unwrap();
        fs::create_dir_all(home.join("themes")).unwrap();
        fs::create_dir_all(home.join("plugins")).unwrap();
        fs::create_dir_all(&restored).unwrap();
        fs::write(home.join("plugins.json"), r#"{"enabled":["a"]}"#).unwrap();
        fs::write(home.join("storage/a.json"), r#"{"n":1}"#).unwrap();
        fs::write(home.join("themes/x.theme.css"), ":root{}").unwrap();
        fs::write(home.join("plugins/custom.js"), "// custom").unwrap();
        fs::write(home.join("plugins/bundled.wasm"), b"\0asm").unwrap();

        let bundle = export_profile(&home, &backups, 100).unwrap();
        let text = fs::read_to_string(&bundle).unwrap();
        assert!(text.contains("themes/x.theme.css"));
        assert!(text.contains("plugins/custom.js"));
        assert!(!text.contains("plugins/bundled.wasm"));

        fs::write(restored.join("plugins.json"), "{}").unwrap();
        fs::create_dir_all(restored.join("themes")).unwrap();
        fs::write(restored.join("themes/extra.theme.css"), ":root{}").unwrap();
        let count = import_profile(&restored, &bundle, Some(&backups), 200).unwrap();
        assert_eq!(count, 4);
        assert_eq!(
            fs::read_to_string(restored.join("storage/a.json")).unwrap(),
            r#"{"n":1}"#
        );
        assert_eq!(
            fs::read_to_string(restored.join("plugins/custom.js")).unwrap(),
            "// custom"
        );
        assert!(restored.join("themes/x.theme.css").exists());
        assert!(!restored.join("themes/extra.theme.css").exists());
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn rejects_unsafe_or_wrong_files() {
        let root = scratch("reject");
        let home = root.join("home");
        fs::create_dir_all(&home).unwrap();
        let path = root.join("bad.json");
        for body in [
            "not json",
            r#"{"format":"other","version":1,"created":0,"files":{}}"#,
            r#"{"format":"raven-profile","version":1,"created":0,"files":{"../evil.json":"x"}}"#,
            r#"{"format":"raven-profile","version":1,"created":0,"files":{"themes/a.txt":"x"}}"#,
            r#"{"format":"raven-profile","version":1,"created":0,"files":{"plugins.json":"[]"}}"#,
        ] {
            fs::write(&path, body).unwrap();
            assert!(import_profile(&home, &path, None, 0).is_err(), "{body}");
        }
        fs::remove_dir_all(&root).unwrap();
    }
}
