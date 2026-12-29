pub use raven_sdk_macros::{
   Choice,
   FromJson,
   Settings,
   Tag,
   ToJson,
   plugin,
};
#[doc(hidden)]
pub use talc;
#[doc(hidden)]
pub use wit_bindgen;

macro_rules! names {
   ($(#[$meta:meta])* $name:ident { $($(#[$doc:meta])* $variant:ident = $text:literal,)* }) => {
      $(#[$meta])*
      #[derive(Clone, Copy, Debug, PartialEq, Eq)]
      #[non_exhaustive]
      pub enum $name {
         $($(#[$doc])* $variant,)*
      }

      impl $name {
         #[must_use]
         pub const fn name(self) -> &'static str {
            match self {
               $(Self::$variant => $text,)*
            }
         }
      }

      impl std::str::FromStr for $name {
         type Err = ();

         fn from_str(name: &str) -> Result<Self, ()> {
            match name {
               $($text => Ok(Self::$variant),)*
               _ => Err(()),
            }
         }
      }
   };
}

names! {
   Event {
      Ready = "READY",
      ReadySupplemental = "READY_SUPPLEMENTAL",
      UserUpdate = "USER_UPDATE",
      UserSettingsProtoUpdate = "USER_SETTINGS_PROTO_UPDATE",
      PresenceUpdate = "PRESENCE_UPDATE",
      MessageCreate = "MESSAGE_CREATE",
      MessageUpdate = "MESSAGE_UPDATE",
      MessageDelete = "MESSAGE_DELETE",
      MessageDeleteBulk = "MESSAGE_DELETE_BULK",
      GuildCreate = "GUILD_CREATE",
      GuildDelete = "GUILD_DELETE",
      GuildMemberUpdate = "GUILD_MEMBER_UPDATE",
      GuildEmojisUpdate = "GUILD_EMOJIS_UPDATE",
      GuildStickersUpdate = "GUILD_STICKERS_UPDATE",
      ChannelCreate = "CHANNEL_CREATE",
      ChannelUpdate = "CHANNEL_UPDATE",
      ChannelDelete = "CHANNEL_DELETE",
      RelationshipAdd = "RELATIONSHIP_ADD",
      RelationshipUpdate = "RELATIONSHIP_UPDATE",
      RelationshipRemove = "RELATIONSHIP_REMOVE",
      TypingStart = "TYPING_START",
      VoiceStateUpdate = "VOICE_STATE_UPDATE",
      VoiceStateUpdateBatch = "VOICE_STATE_UPDATE_BATCH",
      PassiveUpdateV2 = "PASSIVE_UPDATE_V2",
      CallCreate = "CALL_CREATE",
      CallDelete = "CALL_DELETE",
   }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SendOp {
   Heartbeat,
   PresenceUpdate,
   VoiceStateUpdate,
   RequestGuildMembers,
}

impl SendOp {
   #[must_use]
   pub const fn op(self) -> u32 {
      match self {
         Self::Heartbeat => 1,
         Self::PresenceUpdate => 3,
         Self::VoiceStateUpdate => 4,
         Self::RequestGuildMembers => 8,
      }
   }
}

impl TryFrom<u32> for SendOp {
   type Error = u32;

   fn try_from(op: u32) -> Result<Self, u32> {
      match op {
         1 => Ok(Self::Heartbeat),
         3 => Ok(Self::PresenceUpdate),
         4 => Ok(Self::VoiceStateUpdate),
         8 => Ok(Self::RequestGuildMembers),
         other => Err(other),
      }
   }
}

names! {
   Tweak {
      HideFriendRequestCount = "hide-friend-request-count",
      HideMessageRequestCount = "hide-message-request-count",
      KeepDmCalls = "keep-dm-calls",
      NoAfkMove = "no-afk-move",
      SaveAvatars = "save-avatars",
      FavoriteMedia = "favorite-media",
      CollapseChannels = "collapse-channels",
      ExpandProfileRoles = "expand-profile-roles",
      StayAfterForward = "stay-after-forward",
      NoF1 = "no-f1",
      OpenUnloadedUsers = "open-unloaded-users",
      SuperReactions = "super-reactions",
      NoHaptics = "no-haptics",
      SpotifyKeepPlayingInVoice = "spotify-keep-playing-in-voice",
      SpotifyKeepActivityWhenIdle = "spotify-keep-activity-when-idle",
      SpotifyFreeListenAlong = "spotify-free-listen-along",
      UnlockStreamQuality = "unlock-stream-quality",
      WheelLineHeight = "wheel-line-height",
      NativeTitlebar = "native-titlebar",
      NoAnimationMessageFade = "no-animation-message-fade",
      CtrlEnterSend = "ctrl-enter-send",
      GifPaste = "gif-paste",
   }
}

#[must_use]
pub fn quick_reactions(count: u8) -> String {
   format!("quick-reactions-{count}")
}

#[must_use]
pub fn sound_volume(percent: u8) -> String {
   format!("sound-volume-{percent}")
}

#[must_use]
pub fn stream_codecs(video: &str, fallback: &str, audio: &str, force: bool) -> String {
   format!("stream-codecs:{video}:{fallback}:{audio}:{force}")
}

names! {
   Api {
      Messages = "messages",
      Message = "message",
      Search = "search",
      Pins = "pins",
      Attachments = "attachments",
      Typing = "typing",
      Profile = "profile",
      Badges = "badges",
      Relationships = "relationships",
      Reaction = "reaction",
   }
}

names! {
   Slot {
      ComposerActions = "composer-actions",
      AccountActions = "account-actions",
      HeaderActions = "header-actions",
      ServerList = "server-list",
      GifPicker = "gif-picker",
      SettingsPage = "settings-page",
   }
}

names! {
   Decoration {
      MessageContent = "message-content",
      MessageContentMarkup = "message-content-markup",
      MessageHeader = "message-header",
      MessageText = "message-text",
      MemberName = "member-name",
      AuthorName = "author-name",
      ChannelStart = "channel-start",
      ChannelEnd = "channel-end",
      ServerTooltip = "server-tooltip",
   }
}

names! {
   AccountSwitch {
      AlwaysDeliver = "ads.always_deliver",
      DarkSidebar = "appearance.dark_sidebar",
      DeveloperMode = "appearance.developer_mode",
      AllowVoiceRecording = "clips.allow_voice_recording",
      RtcPanelShowVoiceStates = "debug.rtc_panel_show_voice_states",
      ViewedTutorial = "inbox.viewed_tutorial",
      CustomStatusPushNotifications = "notifications.custom_status_push_notifications",
      EnableBurstReactionNotifications = "notifications.enable_burst_reaction_notifications",
      EnableFriendAnniversaryNotifications = "notifications.enable_friend_anniversary_notifications",
      EnableFriendGamingActivityNotifications = "notifications.enable_friend_gaming_activity_notifications",
      EnableFriendOnlineNotifications = "notifications.enable_friend_online_notifications",
      EnableProfileUpdatesNotifications = "notifications.enable_profile_updates_notifications",
      EnableScreenDowntimeScheduleNotifications = "notifications.enable_screen_downtime_schedule_notifications",
      EnableSummaryReminderNotifications = "notifications.enable_summary_reminder_notifications",
      EnableUpcomingServerEventNotifications = "notifications.enable_upcoming_server_event_notifications",
      EnableVoiceActivityNotifications = "notifications.enable_voice_activity_notifications",
      NotifyFriendsOnComeOnline = "notifications.notify_friends_on_come_online",
      NotifyFriendsOnCustomStatusUpdate = "notifications.notify_friends_on_custom_status_update",
      NotifyFriendsOnGoLive = "notifications.notify_friends_on_go_live",
      NotifyFriendsOnProfileUpdate = "notifications.notify_friends_on_profile_update",
      NotifyServerMembersOnGoLive = "notifications.notify_server_members_on_go_live",
      AllowActivityPartyPrivacyFriends = "privacy.allow_activity_party_privacy_friends",
      AllowActivityPartyPrivacyVoiceChannel = "privacy.allow_activity_party_privacy_voice_channel",
      DetectPlatformAccounts = "privacy.detect_platform_accounts",
      FamilyCenterEnabledV2 = "privacy.family_center_enabled_v2",
      ShowCurrentGame = "status.show_current_game",
      AnimateEmoji = "text_and_images.animate_emoji",
      ConvertEmoticons = "text_and_images.convert_emoticons",
      DisplayCompactAvatars = "text_and_images.display_compact_avatars",
      EnableTtsCommand = "text_and_images.enable_tts_command",
      GifAutoPlay = "text_and_images.gif_auto_play",
      IncludeGameMentionsInAutocomplete = "text_and_images.include_game_mentions_in_autocomplete",
      IncludeStickersInAutocomplete = "text_and_images.include_stickers_in_autocomplete",
      InlineAttachmentMedia = "text_and_images.inline_attachment_media",
      InlineEmbedMedia = "text_and_images.inline_embed_media",
      IsCrossDmSearchEnabled = "text_and_images.is_cross_dm_search_enabled",
      MessageDisplayCompact = "text_and_images.message_display_compact",
      RenderEmbeds = "text_and_images.render_embeds",
      RenderReactions = "text_and_images.render_reactions",
      ShowCommandSuggestions = "text_and_images.show_command_suggestions",
      UseLegacyChatInput = "text_and_images.use_legacy_chat_input",
      UseRichChatInput = "text_and_images.use_rich_chat_input",
      UseThreadSidebar = "text_and_images.use_thread_sidebar",
      ViewImageDescriptions = "text_and_images.view_image_descriptions",
      AlwaysPreviewVideo = "voice_and_video.always_preview_video",
      DisableStreamPreviews = "voice_and_video.disable_stream_previews",
      NativePhoneIntegrationEnabled = "voice_and_video.native_phone_integration_enabled",
      StreamNotificationsEnabled = "voice_and_video.stream_notifications_enabled",
   }
}

pub const USER_SETTINGS: &str = "SELECT v FROM user_settings_proto WHERE k = 'settings.preloaded'";

pub struct UserSettings<'a>(&'a [u8]);

impl<'a> UserSettings<'a> {
   #[must_use]
   pub const fn new(proto: &'a [u8]) -> Self {
      Self(proto)
   }

   #[must_use]
   pub fn locale(&self) -> Option<&'a str> {
      let value = message(self.0, 12).and_then(|localization| message(localization, 1))?;
      str::from_utf8(message(value, 1)?).ok()
   }

   #[must_use]
   pub fn shows_current_game(&self) -> Option<bool> {
      let value = message(self.0, 11).and_then(|status| message(status, 3))?;
      Some(
         fields(value)
            .any(|(number, field)| number == 1 && matches!(field, Field::Varint(on) if on != 0)),
      )
   }
}

enum Field<'a> {
   Varint(u64),
   Bytes(&'a [u8]),
   Fixed,
}

fn message(proto: &[u8], number: u64) -> Option<&[u8]> {
   fields(proto)
      .filter_map(|(at, field)| {
         match field {
            Field::Bytes(bytes) if at == number => Some(bytes),
            _ => None,
         }
      })
      .last()
}

fn fields(mut proto: &[u8]) -> impl Iterator<Item = (u64, Field<'_>)> {
   std::iter::from_fn(move || {
      let key = varint(&mut proto)?;
      let field = match key & 7 {
         0 => Field::Varint(varint(&mut proto)?),
         1 | 5 => {
            let width = if key & 7 == 1 { 8 } else { 4 };
            proto = proto.get(width..)?;
            Field::Fixed
         },
         2 => {
            let len = usize::try_from(varint(&mut proto)?).ok()?;
            let (bytes, rest) = proto.split_at_checked(len)?;
            proto = rest;
            Field::Bytes(bytes)
         },
         _ => return None,
      };
      Some((key >> 3, field))
   })
}

fn varint(proto: &mut &[u8]) -> Option<u64> {
   let mut value = 0u64;
   for shift in (0..64).step_by(7) {
      let (&byte, rest) = proto.split_first()?;
      *proto = rest;
      value |= u64::from(byte & 0x7F) << shift;
      if byte < 0x80 {
         return Some(value);
      }
   }
   None
}
