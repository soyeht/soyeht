# Contract 25 · Safe defaults on screen

Status: v1. Decision: ADR 0186. Code: `SafeDefaultsPresentation` (the Mac, `apps/shared`) and
the Windows and Linux app (`soyeht_client::safe_defaults`, in its own pull request). Rules: `contracts/vectors/safe-defaults.json`.
Texts: `permission*`, `projectTrust*` and `privacy*` of `x-clientPolicy.texts` in `contracts/protocol.json`.

Soyeht's defaults are safer than those of the tools it runs: an agent asks before it acts, an unknown folder's
language servers run with code execution off (contract 18), and nothing is sent anywhere by default. A default nobody can see is not a promise a person can
check, so each client says it where the person already looks. Nothing here adds a behaviour or a method; it
shows what the engine already does.

## 1. The permission chip

Each agent pane's header shows the permission mode of the agent: the harness's own name for the mode
(Soyeht maps no harness mode to a vocabulary of its own), and a shield.

- The title is the confirmed mode, or the requested one while the harness has not confirmed the change (the
  chip then shows a progress mark and waits). A confirmed value the harness did not announce is shown as it
  came.
- A mode the harness announces with kind `full_access` is drawn in the warning role once it is confirmed, with
  the open-shield glyph, and the chip's help says "Full access: the agent runs every action without asking."
  A request for full access is not flagged until the harness confirms it.
- The chip opens the same menu as the composer's chip. It is absent when the agent announced no permission selector, or one that names no current mode (the header then reserves no room for it).
- The header keeps room for it (`paneLayout.headerModeChipWidth`) before it folds the actions into a menu:
  what an agent may do without asking is never the first thing to disappear.

## 2. The trust chip

The top bar of the workspace on screen shows whether its folder is trusted (contract 18): "Restricted" for an
`undecided` or a `restricted` folder (an undecided folder runs as a restricted one) and "Trusted" for a trusted
one. It shows nothing while the engine has said nothing. Its help repeats what the state means
(`projectTrustRestrictedNote`, `projectTrustTrustedNote`), and a click opens the question again, where the
answer can be changed, whichever state the chip shows. The chip is drawn in the secondary role in both states and a glyph
that differs by state (a check mark for trusted): a restricted folder is the safe default, so
it is not drawn as a warning.

## 3. The Privacy page

Preferences has a "Privacy" page of short, plain sentences, the same on every client
(`SafeDefaultsPresentation.privacy`): no telemetry, what stays on this computer, who may connect, the
network calls the app makes, where crash reports go, the licence, the platforms and a pointer to the full
policy (`PRIVACY.md`). Each sentence is a text of the policy; a client adds none of its own.

A sentence is written only after the code was read. The evidence, with the file that proves each claim:

| Claim | Evidence |
| --- | --- |
| No telemetry, no account, no analytics | No analytics or crash-reporting library is in `engine/Cargo.lock`, `apps/desktop/Cargo.lock` or the `Package.resolved` of `apps/shared`, `apps/dictation`, the Mac and the iPhone projects (searched for the common names). The hosts the engine and the desktop client name in production code are the ones listed below and no host of Soyeht's. `PRIVACY.md` states the same and every change that sends data must change it in the same pull request. |
| Data stays on this computer | The engine's store and logs live in the profile's data directory (`soyeht_platform::dirs`); the log records event names and failure kinds, never message text (ADR 0088). Each app keeps its own preferences on this computer (the Mac in `UserDefaults`). |
| By default the engine accepts only this computer and the person's Tailscale network | `engine/soyeht-engine/src/launch.rs` starts `127.0.0.1` plus tailnet listeners; `network.rs` keeps a tailnet listener only for an address `permitted_address` allows (loopback and the Tailscale ranges), and its test `listener_refuses_public_lan_and_wildcard_addresses` refuses LAN, public and wildcard addresses. No program that starts the engine (the service, the window's autostart) passes `--listen`; that flag is for tests and development. |
| Update check: once a day (an hour after one that failed), a plain GET, no identifier, can be turned off | `contracts/update.json` (`check.intervalSeconds` 86,400); the Mac fetch (`fetchManifest`, an ephemeral session with one `User-Agent`) and the Windows and Linux fetch (`curl_arguments`: `--disable`, HTTPS only, one `--user-agent`, no body) send nothing else; the toggle is `UpdateChecker.enabled` and `Updates::set_enabled`. |
| Models download only after Install | The dictation engines' `install` runs from `DictationEngineStore.install(engineID:)`, called by the Install button of `DictationPreferencesView`; the voice models and runtime of the Windows and Linux app run from `VoiceModels::install` and `install_runtime`, called by the Install buttons of Preferences. The face models of the avatar come only after the person asks, from the Install button of the avatar settings or `soyeht avatar models install`. |
| Usage meters ask each provider with the agent's own sign-in, and on macOS may fall back to the browser's | `engine/soyeht-engine/src/usage/host.rs` reads the login the agent keeps on this computer and calls the usage endpoints listed in `PRIVACY.md` (the providers' own hosts), through `soyeht_process::curl`; nothing goes to a host of Soyeht's. On macOS `browser_cookies` (`usage/host.rs`) also reads the browser's cookie stores: `soyeht-usage/src/sources/claude/web.rs` sends the claude.ai `sessionKey` cookie to claude.ai and `sources/cursor.rs` the cursor.com one to cursor.com, as the third (Claude) and second (Cursor) source of contract 10, section 3. |
| Built-in agents fetch their adapter package when first started, with no Install press | `engine/soyeht-engine/src/agents/adapter_install.rs` runs `npm ci` from the engine's own lockfile with scripts off, and `agents/registry.rs` (`valid_builtin_runner`) accepts a pinned `npx --yes <package>@<version>` or `uvx <package>` launch for the others; the package comes from the public registry. `PRIVACY.md`, "The agents you run". |
| Dictation and voice use Apple's speech recognition (Mac, iPhone, iPad); on Windows and Linux voice runs on the installed Whisper model or a provider the person adds | `AppleSpeechRecognizer.swift` asks for on-device recognition when `supportsOnDeviceRecognition` is true; for a language with no on-device model Apple's service may process the audio (`PRIVACY.md`, "Dictation"). The Windows and Linux app has no dictation (its composer says so) and has no Apple speech; its voice is described in `PRIVACY.md`, "The voice conversation on Windows and Linux". |
| Agents talk to their own providers; Soyeht does not relay them | An agent is a process the engine starts on this computer (`soyeht-acp` adapts it over local pipes); the engine keeps the transcript in its store, and its only requests to a provider's host are the usage reads above. |
| A cloud speech or image provider exists only if the person adds one | No provider is built in (`PRIVACY.md`, "A speech provider you add" and "An image provider you add"); the key is kept on the computer that calls it and sent to that provider's address only. |
| Web panes load the pages the person opens | The web pane is the system web view loading the page the person or an agent asked to open (contract 11). |
| Crash reports stay on this computer | `soyeht_platform::crash` writes a file and has no network code; the person copies a report by hand (contract 16, ADR 0127). |
| Licence | `LICENSE` is the Apache License 2.0, and both Cargo workspaces declare `Apache-2.0`. |
| Platforms | `docs/platforms.md`: the Mac and the iPhone and iPad app, the Windows and Linux app; the phone app drives a computer that runs Soyeht (ADR 0078). |

The page is about the Mac, Windows and Linux apps. The Android app's handwriting library is the one exception
`PRIVACY.md` lists, and the Android app is not published.

## 4. What this contract does not do

It adds no setting and no wire value. It does not map a harness's modes to a Soyeht vocabulary, and it does not
turn a restricted folder into a trusted one: the only way to trust a folder stays the person's answer to the
question of contract 18.
