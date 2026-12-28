//! The Theme Catalog: themes published in Raven's `ravenwo/themes`
//! repository, fetched from its `index.json` and installed into `themes/`.

use std::{
    sync::{Mutex, PoisonError},
    thread,
};

use serde::Deserialize;

use crate::looks;

/// Where the themes repository publishes its generated catalog.
pub const CATALOG_URL: &str = "https://raw.githubusercontent.com/ravenwo/themes/main/index.json";
/// Only themes served from the official themes repository are offered.
const THEME_SOURCE: &str = "https://raw.githubusercontent.com/ravenwo/themes/";
/// Themes are a few kilobytes; anything far larger is a wrong URL.
const CATALOG_LIMIT: usize = 1 << 20;

/// One theme the catalog lists.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct CatalogTheme {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub version: String,
    pub file: String,
    pub url: String,
    pub sha256: String,
}

#[derive(Deserialize)]
struct Index {
    schema: u32,
    themes: Vec<CatalogTheme>,
}

/// What the last fetch of the theme catalog found.
#[derive(Clone)]
pub enum Catalog {
    Unfetched,
    Loading,
    Loaded(Vec<CatalogTheme>),
    Failed(String),
}

static CATALOG: Mutex<Catalog> = Mutex::new(Catalog::Unfetched);

/// The theme catalog as last fetched.
pub fn catalog() -> Catalog {
    CATALOG
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

/// Fetches the theme catalog again, so themes added since the last fetch
/// show after it loads.
pub fn refresh_catalog() {
    *CATALOG.lock().unwrap_or_else(PoisonError::into_inner) = Catalog::Unfetched;
    fetch_catalog();
}

/// Fetches the theme catalog in the background, unless it is loaded or on
/// its way. A failed fetch is retried on the next call.
pub fn fetch_catalog() {
    {
        let mut catalog = CATALOG.lock().unwrap_or_else(PoisonError::into_inner);
        if matches!(*catalog, Catalog::Loading | Catalog::Loaded(_)) {
            return;
        }
        *catalog = Catalog::Loading;
    }
    thread::spawn(|| {
        let fetched = raven_runtime::fetch::get(CATALOG_URL)
            .map_err(|err| err.to_string())
            .and_then(|body| parse(&body));
        *CATALOG.lock().unwrap_or_else(PoisonError::into_inner) = match fetched {
            Ok(themes) => Catalog::Loaded(themes),
            Err(err) => {
                log::info!("theme catalog: {err}");
                Catalog::Failed(err)
            }
        };
        crate::settings::refresh();
    });
}

/// Parses and validates the catalog `index.json`.
fn parse(body: &[u8]) -> Result<Vec<CatalogTheme>, String> {
    if body.len() > CATALOG_LIMIT {
        return Err(format!(
            "the theme catalog is over {} KiB",
            CATALOG_LIMIT >> 10
        ));
    }
    let index: Index =
        serde_json::from_slice(body).map_err(|err| format!("theme catalog: {err}"))?;
    if index.schema != 1 {
        return Err(format!(
            "unsupported theme catalog schema {}; expected 1",
            index.schema
        ));
    }
    let mut themes: Vec<CatalogTheme> = Vec::with_capacity(index.themes.len());
    for theme in index.themes {
        if !raven_themes::valid_theme_file(&theme.file) {
            return Err(format!("invalid theme file {:?}", theme.file));
        }
        if theme.name.trim().is_empty() {
            return Err(format!("theme {} has no name", theme.file));
        }
        if !theme.url.starts_with(THEME_SOURCE) {
            return Err(format!(
                "{}: {} is not an official theme link",
                theme.file, theme.url
            ));
        }
        let sha256 = theme.sha256.trim().to_ascii_lowercase();
        if sha256.len() != 64 || !sha256.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(format!(
                "{}: {:?} is not a SHA-256",
                theme.file, theme.sha256
            ));
        }
        if themes
            .iter()
            .any(|other| other.file.eq_ignore_ascii_case(&theme.file))
        {
            return Err(format!("theme {} is listed twice", theme.file));
        }
        themes.push(CatalogTheme { sha256, ..theme });
    }
    Ok(themes)
}

/// Downloads `theme`, checks its SHA-256, validates it, and saves it in the
/// themes folder. Returns the notice to show. Downloads, so call it off
/// Discord's UI thread.
pub fn install(theme: &CatalogTheme) -> Result<String, String> {
    let bytes = raven_runtime::fetch::get(&theme.url)
        .map_err(|err| format!("Downloading {}: {err}", theme.file))?;
    let actual = raven_runtime::repos::sha256(&bytes);
    if actual != theme.sha256 {
        return Err(format!(
            "{}: SHA-256 {actual} is not the {} the theme catalog lists",
            theme.file, theme.sha256
        ));
    }
    let imported = raven_themes::import::prepare(&theme.file, &bytes)
        .map_err(|err| format!("Not installed: {err}"))?;
    if imported.file != theme.file {
        return Err(format!(
            "{} names itself {:?}, which does not match the theme catalog",
            theme.file, imported.file
        ));
    }
    let replaced = raven_themes::import::save(&looks::themes_dir(), &imported)
        .map_err(|err| err.to_string())?;
    Ok(format!(
        "{} {}",
        if replaced { "Updated" } else { "Installed" },
        imported.file
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHA: &str = "4e4928b45b4e403b8cefe46b0512ac3804db7565afae36a279d25b7fbe199d18";

    fn index(themes: &str) -> Vec<u8> {
        format!(r#"{{"schema":1,"themes":[{themes}]}}"#).into_bytes()
    }

    fn theme() -> String {
        format!(
            r##"{{
                "id": "midnight",
                "name": "Midnight",
                "description": "A calm dark blue theme",
                "author": "Raven",
                "version": "1.0.0",
                "mode": "dark",
                "file": "midnight.theme.css",
                "url": "https://raw.githubusercontent.com/ravenwo/themes/main/themes/midnight.theme.css",
                "sha256": "{}",
                "colors": {{ "bg": "#0e1014" }}
            }}"##,
            SHA.to_ascii_uppercase()
        )
    }

    #[test]
    fn parses_catalog_themes_and_rejects_bad_entries() {
        let themes = parse(&index(&theme())).expect("valid catalog");
        assert_eq!(themes.len(), 1);
        assert_eq!(themes[0].file, "midnight.theme.css");
        assert_eq!(themes[0].name, "Midnight");
        assert_eq!(themes[0].sha256, SHA);

        assert!(parse(br#"{"schema":2,"themes":[]}"#).is_err());
        assert!(parse(br#"not json"#).is_err());
        assert!(
            parse(&index(
                &theme().replace("midnight.theme.css", "../midnight.theme.css")
            ))
            .is_err()
        );
        assert!(
            parse(&index(&theme().replace(
                "raw.githubusercontent.com/ravenwo/themes/",
                "raw.githubusercontent.com/someone/themes/"
            )))
            .is_err()
        );
        assert!(
            parse(&index(
                &theme().replace(&SHA.to_ascii_uppercase(), "not-a-sha")
            ))
            .is_err()
        );
        assert!(parse(&index(&theme().replace("Midnight", " "))).is_err());
        let twice = format!(r#"{{"schema":1,"themes":[{},{}]}}"#, theme(), theme());
        assert!(parse(twice.as_bytes()).is_err());
        assert!(parse(&[b' '; CATALOG_LIMIT + 1]).is_err());
    }

    #[test]
    fn accepts_an_empty_catalog() {
        assert_eq!(parse(br#"{"schema":1,"themes":[]}"#).unwrap().len(), 0);
    }

    #[test]
    fn catalog_theme_names_import_unchanged() {
        // The themes repository keeps file names in the same form Raven's
        // importer gives a theme, so an installed theme keeps its catalog name.
        let css = "/**\n * @name Midnight\n * @author Raven\n * @description Dark\n * @version 1.0.0\n **/\n:root { --bg-primary: #16181d; --accent: #4c8dff; }";
        for file in [
            "midnight.theme.css",
            "soft-night.theme.css",
            "daybreak.theme.css",
        ] {
            let imported = raven_themes::import::prepare(file, css.as_bytes()).expect("imports");
            assert_eq!(imported.file, file);
        }
    }
}
