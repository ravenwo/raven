use core::fmt;

pub mod plugins;
#[cfg(windows)]
pub mod windows;

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct FeatureId(String);

impl FeatureId {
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

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FeatureState {
    Planned,
    InProgress,
    Review,
    Available,
    Partial,
    Unsupported,
}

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

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ClientBuild {
    pub product: String,
    pub version: String,
    pub channel: String,
    pub platform: String,
    pub architecture: String,
}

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
