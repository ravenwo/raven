//! Validated built-in plugin metadata and local enablement settings.
//!
//! The persisted shape is shared with Raven's in-client plugin runtime.

use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeSet, HashSet},
    fs::{self, OpenOptions},
    io::Write,
    path::{Component, Path, PathBuf},
};

const CATALOG_JSON: &str = include_str!("../../../plugins/catalog.json");
const CATALOG_SCHEMA_VERSION: u32 = 1;

#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PluginDefinition {
    pub id: String,
    pub description: String,
    pub version: String,
    pub author: String,
    pub permissions: Vec<String>,
    pub platforms: Vec<String>,
    pub enabled_by_default: bool,
    pub entry: String,
    pub readme: String,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PluginCatalog {
    schema_version: u32,
    plugins: Vec<PluginDefinition>,
}

impl PluginCatalog {
    /// Parses and validates the plugin catalog embedded in this Raven build.
    pub fn embedded() -> Result<Self, String> {
        let catalog: Self = serde_json::from_str(CATALOG_JSON)
            .map_err(|error| format!("could not parse Raven plugin catalog: {error}"))?;
        catalog.validate()?;
        Ok(catalog)
    }

    /// Parses a catalog string. Kept public for tools that validate generated catalogs.
    pub fn parse(source: &str) -> Result<Self, String> {
        let catalog: Self = serde_json::from_str(source)
            .map_err(|error| format!("could not parse Raven plugin catalog: {error}"))?;
        catalog.validate()?;
        Ok(catalog)
    }

    pub fn plugins(&self) -> &[PluginDefinition] {
        &self.plugins
    }

    pub fn get(&self, id: &str) -> Option<&PluginDefinition> {
        self.plugins.iter().find(|plugin| plugin.id == id)
    }

    fn validate(&self) -> Result<(), String> {
        if self.schema_version != CATALOG_SCHEMA_VERSION {
            return Err(format!(
                "unsupported Raven plugin catalog schema {}; expected {CATALOG_SCHEMA_VERSION}",
                self.schema_version
            ));
        }
        let mut ids = HashSet::with_capacity(self.plugins.len());
        for plugin in &self.plugins {
            if !valid_plugin_id(&plugin.id) {
                return Err(format!("invalid Raven plugin id: {}", plugin.id));
            }
            if !ids.insert(plugin.id.as_str()) {
                return Err(format!("duplicate Raven plugin id: {}", plugin.id));
            }
            if plugin.description.trim().is_empty() {
                return Err(format!("plugin {} has no description", plugin.id));
            }
            if !safe_catalog_path(&plugin.entry) || !plugin.entry.ends_with("/index.js") {
                return Err(format!("plugin {} has an unsafe entry path", plugin.id));
            }
            if !safe_catalog_path(&plugin.readme) || !plugin.readme.ends_with("/README.md") {
                return Err(format!("plugin {} has an unsafe README path", plugin.id));
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct PluginSettings {
    #[serde(alias = "enabledPlugins")]
    enabled: BTreeSet<String>,
    disabled: BTreeSet<String>,
    settings: serde_json::Map<String, serde_json::Value>,
    remote_shell: bool,
}

impl PluginSettings {
    /// Loads persisted overrides. The runtime applies each plugin's declared default.
    pub fn load(path: &Path, _catalog: &PluginCatalog) -> Result<Self, String> {
        let bytes = match fs::read(path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Self::default());
            }
            Err(error) => {
                return Err(format!(
                    "could not read Raven settings {}: {error}",
                    path.display()
                ));
            }
        };
        let settings: Self = serde_json::from_slice(&bytes)
            .map_err(|error| format!("Raven plugin settings are invalid JSON: {error}"))?;
        if settings
            .enabled
            .iter()
            .chain(&settings.disabled)
            .any(|id| !valid_plugin_id(id))
        {
            return Err("Raven plugin settings contain an invalid plugin id".to_owned());
        }
        Ok(settings)
    }

    pub fn is_enabled(&self, catalog: &PluginCatalog, id: &str) -> bool {
        if self.enabled.contains(id) {
            return true;
        }
        if self.disabled.contains(id) {
            return false;
        }
        catalog
            .get(id)
            .is_some_and(|plugin| plugin.enabled_by_default)
    }

    pub fn enabled_plugins<'a>(
        &'a self,
        catalog: &'a PluginCatalog,
    ) -> impl Iterator<Item = &'a str> {
        catalog
            .plugins()
            .iter()
            .filter(|plugin| self.is_enabled(catalog, &plugin.id))
            .map(|plugin| plugin.id.as_str())
    }

    /// Changes the saved preference for a catalog plugin and reports whether it changed.
    pub fn set_enabled(
        &mut self,
        catalog: &PluginCatalog,
        id: &str,
        enabled: bool,
    ) -> Result<bool, String> {
        if catalog.get(id).is_none() {
            return Err(format!("unknown Raven plugin: {id}"));
        }
        let default = catalog
            .get(id)
            .is_some_and(|plugin| plugin.enabled_by_default);
        let changed = if enabled == default {
            self.enabled.remove(id) | self.disabled.remove(id)
        } else if enabled {
            self.disabled.remove(id) | self.enabled.insert(id.to_owned())
        } else {
            self.enabled.remove(id) | self.disabled.insert(id.to_owned())
        };
        Ok(changed)
    }

    /// Removes saved enablement and settings for a plugin that is no longer in Raven.
    pub fn clear_plugin_state(&mut self, id: &str) -> bool {
        self.enabled.remove(id) | self.disabled.remove(id) | self.settings.remove(id).is_some()
    }

    /// Writes through a same-directory temporary file before replacing settings.
    pub fn save(&self, path: &Path) -> Result<(), String> {
        let parent = path
            .parent()
            .ok_or_else(|| "Raven settings path has no parent directory".to_owned())?;
        fs::create_dir_all(parent)
            .map_err(|error| format!("could not create Raven settings directory: {error}"))?;
        let temporary = temporary_path(path)?;
        let result = (|| {
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temporary)
                .map_err(|error| format!("could not create temporary Raven settings: {error}"))?;
            serde_json::to_writer_pretty(&mut file, self)
                .map_err(|error| format!("could not encode Raven settings: {error}"))?;
            file.write_all(b"\n")
                .and_then(|()| file.sync_all())
                .map_err(|error| format!("could not flush Raven settings: {error}"))?;
            drop(file);
            fs::rename(&temporary, path)
                .map_err(|error| format!("could not replace Raven settings: {error}"))
        })();
        if result.is_err() {
            let _ = fs::remove_file(&temporary);
        }
        result
    }
}

pub fn settings_path(home: &Path) -> PathBuf {
    home.join("plugins.json")
}

fn valid_plugin_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        && id
            .split('-')
            .all(|part| !part.is_empty() && part.as_bytes()[0].is_ascii_lowercase())
}

fn safe_catalog_path(value: &str) -> bool {
    let path = Path::new(value);
    value.starts_with("plugins/")
        && !value.contains('\\')
        && path
            .components()
            .all(|component| matches!(component, Component::Normal(_)))
}

fn temporary_path(path: &Path) -> Result<PathBuf, String> {
    let name = path
        .file_name()
        .ok_or_else(|| "Raven settings path has no file name".to_owned())?;
    let mut temporary_name = name.to_os_string();
    temporary_name.push(format!(".tmp.{}", std::process::id()));
    Ok(path.with_file_name(temporary_name))
}

#[cfg(test)]
mod tests {
    use super::{PluginCatalog, PluginSettings};
    use std::{
        fs,
        path::PathBuf,
        sync::atomic::{AtomicU64, Ordering},
    };

    static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

    fn temp_settings_path() -> PathBuf {
        std::env::temp_dir()
            .join(format!(
                "raven-settings-test-{}-{}",
                std::process::id(),
                NEXT_TEMP.fetch_add(1, Ordering::Relaxed)
            ))
            .join("plugins.json")
    }

    #[test]
    fn embedded_catalog_validates_and_contains_expected_modules() {
        let catalog = PluginCatalog::embedded().expect("embedded catalog should validate");
        assert_eq!(catalog.plugins().len(), 59);
        assert!(catalog.get("clear-urls").is_some());
        assert!(catalog.get("../../outside").is_none());
    }

    #[test]
    fn plugin_preferences_seed_defaults_and_persist_changes() {
        let catalog = PluginCatalog::embedded().expect("embedded catalog should validate");
        let path = temp_settings_path();
        let mut settings = PluginSettings::load(&path, &catalog).expect("load defaults");
        assert!(settings.is_enabled(&catalog, "no-track"));
        assert!(!settings.is_enabled(&catalog, "clear-urls"));

        settings
            .set_enabled(&catalog, "clear-urls", true)
            .expect("enable known module");
        settings.save(&path).expect("save preferences");
        let mut loaded = PluginSettings::load(&path, &catalog).expect("reload preferences");
        assert!(loaded.is_enabled(&catalog, "clear-urls"));
        assert!(loaded.is_enabled(&catalog, "no-track"));
        loaded
            .set_enabled(&catalog, "clear-urls", false)
            .expect("disable known module");
        loaded.save(&path).expect("replace preferences");
        let mut loaded =
            PluginSettings::load(&path, &catalog).expect("reload replaced preferences");
        assert!(!loaded.is_enabled(&catalog, "clear-urls"));
        assert!(loaded.set_enabled(&catalog, "not-a-plugin", true).is_err());

        fs::remove_dir_all(path.parent().expect("settings parent"))
            .expect("remove temporary settings");
    }
}
