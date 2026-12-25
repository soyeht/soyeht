# Rules for agents working in this repository

These rules are enforced by the merge gate where a check exists. Where the gate
cannot see a rule yet, the rule still applies. If code and this file disagree,
fix one of them in the same PR.

## Architecture layers

Each layer depends only on the layers listed above it.

1. `contracts/`: `protocol.json` (wire methods, events, limits, the clients' shared policy,
   error codes),
   `profiles.json` (installed profile values), `release.json` (the product version),
   `update.json` (the update manifest's address, public keys, limits and wording, ADR 0122) and
   `design-tokens.json` (palettes, radii, spacing, type scale, shadows, layout metrics, fonts).
   This is the only place where wire values and design tokens are defined.
2. `engine/soyeht-protocol`: generated wire models, limits and framing, plus the
   transport-agnostic rules every client shares: the greeting and `hello`
   validation (`handshake`), snapshot page assembly (`snapshot`), the bytes a paired device and the
   engine sign and prove to each other (`device_auth`, ADR 0132), the pairing link and the addresses
   it may name (`pairing_link`, ADR 0134) and the reading of the signed
   update manifest (`update`). It has no
   Soyeht dependencies and no IO or async runtime.
   `engine/soyeht-platform` sits at the same level: the operating-system seams
   (the local endpoint, owner-only files, process launch and termination, the user's
   identity, whether what the account started outlives its last session, the native data directory,
   the structured log line, the limit on the size of a program's standard-error log
   (`log::stderr_rotation`, ADR 0082), the limit of open files, and the program's own file with the
   Linux login units that name it: `program` and `program::unit`). It has no Soyeht dependencies, and these system
   calls live there (ADR 0086). It also holds `hold_cost`, an accounting facility like `log`
   and not an operating-system seam: the time a hold of the engine's Core lock spent on
   statements, segment files and the file port (ADR 0147). A crate above it may keep a `cfg` module for a concern
   specific to its own job (`soyeht-ptyd`'s child, pty and login session, the desktop's
   `os_notify`), under the rule below: the same public shape on every system.
   `engine/soyeht-process`, the bounded runner for every external command the engine
   starts, depends on nothing but `soyeht-platform` (ADR 0079). Its `curl` module is the engine's
   one place that builds a request for the system's `curl` (no `.curlrc`, no globbing, no redirect
   unless asked, credentials only on standard input); the usage host and the image adapters use
   it. The Windows and Linux app's update check
   (`apps/desktop/crates/soyeht-client/src/update.rs`) still makes its own `curl` call, which finds
   `curl` on the search path: the exception, until its follow-up (`docs/platforms.md`).
   `Secret`, a value that never prints, is `soyeht_platform::secret::Secret`.
   `engine/soyeht-powerd`, the Mac's power helper (a root launchd daemon that sets the
   sleep-disabled flag while the engine holds a connection, ADR 0193), sits at the same level and
   depends on nothing but `soyeht-platform`, whose `power::helper` holds the words both sides speak.
3. Engine building blocks, each depending only on `soyeht-protocol` and
   `soyeht-platform`, and on `soyeht-process` where they run a command:
   - `soyeht-ptyd`: the process supervisor that holds pseudoterminals.
   - `soyeht-acp`: the ACP v1 adaptation. Process ownership and durable effects
     belong to the engine.
   - `soyeht-store`: the only crate with SQL or `rusqlite`
     (`hardening_gate.py check-no-sql-outside-store`).
   - Pure, bounded domain crates: `soyeht-editor`, `soyeht-writing`,
     `soyeht-web`, `soyeht-pane-state`, `soyeht-usage` (which takes `Secret` from
     `soyeht-platform`; its `Host` seam is its only way out), `soyeht-lsp`, and
     `soyeht-vcs` (whose only Soyeht dependencies are `soyeht-platform`, for
     canonical paths, and `soyeht-process`).
   - `soyeht-skills`: the skill folders (`SKILL.md`) shared by every harness.
   - `soyeht-transcript`: the rendered view of a terminal pane (ADR 0194): a bounded reader of a
     harness's own record, one decoder per harness, and the versioned view of its items. It also runs
     a harness's own program through `soyeht-process` for a harness that keeps its conversation in a
     server, not in a file.
   - `soyeht-ink`: handwriting recognition (ADR 0158): limits, the rasterizer and the recognizer
     trait, with Apple Vision on the Mac and a typed refusal elsewhere. It depends on
     `soyeht-protocol` and `soyeht-process` only.
   - `soyeht-avatar`: the avatar of a workspace (ADR 0166): the avatar package format and its
     validator, the H0 continuous mouth (five parameters with eased motion and coarticulation, and
     the morph weights of nine lip contours; never a step between pictures), the audio-to-mouth
     aligner and the acting layer. It has no Soyeht dependencies, no IO and no async runtime.
     The Swift and desktop renderers pass the same vectors (`contracts/vectors/avatar-*.json`),
     and `apps/desktop` and `soyeht-cli` (`soyeht avatar build`) may depend on it.
   - `soyeht-image`: the image catalogue and the frame tooling of an avatar (ADR 0166): the image
     providers as data (a descriptor each, local or cloud, no model hard-wired), the adapters
     that send one edit to a provider with `soyeht-process`'s `curl` and the person's own key
     (kept in an owner-only file per provider and address, never on a command line), the frame spec and the
     deterministic check of an edited frame. It depends on `soyeht-platform` and
     `soyeht-process`; `soyeht-cli` (`soyeht avatar frame` and `check`) uses it.
   - `soyeht-onnx-runtime`: the ONNX Runtime as the person's own file, in one place (ADR 0166,
     section 8): the pins of each system (`scripts/third_party/onnxruntime.json`: Microsoft's wheel on
     the Python Package Index, and the library, license and notices taken out of it, each with its
     size and SHA-256), the opt-in install, and the load (the library is checked against its pin once
     for the process, immediately before it is first loaded, in a folder that holds only the pinned
     files, loaded through the file that was hashed with its system needs opened first, through
     `soyeht_platform::library`, and handed to `ort` with `load-dynamic`; a refusal says its cause). It depends on the foundation
     only; `soyeht-avatar-build` and the desktop's `soyeht-voice-models` use it, so the runtime sits
     in one folder (`<models>/onnxruntime-<version>`) that both read, and no other crate pins,
     downloads or loads it.
   - `soyeht-avatar-build`: the avatar build (ADR 0166, slice 9b, `docs/avatar-build.md`): the
     face landmarks through the ONNX runtime (`soyeht-onnx-runtime`; the two models are
     installed on request, pinned by commit and SHA-256), the places of this face derived from
     them, the frames composited over the source, the mouth mesh and the package writer, which
     loads what it wrote with the loader of `soyeht-avatar`. It depends on the foundation, on
     `soyeht-avatar` (the one block that depends on another, since it writes that crate's format),
     on `soyeht-image` (its PNG decoder) and on `soyeht-onnx-runtime`;
     only `soyeht-cli`'s second program, `soyeht-avatar-build`, uses it: it is the one program that
     loads the ONNX Runtime (a library the person installs) and, on a Mac, the one that carries the
     `disable-library-validation` entitlement (ADR 0120); `soyeht` runs it as a sibling, as does the
     engine, so neither links or loads the runtime.
   - `soyeht-service`: the service seam (ADR 0114), which renders and registers the launchd
     agent, systemd user unit or Task Scheduler task that starts the engine and the supervisor
     at login. Only the command line uses it; the engine does not register itself (it does remove its
     own Linux units when its program is gone, ADR 0130), and the Mac app
     registers the services by running the `soyeht` command line it carries in its bundle (ADR 0120).
4. `engine/soyeht-engine`: assembles the crates above behind one local socket
   and WebSocket API. The `soyeht-cli` crate has two programs: `soyeht` uses protocol, platform, process, service and
   image, and `soyeht-avatar-build` uses avatar-build (its tests also use ptyd, store and avatar); the `soyeht-mcp` binary uses protocol, platform
   and skills. Neither depends on the engine crate.
5. `apps/shared` (`SoyehtClient`): the shared Swift client. It holds the engine
   client, replicas, presentation policies, layout math and the theme. Put logic
   here so `swift test --package-path apps/shared` covers it. The package has a second, small
   target, `SoyehtAvatarRaster`: the avatar's per-pixel code (`docs/avatar-runtime.md`), compiled
   optimised in a debug build too, which the targets above it use by `package` access and which has
   no Soyeht dependency. Four more targets sit below `SoyehtClient` so that a watch app can link
   them without it: `SoyehtAvatar` (the avatar runtime, renderer and stage, over
   `SoyehtAvatarRaster`), `SoyehtVoice` (the voice loop's rules, the speech protocols and the
   Markdown reply parser, over `SoyehtProtocol`), `SoyehtTheme` (the palettes and design tokens
   generated from `contracts/design-tokens.json`) and `SoyehtWatchRelay` (the rules of what the
   phone and the watch say to each other, `docs/contracts/21-watch-relay.md`, over `SoyehtProtocol`
   and `SoyehtVoice`). None depends on SwiftTerm, the speech framework or a view of the client,
   `SoyehtClient` re-exports them, and `scripts/check_watchos.sh` (step `swift:watchos-build`)
   builds them, and the watch app that links them, for the watchOS SDK in `arm64` and `arm64_32` and
   for the watch simulator.
   `apps/dictation` (`SoyehtDictation`) is a second package on top of it: the
   dictation engines and the text-to-speech providers that need third-party
   dependencies (Nemotron, Kokoro), and the catalogues of both
   (`DictationCatalogue`, `VoiceCatalogue`, and `VoiceModelCatalogue` for the voice loop's
   voice-activity and end-of-turn models; ADR 0083, ADR 0166).
6. `apps/mac/Sources` and `apps/ios/Sources`: thin views over `SoyehtClient`.
   They render and forward input. They do not own state rules or wire handling. The watch app
   (`apps/ios/Sources/Watch`, the `SoyehtWatch` target of the iPhone project) is the same kind of
   thin view over `SoyehtWatchRelay`, `SoyehtAvatar` and `SoyehtTheme`: its conversation is
   `WatchCompanion`, and it links nothing of `SoyehtClient`. The Mac
   creates and injects every observable environment object once, in `SoyehtMacApp.swift`, and its
   menus read such an object, never a SwiftUI focused value (`check_mac_environment.py`).
7. `apps/desktop`: the Rust client for Linux and Windows (GPUI, ADR 0084). It is
   its own cargo workspace and depends on `engine/soyeht-protocol` and, for the local endpoint
   (the Unix socket, and on Windows the loopback endpoint file), `engine/soyeht-platform`, and,
   for the update check's `curl` (ADR 0122), `engine/soyeht-process`, and, for the avatar's rules
   (ADR 0166), `engine/soyeht-avatar`; its `avatar` module is the stage view, which has the picture
   drawn on a background thread by `soyeht-avatar-raster`, a crate of its own with no window (the
   package folder and the software rasteriser, optimised in debug builds too). Its
   `soyeht-client` crate holds the connection and state (and the avatar packages fetched from the engine and kept
   for the avatar panes, `avatar_package`, contract 19 section 8; the local socket and, for a paired device,
   the WebSocket, the pairing and the check of the engine's proof: its `device` module, which the
   Android core uses; and the web host the engine's agents
   read a web pane through), `soyeht-webview` the system web view (WebKitGTK on Linux, loaded at
   run time, ADR 0110; WebView2 on Windows, ADR 0124; no Soyeht dependency), `soyeht-voice` the
   voice loop (ADR 0166, contract 20): the pure rules (the turn machine, the speech text, the
   sentence chunker, the reply feed, the heard part, the avatar pane's rules and its `Conversation` over
   the `VoiceSession` seam: the face, the mode, the replies of a transcript, which are spoken; and the
   front end that frames the microphone for the models; the speech text reads the shared Markdown parser,
   which is `soyeht-client`'s, so the crate sits on it, and `soyeht-desktop` depends on it for the avatar
   pane) and the loop that drives them, which reaches the microphone, the
   speaker, the recognizer and the voice only through its own traits, with no audio, no model
   and no device of its own. `soyeht-voice-audio` implements the microphone and the speaker with
   cpal (the one crate that talks to the system's audio; besides `soyeht-voice` it may depend only on
   `soyeht-protocol`, for the deadline of a device's start from the shared policy, and on
   `soyeht-platform`, for the log line through `soyeht_platform::log` and its panic guard, ADR 0229);
   `soyeht-voice-models` implements the
   voice-activity and end-of-turn models, Whisper and Kokoro on the ONNX Runtime, which is
   `soyeht-onnx-runtime`'s (loaded at run time from a file the person installs with the models; its
   folder is the one the avatar build reads), and the pinned, checked, opt-in download of those
   files (through `soyeht-process`'s `curl` and into the folder the caller names);
   `soyeht-voice-providers` is the catalogue of what listens and what speaks (those two models and the
   cloud adapters over the OpenAI-compatible audio endpoints, with the person's own key kept in an
   owner-only file) behind the loop's recognizer and voice traits. `soyeht-desktop` the views (and, in its
   `voice_session`, the one place that makes the voice loop's session from those crates: the devices, the models
   and the providers of an avatar's binding, built on the loop's own thread), and its `theme` module holds the palettes and tokens generated from
   `contracts/design-tokens.json`, the same source the Swift side is generated from. Two small
   crates of ours stand in for dependencies of GPUI whose licenses a product may not ship
   (ADR 0149): `crates/ztracing` for Zed's GPL-3.0 crate of that name, and
   `shims/wayland-protocols-plasma` for the LGPL-2.1 protocol crate (blur stays off).
   Three seams belong to the window, each the same on every system: the log also goes to a
   rotating file (`soyeht_platform::log::to_file`, ADR 0101); a window that finds no engine
   asks a registered login service to start (`soyeht service start`, ADR 0136) or else starts
   `soyeht-ptyd` and `soyeht-engine` detached (`soyeht-client`'s `autostart` through
   `soyeht_platform::process::detached`, ADR 0102); and `os_notify` raises the system
   notification when an agent needs the person (ADR 0103).

8. `apps/android`: the Android app, a companion of the engine like the iPhone (ADR 0134). Its
   Rust core, `soyeht-android` (`apps/android/core`, its own cargo workspace, exposed to Kotlin
   through UniFFI), depends on `soyeht-client`, `soyeht-protocol` and `soyeht-platform`; it holds
   no rule of its own. The Kotlin app (`apps/android/app`, Jetpack Compose) is a thin view over it,
   like `apps/ios/Sources`: it renders and forwards input, and every colour, radius and size comes
   from the Kotlin output of `contracts/design-tokens.json`. The core is held to the engine's
   rules below (no `unwrap`/`expect`/`panic!`, `check_logging`, `check_swallowed_errors`,
   `check_wire_names`, `check_dead_pub`, the 800-line rule and the `4096`/`512` literals), and the
   Kotlin to the 800-line rule and jscpd. The core is formatted, linted and tested on the host in the
   fast tier (`android-core:*`, area `android_core`) when it, the desktop client or an engine crate
   the desktop builds on changes; `scripts/check_android.sh` builds the app (`android-app:*`, the
   full tier only; `docs/apps-android.md`).

`scripts/check_layers.py` reads every `Cargo.toml` of `engine/`, `apps/desktop/` and `apps/android/` and
fails when a crate depends on a Soyeht crate outside its layer, or when a new crate is not
in its `LAYERS` table. Place a new crate there and in the list above.
It also fails when the three cargo workspaces differ in the `vt100` fork under `[patch.crates-io]`,
the `rust-version` or the `[workspace.lints]` table; change them in all three together.

Every feature starts in `docs/contracts/`. Decisions live in `docs/adr/`; add an
ADR when you change a boundary.

## Single source of truth

- `contracts/protocol.json`, `contracts/profiles.json` and `contracts/design-tokens.json`
  are the sources.
  `uv run python contracts/generate.py` writes the Rust, Swift, TypeScript and
  Python outputs. A file whose first line starts with `// Generated from
  contracts/` (or `# Generated from contracts/`) is an output: never edit it by
  hand. Commit the outputs with their source; the gate runs `--check`.
- The `desktop` section of `design-tokens.json` is Rust-only and last in the file: window
  frame, popup gaps, glyph sizes and the sizes of views the Mac does not have. A size both
  clients draw (a sheet, a popover, a field, a column) is a token of a shared section
  (`layout`, `composer`, ...) that the Mac reads as `DesignTokens`; the same number as a Mac
  literal and a `desktop` token is the copy this rule stops. The `eink` section and `einkPalette` (the
  Android e-ink mode, ADR 0155) are read by the Kotlin output alone. `contracts/test_design_tokens_mac.py`
  proves a token that replaces a Mac literal against the pre-generation Mac source
  (`INLINE_LITERALS`), and a token with no such source is listed in `ADDED_AFTER_GENERATION`.
- Once a generated form exists, use it. Do not hand-type a method or event name,
  a limit, a frame kind or an error code. Examples: `RequestMethod`, `EventName`,
  `FrameKind` and `ProtocolLimits` in Swift; `method::*`, `event::*`, `limits::*` and
  `error_code()` in Rust. `scripts/check_wire_names.py` fails on a string literal equal to a
  method name, event name or error code in production code (`ErrorKind` is the generated
  form of the codes; the supervisor's own kinds live in `soyeht_ptyd::wire_kind`).
  `scripts/check_doc_names.py` fails when a document in `docs/` or `contracts/` (dated
  `docs/reports/` and `docs/archive/` excepted) names a method, event, setting or field
  that does not exist. A limit the contract names has a reader: `contracts/test_limit_readers.py`
  fails on a constant of `limits.rs` that no production Rust reads through `limits::`, unless it
  lists the constant with the reason.
- The engine builds an event from the generated type of its schema: the `...Draft` types
  (without the `eventId`, `at` and `actor` the store assigns) and `model::pending`, never a new
  `json!` literal with a `"paneId"` key. `scripts/check_event_literals.py` holds the count of
  those literals down. The `contract-checks` feature (ADR 0090) checks every event and result
  the engine sends against the contract; the merge gate builds and tests with it, so a field
  the contract does not have fails the request or, for a background publication, the engine
  integration rig and the end-to-end run that read the engine log.
- A handler reads the parameters of its request through the generated `...Params` type of the
  method (deserialize once, then read typed fields), never `params["field"]` on a `Value`: an
  optional field that changes then fails to compile instead of at run time.
  `scripts/check_params_reads.py` holds the count of those reads down.
- Rules every client must share that are not wire values (the Markdown subset of agent
  replies, ADR 0087) are vector files in `contracts/vectors/`, and each client's tests pass
  the same file. Change the vectors first. A change to a vector file runs the areas of the
  sources that read it, found by scanning the sources (`scripts/gate_vectors.py`): nothing is
  listed by hand, a vector file nothing is found to read runs every area, and a loader that the
  scan cannot see goes in `HELPERS` (`test_gate_vectors.py` fails until it does). The fast
  tier runs the Swift tests that read it, the `protocol-vectors` program, the integration
  tests of `soyeht-protocol`, the desktop, Android core and TypeScript tests, and the library tests
  of an engine crate that reads it; the other engine integration tests run after the merge.
- The rules the Mac, iOS and desktop clients share are `x-clientPolicy` in `protocol.json`:
  request, greeting and reconnect timings, the values of the `ssh` route to a remote machine
  (`remote`, contract 22; `contracts/vectors/ssh-route.json` holds its cases), the Mac client's apply
  slice, the web read's settle poll
  and deadline share, the terminal input chunk, the `caps` (waiting messages read, links found in one
  text, pages of a model catalogue, tool calls the ticker lists, characters of a subject the pane
  header shows, the bytes the client's backlog of
  unapplied frames may hold, the requests it lets wait for the engine at once and the deadline windows
  a request waits while the engine answers others), the usage and context band thresholds and ring opacities,
  the weekly-window rule, provider names, which configuration selector is the model, effort or
  permission one, and the `voice` group: the voice loop's frame size, timings, listener noises and
  sentence limits and stops (`contracts/vectors/voice-turns.json` and `speech-text.json` are written
  for those values), the `responseAttachments` group (how many attachments of answers, how many bytes and
  how old a client holds while their answers have not arrived, `contracts/vectors/response-attachments.json`)
  and the `packageFetch` group (the tries and the first wait of a fetch of an avatar package). Use `ClientPolicy` and
  `ConfigOption.isModel`/`isEffort`/`isPermissionMode` in Swift and
  `soyeht_protocol::client_policy` in Rust. Behaviour the two languages implement separately
  (the usage presentation, the pane layout and each kind of pane's floor, of which the desktop
  holds only the agent's) is held together by the cases of
  `contracts/vectors/` that both pass. Theme names, their order and display names are the
  `palettes` of `design-tokens.json`; `TerminalColorTheme` and `ThemeName` are generated.
- One rule, one place. Before you add a helper, a constant or a policy, search
  for an existing one and reuse or extend it.
- The product version is `productVersion` in `contracts/release.json` (ADR 0115). Never type it:
  Rust reads `CARGO_PKG_VERSION`, Swift reads the generated `ProductVersion.current`, and the
  Cargo workspaces, lockfiles, npm package and Xcode projects are written by
  `uv run python scripts/release.py bump ...` and checked by `release.py check`. A new crate
  uses `version.workspace = true`.
- The update check reads one signed manifest (ADR 0122, `docs/contracts/15-updates.md`). Its
  address, public keys, limits and wording are `contracts/update.json`, generated as
  `soyeht_protocol::update_policy` and `UpdatePolicy`/`UpdateText`. The reading rules exist in
  `soyeht_protocol::update`, `UpdateCheck` and `contracts/update_manifest.py`, and all three pass
  `contracts/vectors/update.json`; change the vectors first
  (`uv run python contracts/test_update_manifest.py --write`). The private signing key never
  enters the repository: `scripts/release_manifest.py` reads it from the environment.
- Third-party notices: `THIRD-PARTY-NOTICES.txt` is generated from the lock files by
  `uv run python scripts/third_party_notices.py generate` (ADR 0149) and ships in every package
  (`package_common.LICENSE_DOCUMENTS`). A change to `Cargo.lock`, a `Package.resolved` or the Android
  `build.gradle.kts` commits the regenerated file with it, and a dependency whose license is outside
  `scripts/third_party/policy.json` (no GPL, AGPL or LGPL alone) fails `third-party-notices:check`.
- Canonical paths come from `soyeht_platform::fs::canonicalize` only. The standard
  `canonicalize` gives Windows' `\\?\C:\...` form, which `cmd.exe` and `git` read differently;
  `engine/soyeht-platform/tests/canonical_paths.rs` fails on any other use.

## No duplication and no god files

`scripts/check_quality.py` fails when a measurement is above `scripts/quality_baseline.json`
(ADR 0221):

- jscpd clones and duplicated lines per area may not grow. The areas are the engine, the
  desktop (and its views at a smaller window), the Android core and the Kotlin of the Android app
  (`android_core`, `android`; the generated `DesignTokens.kt` is not scanned), each Swift package,
  and the Python of `scripts/` and `contracts/`.
- A new Rust, Swift or Python file may not exceed 800 lines, tests included. A file already above
  800 lines may not grow past its recorded cap. Split it instead. A generated output is not counted
  by this rule in any language: its first line is the header, or its name is `generated.rs`,
  `Generated.swift` or `generated.ts`. `contracts/generate.py --check` fails on a file that has the
  header or one of these names and that the generator does not write. The Python measured is that of
  `scripts/` and `contracts/`. The check does not measure TypeScript yet: the rule still applies to
  it, but nothing enforces it.
- Loose Swift padding, corner-radius, system font-size and font-name literals, and the
  numbers `4096` and `512` anywhere in a Rust line of the engine, `apps/desktop` or `apps/android/core` (code, test
  or comment; `limits.rs` and generated files are exempt), may not grow per file. Use a
  token, a policy or the generated limits.
- Engine, `apps/desktop` and `apps/android/core` production code has no `unwrap`/`expect`/`panic!`
  calls. The limit is 0, and no baseline edit or written reason can raise it.
  Test code is exempt:
  crate `tests/` and `benches/`, inline `#[cfg(test)]` and
  `#[cfg(all(test, ...))]` items, and modules declared `#[cfg(test)] mod x;`,
  including their submodules. Clippy denies these calls through the workspace
  lints too.
- Swallowed errors (`swallowed_errors`): Swift `try?` and Rust `.ok()` / `let _ =` /
  `Err(_) =>` in production code may not grow. Log, propagate or surface the error
  instead. Two forms are not counted: a Rust `.ok()` directly on a pure conversion call
  (`parse`, `try_from`, `from_utf8`, `parse_from_rfc3339`, ... the `CONVERSIONS` of the script;
  the call does no IO, and `None` says all it can fail with), and a site that carries a
  `// ignored: <reason>` comment at the end of its line or alone on the line(s) directly above
  it, saying why dropping the error is correct. Test code is not counted: any
  directory named `tests`, `benches` or `Tests`, inline `#[cfg(test)]` items, modules declared
  `#[cfg(test)] mod x;` or `#[cfg(all(test, ...))] mod x;` with their submodules, and test-support
  files by name. Generated files are not counted either (`IGNORED_FILES` of the script holds both
  kinds of names).
  `uv run python scripts/check_swallowed_errors.py` lists every counted site, and `--exempt` the
  others with the form that exempts them.
- The four counts of `central_objects` may not grow: the engine files that hold an inherent
  `impl Core`, including a path-qualified one such as `impl crate::core::Core`, the `pub`,
  `pub(crate)` and `pub(super)` fields of `struct Core`, the shared-client files with an
  `extension EngineClient`, and the desktop files with an inherent `impl Workbench`, again
  path-qualified ones included, production code only. Test code is not counted: crate `tests/`,
  `#[cfg(test)]` modules kept in their own files or inline. New state belongs in a domain struct
  with private fields, not on `Core`, `EngineClient` or `Workbench`.
- Ending a child process: kill it if it still runs, then reap it within a bound, through
  `soyeht_platform::process::end_child` (a `std::process::Child`) or, for a supervisor child,
  `soyeht_ptyd::child::Child::end`. Do not write `let _ = child.kill(); let _ = child.wait();`.
- Logging: every log line is written by `soyeht_platform::log` (`event`, `failure`,
  `failure_with`, or a `Line` built now and emitted later). A failure logs its kind, never
  its message text, which can carry paths. A failure that can repeat keeps a
  `Streak` (`soyeht_platform::log::streak`): it carries the retry backoff and says when to log, which is the
  first failure and each change of kind; the caller logs the recovery when it wants to.
  A `Streak` is for what this program retries; a failure that a peer causes, where a change of kind
  must not buy a line, keeps a `Repeats` (`soyeht_platform::log::repeats`): the first of each kind,
  then one line a minute with the count.
  A repeating condition that is not a failure follows the same idea: a slow Core lock hold
  logs the first, a hold twice as long, and a summary each minute with the count and the
  worst (`slow_holds.rs`).
  `scripts/check_logging.py` rejects `eprintln!` in `engine`, `apps/desktop` and `apps/android` `src`
  outside `soyeht-platform/src/log.rs` and a binary's `main.rs` (ADR 0088).
- Dead code: `scripts/check_dead_pub.py` fails on a `pub fn` of an engine, `apps/desktop` or
  `apps/android/core` crate that no production code references (`pub` hides it from the compiler's
  unused-code lint). A method the Android core exports is referenced by the Kotlin app, which calls it
  in lower camel case; that excuse covers only functions defined under `apps/android/core`. Test code
  counts neither way, and the code behind the `test-hooks` and `test-support` features is test code:
  `check_no_test_backdoors.py` fails when a manifest of `engine`, `apps/desktop` or `apps/android`
  turns one of them on from a feature other than these two, a normal or build dependency or
  `[workspace.dependencies]`; a development dependency may. Delete
  it and the tests that only exercise it. An entry of `scripts/dead_pub_allowlist.json`
  needs a reason, and fails once it is no longer needed.
  `scripts/check_dead_public_swift.py` does the same for a `public` declaration of `apps/shared`
  that no production Swift code in `apps` or the generated `contracts/swift` refers to (a test keeps
  no declaration alive), with `scripts/dead_public_swift_allowlist.json` for the names a framework
  calls, or a seam a contract describes that waits for its caller.
- A number that improves passes: the check prints it, and the change leaves the baseline alone
  (it may still lower it, with
  `uv run python scripts/check_quality.py --print-baseline > scripts/quality_baseline.json`).
  The baseline is lowered after the merge: `quality:check` records what it measured,
  `post_merge.py` puts that in the record of a green run, and `main_watch.py --apply` opens and
  merges `main-watch/lower-baseline-<sha>`, which changes only that file. It does so after a
  `pass` or `needs-measurement` run with no flaky step, while `origin/main` is still the measured
  commit, and it never raises a number; a lowering left open for an older main is closed first.
  A dry run lowers nothing unless `--lower-baseline` says so, which lowers and reverts nothing.
  Until the lowering lands, a change can use up what an earlier one removed. And a change that
  passed against the file before a lowering, yet lands after it, can leave main above the lowered
  file: main turns red, the search names that change and it is reverted (it did make the number
  worse than its base). The landing rule below is what stops it.
- A measured path that is not there (every path of the scans and of the central objects, while the
  file holds an entry for it), a renamed `struct Core`, and a `central_objects` count that goes
  from above 0 to 0 are not improvements: they fail until the same change points the check at the
  new place, or writes the 0.
- Raising a baseline entry needs a reason for the exact new value, written by the change that
  raises it (one `origin/main` already holds justified an earlier raise), in
  `scripts/quality_baseline_justifications.json`. `review_report.py` shows each
  reason to the reviewer.

`scripts/hardening_gate.py` also fails when the number of functions over 120 or
over 200 lines grows, when an existing long function grows, when an acceptance or a gate
step (an id of `check_all.sh`) is removed, no longer runs in a tier it ran in, or moves to
an area other than `always`, or when a Rust test becomes `#[ignore]`d (the other languages'
skip markers are not read). The PR body then needs one `Verification change:` line per thing,
naming it and giving a reason of at least three words:
`Verification change: removes step <id> because <reason>`, `... removes acceptance <name>
because <reason>` or `... ignores <test> because <reason>` (the function name, or `path::name`).
"none" or a line that names nothing waives nothing. The number of tests is not a rule:
deleting a test needs no line, and the gate prints the name of each test it no longer
finds, so a reviewer sees it. A step whose command changed is printed too, and blocks nothing.

`scripts/growth_gate.py` fails when a change adds more than 400 net lines of test code
(the test code of the working tree minus that of the merge base, so deleting tests elsewhere
pays for adding some; when the event names the pull request's head commit and the checkout is
that commit or a merge of it, the net is the pull request's own diff against its merge-base with
`origin/main` or, for a stacked pull request, with its base branch, so what landed on main after
the fork is not counted). Test code is what `lines_of_test_code` in that file counts: the
non-blank lines of Rust files under a `tests` or `benches` directory, of Rust modules declared
`#[cfg(test)] mod x;` and of `#[cfg(test)]` items, statements and fields; of Swift under a
`Tests` directory or one ending in `Tests`; of Python `test_*.py`; of Kotlin in a `test` or
`androidTest` source set; of TypeScript `*.test.ts` and `test` directories. Generated files
never count, and neither do the shared vectors of `contracts/vectors/` (JSON), `scripts/e2e*.py`
or a test-support module that no `#[cfg(test)] mod x;` declares. (`check_quality.py` and
`check_swallowed_errors.py` find those modules with the same function,
`hardening_gate.test_module_files`, but keep their own lists of directories and file names;
sharing one is a follow-up.) More than 400 needs a line in the PR body that says why:
`Test growth allowance: <N> lines because <reason>`, with N from the net to the net plus
10% (at least 50) and a reason of at least three words. The pre-merge gate reads it from the
PR, the post-merge gate from the squash commit message, as for `Verification change:`.
`agent_precheck.py` shows the number, the removed tests and the waived weakenings before a
push (give it the body with `--pr-text FILE`, so it reads the lines too).
After a merge the length check reports and never fails, whatever made the function long, because two landings
can do it together. Every function of main over 120 lines, with the landings that made it longer, is printed by
each post-merge run, each pass of the watch and each fast plan until it is split (`post_merge_lengths.py`,
ADR 0092).

## The Core lock

The engine holds all state behind one Core lock, which the terminal output path
also takes. Never hold it across blocking IO: an external command, a network
request or a directory walk (ADR 0079). Copy the inputs under the lock, run the
work through `Outcome::Offload` (a request) or `Core::spawn_background` (engine
work), and apply the result under the lock. Run every external command through
`soyeht_process::run`, which has a deadline and refuses to start under the lock.
A request to the supervisor waits too (up to `soyeht_ptyd::client::IO_TIMEOUT`): call it through
`Supervisor::call` in the work of an offload or a background job and settle the answer under the
lock with `Core::settle_supervisor`, never through `pty_request` in new code (ADR 0117, 0119).
A poll that keeps its place in the tick takes its read from `read_ahead`; a close nobody waits
for is `Core::close_process`, and a send nobody waits for is `Core::send_later`.
The tick sleeps until the earliest deadline its subsystems report (`tick_due.rs`) and is raised
by an event, so new work in `poll_output` reports when it needs the tick, or starts only from an
event that raises it (ADR 0147, step 1b); `tests/tick_deadlines.rs` runs the engine with the
ceiling at a minute to show that none relies on the safety net.
The helpers that walk a project folder, hash a program or prepare a harness, listed in ADR 0079
("Enforcement"), refuse a thread that holds the lock (`disk_walk::refuse_under_lock`); a new helper of
that kind does too. `disk_walk::Accepted` lists the walks the ADR accepts there.
A write to a file waits as well, for as long as the disk does. A terminal's output is queued with
`Screen::append_deferred` and written off the lock by `terminal_writes` (ADR 0095).
`tests/blocking_io_rule.rs` and `tests/core_lock.rs` enforce this; the first counts the callers
of `pty_request` and the segment writes that have not moved yet, and the counts may not grow.

## Test hooks

Production engine code holds no behaviour that exists only for a test: no `cfg(debug_assertions)`,
no marker file named `test-...` and no `SOYEHT_TEST_...` variable (ADR 0091), because the app a
developer installs is a debug build. A test that needs the running engine to misbehave adds a
method with a default to `soyeht_engine::hooks::Hooks`, which `Core` receives through
`Core::open_with`, and implements it in `test_hooks::FileHooks`. That module, `usage::FixtureHost`
and the `soyeht-engine-test` program exist only with the `test-hooks` feature, which no default
build enables. Unit tests pass their own hook to `Core::open_with`. `scripts/check_no_test_backdoors.py`
enforces it, with an allowlist whose entries each need a reason.

## Files of the Mac app

To add, rename or delete a source file of the Mac app or of its UI test, change the file under
`apps/mac/Sources` or `apps/mac/PerformanceUITests` and nothing else: the project takes both
folders as file-system-synchronized folders (ADR 0222). Never list a source file in
`project.pbxproj`, and never leave one out of its target there (Xcode's membership checkbox).
Those folders hold Swift files only. A resource goes under `apps/mac/Resources`: a font in
`Resources/Fonts` and an image in `Resources/Assets.xcassets` need no project edit, because the
project takes those two folders whole; only another resource is listed in the project.
`check_xcode_project_ids.py` enforces the rules of the two source folders. `apps/ios` still
lists each file by hand in its project, with an object id that no other object has (the same
script checks it). The Mac project has `objectVersion` 77, so Xcode 16 is the oldest that opens
it.

For a branch that added Mac source files by listing them, when it merges this form of the
project: run `git merge --no-commit <main, or your base branch once it has main>`, take the
incoming project file whole with
`git checkout MERGE_HEAD -- apps/mac/SoyehtMac.xcodeproj/project.pbxproj`, re-apply only your
own non-source edits to it (build settings, script phases, targets; list them with
`git diff $(git merge-base HEAD MERGE_HEAD) HEAD -- apps/mac/SoyehtMac.xcodeproj/project.pbxproj`),
add no entry for any file under apps/mac/Sources (being on disk is enough), and check with
`uv run python scripts/check_xcode_project_ids.py`.

## How to add an STT engine

Dictation engines are a catalogue (ADR 0083). A new engine is one file and one entry:

1. Add one file to `apps/dictation/Sources/SoyehtDictation/` with a `SpeechRecognizing`
   implementation and its `DictationEngine` descriptor (id, names, platforms, languages,
   `usesVocabulary`, `model` when it needs an install, `availability`, `make`). Reuse
   `MicrophoneCapture`, `AudioResampler`, `SystemCallback` and the installer of
   `DictationModelStore`; write no permission request, install state or vocabulary store.
   An engine with a model is opt-in: nothing downloads before the person presses Install.
2. List the descriptor in `DictationCatalogue.registry`.
3. Add tests with a fake engine.

Do not edit the composer, Preferences or `DictationController` to add an engine: they are
generated from the registry. System callbacks and audio taps are `@Sendable` and never
inherit the main actor.

## How to add a text-to-speech provider

Voice providers are a catalogue too (ADR 0166, in the style of ADR 0083). A new provider is one
file and one entry:

1. Add one file with a `SpeechSynthesizing` implementation and its `SpeechSynthesisProvider`
   descriptor (id, names, platforms, `license` with its `commercialUse` flag, `voices`, `model` when
   it needs an install, `cloud` when it is someone else's computer and what it receives,
   `availability`, `make`). It goes in `apps/dictation/Sources/
   SoyehtDictation/` when it needs a third-party package, else in `apps/shared`. A model uses
   `DictationModelInfo` (size, license name, `commercialUse`, installer) and so
   `DictationModelStore`; write no install state. An installed model loads from disk with no
   network, and nothing downloads before the person presses Install.
2. List the descriptor in `VoiceCatalogue.synthesis`.
3. Add tests with a fake. Never call a real provider, play audio or open the microphone.

A provider's key lives in a `ProviderKeyVault` (the system keychain in the app, a fake in tests):
never in a setting, never in an error or a log line, and never sent to the engine. No library that
links may be GPL (espeak-ng is), and a model whose license is not permissive is not offered.

## Design

- Colors come only from the palette: `SoyehtThemeColors`/`MacTheme`, backed by
  `ThemePalette.swift` and the palettes generated from `contracts/design-tokens.json`
  (ADR 0065). Radii, spacing, type sizes, shadows and layout metrics are tokens of the
  same file (`DesignTokens` in Swift, `theme::{radius, space, ...}` in Rust); to change
  one, edit the JSON and regenerate. Do not add literal or system colors, and do not
  add new colors. `check_mac_view_colors.py` enforces this.
  On the desktop, `check_desktop_tokens.py` rejects a size derived from a token by hand
  (`type_scale::BODY - 1.0`) or a numeric neumorphic radius: name the size in the JSON.
- Pane interiors are flat. `paneShell()` is the only raised (neumorphic) surface.
  Inside a pane, use no shadows, no raised or inset modifiers, and palette roles
  only. `check_pane_interior.py` enforces this.
- Floating surfaces (menus, popovers, tooltips, sheets, Preferences) are never neumorphic. They are
  flat `face` with a 1 px hairline (`well`) and the `floating` shadow (`neo::floating`; tokens
  `floating`, `menu`, `control`, `sheet`, `preferences`); inside them nothing is raised or inset. Rows
  have a fixed height, hover is the `hover` fill and the chosen row has one signal, a check; one
  ink-filled primary button per surface, the others hairline; section headers are sentence case in
  `secondary`; menus and sheets speak Inter. Neumorphic surfaces are only those that rest on the
  window: the pane shell, the top bar and the active rail item. `check_floating_surfaces.py` reads
  every file of the desktop's `views/` and rejects `neo::raised`, `neo::well`, `raised_chip` and
  `field_well` in it, so a new popover file is covered the day it is added; its `ALLOWED` list names
  the few files of a resting surface, each with its reason. A focused field has a 1.5 px `accent`
  border (`control.focusWidth`); what a surface casts is the generated palette role `cast` (ink on a
  light palette, `well` on a dark one), and the shadows and the scrim have a stronger variant for
  dark palettes (`floating.dark*`).
- Use only the approved fonts (`check_mac_text_fonts.py`).
- A Mac `Text` literal that interpolates an identifier (a port, a pid, a line number) does so
  explicitly (`check_mac_identifier_text.py`).
- A `TextField`, `TextEditor` or `SecureField` of `apps/mac` or `apps/shared` takes a dropped or
  pasted path of this computer back out on a window of another machine: it carries
  `.keepsHostPathsOut(of:for:)` with its own binding, or an entry with a reason in
  `scripts/mac_path_fields_allowlist.json` (`check_mac_path_fields.py`).
- A representable's `updateNSView`/`updateUIView` (and `make...`) writes no stored property of an
  `@Observable` class that SwiftUI observes, directly or through a method it calls: the update
  invalidates itself and the window never opens. Bookkeeping no view draws is
  `@ObservationIgnored`; an observed write goes in a `Task` (`check_representable_updates.py`).

## Commands

- Python: always `uv run python ...`, never a bare `python3`.
- Before every push an agent runs `uv run python scripts/agent_precheck.py` (`--quick` leaves out
  the minutes-long quality scan). It needs no build and no vocabulary and reports every failure
  at once: the cheap `always` checks of `check_all.sh --list` (their unit tests included, whatever
  changed: some read the sources of the engine and the apps; only the slow unit tests of the gate
  scripts wait for their script to change), the commit messages (and, with
  `--pr-text FILE`, the PR title and body you are about to give `gh pr create`) for AI
  attribution, `swift format lint --strict` (100 columns, `.swift-format`) on the changed Swift
  files, `contracts/generate.py --check` with the contracts tests, then `check_quality.py`.
  The checks run 4 at a time (`SOYEHT_PRECHECK_JOBS`, from 1 to 16; anything else is an error)
  with the report in the same order, and `check_quality.py` runs alone at the end; a new check must
  be able to run beside the others, or it goes in `RUN_ALONE` or `NOT_TOGETHER` of the script with
  its reason. The bound is there because the longest check sets the wall time long before it, and
  checks started beyond the cores only slow tests that have deadlines of their own. The precheck
  does not look at the host load: where several run at once, set the variable lower.
  Do not skip the forbidden-terms step: with no vocabulary it still scans messages. With a
  vocabulary (see "The vocabulary lookup" below) it runs the full scan too.
- Fast check, also run by the pre-push hook
  (`git config core.hooksPath .githooks`, which also scans the commits being pushed for AI
  attribution and, with the vocabulary, for restricted terms in their messages and added lines):
  `uv run python scripts/check_quality.py`.
  Its duplication scan has a deadline of 300 s that grows with the host load (up to 1800 s),
  so a busy machine does not fail it; a real hang still does. `SOYEHT_SCAN_TIMEOUT` (seconds)
  sets the deadline.
- Merge gate, before every merge:
  `FORBIDDEN_TERMS=... bash scripts/check_all.sh --tier fast` (ADRs 0089 and 0092). Get the
  vocabulary from outside the repository. `scripts/check_all.sh` is the only list of
  gate steps, and each step has an area and a tier. The fast tier is cheap (a few minutes on a
  warm cache): every `always` check plus, for the areas that `scripts/gate_plan.py` selects
  from the changed paths (the plan is the top of the log), format, lint, a build and the
  tests: `cargo test --lib --bins` of the engine crates changed and the crates that depend on
  them, the whole `cargo test` of the desktop (its `tests/` directories included),
  for each directory of Swift code what is built from it (`APPLE_AREAS`: `swift format lint`,
  `swift build` of `apps/shared`, and so on), the watchOS build (`swift:watchos-build`, only for its inputs;
  `scripts/check_watchos.sh`) of the four targets a watch app links (avatar, voice, watch relay and
  theme) in `arm64` and `arm64_32`, and of the watch app itself (`SoyehtWatch`, unsigned) for those two
  slices and the watch simulator (this needs the watchOS simulator runtime that matches the SDK,
  for the app's icon), the Swift tests that read `contracts/vectors/` and the `protocol-vectors` program (`swift:test-shared-changed`, area
  `swift_vectors`: a vector file or `apps/shared` or `contracts/swift` selects it), the
  integration tests of `soyeht-protocol` that read a vector (`engine:test-fast`), the source-scanning
  rule tests of `tests/` (`engine:source-rules` and `desktop:source-rules`: the standard `canonicalize`, TCP
  listeners and unbounded external commands, a second each once built), and TypeScript. The e2e suites
  (`e2e:*`, with the `engine:build-product` and `engine:build-test-engine` builds and the TCC
  guard around them) run when the engine selection is the whole workspace or its reverse
  closure holds `soyeht-engine`, `soyeht-cli`, `soyeht-ptyd` or `soyeht-mcp`, which every
  engine crate does. That selection also selects `swift_client` for `swift:test-shared-fast`: it builds
  the engine programs and runs the one Swift test that drives them
  (`nativeClientReconnectsAndDrivesItsOwnShellAndEditor`, `scripts/e2e_swift_client.py`, on the
  suites' staged copy of the programs, inside the TCC guard's bracket when the e2e steps run on
  this Mac; about one to two minutes), so an engine change that
  breaks the Swift client's integration test fails before the merge, not after it. The unit tests
  of the gate scripts (`post_merge*`, `main_watch*`, `check_quality`, `gate_list`,
  `gate_timings`, `hosted_gate`) are the `gate_scripts` area: a change under
  `scripts/`, `contracts/*.py` or `.githooks/` selects it. The tests of `check_quality` and
  `gate_list` read sources of the engine and the apps too, but they take about 20 s each, so a source
  change alone does not select them before the merge: the full tier after it catches what it breaks.
  The fast tier leaves out the other engine
  integration tests (`tests/` directories; a new rule test that only reads the sources goes in
  `engine:source-rules`), the rest of the Swift tests and the dictation tests,
  the Mac and iOS app builds, the editor measurement on the VM and the ignored timing tests: they
  are `full` steps. Of these, the hosted check runs the Swift ones before the merge, for a change of Swift
  code: the whole `swift test` of both packages and the app builds of the areas the plan selects, on two Macs
  (`gate mac`, `gate mac-apps`; `FULL_ON_MAC` in `hosted_gate.py`), also for a pull request into another
  branch than main. So push, wait for them with `gh pr checks <number> --watch`, and fix what they show.
  The Mac Studio line stays a full alternative, not a fallback: a change lands on whichever proof arrives
  first, because GitHub sometimes has no Mac to give for hours (ADR 0092). A change to the gate scripts (`check_all.sh`,
  `gate_*`, `hosted_gate`, `post_merge*`, `main_watch*`, `remote_gate*`, `e2e*`, the app build scripts) runs
  the full tier instead, and the log says why; a change to their unit tests alone
  (`scripts/test_*.py`) does not. A file that another directory reads (an `include_str!`, a
  font) goes in `CROSS_READS` of `gate_plan.py`; a test fails when a read is missing. A CI
  workflow calls the script and never lists steps of its own (`test_gate_workflows.py`).
  The hosted check runs the tier in two halves: `--pr-text skip` once per push to a pull request into main
  (one into another branch waits until its base is main), in parallel parts that
  `hosted_gate.py plan` makes from the step list (`LINUX_PARTS`, `MAC_PARTS`; every other area takes the part
  `mac`, which also repeats the engine's two clippy steps, `engine:build` and the unit tests for a path of `MACOS_ENGINE` in
  `gate_plan.py`: new engine code that names a system or processor in a `cfg`, reads `env::consts` or uses
  `libc` goes there, and a test finds it) and that the job `merge-gate` sums up, and
  `--pr-text only` (the three `pr_text_steps`, the only ones that get the `--event-file`) again on every edit of
  the title or body, in minutes and without cancelling the gate. The newest `check-all` of the head
  commit is the verdict, once it is newer than the newest `pr-text` (ADR 0092, amendment of 2026-12-22, has
  the query for a script that lands).
  `check_all.sh --list --tier fast` shows the steps without running them. Moving a step from
  `both` to `full`, or out of the `always` area, is a weakening the verification ratchet
  watches by step id and needs `Verification change: removes step <id> because <reason>` in the PR body.
- Two guards keep a green step honest: a step that names one Rust test passes only when exactly
  that test ran (`require_one_rust_test.py`), and the e2e steps fail when the run made macOS ask
  for a privacy permission on behalf of the engine's executables (`tcc_guard.py`). The second one checks
  something only where the suites run on a Mac: the local gate, the full gate without `--remote` and the
  Mac-only run below. On Linux (the hosted check, the remote host) it has nothing to read, and passes.
- A contributor without the vocabulary sets `SOYEHT_SKIP_FORBIDDEN_TERMS=1`: `forbidden_terms.py` then
  skips the vocabulary scan with a loud banner, still rejects AI attribution in commit messages, and
  `check_all.sh` repeats the reminder at the end. Supplied `FORBIDDEN_TERMS` always win, and
  `post_merge.py` still refuses to run without them. A maintainer runs the real scan before the merge
  (`CONTRIBUTING.md`).
- The vocabulary lookup is one function, `forbidden_terms.load_vocabulary`, used by the pre-push
  hook, `forbidden_terms.py` and `agent_precheck.py`: `FORBIDDEN_TERMS` first, else the file named by
  `git config soyeht.vocabularyFile`, else `~/.config/soyeht/forbidden-terms.txt`. The file is one
  term per line and stays outside the repository. With `git config --bool soyeht.requireVocabulary
  true` a missing or empty vocabulary fails the hook, the precheck and the scanner (fail closed,
  even with `SOYEHT_SKIP_FORBIDDEN_TERMS=1`); otherwise the hook prints one line saying the term scan
  was skipped, so a contributor without the list can still push. A maintainer or an agent that
  pushes to the public repository sets `soyeht.requireVocabulary` once; a malformed value (not a
  boolean) is an error, never "unset". `check_all.sh` asks `forbidden_terms.py --print-source`
  (env, file or none; never the terms), so a list in the file makes a normal run, not a skipped
  one. The pre-push scan reads text diffs only; the gate's full-tree scan covers binary and UTF-16
  additions. The scanners report a file and a line, never the term.
- Landing: the gate checked the baseline of the newest main that the gated commit held. When
  `scripts/quality_baseline.json` on `origin/main` differs from that one, `quality:check` runs
  again on the merge with the new main before the merge. Merge `origin/main` into the branch and
  run `uv run python scripts/check_quality.py --if-baseline-moved <gated commit>`: it returns at
  once when the file is the same, runs the whole check when it is not, and fails when the tree does
  not hold the new main. The gated commit is the full id of what the gate ran on, not of the merge
  the landing has just made: the pull request's head for a local gate, and for a hosted check the
  main commit its merge ref was built on (or that merge commit). The landing script runs the copy
  of the script inside the tree it is landing, with that tree as its working directory: the script
  measures the checkout it belongs to, so another checkout's copy tests the wrong `HEAD`.
- Besides the automatic revert of a confirmed culprit (below), one merge skips the merge gate:
  the watch's own lowering, a change to `scripts/quality_baseline.json` alone, written from what a
  green run on main measured.
- Full gate, after the merge: `scripts/main_watch.py` (one pass; the coordinator runs it
  continuously) fetches `origin/main` and, when it moved, calls `scripts/post_merge.py` once
  on the newest commit. That runs `check_all.sh --tier full` in a clean worktree and writes
  `<sha>.json` (result, duration, per-step times) and `latest.json` in the health directory
  (`$SOYEHT_MAIN_HEALTH_DIR`, else `.cache/main-health` of the main checkout; one place, `gate_base.main_health_dir`). It reads
  the `Verification change:` and `Test growth allowance:` lines from the squash commit message, as
  the pre-merge gate reads them from the PR body, so the merge must keep those lines in the commit body. When it
  is red it reruns the failing step once (never `e2e:tcc-check`, which cannot be judged without the suites: main
  stays red with no culprit until a person looks; a pass is recorded as flaky and blames no commit, and
  the steps the failed run never reached still run), then finds the culprit commit by running only the failing step on the commits since the last
  green main (`last_green.json`: a `pass`, or a `needs-measurement` run, where every step passed
  and only the editor measurement on the VM is missing). A probe first runs the steps its step
  reads from earlier in the run (`PREREQUISITES` in `post_merge_gate.py`: the builds of the engine
  programs for the suites and the Swift tests, the TCC snapshot), so no commit is judged against
  programs built from another one. Before it names any commit, even when the range holds only
  one, it runs the failing step the same way on the last green main, on today's host (the control
  run). A control that fails is run once more, as the head was. A step that fails both times is the
  host's or the environment's (a network failure during an install, a full disk, a toolchain
  update, stale programs): the run is recorded as `host`, no commit is blamed and nothing is
  reverted. A control that cannot run blames nobody either, and the note keeps the commits since. Only
  a step that passes on the last green main and fails at the head can have a culprit. The search can
  still end at a commit that cannot reach the failing step, because a busy host failed a probe: for
  a step of the `engine` or `timing` area, a commit whose changed paths do not select the engine by the
  rules of `gate_plan.py` (`can_break`, `CROSS_READS` and the vector readers included) is not a culprit.
  Two lists adjust those rules for the search alone: `NOT_READ_BY_THE_ENGINE` (three files the plan selects
  everything for, and no engine step reads) and `READ_BY_ENGINE_TESTS` (`apps/desktop/crates/`, which an
  engine test walks: it can break the `engine` steps, never a `timing` one).
  The run is recorded as `host`, with that commit under `cleared` and the host's load after the search.
  Any other commit is named only when the step, run once more, passes on the commit before it and then
  fails on it again. A failure before it is `host` and a pass on it is `flaky` (both count toward
  `chronic`); a run that says nothing leaves the commit a candidate, which is never reverted.
  `main_watch.py --apply` then reverts a
  single confirmed culprit: a branch `main-watch/revert-<sha>`, a pull request "Revert <subject>" naming the failing step, the
  two commits and the log file (no text of the log, which is local and unscanned), merged with
  `gh pr merge --squash`. It does not revert an ambiguous culprit (candidates),
  a flaky or `host` run, a revert, or a revert that does not apply, and it never forces a push or touches
  another branch; `--dry-run` is the default. The revert also reverts the baseline lowerings merged
  after the culprit; when one does not apply, nothing is reverted (`red-not-reverted`, with the
  reason). A revert made by hand does the same. It writes `watch.json` in the health directory, with
  the flaky steps that are `chronic` (2 or more flakes in the last 10 runs, from `flakes.json`): fix
  them, never skip them. With
  `--remote HOST --remote-root PATH` the engine, desktop, e2e and timing steps run on a Linux host
  through `scripts/remote_gate.sh` (`docs/dev-local.md`). `post_merge.py --mac` is the Mac-only run for what
  that leaves unchecked on macOS (the e2e suites with the TCC guard, the engine's clippy, build and tests): the
  coordinator runs it once a day and on demand, agents do not. It writes `mac.json` in the health directory,
  names the failing steps and the log, and never causes a revert. The plan prints a warning while
  `latest.json` says main is red, and a note while it says flaky or `host`. The editor measurement on the VM is collected separately,
  when the editor hash changes. Run `--tier full` yourself before a merge when you want
  certainty.
- Red main is fixed by the automatic revert of a confirmed culprit. Its author re-lands a
  fixed change (a new pull request through the fast gate); when the revert could not be made,
  they fix forward or revert by hand within the hour. No other change merges into the
  affected area while main is red. A `host` result has no culprit to revert: `main_watch.py`
  exits 1 and `watch.json` says `host`, which tells the coordinator to fix the environment; the
  pass stays open, so a later pass, or `post_merge.py --force`, runs the head again (a pass comes
  back to it no sooner than `HOST_RETRY_SECONDS`).
- Review: `gate_plan.py` prints `review: required` when a change touches the engine core
  (`soyeht-engine` `core*`, `dispatch*`, `server*`, `agents/`, and `soyeht-store`), the
  protocol and `contracts/profiles.json`, an editor, security-sensitive code (all of
  `soyeht-platform/src`, `soyeht-ptyd`, `soyeht-vcs/src/carry` (git on a repository another machine
  chose) with the tests of what it refuses (`carry_hooks`, `carry_refusals`, `hostile_repository`),
  `moves` (who may start such a clone), `auth`, `pairing`, `push`, `network`, `ui_attestation`,
  web permissions), dependencies (`Cargo.toml`, `Cargo.lock`, `Package.swift`), a ratchet exception
  (`quality_baseline_justifications.json`, `dead_pub_allowlist.json`,
  `mac_path_fields_allowlist.json`) or the gate scripts and their tests. A required review is done by a second
  agent before the merge. An `optional` change merges on a green fast tier with no separate
  reviewer.
- Security tests (`docs/security-testing.md`): `security:fuzz` and `security:attacks` (fast and full
  tier) and `security:fuzz-long` (full tier) attack the parsers of bytes a peer chose, the
  handshake and roles, pairing, every path a method takes, web addresses and the commands the
  engine starts. A new parser of such bytes gets a fuzz target, and a new method that takes a path
  or an address, or a role rule, is covered by the matrices of `attack_paths` and `attack_wire`,
  in the same PR.
- Build cache: when `sccache` is installed (`cargo install sccache --locked`), `check_all.sh`
  uses it with `CARGO_INCREMENTAL=0`. Give every worktree its own target directory, never a
  shared one.
- Step times of every run go to `.cache/gate-timings.json`
  (`uv run python scripts/gate_timings.py top`).
- The ratchets compare with the merge-base of `origin/main` and `HEAD`. They fail
  if it cannot be resolved, so run `git fetch origin main` first. Pass
  `--base FULL_OID` to override it.
- Rust: `export PATH="$HOME/.cargo/bin:$PATH"; (cd engine && cargo build --workspace)`.
  Add `--features soyeht-engine/contract-checks` to build or test with the contract checks on, as
  the merge gate does.
- Linux and Windows engine checks (not gate steps): `scripts/check_engine_linux.sh` and
  `scripts/check_engine_windows.ps1`, or `scripts/vmpal_check_engine.sh` from a Mac
  (`docs/platforms.md`). New platform-specific code goes behind `soyeht-platform`
  or a `cfg` module with the same public shape on every system; where a feature
  cannot exist on a system it returns a typed `Unsupported` error.
  The merge gate lints `soyeht-platform`, `soyeht-process`, `soyeht-ptyd`, `soyeht-mcp` and
  `soyeht-service` for `x86_64-pc-windows-msvc` when `rustc` can build for that target (`rustup target add`,
  or listed in `scripts/linux-gate.nix` on a host with no `rustup`), and
  `soyeht-engine` and `soyeht-cli` as well when the host also has a C compiler that targets
  Windows (their dependencies compile C); `scripts/check_engine_windows.ps1` checks all of
  it on Windows itself. The desktop's Windows build is checked too: `desktop:clippy-windows`
  clippy-checks the whole workspace for the same target when the host has a C compiler that
  targets Windows, and otherwise `cargo check`s the crates that build without one
  (`soyeht-client`, `soyeht-webview`, `ztracing` and `wayland-protocols-plasma`). A step that checks
  less than its name says (no target, no Windows C compiler) prints `check_all: SKIPPED STEP: REASON`,
  records the reason in the timings and names the step in the run's summary: a skip is visible,
  never a quiet pass.

## Repository hygiene

- Write everything in the repository in English: code, comments, docs, commits
  and PRs.
- Add no AI attribution in commits, PR titles or PR bodies: no co-author
  trailers and no "generated by" lines. `forbidden_terms.py` rejects them.
- `scripts/check_repo_files.py` fails on archives, executables, logs and other binaries
  outside the directories it allows (fonts, icons, the PNGs of `docs/archive/reports/`), on any file
  over 1 MB, and on such a file that any commit of `BASE..HEAD` added, even if a later
  commit removed it: it would stay in every clone. A kept exception goes in its
  `ALLOWED_FILES` with a reason.
- Never commit `benchmark/`. It is private local analysis and is ignored.
- Legacy app: the owner's Mac also runs an older app that is not this repository. Its bundle
  identifiers are `com.soyeht.mac` and `com.soyeht.mac.dev`, its program is
  `/Applications/Soyeht.app`, and its data is in `~/Library/Application Support/Soyeht` and
  `~/Library/Application Support/Soyeht Dev`. Every machine identifier of the rewrite (bundle
  id, service label, data directory, application id) contains "next", for ever (ADR 0112).
  Never use, read, write, migrate, open, install over or delete any legacy identifier or path.
  `scripts/legacy_guard.py` refuses them in installers, and `scripts/check_legacy_isolation.py`
  fails on a profile value without "next" and on any file that names a legacy one.
- Never commit secrets or machine-specific values: tokens, keys, team IDs, VM
  addresses or the restricted vocabulary. Pass them through the environment, or keep the
  vocabulary in the file the lookup above reads. The Apple development team reaches the Mac and
  iPhone builds only as `SOYEHT_DEVELOPMENT_TEAM` in the environment (`scripts/check_mac.sh --sign`,
  `scripts/check_ios.sh --sign`); the Xcode projects hold no team. In examples, tests and reports
  write a placeholder such as `<TEAM_ID>` or `ABCDE12345`.
- The pre-push hook and the precheck are the last check before a commit leaves the machine. Do
  not name or quote a restricted term in a commit, a PR, an issue or a review comment to explain
  a failure: cite the file and line the scanner printed.
