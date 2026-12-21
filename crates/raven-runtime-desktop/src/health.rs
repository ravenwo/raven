//! What each patch [`crate::prepare`] installed came to. A critical patch
//! failing means Raven can't work on this Discord build (most likely Discord
//! updated first), which [`crate::recovery`] offers to fix. A feature patch
//! failing only turns that feature off. A feature patch that has nothing to
//! do on this build is skipped, not failed.

use std::sync::{
    Mutex, PoisonError,
    atomic::{AtomicU8, Ordering},
};

use raven_runtime::MountSlot;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Critical,
    Feature,
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct Patch {
    pub name: &'static str,
    pub kind: Kind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skipped: Option<&'static str>,
}

/// Every recorded patch, in install order. A later record of the same name
/// replaces the earlier one.
#[derive(Clone, Debug, Default, serde::Serialize)]
pub struct PatchHealth {
    pub patches: Vec<Patch>,
}

impl PatchHealth {
    fn put(&mut self, patch: Patch) {
        match self.patches.iter_mut().find(|known| known.name == patch.name) {
            Some(known) => *known = patch,
            None => self.patches.push(patch),
        }
    }

    fn record(&mut self, name: &'static str, kind: Kind, outcome: Result<(), String>) {
        self.put(Patch {
            name,
            kind,
            error: outcome.err(),
            skipped: None,
        });
    }

    fn skip(&mut self, name: &'static str, kind: Kind, reason: &'static str) {
        self.put(Patch {
            name,
            kind,
            error: None,
            skipped: Some(reason),
        });
    }

    fn failed(&self, kind: Kind) -> impl Iterator<Item = &Patch> {
        self.patches
            .iter()
            .filter(move |patch| patch.kind == kind && patch.error.is_some())
    }

    #[must_use]
    pub fn critical_failures(&self) -> Vec<Patch> {
        self.failed(Kind::Critical).cloned().collect()
    }

    #[must_use]
    pub fn feature_failures(&self) -> Vec<Patch> {
        self.failed(Kind::Feature).cloned().collect()
    }

    #[must_use]
    pub fn skipped(&self) -> Vec<Patch> {
        self.patches
            .iter()
            .filter(|patch| patch.skipped.is_some())
            .cloned()
            .collect()
    }
}

static HEALTH: Mutex<PatchHealth> = Mutex::new(PatchHealth {
    patches: Vec::new(),
});

/// Bitmask of [`MountSlot`]s where Discord has rendered at least one plugin
/// button in this session.
static DRAWN_SLOTS: AtomicU8 = AtomicU8::new(0);

const fn slot_bit(slot: MountSlot) -> u8 {
    1 << slot as u8
}

/// Records that Discord rendered a plugin button in `slot`.
pub fn slot_drawn(slot: MountSlot) {
    DRAWN_SLOTS.fetch_or(slot_bit(slot), Ordering::Relaxed);
}

/// Every [`MountSlot`] where Discord has rendered at least one plugin button.
#[must_use]
pub fn drawn_slots() -> Vec<MountSlot> {
    const ALL: [MountSlot; 5] = [
        MountSlot::ComposerActions,
        MountSlot::AccountActions,
        MountSlot::HeaderActions,
        MountSlot::ServerList,
        MountSlot::GifPicker,
    ];
    let bits = DRAWN_SLOTS.load(Ordering::Relaxed);
    ALL.into_iter()
        .filter(|&slot| bits & slot_bit(slot) != 0)
        .collect()
}

fn health() -> std::sync::MutexGuard<'static, PatchHealth> {
    HEALTH.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `Ok` when `ok`, else `error`, for patches whose outcome is a check.
pub fn require(ok: bool, error: &str) -> Result<(), String> {
    if ok { Ok(()) } else { Err(error.to_owned()) }
}

pub fn critical(name: &'static str, outcome: Result<(), String>) {
    record(name, Kind::Critical, outcome);
}

pub fn record(name: &'static str, kind: Kind, outcome: Result<(), String>) {
    if let Err(err) = &outcome {
        log::warn!("patch health: {name} ({kind:?}) failed: {err}");
    }
    health().record(name, kind, outcome);
}

/// What a feature patch's installer returns: `()` when it did what it could,
/// or the reason it had nothing to do on this build.
pub trait Installed {
    fn skipped(self) -> Option<&'static str>;
}

impl Installed for () {
    fn skipped(self) -> Option<&'static str> {
        None
    }
}

impl Installed for Option<&'static str> {
    fn skipped(self) -> Option<&'static str> {
        self
    }
}

/// Runs a feature patch's installer and records it as failed when it logged
/// a warning or error, skipped when it returns the reason it had nothing to
/// do on this build, and ok otherwise.
// ponytail: counts this thread's warnings, so an installer that warns about a
// harmless fallback reads as failed and one that fails silently reads as ok,
// unless it returns the reason it was skipped.
pub fn feature<R: Installed>(name: &'static str, install: impl FnOnce() -> R) {
    let before = raven_runtime::console::problems();
    let skipped = install().skipped();
    let logged = raven_runtime::console::problems().wrapping_sub(before);
    if logged != 0 {
        record(
            name,
            Kind::Feature,
            Err(format!("{logged} warning(s) while installing, see the log")),
        );
    } else if let Some(reason) = skipped {
        health().skip(name, Kind::Feature, reason);
    } else {
        record(name, Kind::Feature, Ok(()));
    }
}

#[must_use]
pub fn snapshot() -> PatchHealth {
    health().clone()
}

/// Logs one line naming what failed or was skipped, once [`crate::prepare`] is done.
pub fn log_summary() {
    let health = snapshot();
    let names = |patches: Vec<Patch>| {
        patches
            .iter()
            .map(|patch| patch.name)
            .collect::<Vec<_>>()
            .join(", ")
    };
    let (critical, feature) = (health.critical_failures(), health.feature_failures());
    let skipped = health.skipped();
    let skipped_names = || {
        skipped
            .iter()
            .map(|patch| format!("{} ({})", patch.name, patch.skipped.unwrap_or_default()))
            .collect::<Vec<_>>()
            .join(", ")
    };
    if critical.is_empty() && feature.is_empty() {
        if skipped.is_empty() {
            log::info!("patch health: all {} patches ok", health.patches.len());
        } else {
            let ok = health.patches.len().saturating_sub(skipped.len());
            log::info!(
                "patch health: {ok} patches ok, skipped [{}]",
                skipped_names()
            );
        }
    } else if skipped.is_empty() {
        log::warn!(
            "patch health: critical failed [{}], features failed [{}]",
            names(critical),
            names(feature)
        );
    } else {
        log::warn!(
            "patch health: critical failed [{}], features failed [{}], skipped [{}]",
            names(critical),
            names(feature),
            skipped_names()
        );
    }
}

#[cfg(test)]
mod tests {
    use super::{Kind, PatchHealth};

    #[test]
    fn sorts_failures_by_kind() {
        let mut health = PatchHealth::default();
        health.record("access_gate", Kind::Critical, Ok(()));
        health.record("gateway", Kind::Critical, Err("no registry".to_owned()));
        health.record("badges", Kind::Feature, Err("moved".to_owned()));
        health.record("emoji", Kind::Feature, Ok(()));
        let names = |patches: Vec<super::Patch>| patches.iter().map(|p| p.name).collect::<Vec<_>>();
        assert_eq!(names(health.critical_failures()), ["gateway"]);
        assert_eq!(names(health.feature_failures()), ["badges"]);
    }

    #[test]
    fn a_later_record_replaces_the_earlier_one() {
        let mut health = PatchHealth::default();
        health.record("modal", Kind::Critical, Ok(()));
        health.record(
            "modal",
            Kind::Critical,
            Err("hook installed but did not render".to_owned()),
        );
        assert_eq!(health.patches.len(), 1);
        assert_eq!(health.critical_failures().len(), 1);
    }

    #[test]
    fn a_skipped_patch_is_not_a_failure() {
        let mut health = PatchHealth::default();
        health.record("gateway", Kind::Critical, Ok(()));
        health.skip("ready", Kind::Feature, "session parses READY itself");
        assert!(health.critical_failures().is_empty());
        assert!(health.feature_failures().is_empty());
        let skipped = health.skipped();
        assert_eq!(skipped.len(), 1);
        assert_eq!(skipped[0].name, "ready");
        assert_eq!(skipped[0].skipped, Some("session parses READY itself"));
        assert!(skipped[0].error.is_none());
    }
}
