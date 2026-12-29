use std::{
    ffi::c_void,
    ptr,
    sync::{Arc, Mutex, PoisonError},
};

use raven_runtime::{Chosen, Control};

use super::{Action, DesktopCompat, run, supports_accessories};
use crate::modal::{ModalButton, ModalSection, OnPress, PageModalSpec, SettingField};

static RECORDING: Mutex<Option<(String, String)>> = Mutex::new(None);

static PLUGIN_PAGE: Mutex<Option<(u64, String)>> = Mutex::new(None);
static OPEN_SELECT: Mutex<OpenSelect> = Mutex::new(OpenSelect {
    opened: 0,
    select: None,
});

struct OpenSelect {
    opened: u64,
    select: Option<(String, String)>,
}

pub(super) fn open(name: &str, window: *mut c_void, app: *mut c_void) {
    if !supports_accessories() {
        log::warn!("desktop plugin page: GPUI text elements unavailable, not opening {name}");
        return;
    }
    crate::modal::refill_page_fields(&format!("raven-set-{name}-"));
    stop_recording();
    {
        let mut open = OPEN_SELECT.lock().unwrap_or_else(PoisonError::into_inner);
        open.opened += 1;
        open.select = None;
    }
    if let Some(spec) = page(name) {
        crate::modal::prime_page(&spec, app, window);
        *PLUGIN_PAGE.lock().unwrap_or_else(PoisonError::into_inner) =
            Some((crate::modal::open_page(spec), name.to_owned()));
    }
}

fn page_id(name: &str) -> Option<u64> {
    PLUGIN_PAGE
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_ref()
        .filter(|(_, owner)| owner == name)
        .map(|(id, _)| *id)
}

pub(super) fn refresh(name: &str) {
    if let (Some(id), Some(spec)) = (page_id(name), page(name)) {
        crate::modal::replace_page(id, spec);
    }
    #[cfg(any(x86_desktop, target_os = "macos"))]
    crate::redraw::invalidate_or_fallback(&[
        crate::redraw::Target::Settings,
        crate::redraw::Target::Overlays,
    ]);
    #[cfg(not(any(x86_desktop, target_os = "macos")))]
    crate::modal::force_redraw();
}

fn page_button(
    label: &str,
    primary: bool,
    on_press: impl Fn() + Send + Sync + 'static,
) -> ModalButton {
    ModalButton {
        label: label.to_owned(),
        icon: None,
        size: None,
        danger: false,
        primary,
        on_press: Arc::new(on_press),
    }
}

fn page(name: &str) -> Option<PageModalSpec> {
    let plugin = raven_runtime::plugins()
        .into_iter()
        .find(|p| p.name == name)?;
    let title = super::display_plugin_name(&plugin.name);
    let mut sections = Vec::new();
    if let Some(desc) = &plugin.header.description {
        sections.push(ModalSection::Text {
            title: None,
            text: desc.clone(),
        });
    }
    sections.push(ModalSection::Text {
        title: Some("About".to_owned()),
        text: about(&plugin),
    });
    sections.push(ModalSection::Footer(page_actions(&plugin)));
    if plugin.settings.is_empty() {
        return Some(PageModalSpec {
            title,
            sections,
            frames: Vec::new(),
        });
    }
    if plugin.state.is_on() {
        for setting in &plugin.settings {
            sections.push(setting_section(&plugin.name, setting));
        }
    } else {
        sections.push(ModalSection::Text {
            title: Some("Settings".to_owned()),
            text: "Turn the plugin on to change them.".to_owned(),
        });
    }
    Some(PageModalSpec {
        title,
        sections,
        frames: Vec::new(),
    })
}

fn about(plugin: &raven_runtime::PluginInfo) -> String {
    let mut about = Vec::new();
    match (&plugin.header.version, &plugin.header.author) {
        (Some(version), Some(author)) => about.push(format!("v{version} by {author}")),
        (Some(version), None) => about.push(format!("v{version}")),
        (None, Some(author)) => about.push(format!("By {author}")),
        (None, None) => {}
    }
    if plugin.permissions.is_empty() {
        about.push("No permissions".to_owned());
    } else {
        let labels = plugin
            .permissions
            .iter()
            .map(|permission| permission.label());
        about.push(format!("Reaches {}", labels.collect::<Vec<_>>().join(", ")));
    }
    match DesktopCompat::of(&plugin.name, &plugin.header.platform) {
        DesktopCompat::Full => {}
        DesktopCompat::Partial => about.push("Partial desktop support".to_owned()),
        DesktopCompat::Unsupported => about.push("Unsupported on this platform".to_owned()),
    }
    let broken = crate::holds::missing(&plugin.name);
    if plugin.state.is_on() && !broken.is_empty() {
        about.push(format!(
            "Not working on this Discord build: {}",
            broken.join(", ")
        ));
    }
    if let Some(err) = plugin.state.error() {
        about.push(format!("Error: {err}"));
    }
    about.join("\n")
}

fn page_actions(plugin: &raven_runtime::PluginInfo) -> Vec<ModalButton> {
    let mut actions = Vec::new();
    if !raven_runtime::runs_wasm(&plugin.name) {
        let owned = plugin.name.clone();
        actions.push(page_button("Edit Code", false, move || {
            run(
                Action::EditPluginCode(owned.clone()),
                ptr::null_mut(),
                ptr::null_mut(),
            );
        }));
    }
    if plugin.state.is_on() && plugin.installed {
        let owned = plugin.name.clone();
        actions.push(page_button("Reload", false, move || {
            raven_runtime::reload(&owned);
            refresh(&owned);
        }));
    }
    if !plugin.state.is_on() && plugin.installed {
        let owned = plugin.name.clone();
        actions.push(ModalButton {
            label: "Remove".to_owned(),
            icon: None,
            size: None,
            danger: true,
            primary: false,
            on_press: Arc::new(move || {
                run(
                    Action::UninstallPlugin(owned.clone()),
                    ptr::null_mut(),
                    ptr::null_mut(),
                );
                if let Some(id) = page_id(&owned) {
                    crate::modal::close_page(id);
                }
            }),
        });
    }
    actions
}

fn setting_section(plugin: &str, setting: &raven_runtime::Setting) -> ModalSection {
    let title = |shown: Option<&str>| {
        let mut line = setting.title.clone();
        for part in [setting.description.as_deref(), shown]
            .into_iter()
            .flatten()
        {
            if !part.is_empty() {
                line.push_str(" · ");
                line.push_str(part);
            }
        }
        Some(line)
    };
    let (plugin, key) = (plugin.to_owned(), setting.key.clone());
    match &setting.control {
        Control::Switch(checked) => ModalSection::Switch {
            id: format!("raven-set-{plugin}-{key}"),
            label: setting.title.clone(),
            description: setting.description.clone(),
            checked: *checked,
            on_toggle: Arc::new(move |on| {
                raven_runtime::set_setting(&plugin, &key, Chosen::Switch(on));
                refresh(&plugin);
            }),
        },
        Control::Select { options, chosen } => {
            select_section(&plugin, &key, setting, options, Picked::One(chosen))
        }
        Control::Multi { options, chosen } => {
            select_section(&plugin, &key, setting, options, Picked::Many(chosen))
        }
        Control::Button => ModalSection::Buttons {
            title: setting.description.clone(),
            buttons: vec![page_button(&setting.title, false, move || {
                raven_runtime::press(&plugin, &key);
            })],
        },
        Control::Shortcut { keys, default } => {
            shortcut_section(plugin, key, setting, keys, default)
        }
        Control::Notice { danger } => ModalSection::Notice {
            title: setting.title.clone(),
            text: setting.description.clone().unwrap_or_default(),
            danger: *danger,
        },
        Control::Text(value) => ModalSection::Field {
            id: format!("raven-set-{plugin}-{key}"),
            label: setting.title.clone(),
            description: setting.description.clone(),
            initial: value.clone(),
            keep_text: false,
            multiline: setting.multiline,
            on_change: Arc::new(move |text| {
                raven_runtime::set_setting(&plugin, &key, Chosen::Text(text));
            }),
        },
        Control::Number(value) => {
            ModalSection::Field {
                id: format!("raven-set-{plugin}-{key}"),
                label: setting.title.clone(),
                description: setting.description.clone(),
                initial: value.to_string(),
                keep_text: false,
                multiline: false,
                on_change: Arc::new(move |text| {
                    if let Ok(number) = text.trim().parse::<f64>()
                        && number.is_finite()
                    {
                        raven_runtime::set_setting(&plugin, &key, Chosen::Number(number));
                    }
                }),
            }
        }
        Control::Secret(value) => {
            let shown = if value.is_empty() { "not set" } else { "set" };
            let reopen = plugin.clone();
            let field = SettingField {
                plugin,
                key,
                title: setting.title.clone(),
                then: Some(Arc::new(move || refresh(&reopen))),
            };
            ModalSection::Buttons {
                title: title(Some(shown)),
                buttons: vec![page_button("Edit", false, move || {
                    crate::modal::open_setting_editor(field.clone());
                })],
            }
        }
    }
}

fn shortcut_section(
    plugin: String,
    key: String,
    setting: &raven_runtime::Setting,
    keys: &str,
    default: &str,
) -> ModalSection {
    let recording = RECORDING
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_ref()
        .is_some_and(|(owner, held)| *owner == plugin && *held == key);
    let on_edit: crate::modal::OnPress = if recording {
        let owner = plugin.clone();
        Arc::new(move || {
            stop_recording();
            refresh(&owner);
        })
    } else {
        let (owner, held) = (plugin.clone(), key.clone());
        Arc::new(move || {
            *RECORDING.lock().unwrap_or_else(PoisonError::into_inner) =
                Some((owner.clone(), held.clone()));
            let (recorder, held) = (owner.clone(), held.clone());
            crate::shortcuts::record(move |pressed| {
                let owner = recorder;
                let shown = crate::modal::is_open() && page_id(&owner).is_some();
                RECORDING
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .take();
                if shown {
                    raven_runtime::set_setting(&owner, &held, Chosen::Text(pressed.label()));
                    refresh(&owner);
                }
                shown
            });
            refresh(&owner);
        })
    };
    let on_reset: Option<crate::modal::OnPress> = (keys != default && !recording).then(|| {
        let default = default.to_owned();
        Arc::new(move || {
            raven_runtime::set_setting(&plugin, &key, Chosen::Text(default.clone()));
            refresh(&plugin);
        }) as crate::modal::OnPress
    });
    ModalSection::Keybind {
        label: setting.title.clone(),
        description: setting.description.clone(),
        keys: keys.to_owned(),
        recording,
        on_edit,
        on_reset,
    }
}

fn stop_recording() {
    RECORDING
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take();
    crate::shortcuts::stop_recording();
}

#[derive(Clone, Copy)]
enum Picked<'a> {
    One(&'a str),
    Many(&'a [String]),
}

impl Picked<'_> {
    fn has(self, value: &str) -> bool {
        match self {
            Self::One(chosen) => chosen == value,
            Self::Many(chosen) => chosen.iter().any(|picked| picked == value),
        }
    }
}

fn select_section(
    plugin: &str,
    key: &str,
    setting: &raven_runtime::Setting,
    options: &[raven_runtime::Choice],
    picked: Picked<'_>,
) -> ModalSection {
    let this = (plugin.to_owned(), key.to_owned());
    let (opened, open) = {
        let open = OPEN_SELECT.lock().unwrap_or_else(PoisonError::into_inner);
        (open.opened, open.select.as_ref() == Some(&this))
    };
    let labels: Vec<&str> = options
        .iter()
        .filter(|option| picked.has(&option.value))
        .map(|option| option.label.as_str())
        .collect();
    let shown = match (picked, labels.as_slice()) {
        (Picked::One(chosen), []) => chosen.to_owned(),
        (Picked::Many(_), []) => "None".to_owned(),
        (_, [one]) => (*one).to_owned(),
        (_, [first, second]) => format!("{first}, {second}"),
        (_, [first, rest @ ..]) => format!("{first} and {} more", rest.len()),
    };
    let many = matches!(picked, Picked::Many(_));
    let options = options
        .iter()
        .map(|option| {
            let (plugin, key, value) = (plugin.to_owned(), key.to_owned(), option.value.clone());
            let pick: OnPress = Arc::new(move || {
                if !many {
                    let mut open = OPEN_SELECT.lock().unwrap_or_else(PoisonError::into_inner);
                    if open
                        .select
                        .as_ref()
                        .is_some_and(|(owner, open_key)| *owner == plugin && *open_key == key)
                    {
                        open.select = None;
                    }
                    drop(open);
                }
                if let Some(next) = raven_runtime::plugins()
                    .into_iter()
                    .find(|info| info.name == plugin)
                    .and_then(|info| info.settings.into_iter().find(|setting| setting.key == key))
                    .and_then(|setting| {
                        let (Control::Select { options, .. } | Control::Multi { options, .. }) =
                            &setting.control
                        else {
                            return None;
                        };
                        let at = options.iter().position(|choice| choice.value == value)?;
                        setting.control.pick(at)
                    })
                {
                    raven_runtime::set_setting(&plugin, &key, next);
                }
                refresh(&plugin);
            });
            (option.label.clone(), picked.has(&option.value), pick)
        })
        .collect();
    ModalSection::Select {
        id: format!("raven-set-{plugin}-{key}"),
        label: setting.title.clone(),
        description: setting.description.clone(),
        chosen: shown,
        open,
        menu: None,
        checks: many,
        toggle: Arc::new(move || {
            let mut open = OPEN_SELECT.lock().unwrap_or_else(PoisonError::into_inner);
            if open.opened != opened {
                return;
            }
            open.select = if open.select.as_ref() == Some(&this) {
                None
            } else {
                Some(this.clone())
            };
            drop(open);
            refresh(&this.0);
        }),
        options,
    }
}
