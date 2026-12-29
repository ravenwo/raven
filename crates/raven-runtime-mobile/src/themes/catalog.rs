use std::{
   sync::{
      Mutex,
      PoisonError,
   },
   thread,
};

use raven_themes::catalog::{
   self,
   CatalogTheme,
};

use crate::themes::looks;

pub const CATALOG_URL: &str = "https://raw.githubusercontent.com/ravenwo/themes/main/index.json";

#[derive(Clone)]
pub enum Catalog {
   Unfetched,
   Loading,
   Loaded(Vec<CatalogTheme>),
   Failed(String),
}

static CATALOG: Mutex<Catalog> = Mutex::new(Catalog::Unfetched);

pub fn catalog() -> Catalog {
   CATALOG
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .clone()
}

pub fn refresh_catalog() {
   *CATALOG.lock().unwrap_or_else(PoisonError::into_inner) = Catalog::Unfetched;
   fetch_catalog();
}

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
         },
      };
      crate::settings::refresh();
   });
}

fn parse(body: &[u8]) -> Result<Vec<CatalogTheme>, String> {
   let mut themes = catalog::parse(body)?;
   themes.retain(CatalogTheme::on_mobile);
   Ok(themes)
}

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
   if looks::active_file().as_deref() == Some(theme.file.as_str()) {
      looks::reload().map_err(|err| format!("Updated {}, but not shown: {err}", theme.file))?;
   }
   crate::settings::refresh();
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
   fn lists_only_themes_tagged_for_mobile() {
      let listed = parse(&index(&format!(
         "{},{},{},{},{}",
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
         theme("every.theme.css", "Every", ""),
      )))
      .expect("valid catalog");
      let files: Vec<&str> = listed.iter().map(|theme| theme.file.as_str()).collect();
      assert_eq!(
         files,
         vec![
            "both.theme.css",
            "mobile.theme.css",
            "android.theme.css",
            "every.theme.css"
         ]
      );
   }
}
