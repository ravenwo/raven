use raven_runtime::update;

use super::{Action, BtnSize, BtnVariant, Builder, RELEASE, RawDiv};

pub(super) const SERVER_INVITE: &str = "https://discord.gg/m6NyWQkaSc";

pub(super) fn render_tab(b: &Builder, mut root: RawDiv) -> RawDiv {
    root = heading(b, root, "Startup");
    root = b.push_div(root, startup_card(b));
    root = heading(b, root, "Backup & Diagnostics");
    b.push_div(root, tools_card(b))
}

fn tools_card(b: &Builder) -> RawDiv {
    let mut card = b.card(10.0, 16.0, 8.0, 0.20);
    card = b.push_div(
        card,
        b.action_row(
            "raven-profile-export",
            "Backup Profile",
            "Save settings, themes, plugin scripts and plugin storage to one file.",
            "Backup",
            BtnVariant::Primary,
            BtnSize::Medium,
            Action::ExportProfile,
        ),
    );
    card = b.push_div(card, b.divider());
    card = b.push_div(
        card,
        b.action_row(
            "raven-profile-import",
            "Restore Profile",
            "Replace these files from a backup. Restart Discord after the restore.",
            "Restore",
            BtnVariant::Secondary,
            BtnSize::Medium,
            Action::RestoreProfile,
        ),
    );
    card = b.push_div(card, b.divider());
    b.push_div(
        card,
        b.action_row(
            "raven-diagnostics-save",
            "Save Diagnostics",
            "Save Raven version, patch health, plugins and recent logs for support.",
            "Save Report",
            BtnVariant::Secondary,
            BtnSize::Medium,
            Action::SaveDiagnostics,
        ),
    )
}

fn heading(b: &Builder, mut root: RawDiv, title: &str) -> RawDiv {
    if let Some(label) = b.text_line_weighted(title, b.theme.muted, 13.0, Some(600.0)) {
        root = b.push_div(root, label);
    }
    root
}

fn startup_card(b: &Builder) -> RawDiv {
    let config = crate::config::load();
    let mut start_card = b.card(12.0, 16.0, 8.0, 0.20);
    start_card = b.push_div(
        start_card,
        b.switch_row(
            "raven-auto-start",
            "Start Raven on login",
            Some("Open Discord with Raven when you sign in to your computer."),
            config.auto_start,
            Action::SetStartupSetting(|config, on| config.auto_start = on),
        ),
    );
    #[cfg(windows)]
    {
        start_card = b.push_div(start_card, b.divider());
        start_card = b.push_div(
            start_card,
            b.switch_row(
                "raven-start-minimized",
                "Start minimized on login",
                Some("Open Discord in the system tray when Raven starts at Windows sign-in."),
                config.start_minimized,
                Action::SetStartupSetting(|config, on| config.start_minimized = on),
            ),
        );
    }
    start_card = b.push_div(start_card, b.divider());
    start_card = b.push_div(
        start_card,
        b.switch_row(
            "raven-auto-update",
            "Auto-update Raven on launch",
            Some("Download the newest Raven loader each time the launcher starts Discord."),
            config.auto_update,
            Action::SetStartupSetting(|config, on| config.auto_update = on),
        ),
    );
    let failed = crate::health::snapshot().feature_failures();
    if !failed.is_empty() {
        let names = failed
            .iter()
            .map(|patch| patch.name)
            .collect::<Vec<_>>()
            .join(", ");
        start_card = b.push_div(start_card, b.divider());
        start_card = b.push_div(
         start_card,
         b.text_block(
            "Patch Health",
            &format!(
               "Some features did not hook on this Discord build and are off: {names}. The rest \
                of Raven works."
            ),
         ),
      );
    }
    start_card
}

pub(super) fn updater_card(b: &Builder) -> RawDiv {
    let (desc, button, variant, action) = update_state();
    let mut card = b.card(10.0, 16.0, 8.0, 0.20);
    card = b.push_div(
        card,
        b.action_row(
            "raven-updates",
            "Raven Updates",
            &desc,
            button,
            variant,
            BtnSize::Medium,
            action,
        ),
    );
    card = b.push_div(b.push_div(card, b.divider()), server_row(b));
    card
}

fn server_row(b: &Builder) -> RawDiv {
    b.action_row(
        "raven-join-server",
        "Raven Discord Server",
        "Get help, report bugs, and follow new releases.",
        "Join Server",
        BtnVariant::Secondary,
        BtnSize::Medium,
        Action::JoinServer,
    )
}

fn update_state() -> (String, &'static str, BtnVariant, Action) {
    let status = update::status();
    if update::busy() {
        return (
            status.unwrap_or_else(|| "Checking for updates...".to_owned()),
            "Working...",
            BtnVariant::Secondary,
            Action::CheckUpdates,
        );
    }
    if let Some(found) = update::found() {
        if let Some(version) = &found.loader
            && crate::update_is_staged(&found)
        {
            return (
                format!("Raven {version} is ready. Restart to apply it."),
                "Restart Raven",
                BtnVariant::Primary,
                Action::RestartRaven,
            );
        }
        if let Some(version) = &found.loader
            && let Some(why) = crate::managed::kept(version)
            && !crate::loader_is_installed(version)
        {
            return (
                status.unwrap_or_else(|| {
                    format!(
                        "Raven {version} was installed, but the restart did not load it: {}.",
                        why.describe()
                    )
                }),
                "Apply Updates",
                BtnVariant::Primary,
                Action::ApplyUpdates,
            );
        }
        if !found.plugins.is_empty() {
            let plugins = found.plugins.join(", ");
            let desc = found.loader.as_ref().map_or_else(
                || {
                    development_note().map_or_else(
                        || format!("Plugin updates ready: {plugins}"),
                        |note| format!("Plugin updates ready: {plugins} · {note}"),
                    )
                },
                |version| {
                    let hint = if crate::loader_is_installed(version) {
                        " (restart to apply)"
                    } else if crate::recovery::installs_loader() {
                        ""
                    } else {
                        " (restart to update)"
                    };
                    format!("Plugin updates ready: {plugins} · Raven {version} available{hint}")
                },
            );
            return (
                desc,
                "Apply Updates",
                BtnVariant::Primary,
                Action::ApplyUpdates,
            );
        }
        if let Some(version) = found.loader {
            if crate::recovery::installs_loader() {
                return (
                    status.unwrap_or_else(|| format!("Raven {version} is available.")),
                    "Apply Updates",
                    BtnVariant::Primary,
                    Action::ApplyUpdates,
                );
            }
            return (
                format!("Raven {version} is available — restart Raven to update."),
                "Check for Updates",
                BtnVariant::Secondary,
                Action::CheckUpdates,
            );
        }
    }
    (
        status.unwrap_or_else(|| {
            development_note().map_or_else(
                || format!("Raven {RELEASE} is up to date (build {}).", update::VERSION),
                |note| format!("{note}. Raven {RELEASE} (build {}).", update::VERSION),
            )
        }),
        "Check for Updates",
        BtnVariant::Secondary,
        Action::CheckUpdates,
    )
}

fn development_note() -> Option<String> {
    crate::managed::loader().updates().development_note()
}
