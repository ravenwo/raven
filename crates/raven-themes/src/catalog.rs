use serde::Deserialize;

pub const THEME_SOURCE: &str = "https://raw.githubusercontent.com/ravenwo/themes/";
const CATALOG_LIMIT: usize = 1 << 20;

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct CatalogTheme {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub platforms: Vec<String>,
    pub file: String,
    pub url: String,
    pub sha256: String,
}

impl CatalogTheme {
    #[must_use]
    pub fn supports(&self, os: &str) -> bool {
        self.platforms.is_empty()
            || self.platforms.iter().any(|platform| {
                let target = platform.trim().to_ascii_lowercase();
                let system = target
                    .split_once('-')
                    .map_or(target.as_str(), |(system, _)| system);
                match target.as_str() {
                    "mobile" => matches!(os, "android" | "ios" | "mobile"),
                    "desktop" => matches!(os, "windows" | "linux" | "macos" | "desktop"),
                    _ => system == os || (os == "mobile" && matches!(system, "android" | "ios")),
                }
            })
    }

    #[must_use]
    pub fn on_mobile(&self) -> bool {
        self.supports(MOBILE_OS)
    }
}

#[cfg(target_os = "android")]
const MOBILE_OS: &str = "android";
#[cfg(target_os = "ios")]
const MOBILE_OS: &str = "ios";
#[cfg(not(any(target_os = "android", target_os = "ios")))]
const MOBILE_OS: &str = "mobile";

#[derive(Deserialize)]
struct Index {
    schema: u32,
    themes: Vec<CatalogTheme>,
}

pub fn parse(body: &[u8]) -> Result<Vec<CatalogTheme>, String> {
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
        if !crate::valid_theme_file(&theme.file) {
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

#[cfg(test)]
mod tests {
    use super::*;

    const SHA: &str = "4e4928b45b4e403b8cefe46b0512ac3804db7565afae36a279d25b7fbe199d18";

    fn index(themes: &str) -> Vec<u8> {
        format!(r#"{{"schema":1,"themes":[{themes}]}}"#).into_bytes()
    }

    fn theme(file: &str, name: &str, platforms: &str) -> String {
        format!(
            r##"{{
                "id": "midnight",
                "name": "{name}",
                "description": "A calm dark blue theme",
                "author": "Raven",
                "version": "1.0.0",
                "mode": "dark",
                {platforms}
                "file": "{file}",
                "url": "https://raw.githubusercontent.com/ravenwo/themes/main/themes/{file}",
                "sha256": "{SHA}",
                "colors": {{ "bg": "#0e1014" }}
            }}"##
        )
    }

    #[test]
    fn parses_catalog_themes_and_rejects_bad_entries() {
        let themes = parse(&index(&theme(
            "midnight.theme.css",
            "Midnight",
            r#""platforms": ["desktop", "mobile"],"#,
        )))
        .expect("valid catalog");
        assert_eq!(themes.len(), 1);
        assert_eq!(themes[0].file, "midnight.theme.css");
        assert_eq!(themes[0].name, "Midnight");
        assert_eq!(themes[0].sha256, SHA);

        assert!(parse(br#"{"schema":2,"themes":[]}"#).is_err());
        assert!(parse(b"not json").is_err());
        assert!(
            parse(&index(&theme(
                "../midnight.theme.css",
                "Midnight",
                r#""platforms": ["desktop", "mobile"],"#,
            )))
            .is_err()
        );
        assert!(
            parse(&index(
                &theme(
                    "midnight.theme.css",
                    "Midnight",
                    r#""platforms": ["desktop", "mobile"],"#,
                )
                .replace(
                    "raw.githubusercontent.com/ravenwo/themes/",
                    "raw.githubusercontent.com/someone/themes/"
                )
            ))
            .is_err()
        );
        assert!(
            parse(&index(&theme(
                "midnight.theme.css",
                "Midnight",
                r#""platforms": ["desktop", "mobile"],"#,
            )
            .replace(SHA, "not-a-sha")))
            .is_err()
        );
        assert!(
            parse(&index(&theme(
                "midnight.theme.css",
                " ",
                r#""platforms": ["desktop", "mobile"],"#,
            )))
            .is_err()
        );
        let twice = format!(
            r#"{{"schema":1,"themes":[{},{}]}}"#,
            theme(
                "midnight.theme.css",
                "Midnight",
                r#""platforms": ["desktop", "mobile"],"#
            ),
            theme(
                "midnight.theme.css",
                "Midnight",
                r#""platforms": ["desktop", "mobile"],"#
            ),
        );
        assert!(parse(twice.as_bytes()).is_err());
        assert!(parse(&[b' '; CATALOG_LIMIT + 1]).is_err());
    }

    #[test]
    fn accepts_an_empty_catalog() {
        assert_eq!(parse(br#"{"schema":1,"themes":[]}"#).unwrap().len(), 0);
    }

    #[test]
    fn platform_tags_filter_themes_for_each_device() {
        let listed = parse(&index(&format!(
            "{},{},{},{},{},{}",
            theme("desktop.theme.css", "Desktop", r#""platforms": ["desktop"],"#),
            theme(
                "both.theme.css",
                "Both",
                r#""platforms": ["desktop", "mobile"],"#
            ),
            theme("mobile.theme.css", "Mobile", r#""platforms": ["mobile"],"#),
            theme(
                "android.theme.css",
                "Android",
                r#""platforms": ["android-arm64"],"#
            ),
            theme("ios.theme.css", "iOS", r#""platforms": ["ios"],"#),
            theme("every.theme.css", "Every", ""),
        )))
        .expect("valid catalog");
        let files = |os: &str| -> Vec<&str> {
            listed
                .iter()
                .filter(|theme| theme.supports(os))
                .map(|theme| theme.file.as_str())
                .collect()
        };
        assert_eq!(
            files("ios"),
            vec![
                "both.theme.css",
                "mobile.theme.css",
                "ios.theme.css",
                "every.theme.css"
            ]
        );
        assert_eq!(
            files("android"),
            vec![
                "both.theme.css",
                "mobile.theme.css",
                "android.theme.css",
                "every.theme.css"
            ]
        );
        assert_eq!(
            files("windows"),
            vec!["desktop.theme.css", "both.theme.css", "every.theme.css"]
        );
        let mobile: Vec<&str> = listed
            .iter()
            .filter(|theme| theme.on_mobile())
            .map(|theme| theme.file.as_str())
            .collect();
        assert_eq!(
            mobile,
            vec![
                "both.theme.css",
                "mobile.theme.css",
                "android.theme.css",
                "ios.theme.css",
                "every.theme.css"
            ]
        );
    }

    #[test]
    fn catalog_theme_names_import_unchanged() {
        let css = "/**\n * @name Midnight\n * @author Raven\n * @description Dark\n * @version 1.0.0\n **/\n:root { --bg-primary: #16181d; --accent: #4c8dff; }";
        for file in [
            "midnight.theme.css",
            "soft-night.theme.css",
            "daybreak.theme.css",
        ] {
            let imported = crate::import::prepare(file, css.as_bytes()).expect("imports");
            assert_eq!(imported.file, file);
        }
    }
}
