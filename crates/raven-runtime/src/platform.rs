use rquickjs::{Ctx, Object};
use serde::{Deserialize, Serialize};
use std::{path::Path, str::FromStr, sync::Arc, time::Instant};

use crate::{
    account::FrontAccount,
    discord::{Authorization, DiscordError},
    fetch::{FetchError, Request, Response},
    permissions::Permissions,
    remote,
    store::{Rows, StoreError},
    update::{LoaderUpdates, Slot, Update},
};

#[derive(Clone, Debug)]
pub struct DiscordBuild {
    pub build: String,
    pub distro: &'static str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VoiceAction {
    ToggleMute,
    ToggleDeafen,
    Leave,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum MountSlot {
    ComposerActions,
    AccountActions,
    HeaderActions,
    ServerList,
    GifPicker,
}

#[derive(Clone, Debug)]
pub enum IconSpec {
    Mana(String),
    Svg(String),
    Url(String),
}

#[derive(Clone, Debug)]
pub struct ButtonSpec {
    pub label: String,
    pub icon: Option<IconSpec>,
    pub style: ButtonStyle,
    pub active: bool,
    pub disabled: bool,
    pub menu: Vec<MenuEntry>,
}

#[derive(Clone, Debug)]
pub struct MenuEntry {
    pub label: String,
    pub on: bool,
    pub tag: u32,
}

#[derive(Clone, Debug)]
pub struct ProgressSpec {
    pub value: f32,
    pub start: String,
    pub end: String,
}

#[derive(Clone, Debug)]
pub struct PanelButtonSpec {
    pub id: u64,
    pub label: String,
    pub icon: Option<IconSpec>,
    pub active: bool,
}

#[derive(Clone, Debug)]
pub struct PanelSpec {
    pub image: Option<String>,
    pub title: String,
    pub subtitle: String,
    pub progress: Option<ProgressSpec>,
    pub buttons: Vec<PanelButtonSpec>,
}

#[derive(Clone, Copy, Debug)]
pub enum UiRefusal {
    NotOnThisPlatform,
    NotFoundInThisBuild,
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PresenceRefusal {
    NotOnThisPlatform,
    NoRichPresence,
    BadApplication,
    Refused,
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tweak {
    HideFriendRequestCount,
    HideMessageRequestCount,
    KeepDmCalls,
    NoAfkMove,
    SaveAvatars,
    FavoriteMedia,
    CollapseChannels,
    ExpandProfileRoles,
    StayAfterForward,
    NoF1,
    OpenUnloadedUsers,
    SuperReactions,
    NativeTitlebar,
    NoHaptics,
    SpotifyKeepPlayingInVoice,
    SpotifyKeepActivityWhenIdle,
    UnlockStreamQuality,
    WheelLineHeight,
    NoAnimationMessageFade,
    CtrlEnterSend,
    GifPaste,
    QuickReactions(u8),
    SoundVolume(u8),
    StreamCodecs(crate::codecs::Preferences),
}

const QUICK_REACTIONS: &str = "quick-reactions-";
const SOUND_VOLUME: &str = "sound-volume-";

impl FromStr for Tweak {
    type Err = ();

    fn from_str(name: &str) -> Result<Self, ()> {
        Ok(match name {
            "hide-friend-request-count" => Self::HideFriendRequestCount,
            "hide-message-request-count" => Self::HideMessageRequestCount,
            "keep-dm-calls" => Self::KeepDmCalls,
            "no-afk-move" => Self::NoAfkMove,
            "save-avatars" => Self::SaveAvatars,
            "favorite-media" => Self::FavoriteMedia,
            "collapse-channels" => Self::CollapseChannels,
            "expand-profile-roles" => Self::ExpandProfileRoles,
            "stay-after-forward" => Self::StayAfterForward,
            "no-f1" => Self::NoF1,
            "open-unloaded-users" => Self::OpenUnloadedUsers,
            "super-reactions" => Self::SuperReactions,
            "native-titlebar" => Self::NativeTitlebar,
            "no-haptics" => Self::NoHaptics,
            "spotify-keep-playing-in-voice" => Self::SpotifyKeepPlayingInVoice,
            "spotify-keep-activity-when-idle" => Self::SpotifyKeepActivityWhenIdle,
            "unlock-stream-quality" => Self::UnlockStreamQuality,
            "wheel-line-height" => Self::WheelLineHeight,
            "no-animation-message-fade" => Self::NoAnimationMessageFade,
            "ctrl-enter-send" => Self::CtrlEnterSend,
            "gif-paste" => Self::GifPaste,
            _ => {
                if let Some(options) = name.strip_prefix("stream-codecs:") {
                    return options.parse().map(Self::StreamCodecs);
                }
                if let Some(percent) = name.strip_prefix(SOUND_VOLUME) {
                    return percent.parse().map(Self::SoundVolume).map_err(drop);
                }
                let count = name.strip_prefix(QUICK_REACTIONS).ok_or(())?;
                return count.parse().map(Self::QuickReactions).map_err(drop);
            }
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decoration {
    MessageContent,
    MessageHeader,
    MessageText,
    MemberName,
    AuthorName,
    ChannelStart,
    ChannelEnd,
    ServerTooltip,
    ProfileSection,
    MessageContentMarkup,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Glyph {
    pub frames: Vec<String>,
    pub frame_ms: u32,
    pub color: Option<u32>,
    pub uri: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Piece {
    pub text: String,
    pub color: Option<u32>,
    pub icons: Vec<Glyph>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rendered {
    pub priority: i32,
    pub pieces: Vec<Piece>,
    pub tint: Option<u32>,
}

impl Rendered {
    #[must_use]
    pub fn text(&self) -> String {
        self.pieces
            .iter()
            .map(|piece| piece.text.as_str())
            .collect()
    }

    #[must_use]
    pub fn color(&self) -> Option<u32> {
        self.pieces.iter().find_map(|piece| piece.color)
    }

    pub fn icons(&self) -> impl Iterator<Item = &Glyph> {
        self.pieces.iter().flat_map(|piece| &piece.icons)
    }
}

#[derive(Clone, Debug)]
pub struct WasmDecorator {
    pub id: u64,
    pub plugin: String,
    pub decoration: Decoration,
    pub priority: i32,
    pub title: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShortcutSpec {
    pub key: Arc<str>,
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

impl ShortcutSpec {
    #[must_use]
    pub fn label(&self) -> String {
        let mac = cfg!(target_os = "macos");
        let mut parts = Vec::new();
        if self.ctrl {
            parts.push(if mac { "Cmd" } else { "Ctrl" }.to_owned());
        }
        if self.alt {
            parts.push(if mac { "Option" } else { "Alt" }.to_owned());
        }
        if self.shift {
            parts.push("Shift".to_owned());
        }
        let mut chars = self.key.chars();
        parts.push(chars.next().map_or_else(String::new, |first| {
            first.to_uppercase().chain(chars).collect()
        }));
        parts.join("+")
    }

    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let (mut ctrl, mut shift, mut alt, mut key) = (false, false, false, None);
        for part in text.split('+') {
            match part.trim().to_ascii_lowercase().as_str() {
                "ctrl" | "cmd" => ctrl = true,
                "alt" | "option" => alt = true,
                "shift" => shift = true,
                "" => return None,
                other => {
                    if key.replace(other.to_owned()).is_some() {
                        return None;
                    }
                }
            }
        }
        (ctrl || alt).then(|| {
            Some(Self {
                key: key?.into(),
                ctrl,
                shift,
                alt,
            })
        })?
    }
}

#[derive(Clone, Debug)]
pub struct WasmTab {
    pub id: u64,
    pub plugin: String,
    pub title: String,
    pub priority: i32,
}

#[expect(
    clippy::struct_excessive_bools,
    reason = "the flags of the WIT record it carries"
)]
#[derive(Clone, Copy, Debug)]
pub struct FloatingPanelLook {
    pub width: PanelWidth,
    pub min_width: Option<f32>,
    pub max_width: Option<f32>,
    pub at: Option<(f32, f32)>,
    pub minimized: bool,
    pub drag_anywhere: bool,
    pub minimizable: bool,
    pub closable: bool,
    pub max_height: PanelHeight,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum PanelHeight {
    #[default]
    Standard,
    Fixed(f32),
    Fit,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum PanelWidth {
    #[default]
    Standard,
    Fixed(f32),
    Fit,
}

#[derive(Clone, Debug)]
pub struct PageSpec {
    pub title: String,
    pub root: PageNode,
    pub dialog: Option<DialogSpec>,
    pub header: Option<PageNode>,
}

#[derive(Clone, Debug)]
pub struct DialogSpec {
    pub subtitle: Option<String>,
    pub size: DialogSize,
    pub footer: Option<PageNode>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DialogSize {
    Small,
    Medium,
    Large,
}

#[derive(Clone, Debug)]
pub struct PageNode {
    pub key: u32,
    pub kind: PageKind,
    pub children: Vec<Self>,
}

#[derive(Clone, Debug)]
pub struct SelectEntry {
    pub value: String,
    pub label: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Space {
    None,
    Xs,
    Sm,
    Md,
    Lg,
    Xl,
}

impl Space {
    #[must_use]
    pub const fn px(self) -> f32 {
        match self {
            Self::None => 0.0,
            Self::Xs => 4.0,
            Self::Sm => 8.0,
            Self::Md => 12.0,
            Self::Lg => 16.0,
            Self::Xl => 24.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Start,
    Center,
    End,
    Stretch,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextStyle {
    Body,
    Muted,
    Heading,
    Label,
    Code { highlight: bool },
}

pub fn divides(min: f32, max: f32, step: f32) -> bool {
    let span = f64::from(max) - f64::from(min);
    span <= f64::from(f32::MAX) && (step <= 0.0 || span / f64::from(step) <= f64::from(f32::MAX))
}

#[must_use]
#[expect(
    clippy::cast_possible_truncation,
    reason = "the track reports its top in f32, so that is where it has to equal max"
)]
pub fn steps_fit(min: f32, max: f32, step: f32) -> bool {
    const SLACK: f64 = 1.0e-6;
    if !divides(min, max, step) {
        return false;
    }
    if step <= 0.0 {
        return true;
    }
    let steps = (f64::from(max) - f64::from(min)) / f64::from(step);
    let whole = steps.round();
    whole >= 1.0
        && (steps - whole).abs() <= SLACK * whole
        && f64::mul_add(whole, f64::from(step), f64::from(min)) as f32 >= max
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonStyle {
    Primary,
    Secondary,
    Ghost,
    Pill,
    Icon,
    Danger,
}

#[derive(Clone, Debug)]
pub enum PageKind {
    Row {
        gap: Space,
        align: Align,
        wrap: bool,
    },
    Column {
        gap: Space,
        align: Align,
    },
    Text {
        text: String,
        style: TextStyle,
        color: Option<u32>,
    },
    Button {
        label: String,
        icon: Option<IconSpec>,
        style: ButtonStyle,
        active: bool,
        disabled: bool,
    },
    Input {
        text: String,
        placeholder: String,
        search: bool,
        multiline: bool,
    },
    Scroll {
        max_height: Option<u32>,
        columns: u8,
    },
    Image {
        url: String,
        width: u32,
        height: u32,
    },
    Icon(IconSpec),
    Toggle {
        label: String,
        on: bool,
    },
    Divider,
    Select {
        entries: Vec<SelectEntry>,
        selected: Option<String>,
    },
    Segmented {
        entries: Vec<SelectEntry>,
        selected: Option<String>,
    },
    Progress {
        value: f32,
        label: String,
    },
    Slider {
        min: f32,
        max: f32,
        step: f32,
        value: f32,
        marks: Vec<SliderMark>,
    },
    Range {
        min: f32,
        max: f32,
        step: f32,
        low: f32,
        high: f32,
    },
    Radio {
        entries: Vec<SelectEntry>,
        selected: Option<String>,
    },
    Checkbox {
        label: String,
        checked: bool,
    },
    Badge {
        text: String,
        color: Option<u32>,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct SliderMark {
    pub value: f32,
    pub label: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageControl {
    Segmented,
    Progress,
    Slider,
    Range,
    Radio,
    Checkbox,
    Badge,
}

#[derive(Clone, Debug)]
pub enum PageEvent {
    Pressed(u32),
    Toggled(u32, bool),
    Typed(u32, String),
    Dragged {
        node: u32,
        low: f32,
        high: f32,
        scale: [u32; 3],
    },
    Dismissed,
}

#[derive(Clone, Debug)]
pub struct ChoiceSpec {
    pub label: String,
    pub icon: Option<IconSpec>,
    pub danger: bool,
}

impl ChoiceSpec {
    #[must_use]
    pub fn new(label: &str, danger: bool) -> Self {
        Self {
            label: label.to_owned(),
            icon: None,
            danger,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuTarget {
    Message,
    User,
    Channel,
    Guild,
}

#[derive(Clone, Debug)]
pub struct WasmAction {
    pub id: u64,
    pub plugin: String,
    pub row: ChoiceSpec,
    pub priority: i32,
    pub conditional: bool,
    pub children: Vec<ChoiceSpec>,
    pub target: MenuTarget,
}

#[derive(Clone, Debug)]
pub struct WasmGifAction {
    pub id: u64,
    pub plugin: String,
    pub row: ChoiceSpec,
}

#[derive(Clone, Debug)]
pub struct PickedGif {
    pub url: String,
    pub src: Option<String>,
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Debug)]
pub struct Completion {
    pub name: String,
    pub insert: String,
}

#[derive(Clone, Debug)]
pub struct WasmCompletions {
    pub id: u64,
    pub plugin: String,
    pub rows: Vec<Completion>,
}

#[derive(Clone, Debug)]
pub enum LookError {
    NotOnThisPlatform,
    Failed(String),
}

#[derive(Clone, Debug)]
pub struct ThemeInfo {
    pub file: String,
    pub name: String,
    pub description: Option<String>,
    pub author: Option<String>,
}

#[derive(Clone, Debug)]
pub enum Look {
    ThemeFile(String),
    ThemeCss(String),
    Fonts { main: String, mono: String },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Picker {
    Emoji,
    Sticker,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gesture {
    Reply,
    Edit,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct TapModifiers {
    pub ctrl: bool,
    pub shift: bool,
}

#[derive(Clone, Copy, Debug)]
pub enum Face {
    Discord,
    System,
    Imported,
}

#[derive(Clone, Copy, Debug)]
pub enum Holding {
    StreamCodecs(u64),
    Tweak(u64),
    Hidden(u64),
}

#[derive(Clone, Debug, Default)]
pub struct Here {
    pub channel: Option<String>,
    pub guild: Option<String>,
    pub me: Option<String>,
}

pub enum Notice<'a> {
    UpdateAvailable(&'a Update),
    PluginsUpdated(&'a [String]),
}

#[derive(Clone, Copy, Debug)]
pub struct BannerPicture<'a> {
    pub url: &'a str,
    pub round: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandRefusal {
    NotOnThisPlatform,
    Taken,
}

#[derive(Clone, Debug)]
pub struct WasmCommand {
    pub id: u64,
    pub name: String,
    pub description: String,
    pub icon: Option<IconSpec>,
    pub plugin: String,
    pub parameters: Option<Vec<crate::arguments::Parameter>>,
    pub subcommands: Vec<crate::arguments::Subcommand>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommandOutcome {
    Nothing,
    Send(String),
}

pub trait Platform: Sync {
    fn send(&self, request: &Request) -> Result<Response, FetchError>;

    fn query(&self, database: &Path, sql: &str, args: &[String]) -> Result<Rows, StoreError>;

    fn discord(
        &self,
        method: &str,
        path: &str,
        headers: Vec<(String, String)>,
        body: Vec<u8>,
    ) -> Result<Response, DiscordError>;

    fn authorize(&self, request: &Authorization) -> Result<String, DiscordError>;

    fn mark_read(&self, _guilds: &[u64]) -> Result<(), DiscordError> {
        Err(DiscordError::NotOnThisPlatform)
    }

    fn set_game_activity(&self, _shown: bool) -> Result<(), DiscordError> {
        Err(DiscordError::NotOnThisPlatform)
    }

    fn show_activity(
        &self,
        _plugin: &str,
        _application: u64,
        _activity: &serde_json::Value,
    ) -> Result<(), PresenceRefusal> {
        Err(PresenceRefusal::NotOnThisPlatform)
    }

    fn clear_activity(&self, _plugin: &str) {}

    fn set_account_switch(&self, _key: &str, _on: bool) -> Result<(), DiscordError> {
        Err(DiscordError::NotOnThisPlatform)
    }

    fn voice(&self, _action: VoiceAction) -> Result<(), DiscordError> {
        Err(DiscordError::NotOnThisPlatform)
    }

    fn front_account(&self) -> FrontAccount {
        FrontAccount::Untracked
    }

    fn host(&self) -> (&'static str, &'static str) {
        (std::env::consts::OS, std::env::consts::ARCH)
    }

    fn init(&self, ctx: &Ctx<'_>) -> rquickjs::Result<()>;

    fn api<'js>(
        &self,
        ctx: &Ctx<'js>,
        plugin: &str,
        permissions: &Permissions,
        api: &Object<'js>,
        messages: &Object<'js>,
    ) -> rquickjs::Result<()>;

    fn console<'js>(&self, _ctx: &Ctx<'js>, _phoenix: &Object<'js>) -> rquickjs::Result<()> {
        Ok(())
    }

    fn unload(&self, ctx: &Ctx<'_>, plugin: &str);

    fn gateway(&self, _store: *mut std::ffi::c_void) {}

    fn deliver(&self, _event: &str, _data: &str, _expires: Instant) {}

    fn rewritten(&self, _original: String, _shown: String) {}

    fn before_plugins(&self, _home: &Path) {}

    fn started(&self, first_run: bool, plugins: &[String]);

    fn plugins_changed(&self) {}

    fn refresh(&self);

    fn logged(&self, _target: &str) {}

    fn toast(&self, message: &str);

    fn notify(&self, notice: Notice<'_>);

    fn banner(
        &self,
        _plugin: &str,
        _title: &str,
        _body: Option<&str>,
        _sticky: bool,
        _picture: Option<BannerPicture<'_>>,
    ) {
    }

    fn discord_build(&self) -> Option<DiscordBuild> {
        None
    }

    fn loader_updates(&self) -> LoaderUpdates {
        LoaderUpdates::ByHand
    }

    fn loader_update_hint(&self) -> &'static str {
        "restart Raven to update"
    }

    fn update_loader(&self, _slot: Slot, _version: &str, _update: &Update) {}

    fn route(&self, _request: &remote::Request) -> Option<remote::Reply> {
        None
    }

    fn routes(&self) -> &'static str {
        ""
    }

    fn about(&self) -> Vec<(&'static str, String)> {
        Vec::new()
    }

    fn mount_button(
        &self,
        _plugin: &str,
        _slot: MountSlot,
        _id: u64,
        _button: &ButtonSpec,
    ) -> Result<(), UiRefusal> {
        Err(UiRefusal::NotOnThisPlatform)
    }

    fn update_button(&self, _id: u64, _button: &ButtonSpec) {}

    fn unmount(&self, _id: u64) {}

    fn set_folder_icon(&self, _id: u64, _folder: u64, _url: &str) -> Result<(), UiRefusal> {
        Err(UiRefusal::NotOnThisPlatform)
    }

    fn add_shortcut(&self, _id: u64, _shortcut: ShortcutSpec) -> Result<(), UiRefusal> {
        Err(UiRefusal::NotOnThisPlatform)
    }

    fn remove_shortcut(&self, _id: u64) {}

    fn user_panels(&self) -> Result<(), UiRefusal> {
        Err(UiRefusal::NotOnThisPlatform)
    }

    fn show_user_panel(&self, _id: u64, _panel: Option<&PanelSpec>) {}

    fn remove_user_panel(&self, _id: u64) {}

    fn open_floating_panel(
        &self,
        _id: u64,
        _page: &PageSpec,
        _look: &FloatingPanelLook,
    ) -> Result<(), UiRefusal> {
        Err(UiRefusal::NotOnThisPlatform)
    }

    fn set_floating_panel(&self, _id: u64, _look: &FloatingPanelLook) -> Result<(), UiRefusal> {
        Err(UiRefusal::NotOnThisPlatform)
    }

    fn open_page(&self, _id: u64, _page: &PageSpec) -> Result<(), UiRefusal> {
        Err(UiRefusal::NotOnThisPlatform)
    }

    fn update_page(&self, _id: u64, _page: &PageSpec) {}

    fn close_page(&self, _id: u64) {}

    fn here(&self) -> Here {
        Here::default()
    }

    fn insert_composer(&self, _text: &str) -> Result<(), UiRefusal> {
        Err(UiRefusal::NotOnThisPlatform)
    }

    fn command_added(&self, _command: &WasmCommand) -> Result<(), CommandRefusal> {
        Err(CommandRefusal::NotOnThisPlatform)
    }

    fn command_removed(&self, _id: u64) {}

    fn copy(&self, _text: &str) -> Result<(), UiRefusal> {
        Err(UiRefusal::NotOnThisPlatform)
    }

    fn open_url(&self, _url: &str) -> Result<(), UiRefusal> {
        Err(UiRefusal::NotOnThisPlatform)
    }

    fn take(&self, _plugin: &str, _tweak: Tweak) -> Result<Holding, UiRefusal> {
        Err(UiRefusal::NotOnThisPlatform)
    }

    fn hide(&self, _plugin: &str, _id: &str) -> Result<Holding, UiRefusal> {
        Err(UiRefusal::NotOnThisPlatform)
    }

    fn let_go(&self, _holding: Holding) {}

    fn double_taps(&self, _on: bool) -> Result<(), UiRefusal> {
        Err(UiRefusal::NotOnThisPlatform)
    }

    fn voice_joins(&self, _on: bool) -> Result<(), UiRefusal> {
        Err(UiRefusal::NotOnThisPlatform)
    }

    fn pickers(&self, _picker: Picker, _on: bool) {}

    fn themes(&self) -> Result<Vec<ThemeInfo>, LookError> {
        Err(LookError::NotOnThisPlatform)
    }

    fn set_look(&self, _id: u64, _look: &Look) -> Result<(), LookError> {
        Err(LookError::NotOnThisPlatform)
    }

    fn drop_look(&self, _id: u64) {}

    fn open_themes_folder(&self) -> Result<(), LookError> {
        Err(LookError::NotOnThisPlatform)
    }

    fn font_families(&self) -> Result<Vec<String>, LookError> {
        Err(LookError::NotOnThisPlatform)
    }

    fn import_font(&self, _plugin: &str) -> Result<bool, LookError> {
        Err(LookError::NotOnThisPlatform)
    }

    fn set_face(&self, _plugin: &str, _face: Face) -> Result<(), LookError> {
        Err(LookError::NotOnThisPlatform)
    }

    fn restart(&self) -> Result<(), LookError> {
        Err(LookError::NotOnThisPlatform)
    }

    fn native_query(&self, _what: &str) -> Option<String> {
        None
    }

    fn drawn_message(&self, _id: u64) -> Option<Arc<str>> {
        None
    }

    fn request_frames(&self) {}

    fn animate_frames(&self, _on: bool) -> bool {
        false
    }

    fn present_again(&self, _pace_with_display: bool) {}

    fn backdrop_changed(&self) {}

    fn choose(
        &self,
        _title: Option<&str>,
        _message: Option<&str>,
        _options: &[ChoiceSpec],
    ) -> Result<Option<u32>, UiRefusal> {
        Err(UiRefusal::NotOnThisPlatform)
    }

    fn page_control(&self, _control: PageControl) -> Result<(), UiRefusal> {
        Err(UiRefusal::NotOnThisPlatform)
    }

    fn action_added(&self, _action: &WasmAction) -> Result<(), UiRefusal> {
        Err(UiRefusal::NotOnThisPlatform)
    }

    fn action_removed(&self, _action: &WasmAction) {}

    fn gif_action_added(&self, _action: &WasmGifAction) -> Result<(), UiRefusal> {
        Err(UiRefusal::NotOnThisPlatform)
    }

    fn gif_action_removed(&self, _action: &WasmGifAction) {}

    fn completions_added(&self, _completions: WasmCompletions) -> Result<(), UiRefusal> {
        Err(UiRefusal::NotOnThisPlatform)
    }

    fn completions_removed(&self, _id: u64) {}

    fn decorator_added(&self, _decorator: &WasmDecorator) {}

    fn decorator_removed(&self, _decorator: &WasmDecorator) {}

    fn tab_added(&self, _tab: &WasmTab) -> Result<(), UiRefusal> {
        Err(UiRefusal::NotOnThisPlatform)
    }

    fn tab_removed(&self, _tab: &WasmTab) {}

    fn show_tab(
        &self,
        _tab: &WasmTab,
        _user: u64,
        _id: u64,
        _page: &PageSpec,
    ) -> Result<(), UiRefusal> {
        Err(UiRefusal::NotOnThisPlatform)
    }

    fn redecorate(&self, _decorator: &WasmDecorator, _id: Option<u64>) {}
}

#[cfg(test)]
mod tests {
    use super::ShortcutSpec;

    #[test]
    fn a_shortcut_reads_back_what_its_label_says() {
        let spec = ShortcutSpec {
            key: "t".into(),
            ctrl: true,
            shift: true,
            alt: false,
        };
        let label = spec.label();
        assert!(label.ends_with("+Shift+T"), "{label}");
        assert_eq!(ShortcutSpec::parse(&label), Some(spec));
        assert_eq!(
            ShortcutSpec::parse("alt + PageDown").map(|spec| spec.key),
            Some("pagedown".into())
        );
        for refused in ["", "T", "Shift+T", "Ctrl+", "Ctrl+A+B", "Ctrl++"] {
            assert_eq!(ShortcutSpec::parse(refused), None, "{refused}");
        }
    }
}
