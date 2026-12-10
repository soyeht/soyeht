// The avatar and the voice rules live in targets of their own so that a watch app can link them
// without the terminal, the speech framework or the views (AGENTS.md, layer 5). A caller of this
// library keeps importing `SoyehtClient` only.
@_exported import SoyehtAvatar
@_exported import SoyehtVoice
// The phone and the watch speak the watch relay's rules (contract 21) from the same target.
@_exported import SoyehtWatchRelay
