use std::{
    path::PathBuf,
    sync::{Mutex, PoisonError},
};

use crate::{gpui_font, gpui_theme, mana_theme};

#[derive(Clone, PartialEq, Eq)]
pub enum Owner {
    Js(String),
    Wasm(u64),
    Settings,
}

struct Theme {
    owner: Owner,
    file: Option<String>,
}

static THEME: Mutex<Option<Theme>> = Mutex::new(None);
static FONTS: Mutex<Option<Owner>> = Mutex::new(None);

pub fn themes_dir() -> PathBuf {
    raven_runtime::state().map_or_else(
        || PathBuf::from("themes"),
        |state| state.plugins_dir().with_file_name("themes"),
    )
}

pub fn apply_file(owner: Owner, file: &str) -> Result<(), String> {
    if !mana_theme::is_supported() {
        return Err("themes are not supported on this build".to_owned());
    }
    mana_theme::apply_file(&themes_dir(), file)?;
    *THEME.lock().unwrap_or_else(PoisonError::into_inner) = Some(Theme {
        owner,
        file: Some(file.to_owned()),
    });
    Ok(())
}

pub fn set_css(owner: Owner, css: &str) -> bool {
    *THEME.lock().unwrap_or_else(PoisonError::into_inner) = Some(Theme { owner, file: None });
    mana_theme::forget_saved();
    gpui_theme::set_css(css)
}

pub fn clear_theme() {
    *THEME.lock().unwrap_or_else(PoisonError::into_inner) = None;
    gpui_theme::clear();
}

pub fn active_file() -> Option<String> {
    THEME
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_ref()
        .map_or_else(mana_theme::active_file, |theme| theme.file.clone())
}

pub fn owns_file(owner: &Owner) -> bool {
    THEME
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_ref()
        .is_some_and(|theme| &theme.owner == owner && theme.file.is_some())
}

pub fn set_fonts(owner: Owner, main: &str, mono: &str) {
    gpui_font::set(main, mono);
    *FONTS.lock().unwrap_or_else(PoisonError::into_inner) = Some(owner);
}

pub fn clear_fonts() {
    *FONTS.lock().unwrap_or_else(PoisonError::into_inner) = None;
    gpui_font::clear();
}

pub fn release(owner: &Owner) {
    let theme = THEME
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_ref()
        .is_some_and(|theme| &theme.owner == owner);
    if theme {
        clear_theme();
    }
    let fonts = FONTS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_ref()
        == Some(owner);
    if fonts {
        clear_fonts();
    }
}

const fn saved_showing(theme: Option<&Owner>) -> bool {
    !matches!(theme, Some(Owner::Js(_) | Owner::Wasm(_)))
}

pub fn follow_plugin_looks() {
    if !mana_theme::show_saved(true) {
        log::info!("themes: shown");
    }
    let restore = {
        let mut theme = THEME.lock().unwrap_or_else(PoisonError::into_inner);
        let restore = saved_showing(theme.as_ref().map(|theme| &theme.owner));
        if restore {
            *theme = None;
        }
        restore
    };
    if restore {
        std::thread::spawn(mana_theme::restore_persisted);
    }
    crate::settings::refresh();
}

#[cfg(test)]
mod tests {
    use super::{Owner, saved_showing};

    #[test]
    fn a_plugin_look_stays_over_the_saved_theme() {
        assert!(saved_showing(None));
        assert!(saved_showing(Some(&Owner::Settings)));
        assert!(!saved_showing(Some(&Owner::Wasm(3))));
        assert!(!saved_showing(Some(&Owner::Js("theme".to_owned()))));
    }
}
