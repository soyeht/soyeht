# Changelog

All notable changes to Soyeht are written here, for the person who uses it. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the version is the one in
`contracts/release.json` ([ADR 0115](docs/adr/0115-one-product-version.md)).

A release's section is drafted from the pull requests merged since the last tag
(`uv run python scripts/changelog.py draft`), edited by a person, and becomes the text of the
GitHub release that the update notice links to (`docs/release.md`). Entries that wait for the next
release go under Unreleased, in the categories Added, Changed, Deprecated, Removed, Fixed and
Security.

## [Unreleased]

### Added

- A workspace can be a project with no folder of your own: Soyeht makes an empty one under its data
  folder, named from the project's name. Giving a workspace an avatar now starts the avatar's pane as
  the workspace's chief agent, with the avatar's name and the persona you wrote. The persona reaches
  the harness as its system prompt where the harness takes one, and as a block ahead of the first message of the
  conversation where it does not. Soyeht writes nothing in your folder for it.

- The Android app can read the pen's handwriting in the message field on devices below Android 14, with Google's ML
  Kit. It is off until you turn on "Handwriting on this device" in Settings. Turning it on starts ML Kit, which sends
  diagnostics and usage metrics to Google (`PRIVACY.md` lists them); what you write is not among the data Google lists.
  The Android app contains proprietary runtime libraries from Google (ML Kit and Google Play services), under Google's
  terms and not open source, and are listed in `THIRD-PARTY-NOTICES.txt`.

- An agent can show a file of the project as a page in a web pane: `web_open` takes `path`, the file is served
  read-only to the pane on the loopback interface, and the page reloads when a file it loaded changes. The page's
  script can read every file below the file's folder that has no part starting with a dot (a file at the project
  root exposes the whole project to it). It runs sandboxed, with no cookies and no storage, can fetch nothing but
  those files (WebRTC and DNS lookups are not covered), and the pane cannot navigate away from it. The page is served again when the engine restarts.

### Fixed

- A Codex pane answers with the default model of your own Codex configuration. The adapter it runs carried a Codex
  command line too old for the current models, so the first reply was a "model not supported" error. The adapter
  is now version 2.6.0, installed from the same kind of lockfile; a pane opened before the update moves to it
  the next time Soyeht starts it. The adapter no longer asks the model for a suggested next message after every turn.

- Typing in a terminal from a paired iPhone, iPad or Android device shows each character sooner. The echo of a key
  used to wait until the device acknowledged the answer before it, tens of milliseconds on every key.

- An iPhone or iPad whose access was revoked on the computer says so on the pane it has open too, with "Forget this
  computer" under it. The pane used to say "Updating screen" until you left it. The iPhone, iPad and Android apps now use the
  same words for it.

- A device that holds too many connections to the computer is no longer treated as removed: it says so and keeps trying,
  and does not have to be paired again. Both the computer and the device need this version.

### Removed

- `soyeht device pair-start` is gone. A pairing is started and approved only in the Soyeht app.

### Security

- Pairing a device no longer sends the one-time code to the address the device dials before that address
  has proved it is your computer. Update both the computer and the device to get this.

- On macOS, only the signed Soyeht app can start a pairing, approve one or revoke a device. On Linux, a
  pairing is approved with the six-digit code that the new device shows. On Windows, a device cannot be
  paired yet. On macOS, a shell, a script or a terminal can no longer open a
  pairing window and make an approval prompt appear in the app with a device name of its own.

## [0.1.0] - 2026-11-04

The first public release.

Push notifications are not part of this release. The iPhone and iPad app does not ask for
notification permission, and your computer sends nothing to Apple's push service. The Mac, Windows
and Linux apps still raise a system notification on your computer when an agent needs you. Push
comes back in a later release.

### Added

- Soyeht for the Mac, for Windows and Linux, and for the iPhone and iPad. The phone and the tablet
  connect to your Mac and work with the same terminals, agents and documents.
- Agent panes, terminals, a code editor, texts, screenplays, presentations and web panes in one
  workspace. Windows and Linux have the same panes, including web panes (on WebView2 and on the
  system's web view), and keep the theme you chose.
- Terminals and agents keep running when you close the window: the engine and the supervisor that
  hold them start at login, and a supervisor that was lost is started again.
- An agent pane runs the version of the agent's command line that you have installed.
- A Copy button on the code blocks of an agent reply.
- The terminal on the iPhone and iPad takes handwriting from Apple Pencil, and the pane board keeps
  its arrangement when the keyboard opens.
- Usage rings for the coding agents you use, including one more provider, shown beside the pane.
- A notice when a newer Soyeht is published. Once a day the app asks GitHub for a signed manifest;
  the request carries no version, system or identifier, you can turn it off in Preferences, and
  nothing is installed without you.
- A notarized disk image for the Mac, a `.deb` and an AppImage for Linux, and a per-user installer for
  Windows. The Mac app starts its own engine from the bundle.
- `soyeht uninstall`, which also ends the engine and the supervisor that the window started, and
  `soyeht diagnostics`; the Mac, Windows and Linux apps can copy a diagnostics report with the
  private details removed.
- A local crash report when the engine, the supervisor or a window fails, and a message that Soyeht
  closed unexpectedly. Reports stay on your machine until you choose to send one.
- Soyeht asks before it closes a workspace, a terminal or an agent pane.

### Security

- Pairing is approved only in the signed Mac app, never from a paired device or a shell, and a tapped
  pairing link asks before it pairs and names the Mac it would replace.
- A paired iPhone or iPad now checks that the server it connects to is your Mac. The Mac signs each
  connection with a key that the pairing code carries. **Every iPhone and iPad paired before this
  version must be paired again**, and the Mac must be updated before the phone is: a phone that finds
  an older Mac says to update it, and one paired before says to pair again.
- The supervisor's socket checks the user on the other end, and a private directory counts as private only
  when you own it. A web page can no longer open a WebSocket to the engine.
