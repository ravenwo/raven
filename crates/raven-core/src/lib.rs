//! Shared, platform-neutral types for Raven.
//!
//! This crate deliberately contains no Phoenix hooks or network code. Those belong
//! behind an adapter boundary so a client update cannot corrupt shared state.

use core::fmt;

pub mod plugins;
#[cfg(windows)]
pub mod windows;

/// A stable identifier for a Raven feature. IDs should be lowercase ASCII and
/// never depend on display names, allowing settings to survive UI renames.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct FeatureId(String);

impl FeatureId {
    /// Creates a feature ID. Callers should use the canonical lowercase
    /// kebab-case form.
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for FeatureId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// State shown for each item in Raven's feature catalog.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FeatureState {
    Planned,
    InProgress,
    Review,
    Available,
    Partial,
    Unsupported,
}

/// High-level areas used for catalog navigation and release planning.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FeatureCategory {
    Appearance,
    Accessibility,
    Messages,
    Media,
    Voice,
    ServersAndUsers,
    Privacy,
    Integrations,
    PlatformSpecific,
    Performance,
    Utilities,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Platform {
    Windows,
    MacOS,
    Linux,
    Android,
    IOS,
}

/// Metadata Raven can validate before enabling a feature. This is not a
/// guarantee that the active Phoenix build exposes every required capability.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FeatureManifest {
    pub id: FeatureId,
    pub display_name: String,
    pub description: String,
    pub category: FeatureCategory,
    pub state: FeatureState,
    pub required_capabilities: Vec<Capability>,
    pub supported_platforms: Vec<Platform>,
}

/// Compatibility is evaluated against an observed Phoenix build, not a guessed
/// address or an unchecked version string.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ClientBuild {
    pub product: String,
    pub version: String,
    pub channel: String,
    pub platform: String,
    pub architecture: String,
}

/// The adapter reports whether Raven can safely enable UI-facing integrations
/// for a build. Network-only or standalone features may have different support.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Compatibility {
    Supported,
    Unsupported,
    Unknown,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CompatibilityReport {
    pub build: ClientBuild,
    pub status: Compatibility,
    pub reason: Option<String>,
}

/// Capabilities are explicit so plugin review can reason about access before a
/// user enables an extension.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Capability {
    ReadVisibleMessages,
    ObserveGateway,
    InterceptDiscordRequests,
    ModifyGatewayTraffic,
    AddLocalUi,
    ChangeLocalPresentation,
    UseDiscordSessionRequests,
    UseClipboard,
    OpenExternalLinks,
    ExternalNetwork,
    LocalStorage,
    Notifications,
    VoiceAndMedia,
    RewriteOutgoingMessageText,
}
