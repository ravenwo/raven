use std::{
    fs,
    path::{Path, PathBuf},
};

use raven_runtime::PluginState;
use serde::Serialize;

#[derive(Serialize)]
struct PluginReport {
    name: String,
    state: String,
    installed: bool,
    version: Option<String>,
    description: Option<String>,
    error: Option<String>,
}

#[derive(Serialize)]
struct Report {
    format: &'static str,
    created: u64,
    raven: &'static str,
    os: &'static str,
    arch: &'static str,
    patch_health: crate::health::PatchHealth,
    plugins: Vec<PluginReport>,
    log_tail: Vec<String>,
}

fn plugin_state(state: &PluginState) -> (&'static str, Option<String>) {
    match state {
        PluginState::Unsupported { .. } => ("unsupported", None),
        PluginState::Off => ("off", None),
        PluginState::On => ("on", None),
        PluginState::Failed(error) => ("failed", Some(error.clone())),
    }
}

fn log_tail(home: &Path) -> Vec<String> {
    let Ok(text) = fs::read_to_string(home.join("logs").join("raven.log")) else {
        return Vec::new();
    };
    let lines: Vec<&str> = text.lines().collect();
    let start = lines.len().saturating_sub(150);
    let mut out = Vec::new();
    let mut bytes = 0_usize;
    for line in lines[start..].iter().rev() {
        let line = line.chars().take(500).collect::<String>();
        bytes += line.len();
        if bytes > 48 * 1024 {
            break;
        }
        out.push(line);
    }
    out.reverse();
    out
}

fn build(home: &Path, now: u64) -> Report {
    let plugins = raven_runtime::plugins()
        .into_iter()
        .map(|plugin| {
            let (state, error) = plugin_state(&plugin.state);
            PluginReport {
                name: plugin.name,
                state: state.to_owned(),
                installed: plugin.installed,
                version: plugin.header.version,
                description: plugin.header.description,
                error,
            }
        })
        .collect();
    Report {
        format: "raven-diagnostics",
        created: now,
        raven: env!("CARGO_PKG_VERSION"),
        os: std::env::consts::OS,
        arch: std::env::consts::ARCH,
        patch_health: crate::health::snapshot(),
        plugins,
        log_tail: log_tail(home),
    }
}

pub fn write_report(home: &Path, dir: &Path, now: u64) -> Result<PathBuf, String> {
    let report = build(home, now);
    let json = serde_json::to_string_pretty(&report).map_err(|err| err.to_string())?;
    fs::create_dir_all(dir).map_err(|err| format!("{}: {err}", dir.display()))?;
    let path = dir.join(format!("raven-diagnostics-{now}.json"));
    let temp = dir.join(format!(".raven-diagnostics-{now}.tmp"));
    fs::write(&temp, json).map_err(|err| format!("{}: {err}", temp.display()))?;
    fs::rename(&temp, &path).map_err(|err| {
        let _ = fs::remove_file(&temp);
        format!("{}: {err}", path.display())
    })?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::write_report;

    #[test]
    fn report_contains_health_and_plugin_list() {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |time| time.as_nanos());
        let root = std::env::temp_dir().join(format!("raven-diagnostics-{stamp}"));
        let home = root.join("home");
        let out = root.join("out");
        fs::create_dir_all(home.join("logs")).unwrap();
        fs::write(home.join("logs/raven.log"), "line one\nline two\n").unwrap();
        let path = write_report(&home, &out, 123).unwrap();
        let text = fs::read_to_string(path).unwrap();
        assert!(text.contains("\"format\": \"raven-diagnostics\""));
        assert!(text.contains("patch_health"));
        assert!(text.contains("line two"));
        fs::remove_dir_all(&root).unwrap();
    }
}
