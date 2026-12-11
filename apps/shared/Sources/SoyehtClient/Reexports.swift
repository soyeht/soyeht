// The avatar, the voice, the palettes and the watch relay's rules live in targets of their own so that
// a watch app can link them without the terminal, the speech framework or the views (AGENTS.md,
// layer 5). A caller of this library keeps importing `SoyehtClient` only.
@_exported import SoyehtAvatar
@_exported import SoyehtTheme
@_exported import SoyehtVoice
@_exported import SoyehtWatchRelay
