"""Generate Raven's behavior-only feature matrix from a read-only Vencord checkout.

The script reads plugin directory names only. It never copies or imports source
files. Use: python tools/generate_feature_matrix.py work/references/vencord/src/plugins
"""

from __future__ import annotations

import json
import sys
from pathlib import Path


GROUPS = {
    "Appearance": set("""alwaysAnimate alwaysExpandRoles betterFolders betterRoleContext
    betterRoleDot clientTheme colorSighted decor editUsers fakeProfileThemes
    fixCodeblockGap fixImagesQuality imageFilename imageLink imageZoom ircColors
    loadingQuotes noMosaic noProfileThemes plainFolderIcon roleColorEverywhere
    showAllMessageButtons showMeYourName themeAttributes typingIndicator
    typingTweaks unlockedAvatarZoom usrbg viewIcons""".split()),
    "Messages": set("""addAttachments clearURLs customCommands friendInvites copyFileContents
    hideAttachments messageClickActions messageLatency messageLinkEmbeds
    messageLogger noBlockedMessages noMaskedUrlPaste noReplyMention noUnblockToJump
    previewMessage quickMention quickReply readAllNotificationsButton replyTimestamp
    sendTimestamps silentMessageToggle silentTyping textReplace unindent validReply
    validUser viewRaw whoReacted""".split()),
    "Media": set("""betterGifAltText betterGifPicker directFileDownload.desktop
    gifPaste gifProviderSwitcher greetStickerPicker pictureInPicture
    reverseImageSearch stickerPaste voiceDownload voiceMessages""".split()),
    "Voice": set("""callTimer disableCallIdle notificationVolume secretRingTone
    streamerModeOnStream vcDoubleClick vcNarrator volumeBooster""".split()),
    "Servers and users": set("""accountPanelServerProfile betterSessions forceOwnerCrown
    implicitRelationships memberCount mutualGroupDMs permissionsViewer pinDms
    platformIndicators relationshipNotifier reviewDB serverInfo serverListIndicators
    showConnections showHiddenChannels showHiddenThings showTimeoutDuration
    sortFriendRequests userMessagesPronouns userVoiceShow""".split()),
    "Privacy and controls": set("""alwaysTrust anonymiseFileNames blurNsfw customIdle fakeNitro
    iLoveSpam noPendingCount noSystemBadge.discordDesktop noTrack noTypingAnimation
    onePingPerDM pauseInvitesForever revealAllSpoilers spotifyCrack""".split()),
    "Developer tools": set("""consoleJanitor consoleShortcuts crashHandler
    devCompanion.dev experiments f8break noDevtoolsWarning reactErrorDecoder
    startupTimings""".split()),
    "Integrations": set("""arRPC.web autoDndWhilePlaying.discordDesktop customRPC dearrow
    ignoreActivities musicRichPresence openInApp replaceGoogleSearch spotifyControls
    spotifyShareCommands translate xsOverlay betterYoutubeEmbeds.desktop""".split()),
}

REVIEW = {
    "alwaysTrust",
    "betterYoutubeEmbeds.desktop",
    "fakeNitro",
    "fakeProfileThemes",
    "spotifyCrack",
    "noDevtoolsWarning",
    "permissionFreeWill",
    "showHiddenChannels",
    "showHiddenThings",
    "iLoveSpam",
    "friendInvites",
    "experiments",
    "crashHandler",
    "messageLogger",
    "accountPanelServerProfile",
    "betterSessions",
    "permissionsViewer",
    "relationshipNotifier",
    "showTimeoutDuration",
    "imageZoom",
    "pictureInPicture",
    "voiceDownload",
    "openInApp",
    "gifPaste",
    "stickerPaste",
    "gifProviderSwitcher",
}

REVIEW_NOTES = {
    "alwaysTrust": "Suppresses link safety prompts; needs a separate safety review.",
    "betterYoutubeEmbeds.desktop": "May bypass publisher or platform playback restrictions; review before considering.",
    "fakeNitro": "Cannot grant server-side entitlements; do not claim paid features work.",
    "fakeProfileThemes": "Relies on deceptive profile encoding; review before considering.",
    "spotifyCrack": "May bypass Spotify or Discord product limits; review before considering.",
    "noDevtoolsWarning": "Changes security warnings and can expose sensitive account data; do not implement casually.",
    "permissionFreeWill": "Attempts to remove client restrictions around permission changes; review before considering.",
    "showHiddenChannels": "Must not expose content the account cannot access.",
    "showHiddenThings": "Must not expose moderator-only or permission-restricted data.",
    "iLoveSpam": "Changes spam filtering behavior; review user safety and abuse implications.",
    "friendInvites": "Creates account/server invite resources; require explicit user action and limits.",
    "experiments": "Exposes experimental features; assess account and client stability risks.",
    "crashHandler": "Vencord's crash handling is tied to Electron; assess a Phoenix-specific recovery API first.",
    "accountPanelServerProfile": "The host API does not expose the current server context for the account panel.",
    "betterSessions": "Session metadata is sensitive; review a Phoenix-native, user-controlled session API before implementation.",
    "permissionsViewer": "Requires an accurate, build-supported model of visible guild roles and channel overwrites; do not infer permissions from partial data.",
    "relationshipNotifier": "The host API does not currently expose reliable relationship add/remove events.",
    "showTimeoutDuration": "Requires reliable guild member timeout state and a context-aware location for the indicator.",
    "imageZoom": "Requires reliable pointer and gesture hooks on Phoenix media views; the public plugin API has no stable media viewer target.",
    "pictureInPicture": "Requires a Phoenix native window or system picture-in-picture API that the public plugin surface does not expose.",
    "voiceDownload": "The host API does not provide a file-save interface for binary voice attachments.",
    "openInApp": "Phoenix's link opener accepts only HTTP(S) and Discord links; it does not expose app-specific URI schemes.",
    "gifPaste": "Phoenix's GIF picker selection and composer insertion hooks are not exposed by the current host API.",
    "stickerPaste": "The host reports sticker picks, but does not expose a composer link insertion API equivalent to this feature.",
    "gifProviderSwitcher": "Phoenix does not expose the GIF provider picker or provider configuration through its plugin API.",
}

CORE_FEATURES = [
    ("ravenPrivacyBaseline", "Privacy and controls", "In progress", "Raven-owned logic draft; waiting for Raven's native plugin API and UI integration."),
    ("settings", "Utilities", "Planned", "Raven settings surface and feature manager."),
    ("concatenatedComponentExtractor", "Developer tools", "Review", "Vencord bundler-specific; likely no direct Phoenix equivalent."),
    ("fixDiscordCss", "Performance", "Review", "Electron CSS optimization; assess Phoenix-specific rendering needs instead."),
    ("supportHelper", "Utilities", "Planned", "Raven support and diagnostics flow; never include secrets in reports."),
    ("vesktopPatches", "Platform-specific", "Review", "Vesktop-only behavior; not a Phoenix target."),
]

IMPLEMENTATION_STATUS = {
    "clearURLs": ("In progress", "Raven-owned logic draft; waiting for Raven's native plugin API and UI integration."),
    "textReplace": ("In progress", "Raven-owned logic draft; waiting for Raven's native plugin API and UI integration."),
    "unindent": ("In progress", "Raven-owned logic draft; waiting for Raven's native plugin API and UI integration."),
    "viewRaw": ("In progress", "Raven-owned logic draft; waiting for Raven's native plugin API and UI integration."),
    "copyUserURLs": ("In progress", "Raven-owned logic draft; waiting for Raven's native plugin API and UI integration."),
    "noTrack": ("In progress", "Raven-owned logic draft; waiting for Raven's native plugin API and UI integration."),
    "noReplyMention": ("In progress", "Raven-owned logic draft; waiting for Raven's native plugin API and UI integration."),
    "disableCallIdle": ("In progress", "Raven-owned logic draft; waiting for Raven's native plugin API and UI integration."),
    "noPendingCount": ("In progress", "Raven-owned logic draft; waiting for Raven's native plugin API and UI integration."),
    "clientTheme": ("In progress", "Raven-owned logic draft; waiting for Raven's native plugin API and UI integration."),
    "serverInfo": ("In progress", "Raven-owned logic draft; waiting for Raven's native plugin API and UI integration."),
    "replyTimestamp": ("In progress", "Raven-owned logic draft; waiting for Raven's native plugin API and UI integration."),
    "customCommands": ("In progress", "Raven-owned logic draft; waiting for Raven's native plugin API and UI integration."),
    "copyFileContents": ("In progress", "Raven-owned logic draft; waiting for Raven's native plugin API and UI integration."),
    "messageLogger": ("In progress", "Raven-owned logic draft; waiting for Raven's native plugin API and UI integration."),
    "messageClickActions": ("In progress", "Raven-owned logic draft; waiting for Raven's native plugin API and UI integration."),
    "messageLinkEmbeds": ("In progress", "Raven-owned logic draft; waiting for Raven's native plugin API and UI integration."),
    "silentMessageToggle": ("In progress", "Raven-owned logic draft; waiting for Raven's native plugin API and UI integration."),
    "showConnections": ("In progress", "Raven-owned logic draft; waiting for Raven's native plugin API and UI integration."),
    "userMessagesPronouns": ("In progress", "Raven-owned logic draft; waiting for Raven's native plugin API and UI integration."),
    "sendTimestamps": ("In progress", "Raven-owned logic draft; waiting for Raven's native plugin API and UI integration."),
    "memberCount": ("In progress", "Raven-owned logic draft; waiting for Raven's native plugin API and UI integration."),
    "userVoiceShow": ("In progress", "Raven-owned logic draft; waiting for Raven's native plugin API and UI integration."),
    "platformIndicators": ("In progress", "Raven-owned logic draft; waiting for Raven's native plugin API and UI integration."),
    "callTimer": ("In progress", "Raven-owned logic draft; waiting for Raven's native plugin API and UI integration."),
    "silentTyping": ("In progress", "Raven-owned logic draft; waiting for Raven's native plugin API and UI integration."),
    "mutualGroupDMs": ("In progress", "Raven-owned logic draft; waiting for Raven's native plugin API and UI integration."),
    "validReply": ("In progress", "Raven-owned logic draft; waiting for Raven's native plugin API and UI integration."),
    "noBlockedMessages": ("In progress", "Raven-owned logic draft; waiting for Raven's native plugin API and UI integration."),
    "anonymiseFileNames": ("In progress", "Raven-owned logic draft; waiting for Raven's native plugin API and UI integration."),
    "messageLatency": ("In progress", "Raven-owned logic draft; waiting for Raven's native plugin API and UI integration."),
    "reverseImageSearch": ("In progress", "Raven-owned logic draft; waiting for Raven's native plugin API and UI integration."),
    "copyEmojiMarkdown": ("In progress", "Raven-owned logic draft; waiting for Raven's native plugin API and UI integration."),
    "customIdle": ("In progress", "Raven-owned logic draft; waiting for Raven's native plugin API and UI integration."),
    "imageFilename": ("In progress", "Raven-owned logic draft; waiting for Raven's native plugin API and UI integration."),
    "quickMention": ("In progress", "Raven-owned logic draft; waiting for Raven's native plugin API and UI integration."),
    "ravenPrivacyBaseline": ("In progress", "Raven-owned logic draft; waiting for Raven's native plugin API and UI integration."),
}


def main() -> int:
    if len(sys.argv) != 2:
        print(__doc__)
        return 2
    plugin_root = Path(sys.argv[1])
    if not plugin_root.is_dir():
        raise SystemExit(f"Plugin directory not found: {plugin_root}")

    rows: list[tuple[str, str, str, str]] = []
    for plugin in sorted(p.name for p in plugin_root.iterdir() if p.is_dir() and not p.name.startswith("_")):
        area = next((name for name, values in GROUPS.items() if plugin in values), "Utilities")
        status, notes = "Planned", ""
        if plugin.endswith((".web", ".browser", ".desktop", ".discordDesktop")):
            area, status = "Platform-specific", "Review"
            notes = "Evaluate a Phoenix equivalent; original behavior is platform-specific."
        if plugin in REVIEW:
            status = "Review"
            notes = REVIEW_NOTES.get(plugin, "Review privacy, policy, server-side limits, and user safety before considering.")
        if plugin in IMPLEMENTATION_STATUS:
            status, notes = IMPLEMENTATION_STATUS[plugin]
        rows.append((plugin, area, status, notes))

    for name, area, status, notes in CORE_FEATURES:
        status, notes = IMPLEMENTATION_STATUS.get(name, (status, notes))
        rows.append((name, area, status, notes))
    rows.sort(key=lambda row: row[0].casefold())

    lines = [
        "# Feature parity tracker",
        "",
        "This 174-entry inventory reconciles Vencord's public plugin catalog with its source directory, reviewed 2026-12-15. Plugin IDs are reference labels only. Raven implementations, settings, UI, and code must be Raven-owned. No Vencord source files are included in this repository. Six core/source-only or platform-specific entries supplement the 168 plugin folders.",
        "",
        "Status: `Planned` = not implemented; `Review` = determine Phoenix applicability/eligibility; `In progress`; `Partial`; `Available`; `Unsupported`. Electron- or browser-only behavior is not assumed to map directly to Phoenix.",
        "",
        "| Reference feature | Raven area | Status | Notes |",
        "|---|---|---|---|",
    ]
    lines.extend(f"| `{name}` | {area} | {status} | {notes} |" for name, area, status, notes in rows)
    lines.extend(
        [
            "",
            "## Client-level experience",
            "",
            "| Vencord experience | Raven status | Notes |",
            "|---|---|---|",
            "| Settings surface and plugin manager | Planned | Phoenix-native Raven settings UI and per-feature settings. |",
            "| Themes and custom appearance | Planned | Needs Phoenix-native theme support; Electron CSS selectors are not portable. |",
            "| Backup and restore | Planned | Local export/import of Raven settings and enabled features. |",
            "| Optional settings sync | Review | Requires a privacy-preserving design and an explicit remote service choice. |",
            "| Installer, updater, rollback | Planned | Must keep an unmodified Phoenix launch path and verify downloaded artifacts. |",
            "| Privacy controls and no telemetry | Planned | Raven itself should not collect analytics; client telemetry behavior needs build-specific review. |",
            "| Support across client release channels | Planned | Publish an explicit Phoenix build/channel matrix and fail closed on unknown builds. |",
            "| Browser extension/UserScript mode | Review | Phoenix is native; a browser target only applies if a relevant web client remains in scope. |",
            "",
        ]
    )
    markdown_path = Path("docs/feature-parity.md")
    markdown_path.write_bytes(("\n".join(lines) + "\n").encode("utf-8"))

    json_path = Path("docs/feature-parity.json")
    machine_readable = {
        "schemaVersion": 1,
        "reviewedAt": "2026-12-15",
        "source": "Vencord public plugin directory names and Raven-reviewed behavior notes",
        "features": [
            {"id": name, "area": area, "status": status, "notes": notes}
            for name, area, status, notes in rows
        ],
    }
    json_path.write_bytes((json.dumps(machine_readable, indent=2) + "\n").encode("utf-8"))
    print(f"Wrote {len(rows)} feature rows to {markdown_path} and {json_path}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
