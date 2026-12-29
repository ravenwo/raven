use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use raven_runtime::discord;

use crate::{
    config::{self, LauncherConfig},
    modal::{self, ModalButton, ModalSection, PageModalSpec},
};

const WINDOW_WAIT: Duration = Duration::from_secs(30);
const RENDER_WAIT: Duration = Duration::from_secs(10);

static PAGE: AtomicU64 = AtomicU64::new(0);
static ANSWERED: AtomicBool = AtomicBool::new(false);

pub fn start() {
    let _ = thread::Builder::new()
        .name("raven-onboarding".to_owned())
        .spawn(run);
}

fn run() {
    if modal::hooked() {
        while !discord::signed_in() {
            thread::sleep(Duration::from_millis(250));
        }
        let deadline = Instant::now() + WINDOW_WAIT;
        while !modal::window_seen() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(100));
        }
        if !modal::window_seen() {
            return;
        }
    }
    open();
    thread::sleep(RENDER_WAIT);
    if modal::rendered() || ANSWERED.load(Ordering::Acquire) {
        return;
    }
    modal::close_page(PAGE.load(Ordering::Acquire));
    crate::health::critical("modal", Err("hook installed but did not render".to_owned()));
    crate::recovery::start();
}

fn open() {
    let id = modal::open_page_closing(spec(), Some(Arc::new(finish)));
    PAGE.store(id, Ordering::Release);
}

fn spec() -> PageModalSpec {
    let config = config::load();
    let switch =
        |id: &str, label: &str, description: &str, checked, set: fn(&mut LauncherConfig, bool)| {
            ModalSection::Switch {
                id: id.to_owned(),
                label: label.to_owned(),
                description: Some(description.to_owned()),
                checked,
                on_toggle: Arc::new(move |on| toggle(|config| set(config, on))),
            }
        };
    PageModalSpec {
        title: "Welcome to Raven".to_owned(),
        sections: vec![
            ModalSection::Text {
                title: None,
                text: "Raven is running inside Discord. Choose how it starts; you can change this \
                    any time in User Settings -> Raven -> General."
                    .to_owned(),
            },
            switch(
                "raven-onboard-auto-start",
                "Start Raven on login",
                "Open Discord with Raven when you sign in to your computer.",
                config.auto_start,
                |config, on| config.auto_start = on,
            ),
            switch(
                "raven-onboard-auto-update",
                "Auto-update Raven on launch",
                "Download the newest Raven loader each time the launcher starts Discord.",
                config.auto_update,
                |config, on| config.auto_update = on,
            ),
            ModalSection::Buttons {
                title: None,
                buttons: vec![ModalButton {
                    label: "Save & Continue".to_owned(),
                    icon: None,
                    size: None,
                    danger: false,
                    primary: true,
                    on_press: Arc::new(|| {
                        modal::close_page(PAGE.load(Ordering::Acquire));
                        finish();
                    }),
                }],
            },
        ],
        frames: Vec::new(),
    }
}

fn toggle(change: impl FnOnce(&mut LauncherConfig)) {
    config::update(change);
    if !modal::replace_page(PAGE.load(Ordering::Acquire), spec()) {
        modal::close_page(PAGE.load(Ordering::Acquire));
        open();
    }
}

fn finish() {
    ANSWERED.store(true, Ordering::Release);
    config::update(|config| config.onboarded = true);
    config::save_or_report();
}
