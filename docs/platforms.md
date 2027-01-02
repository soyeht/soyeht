# Platforms

The engine (`engine/`, the Rust workspace) builds and passes its tests on macOS,
Linux and Windows. The native apps are Swift on macOS and iOS; Linux and Windows
have the desktop client (`apps/desktop`, Rust with GPUI, ADR 0084), which the same
check scripts format-check, lint and test.

| Platform | Engine builds | Engine tests | Desktop client | Check script |
| --- | --- | --- | --- | --- |
| macOS (Apple silicon) | yes | yes | builds (development only) | `scripts/check_all.sh` |
| Linux (Ubuntu 26.04, arm64) | yes | yes | yes | `scripts/check_engine_linux.sh` |
| Windows (11 24H2, arm64) | yes | yes, see "Tests" | yes | `scripts/check_engine_windows.ps1` |

Behaviour that exists on only some systems sits behind `cfg` and keeps the same
public shape everywhere. The calls that differ for the local endpoint, owner-only
files and the user's identity live in `engine/soyeht-platform` (ADR 0086). Where a
feature cannot exist on a system, it returns a typed "unsupported" error; it never
does nothing silently.

## What differs

**Linux** (ADR 0085)

- A local client is accepted when it runs as the engine's own user. Only macOS can
  also prove that the peer is the signed Soyeht app, so on Linux and Windows no local
  client counts as a signed UI and `pane.experiment.*` stays refused. Starting or deciding a
  pairing and revoking a device stay refused on Windows (ADR 0162, 0163). On Linux they are the
  local human's, and a pairing is approved only with the code the new device shows (ADR 0164): the
  new device must connect through the tailnet interface from another node, the engine asks the
  local `tailscaled` who it is (`/var/run/tailscale/tailscaled.sock`; with no daemon, or Tailscale
  in userspace mode, nothing pairs), and the engine marks itself non-dumpable.
- Moving a project entry to the trash is unsupported (the caller asks before deleting
  permanently). Reading the macOS keychain and browser cookies for usage sources is
  unsupported; those sources report it as such.
- A new terminal pane starts `$SHELL` as a login shell, else the shell the account names in the
  user database (macOS always starts `zsh`).
- The tailnet address watcher recognises the `tailscale0` interface.

**Windows** (ADR 0086)

- The local endpoint is a loopback port guarded by a secret in an owner-only file
  (contract 08, section 2.5), not a Unix socket. Client and listener prove to each
  other that they know the secret without sending it.
- The skill folders are linked into each harness's folder with a directory symbolic
  link when the account may create one and with a junction otherwise, so skills need
  no special privilege on Windows.
- Terminals run on a pseudo console (ConPTY). Every process the supervisor starts
  lives in a job object that ends with the supervisor, so no guardian process exists
  and closing a terminal also ends processes the person detached from its shell.
- A console program that reads its input as key records or wide characters gets typed and pasted text
  unchanged, accents and characters outside the BMP included. One that reads bytes gets them in the code
  page it has set; with UTF-8 that is the same text, except that a character outside the BMP (an emoji)
  becomes two replacement characters (U+FFFD). The supervisor writes the UTF-8 it is given, sets no code
  page and makes no key records. Measured on Windows 11 build 26300, ARM64 only: the x86_64 build was compiled
  and not run, and builds 26100 and 26200 were not measured.
- Data folders get a protected ACL for the user and the system. Agent file access
  opens each folder and file as the link it may be and refuses links; it cannot be
  descriptor-relative, so a folder swapped for a link between two steps is the one
  race it cannot close.
- Unsupported, with a typed result: the list of local servers (`lsof`; the poller
  never scans and `servers.local.list` answers `platform_unsupported`), cleaning a
  task worktree (the processes inside it cannot be listed), moving to the trash,
  reading the macOS keychain and browser cookies, the signed-UI check.
  Writing over a read-only file is refused.
- The default shell is `%COMSPEC%`. The engine does not ask a login shell for `PATH`, so it
  keeps no remembered launch `PATH` (`launch-path`) either.

**Android** (ADR 0134)

- The engine does not run on Android. The phone is a paired device (`apps/android`), and its Rust
  core (`soyeht-android`) builds the same crates the desktop client uses, for
  `aarch64-linux-android` and `x86_64-linux-android`. `soyeht-platform` therefore compiles there:
  the kernel is Linux, so the process tree and the no-replace rename are the Linux ones, and a
  crash report carries no stack frames because Android's C library has no `backtrace`.
- Android's C library exports `renameat2` only from API 30 and the phone's `minSdk` is 26, so the no-replace
  rename calls the kernel directly (`syscall`) there. The phone's core never reaches it: only the engine's
  editor uses `rename_no_replace`.
- The local endpoint, the service seam and the detached start are never used by the phone; they
  keep the Unix code they have on Linux.

## Starting the engine

The engine listens before it waits for anything the system or the person's environment
can make slow. Two things used to hold the socket back for seconds on a busy machine:

- The `PATH` of the person's interactive login shell (it reads the person's startup
  files). The engine remembers the last answer in `launch-path` in its data directory,
  uses it at once, and asks the shell again on a thread. Only a first start, which has
  nothing remembered, waits for the shell when something needs the `PATH`. A shell
  that fails keeps the remembered `PATH` and reports the failure in the harness
  catalogue. A catalogue rescan asks the shell again on its own thread, and every other
  request keeps using the previous answer meanwhile, so nothing under the Core lock
  waits for the shell. The shell asked is the preferred shell
  (`soyeht_platform::user::preferred_shell`, the same rule the terminals use on Linux): a usable
  `$SHELL`, else the one the account names in the user database unless it refuses logins, else
  `bash`, else `sh`, because a program a desktop session started may carry no `$SHELL`, or a
  stale one. Windows has no login shell to ask.
- The file-event stream of the user's skill folder. The system's file-event service
  can take seconds to start a stream. It starts on its own thread and the folder is
  read by polling until it is live, then once more.

## Starting the engine from the desktop window

When the login services are not installed or not running and the desktop client finds nothing at
the engine endpoint, it starts `soyeht-ptyd` (unless it answers) and `soyeht-engine` itself, from
the folder of its own executable, with `--data-dir` set to the directory it resolved, and connects
(ADR 0102). The programs are started by `soyeht_platform::process::detached::spawn_detached`, so
they outlive the window: a session of their own on Linux, a hidden console and a process group of
their own on Windows (outside the launcher's job when the job lets them go). Their output goes to
`logs/engine.log` and `logs/ptyd.log` in the data directory, and `desktop-start.lock` there keeps
two windows from starting two engines. `SOYEHT_ENGINE_SOCKET` turns this off. A missing program
or a failed start is a line under the top bar that names the program, and a `desktop.engine_start_failed`
log line with the kind of the failure.

## Notifications from the desktop window

When an agent starts waiting for a permission or an answer and no window of the desktop client has
keyboard focus, the client raises a system notification: the title "Agent needs your input" and the
line "<pane> · <workspace>" (ADR 0103; the rule is `contracts/vectors/agent-attention.json`, shared
with the Mac). Linux needs a notification service on the session bus (GNOME, KDE and the common
desktops run one); Windows shows a toast. A click selects the pane and asks the window system to bring the
window forward, which GNOME under Wayland refuses (the pane is then selected for when the window is
in front); the click is a `desktop.notification_clicked` log line. `SOYEHT_NOTIFICATIONS=off` turns them off for a run;
a failure is a `desktop.notification_failed` log line with its kind. The Windows toast carries the
PowerShell application identity until a packaged build registers its own.

## Follow-up: the update check's `curl`

The Windows and Linux app's update check (`apps/desktop/crates/soyeht-client/src/update.rs`) runs
`curl` with its own command line, apart from the engine's one builder (`soyeht_process::curl`,
used by the usage readings and the image adapters). It already starts `curl` with `--disable` and
resolves `curl` through `soyeht_process::curl::system_program()`. Moving its command line to the
builder is a follow-up, left out of the avatar work for scope, not for any difference in what it
needs.

## Tests

Tests that need a POSIX shell, `ps`, `perl`, permission modes, or a shell script as
a fake program run on Unix only (they are marked `cfg(unix)`). The fakes the engine
rig needs are Rust programs, so the rig itself runs on Windows. Windows has its own
supervisor tests for terminals, pipe processes and jobs
(`engine/soyeht-ptyd/tests/supervisor_windows.rs`). Tests that create symbolic links
need the right to create them on Windows (Developer Mode, or an elevated shell).

## Release builds

The version is one number, `productVersion` in `contracts/release.json` (ADR 0115), with a `buildRevision`
(0 to 99) for uploading the same version again. `uv run python scripts/release.py show` prints them and
the Mac and iOS build number (`(major * 1_000_000 + minor * 1_000 + patch) * 100 + revision`,
`CFBundleVersion`); `bump major|minor|patch|revision` raises it everywhere and regenerates; `check`
fails when a Cargo manifest or lockfile, the npm package or an Xcode project disagrees.
Windows takes the first three fields of the file version from the desktop package's version, which is the
same number, and the fourth from the revision. The script does not tag, push, build or sign. A whole release (the packages of the three systems, the checksums, the signed update manifest and the draft GitHub release) is ordered by `scripts/release_flow.py` and written up in [docs/release.md](release.md). The Linux packages are built by `scripts/package_linux.py` ("Linux packages" below), the Mac package by `scripts/package_mac.py` ("The Mac package" below) and the Windows installers by `scripts/package_windows.py` ("Windows packages").

A release made by `package_mac.py`, `package_linux.py` or `package_windows.py` is built with `--remap-path-prefix` for the builder's source, home, cargo and rustup folders (`package_common.release_environment`), so no path of the build machine ends up in a program (the C libraries get `-ffile-prefix-map` too, and a Windows release compiles its C with clang, so LLVM is needed for x64 as well as Arm).

Both cargo workspaces (`engine/` and `apps/desktop/`) have a `[profile.release]` with
`codegen-units = 1` and `strip = "symbols"`, and both have `lto = "fat"`. The window's has
`opt-level = 3` (fat LTO made it 7% smaller and 4% faster on the terminal reflow). The engine's programs have
`opt-level = "s"`, so they are a fifth smaller (`soyeht-engine` 27.3 MB to 22.1 MB on macOS arm64, which is
1.2 MB less in the disk image), and the crates that do work in bulk are `opt-level = 3` in
`[profile.release.package.*]`: the editor and what it scans and parses with (`memchr`, the `regex` family,
`aho-corasick`, `tree-sitter`), the hash of the executable (`sha2`), SQLite (`libsqlite3-sys`, C compiled by the build
script at the package's level) and the avatar build's pictures (`soyeht-avatar-build`, `soyeht-avatar` and the PNG
crates). A crate of generic code, such as the terminal's parser (`vt100`) or JSON (`serde_json`), is compiled
inside the program that uses it, at that program's level, so an override of it does nothing (the parser measured
124 MB/s against 146 MB/s). The editor benchmark (`check_editor_performance.py --rust`) measured 38 ms (open 100k
lines) and 57 ms (search 1 GB) before, and 39 and 58 ms after. `panic` stays
`"unwind"`, written out so nobody changes it by accident: the engine recovers a poisoned small lock
(a poisoned Core lock is logged and ends the engine with exit code 70, so the service manager starts a
new one, ADR 0159), joins a panicked thread and reports a panicked task as a failure of that task, and `abort` would
turn each of those into the death of the whole process (and of every terminal the supervisor
holds). Build with `cargo build --release --locked -p soyeht-engine -p soyeht-ptyd -p soyeht-cli -p soyeht-mcp -p soyeht-service`
in `engine/` (the engine needs `soyeht-mcp` next to it; a whole-workspace build also makes the
`soyeht-fake-*` programs that only tests use, and they are not shipped) and
`cargo build --release --locked` in `apps/desktop/`. A package puts `soyeht-desktop`,
`soyeht-engine`, `soyeht-ptyd` and `soyeht-mcp` in one folder: the desktop starts the engine and the
supervisor from the folder of its own executable. The engine's `contract-checks` and
`test-hooks` features, and their `test-support` features below them, are off unless named, so a
release has none of them. The desktop's `dev-tools` feature (the fixture replay and the surface
gallery) is off by default and only the examples that need it ask for it, so a packaging step
builds with the default features and never passes `--features dev-tools` or `--all-features`.

A package that starts the engine at login also ships `soyeht` (the command line), which
registers the services: `soyeht service install --programs DIR` on the Mac, Linux and Windows, a
launchd user agent, a systemd user unit or a Task Scheduler task per program (ADR 0114,
`docs/contracts/13-service-seam.md`). On Windows the package also ships `soyeht-service-host.exe`
in the same folder: the task starts it, and it starts the engine or the supervisor with no window.

`soyeht uninstall` is the matching removal on all three systems: it stops the engine and the
supervisor of the profile and unregisters them, and keeps the person's data. `soyeht uninstall
--delete-data` also deletes the profile's data directory, after the person types the profile's name
(`--yes` skips the question for a script). The project folders Soyeht made in it stay unless
`--delete-projects` asks for them too; on a Mac it
also deletes the app's settings, web pane logins, the access to paired machines, and the voice
provider keys (unless another profile still has data on the Mac), which the Mac keeps outside that
folder. The window also asks each paired machine to forget
this computer. It touches only the profile's own names and directory, all of which carry
"next", and never the older app's. Deleting the programs themselves is the package's job
(docs/contracts/13-service-seam.md, section 7, which lists what stays).

When the window itself asks for the removal, what that run could not do is shown in a message, and
its log is kept in `soyeht-next-uninstall/` under `~/Library/Logs` on macOS, `%LOCALAPPDATA%` on
Windows and `~/.local/state` (or `$XDG_STATE_HOME`) on Linux until an uninstall finishes
(contract 13, section 7).

When something breaks, `soyeht diagnostics` prints a report to paste into an issue: the product
version, the system, the profile, whether the engine and the supervisor run, the readiness
checklist, and the last lines of the engine, supervisor and desktop logs, with every path, user
name, address and token taken out (`--lines N`, 40 by default). It works with no engine running
(docs/contracts/14-diagnostics.md).

The desktop binary, `soyeht-desktop`, is a window program in a Windows release: it opens no
console. Its log lines (`soyeht_platform::log`) go to standard error, which a shell can redirect
(`2> soyeht.log`; a debug build keeps the console), and always to `logs/desktop.log` (see "The
desktop client's log" below). When the window cannot open or the profile directory cannot be
resolved, the person also gets a message box, since there is no window and no console. A missing
engine is not one of them: the window shows it.

### The Mac package

`uv run python scripts/package_mac.py` makes the production Mac app from a clean checkout (ADR 0120):
the six engine programs in release for Apple silicon (`soyeht-engine`, `soyeht-ptyd`, `soyeht`,
`soyeht-mcp`, `soyeht-avatar-build` and `soyeht-powerd`, built with `SOYEHT_BUILD_PROFILE=prod`), the app in Release, the programs inside it
in `Contents/MacOS`, every program signed under its identifier and then the app (hardened runtime,
secure timestamp, the entitlements of `apps/mac/Soyeht.entitlements`, never `--deep`), the app
notarized and stapled, and `dist/soyeht-<version>-macos-aarch64.dmg` with its `.sha256`, signed,
notarized and stapled. The version is `contracts/release.json`; `dist/` is ignored. The bundle is
`Soyeht Next.app` (`displayNames` in `contracts/profiles.json`; `Soyeht.app` is the older app's name) with the identifier `com.soyeht.next.mac`.
It is Apple silicon only (the dictation engines are built on MLX).
The app's executable is stripped, as Xcode does for an archive, before it is signed (the Rust
programs are stripped by their profile): 38 MB of names that nothing reads at run time, a fifth of
the image. Its debug symbols are saved first, with the same UUID, as
`dist/symbols/soyeht-<version>-macos-aarch64.dSYM.zip` (`dist/ad-hoc/symbols/` for an ad hoc
build): keep it with the release, since it is the only way to name the frames of a crash. It is
not part of the package, and the release flow does not collect it.

A finished package has a size ceiling in `scripts/package_sizes.json` (bytes, about 3% over what was
measured; see `docs/reports/package-sizes-2026-11-02.md`). The three packaging scripts fail when a
package is over its ceiling, or has a name that is not a kind of the file, so a growth is a
decision written in that file with its reason. A package more than 10% under its ceiling only
prints a warning to lower the number. A kind with `null` has not been built yet and is not
checked. The Mac script measures the image before it signs and notarizes it (counting what the
signature and the ticket will add), so an image over its ceiling fails before the notarization is
paid for, and measures the finished image once more.

| Variable | Holds |
| --- | --- |
| `SOYEHT_MAC_SIGNING_IDENTITY` | The name or SHA-1 of a "Developer ID Application" certificate. The script never looks one up in the keychain. |
| `SOYEHT_DEVELOPMENT_TEAM` | Its ten-character team identifier (the same variable the Dev builds use). The engine attests the app by team. |
| `SOYEHT_NOTARY_PROFILE` | A keychain profile made once with `xcrun notarytool store-credentials`. No password is ever in a variable. |
| `SOYEHT_NOTARY_KEY_FILE`, `SOYEHT_NOTARY_KEY_ID`, `SOYEHT_NOTARY_ISSUER` | Instead of the profile: the path of an App Store Connect API key (`.p8`, kept outside the repository), its key identifier and the issuer identifier. The profile wins when both are set. |

`--ad-hoc`, or no identity in the environment, runs the whole pipeline signed ad hoc, skips
notarization with a banner, and writes to `dist/ad-hoc/` so it cannot be taken for the release;
`--release` fails unless all three variables are set; `--reuse-build` skips the two compiles of an
earlier run. The run ends with checks that open nothing: `codesign --verify --deep --strict`, the
identifier, team and runtime flag of every program, the entitlements (exactly
`com.apple.security.device.audio-input` on the app, none on a program except `cs.disable-library-validation` on `soyeht-avatar-build`, ADR 0120), `lipo -archs`, the bundle's
version, a read-only `hdiutil attach -nobrowse` of the image, and `spctl --assess` of the app and
the image (an ad-hoc build is rejected there, as it should be). The script's exit status is
non-zero when any check found a problem.

The app starts its engine from its own bundle, with the person's consent, by running the bundled
`soyeht service install --programs <Contents/MacOS>` at first launch. At every later launch it runs
`soyeht service status --programs <Contents/MacOS>` and installs again only for a service whose
definition is not current, so a moved app repairs its registration and a person who stopped the
services does not find them started again. It does not register from a disk image
or a translocated path. "Uninstall Soyeht…" in the app menu removes the registration, keeps the data
unless asked and moves the app to the Trash. `soyeht uninstall` removes the registration and keeps
the data, and leaves the app where it is unless `--remove-app` is given (run it before dragging the
app to the Trash by hand); an app dragged to the Trash without it ends the engine and the
supervisor by themselves within about a minute (ADR 0130) and leaves an inert registration. On Linux a
removed package ends them the same way, and they take their units with them.

The desktop's assets live in `apps/desktop/packaging/`. The icon is the Mac app's
(`apps/mac/Resources/Assets.xcassets/AppIcon.appiconset`, itself generated by
`scripts/generate_app_icons.sh`): `generate_icons.py` repackages those PNGs without resizing them.

| File | Use |
| --- | --- |
| `windows/soyeht.ico` | The icon (16 to 256 pixels). |
| `windows/soyeht.rc` | The resource script `crates/soyeht-desktop/build.rs` embeds in the executable on Windows, through `embed-resource`: the icon and the version information. |
| `windows/revision.h` | Generated from `contracts/release.json` (never edited): the build revision, `VERSION_REVISION`, which `soyeht.rc` puts in the fourth field of the version. |
| `linux/icons/hicolor/<size>x<size>/apps/soyeht.png` | The icon in the freedesktop theme layout (16 to 512 pixels), to install under `share/icons`. |
| `linux/com.soyeht.next.metainfo.xml` | The AppStream description of the application (id `com.soyeht.next`). It carries no version: `scripts/package_linux.py` writes the release line. |
| `linux/AppRun`, `linux/deb/` | The AppImage's entry point and the `.deb`'s maintainer scripts (ADR 0121). |
| `linux/com.soyeht.next.desktop` | The launcher entry, to install under `share/applications`. Its file name and `StartupWMClass` are the production application id `com.soyeht.next` (`appIds` in `contracts/profiles.json`), which the window sets; its `Icon` is the icon name `soyeht`. The entry is for the production profile: a Dev build sets the application id `com.soyeht.next.dev`, so it needs an entry of its own (`StartupWMClass=com.soyeht.next.dev`) or none. |

`uv run python apps/desktop/packaging/generate_icons.py` writes the files and `--check` fails when
they are out of date. The Linux `.deb` and AppImage are built from these files (next section).

The build id is the package version plus the short commit, `0.1.0+a1b2c3d4e`. `build.rs` reads the
commit from git; `SOYEHT_BUILD_COMMIT` overrides it for a build from a source archive, and a build
with neither says `unknown`. Preferences shows it at the foot of its sidebar. The Mac app shows only
its marketing version there.

## Linux packages

`uv run python scripts/package_linux.py` builds the production profile (`SOYEHT_BUILD_PROFILE=prod`,
application id `com.soyeht.next`) in release mode and writes, below the ignored `dist/`,
`soyeht-<version>-linux-<arch>.deb` and `soyeht-<version>-linux-<arch>.AppImage` for the machine's
architecture (`x86_64` or `aarch64`; build each on its own). The version is `contracts/release.json`.
Options: `--format deb|appimage|server|all`, `--skip-build` with `--engine-target` and `--desktop-target`
for programs already built, `--runtime FILE` for the AppImage runtime (otherwise the pinned release
of `AppImage/type2-runtime` is downloaded and checked by hash) and `--max-glibc`. The decisions are
in ADR 0121. The `.deb` needs only Python; the AppImage needs `mksquashfs` (`squashfs-tools`); both need
`readelf`.

**Build in the oldest base.** A program needs the glibc of the machine that built it, and the script
refuses a build above `--max-glibc` (2.35). A release is therefore built in an Ubuntu 22.04 userland,
with the packages of the section above, `rustup` and `squashfs-tools`. `scripts/package_linux_rootless.sh` makes that userland without root (below). The `.deb` says
`libc6 (>= X)` for the glibc the programs really need.

*Building without root.* `bwrap` (bubblewrap) and `curl`, `git`, `tar` are all it asks of the host:
`scripts/package_linux_rootless.sh [--format deb|appimage|server|all]` unpacks the Ubuntu 22.04 base image of
the host's architecture into `~/.cache/soyeht-package-base` (`SOYEHT_PACKAGE_BASE`), checks it against
Ubuntu's `SHA256SUMS`, installs the build libraries with `apt` inside a user namespace, installs
`rustup`, copies the committed sources (`git archive HEAD`) and runs `package_linux.py` there; the
packages come out in `dist/`. The first run downloads about 1.5 GB and builds from scratch (about
15 minutes on 8 cores); later runs reuse the toolchain and the build folder. On a Nix host, `bubblewrap`
comes from `nix-shell -p bubblewrap`, and `SOYEHT_PACKAGE_BASE` can point to a RAM disk when the disk
is small.

*Checking a build.* `dpkg-deb -I` and `-c` list the `.deb`; `apt-get -s install ./file.deb` simulates
the install and its dependencies without root; with no root, `dpkg --root=DIR --force-not-root
--force-depends --force-script-chrootless -i file.deb` runs a full install, `-r` and `-P` into a
private folder, maintainer scripts included; `desktop-file-validate` and `appstreamcli validate
--no-net` check the launcher entry and the metainfo; an AppImage runs with
`--appimage-extract-and-run` where FUSE is missing.

| | `.deb` | AppImage |
| --- | --- | --- |
| Programs | `/usr/lib/soyeht/`, with `/usr/bin/soyeht` and `/usr/bin/soyeht-desktop` linked to it | copied by `AppRun` to `~/.local/share/soyeht-next-appimage/programs` once per build, and run from there |
| Install | `sudo apt install ./soyeht-<version>-linux-<arch>.deb` | `chmod +x` the file and run it. It mounts itself with FUSE (`fusermount`, from `fuse3` or `fuse`); without FUSE run it with `--appimage-extract-and-run` |
| Login start | `soyeht service install` once, as the person | `./soyeht-<version>-linux-<arch>.AppImage soyeht service install` once |
| Command line | `soyeht ...` | `./soyeht-<version>-linux-<arch>.AppImage soyeht ...` |
| Remove | Preferences > Setup > Uninstall Soyeht… (or `soyeht uninstall`), then `sudo apt remove soyeht` | Preferences > Setup > Uninstall Soyeht… (or `./soyeht-<version>-linux-<arch>.AppImage soyeht uninstall`), then delete the file |

**Removing a `.deb` and leaving nothing**, in this order:

1. Each person who used it, before the package goes: Preferences > Setup > Uninstall Soyeht… with
   "Delete my data" (or `soyeht uninstall --delete-data`). The project folders Soyeht made are kept
   unless the box for them is checked (`--delete-projects`).
2. `sudo apt remove soyeht`.
3. `sudo apt autoremove` removes the tools that came with the package (`git`, `nodejs`, `npm` and
   what they pull) when nothing else uses them. The product never runs it.

A person who did not do step 1 still has the data, in `~/.local/share/soyeht-next` (under
`XDG_DATA_HOME` when that is set), and no program left to delete it: delete that folder by hand,
with the project folders in it.

Neither format registers the login services by itself, and both keep the person's data on removal
(`soyeht uninstall --delete-data` deletes it). Because the units hold the path of the programs and
the programs sit in a path that does not move, an AppImage can be renamed or upgraded without
breaking them; a unit whose program has gone is skipped at login (`ConditionPathExists`) and not
restarted (`RestartPreventExitStatus=`, contract 13). A running engine keeps its old build after an
upgrade until `soyeht service stop` and `start`, or the next login.

*The server archive.* A machine with no screen takes `soyeht-<version>-linux-<arch>.server.tar.xz`
instead (`--format server`, and part of `--format all`): the command line, the engine, the supervisor
and the MCP server, an `install.sh` and the license documents, in one folder. It is built from the
engine's workspace alone, so `--format server` needs none of the window's libraries, and it needs only
what those programs link (the C library, at the same floor as the other formats). `install.sh` needs no
root: it copies the programs to `~/.local/lib/soyeht-next`, links `soyeht` in `~/.local/bin`, runs
`soyeht service install` and asks for the account to linger. It is not an update package: the update
manifest never offers it. `docs/server.md` is the guide for a person.

What the machine must provide, since the AppImage bundles no library and the `.deb` cannot see what
is loaded at run time: `libxcb1`, `libxkbcommon0`, `libxkbcommon-x11-0` and the sound library `libasound2t64` (`libasound2` before Ubuntu 24.04; `alsa-lib` on Fedora and Arch) (linked), Vulkan
(`libvulkan1`, and `mesa-vulkan-drivers` on a machine without a vendor driver) and
`libwayland-client0` (loaded), `libegl1` and `libwayland-egl1` for the OpenGL fallback, and for web
panes GTK 3 and WebKitGTK 4.1 (`libgtk-3-0t64`, `libwebkit2gtk-4.1-0` on Ubuntu 24.04). The `.deb`
declares the linked libraries, the first two loaded ones and `curl` (the update check) as `Depends`,
and the rest, with `git`, `nodejs` and `npm` (the Setup page's required tools), as `Recommends`. An AppImage on a machine
without the sound library says which package to install and does not start the window.

## Windows packages

`uv run python scripts\package_windows.py` (run on Windows, where `uv` comes from `winget install astral-sh.uv`; plain `python` works too, as the script needs only the standard library; the machine can be x64 or Arm64, it builds both) compiles
the production profile (`SOYEHT_BUILD_PROFILE=prod`) for `x86_64-pc-windows-msvc` and
`aarch64-pc-windows-msvc` and writes, below the ignored `dist/`, `soyeht-<version>-windows-x86_64.exe` and
`soyeht-<version>-windows-aarch64.exe`: a per-user installer built by Inno Setup 6 from
`apps/desktop/packaging/windows/soyeht.iss` (ADR 0123, which weighs it against an MSI and an MSIX). The
version is `contracts/release.json`. Options: `--arch x86_64|aarch64|all`, `--skip-build` with
`--engine-target` and `--desktop-target` for programs already built (one target directory serves both
architectures), `--inno` and `--signtool` for the tools, `--require-signature`.

What the build machine needs: rustup with both MSVC targets, the Visual Studio Build Tools with the C++ tools
for x64 and Arm64 and a Windows SDK, Git, Python 3, LLVM on `PATH` (`winget install LLVM.LLVM`: a Windows release compiles its C with clang, which also keeps the builder's paths out of the programs), and Inno Setup 6.7 (`winget install JRSoftware.InnoSetup
--scope user`; the script looks in the usual folders, else `SOYEHT_INNO_COMPILER`). Before it packs anything the script reads the header of
each program and stops when one is for the other processor, or when the window or the service host would
open a console.

| | |
| --- | --- |
| Needs | no administrator. An x64 installer also opens on Windows on Arm (it runs the x64 programs); an Arm64 one opens only on Arm |
| Programs | `%LOCALAPPDATA%\Programs\Soyeht Next\`: `soyeht-desktop.exe` (no console), `soyeht-engine.exe`, `soyeht-ptyd.exe`, `soyeht-mcp.exe`, `soyeht-avatar-build.exe`, `soyeht.exe` (the command line) and `soyeht-service-host.exe`, with `LICENSE`, `NOTICE`, `THIRD-PARTY-NOTICES.txt`, `PRIVACY.md`, `PRIVACY-VOICE.txt` and `soyeht.png` |
| Start menu | one shortcut, "Soyeht" |
| Add or remove programs | "Soyeht", under `HKCU`, key `com.soyeht.next_is1` (`appIds.windows`) |
| Data | `%LOCALAPPDATA%\Soyeht.next`, outside the install folder; install, upgrade and removal keep it unless the person says otherwise |
| Login start | a box on the installer, **unchecked**: "Start Soyeht when I log in" runs `soyeht service install --programs <folder>` (contract 13 section 3). A silent install opts in with `/TASKS=loginstart`. Nothing is registered otherwise |
| Silent install | `soyeht-<version>-windows-<arch>.exe /VERYSILENT /SUPPRESSMSGBOXES /NORESTART [/TASKS=loginstart]` |
| Upgrade | run the newer installer; it replaces the programs in place and keeps the data and the person's choice about login start |
| Remove | Settings > Apps, or `"%LOCALAPPDATA%\Programs\Soyeht Next\unins000.exe"`; `/VERYSILENT` for a script, `/DELETEDATA` to delete the data as well |

*Upgrade.* The installer asks only the window to close (Windows' Restart Manager, so a window with an
unsaved dialog is not killed silently). It does not stop the engine or the supervisor, because restarting the
supervisor ends the person's terminals (contract 07). Windows lets a running program's file be renamed but
not overwritten, so the installer first renames each installed program to `NAME.exe.<n>.old`, writes the new
ones, and deletes the `.old` files it can. An engine or a supervisor that was running keeps running from its
renamed file, and the installer says so; the new build starts the next time it starts (`soyeht service stop`
and `start` for the registered tasks, or the next login; a supervisor restart ends the terminals). The
leftovers of a program still running are removed by the next install or the uninstall. The login tasks name
the same paths in every version, so they need no re-registration.

*Removal.* The window whose "Uninstall Soyeht…" opened the uninstaller closes itself. The uninstaller waits a
few seconds for the windows of the install folder: when one stays, it says that text not saved in it would be
lost and offers Retry or Cancel, and Cancel changes nothing. **A silent run (`/SILENT`, `/VERYSILENT`, a
package manager) asks nobody and ends the windows by force.** After the usual "are you sure" it asks whether to
delete the data too (default: No), in the words the apps use. It runs
`soyeht uninstall` (the tasks of the production profile, `Soyeht.Next.Engine` and `Soyeht.Next.Ptyd`, are
stopped and unregistered, and the power settings keep-awake changed are put back; ADR 0118; when the command
fails, the programs of the folder are ended and it is run once more, and only then are the tasks removed by
name), ends the engine and the supervisor the window started (they are in no
task) by their process identifiers, only those whose program is in the install folder, and with "delete" runs
`soyeht uninstall --delete-data --yes`, which keeps the project folders (the question says where they are). It then removes the programs, the shortcut and the registry key. A
silent removal keeps the data unless `/DELETEDATA` is given.

*Signing.* With none of the variables below the installers are built **unsigned**, with a loud message on
standard error; Windows SmartScreen then warns the person who runs one, which is fine for a test and not for a
release (`--require-signature` makes it an error). To sign, set one of:

| Variable | Meaning |
| --- | --- |
| `SOYEHT_WINDOWS_SIGN_THUMBPRINT` | SHA-1 thumbprint of a code-signing certificate in the builder's certificate store (an EV or OV certificate, or a hardware token) |
| `SOYEHT_WINDOWS_SIGN_AZURE_DLIB` and `SOYEHT_WINDOWS_SIGN_AZURE_METADATA` | Azure Artifact Signing: the path of `Azure.CodeSigning.Dlib.dll` and of the `metadata.json` that names the account, the endpoint and the certificate profile. The Azure credentials are the usual Azure ones of the environment (`AZURE_TENANT_ID`, ...) |
| `SOYEHT_WINDOWS_SIGN_TIMESTAMP_URL` | replaces the timestamp service (DigiCert's for a thumbprint, Microsoft's for Azure) |
| `SOYEHT_WINDOWS_SIGNTOOL` | `signtool.exe` (default: the newest Windows SDK) |

Every program is signed with `signtool sign /fd SHA256 /tr <timestamp> /td SHA256` and verified with
`signtool verify /pa` before the installer is built; Inno then signs the installer and its uninstaller with the
same command, and the installer is verified as well. A certificate, a password or a token is never in the
repository.

*A Certum certificate through SimplySign (not yet used for a release).* The Certum Open Source code-signing
certificate lives in Certum's cloud, not on the builder. **SimplySign Desktop** on the Windows host signs in with
a code from the SimplySign mobile app and then shows the certificate, as a virtual smart card, in the
**Current User** store of the Windows account that is signed in. So the flow is the thumbprint one above:

1. Install SimplySign Desktop on the host that runs `package_windows.py` and sign in (the mobile app gives the
   code). The session ends after a while, and a signing run that finds the card gone fails; sign in again first.
2. Read the thumbprint: `Get-ChildItem Cert:\CurrentUser\My -CodeSigningCert | Format-Table Thumbprint, Subject, NotAfter`.
3. `$env:SOYEHT_WINDOWS_SIGN_THUMBPRINT = "<thumbprint>"`, then `package_windows.py --require-signature` in the
   same account (a service or another user does not see the card). The default timestamp service works with it;
   `SOYEHT_WINDOWS_SIGN_TIMESTAMP_URL` can name Certum's.

Things to know before the first release, none yet tried here: SimplySign Desktop is an x64 program, so on a
Windows on Arm builder its sign-in on that machine is unconfirmed (signing does not depend on the architecture
of the programs, but this script builds and signs in one run, on one host); an Open Source certificate names a
person as the publisher, not the product; and a new certificate has no SmartScreen reputation, so the warning
can persist for the first downloads. Sign with a timestamp (the script always does), so the installers stay valid
after the certificate expires.

## Agents messaging each other

An agent pane of one harness can message a pane of another on every system, the same
way as on the Mac. Each ACP session gets the engine's own MCP server
(`soyeht-workspace`, the `soyeht-mcp` program installed next to the engine) in
`mcpServers`; the program connects to the engine through `soyeht_platform::local`
(the Unix socket, or on Windows the loopback endpoint file), so nothing about it differs
per system. A pane calls `list_agents` and `message_agent`; the engine queues the text,
and the recipient's harness receives a peer prompt that starts with a one-line header naming the
sender, the recipient and a message id once its input is clean. The engine refuses to open an agent whose `soyeht-mcp` is not
installed next to the engine, so build the whole workspace (`cargo build --workspace`),
not only `soyeht-engine`.

`engine/soyeht-engine/tests/agent_messaging.rs` proves the exchange end to end between
two fake harnesses named like Codex and Claude: each calls `list_agents`, a `message_agent`
from either reaches the other as an attributed peer turn, and the answer comes back the
same way. It is part of `cargo test` and so of both check scripts.

The real-harness checks (`scripts/e2e_real_acp.py`, `e2e_real_agent_messaging.py` and
`e2e_real_harnesses.py`) run on every system. Their services start through one seam,
`scripts/e2e_platform.py`: launchd on macOS, plain child processes elsewhere
(`SOYEHT_E2E_LAUNCHER=process|launchd` forces one), and a client reaches the engine
through the Unix socket or, on Windows, the loopback endpoint file of contract 08, section
2.5. They are opt-in (`SOYEHT_REAL_ACP=1`) and need the person to sign the harnesses in
first; a harness that is not signed in, or whose command is not installed, is skipped by
name in `e2e_real_harnesses.py` (Claude's adapter starts `soyeht-mcp` even when signed out,
Codex's creates no session until it is signed in). That script covers Claude Code, Codex,
Cursor, OpenCode and Antigravity: a streamed reply, the model, effort and permission selectors, a stopped
turn, messaging between them through `list_agents` and `message_agent`, one pane switched
through all of them, and an engine kill during turns. On the
Mac run it with `SOYEHT_REAL_ACP=1 uv run python scripts/e2e_real_harnesses.py`; from a
Mac into a VM use `scripts/vmpal_check_real_agents.sh linux|windows "<VM>"` (the VM needs
Node.js 22 or later and Python 3.11 or later besides the engine prerequisites, and the Cursor,
OpenCode and Antigravity (`agy`) commands on the account's `PATH`; on Windows they are `.cmd` shims or `.exe`
files, which the engine resolves by extension).

## Running the Linux check

On a Linux machine with `build-essential`, `git`, `bash` and `rustup`:

```sh
bash scripts/check_engine_linux.sh
```

It runs `cargo fmt --check`, `cargo clippy -D warnings`, `cargo build` and
`cargo test` for the whole workspace, with `SOYEHT_JOBS` (default 4) build jobs, then
`fmt`, `clippy` and `test` for the desktop client's own workspace (`apps/desktop`).
The pinned toolchain in `rust-toolchain.toml` installs itself on first use.

The desktop client compiles GPUI, which needs `cmake`, `clang` and the development
libraries of Wayland, X11, xkbcommon, fontconfig, freetype, OpenSSL and ALSA (on
Ubuntu: `libwayland-dev libx11-dev libxcb1-dev libxkbcommon-dev libxkbcommon-x11-dev
libxcursor-dev libxrandr-dev libxi-dev libfontconfig-dev libfreetype-dev libssl-dev
libasound2-dev`; on Fedora: `wayland-devel libX11-devel libxcb-devel libxkbcommon-devel
libxkbcommon-x11-devel libXcursor-devel libXrandr-devel libXi-devel fontconfig-devel
freetype-devel openssl-devel alsa-lib-devel`). To run it, the system
needs a Vulkan driver (`mesa-vulkan-drivers`); its tests open no window.

### The desktop client's log

A release client on Windows is a GUI program with no console, and a Linux client started from a
menu has no terminal, so standard error goes nowhere. The client also writes every log line,
including its startup advice, to `logs/desktop.log` in the client's profile directory in the
system's native data location (the directory of the engine's socket; `logs/engine.log` is
beside it; ADR 0112). The file is
owner-only and bounded like the engine's log: it rotates at 16 MiB and keeps four rotated files
(`desktop.log.1` to `desktop.log.4`). The first line it holds names its path and the build id (`0.1.0+<commit>`). The code is
`soyeht_platform::log::to_file`, built on the same `RotatingFile` as the engine's log (ADR 0082, ADR 0101). A failure before the
window exists (no usable graphics driver, no profile directory) also shows a message box on
Windows.

### Graphics on Linux

The window is drawn through Vulkan (OpenGL when there is no Vulkan driver). A machine with
a card needs its Mesa or vendor driver. A machine without one (a virtual machine, a remote
session) draws on the processor through Mesa's software renderer, llvmpipe, which is part of
the Vulkan driver package:

| Distribution | Package |
| --- | --- |
| Fedora | `sudo dnf install mesa-vulkan-drivers` |
| Ubuntu | `sudo apt install mesa-vulkan-drivers` |
| Arch | `sudo pacman -S vulkan-swrast` |

Keep Mesa up to date. Fedora 44 on arm64 with Mesa 26.0.3 and LLVM 22.1.8 (what a fresh
install holds after its updates) crashes with a segmentation fault inside LLVM, in
`llvmpipe_update_fs`, while compiling the first shader the window draws, so the window never
appears. `sudo dnf upgrade mesa-vulkan-drivers` (Mesa 26.2.4) fixes it. `vulkaninfo --summary`
shows the driver in use. The window's chrome says nothing when it draws on a software renderer; the
client logs one `desktop.software_renderer` line naming it and its Mesa version, for support,
and Preferences, under Setup, has a Graphics section that says it in a sentence.
When no driver can open the window it prints the packages above. A client started from a menu
has no terminal, so that text (and every log line) is also written to `desktop.log`; see "The
desktop client's log" below.

## A Linux gate host

A Linux machine can run the merge gate's engine, desktop and end-to-end steps for a commit that
a Mac sends it (`post_merge.py --remote HOST --remote-root PATH`, docs/dev-local.md), so the Mac
does not build them. `scripts/remote_gate.sh` is the entry point on the host and
`scripts/linux-gate.nix` the Nix shell it runs the gate in. The shell holds the pinned Rust
toolchain (`rust-toolchain.toml`, with the Windows target for the Windows lints), a C toolchain,
the GPUI libraries, git, zsh, uv, Python and sccache, so it works on NixOS, where a rustup
toolchain cannot run, and needs no administrator rights. NixOS has no `/bin/bash` or
`/usr/bin/git`, which some tests and the end-to-end scripts name, so the gate runs inside
`soyeht-gate-fhs`, a user-namespace root that has them (the shell exports `SHELL` as zsh, which
the end-to-end suites configure through a startup file). That zsh keeps its first-run wizard, as
Ubuntu's does: whatever starts a pane writes a startup file in the `ZDOTDIR` it gives the
programs, or the wizard takes the first key typed into the pane. The shell has no Node: a fake
`npx` in the engine tests must come first on the search path, and the TypeScript steps
(`typescript:*`) are not run on this host. A host with another distribution installs the same
tools and runs the script without Nix; the script uses Nix only on Linux when `nix-shell`
exists.

```sh
scripts/remote_gate.sh --sha FULL_SHA --steps ID[,ID...] [--base FULL_SHA] [--slot NAME]
ssh HOST 'cd PATH && bash scripts/remote_gate.sh --sha <sha> --steps engine:fmt,engine:clippy'
```

The ids are those of `scripts/check_all.sh --list`. The script fetches the commit into the
clone at PATH, checks it out (detached) in a persistent worktree, removes untracked files but
not the ignored ones (`target` directories), enters the commit's shell file (the clone's when
the commit has none) and runs `check_all.sh --tier full --only IDS` at `nice` 15 with sccache.
Its last lines are `remote_gate: SECONDS STATUS STEP_ID` for each step, `remote_gate:
gate-timings PATH` and `remote_gate: exit CODE`. It exits with the gate's code, 2 when the host
cannot run the gate, 64 for a bad request and 75 when the worktree is busy.

The worktree is `.cache/remote-gate/tree`; `--slot NAME` uses `tree-NAME` and its own timings
file, so two slots run two commits at once. Its `engine/target` and `apps/desktop/target` stay
between runs, so a second run is incremental. On a Nix host the cargo, sccache and uv caches
live in `.cache/remote-gate` too; the temporary files are in `/tmp/soyeht-gate-UID` (a short
path, for the engine tests' Unix sockets; `SOYEHT_GATE_TMPDIR` names another). `SOYEHT_GATE_JOBS`
(default 32), `SOYEHT_GATE_TEST_THREADS` (default 16) and `SOYEHT_GATE_NICE` (default 15) keep a
machine shared with other work usable. `FORBIDDEN_TERMS` defaults to a placeholder that scans
nothing.

One-time setup of a host. The host needs Nix and a clone of the repository; it needs no
credential for the hosting service if you feed it by mirror instead of letting it fetch:

- **Fetching.** Clone from the hosting service with a read-only deploy key (never a person's
  token): `git clone git@HOSTING:ORG/REPO.git PATH`, and, for a key that is not the account's
  default, `git -C PATH config core.sshCommand 'ssh -i ~/deploy_key -o IdentitiesOnly=yes'`.
- **Mirror (no credential on the host).** Create a bare repository on the host, MIRROR, and
  clone it to PATH, so that the clone's `origin` is MIRROR. The coordinator pushes `main` to
  MIRROR before each watch pass (and any commit a manual run needs), from a machine that can
  reach the hosting service:
  `git push --receive-pack=GIT_RECEIVE_PACK ssh://HOST/MIRROR origin/main:refs/heads/main`.
  `GIT_RECEIVE_PACK` is the full path to the host's `git-receive-pack` when a non-interactive
  ssh session has no git on its PATH. The script fetches `origin` in PATH, so a commit that is
  not in MIRROR is a host problem (exit 2), not a red main.

A non-interactive ssh session may have no git on its PATH. Give the script one with
`SOYEHT_GATE_GIT=/full/path/to/git` (the Nix shell has its own). A call over ssh cannot pass
variables, so the host reads them from `gate.env` in the state directory
(`PATH/.cache/remote-gate/gate.env`; `SOYEHT_GATE_ENV_FILE` names another): shell assignments,
owned by the account and not writable by others, for example

```sh
SOYEHT_GATE_GIT=$HOME/ci/git/bin/git
SOYEHT_GATE_TMPDIR=$HOME/ci/tmp
```

`post_merge.py --remote-root` takes a path with a leading `~` as the host's home; quote it
(`--remote-root '~/ci/repo'`) so that the local shell does not expand it first.

The host runs the commit's own code: its `check_all.sh`, its `build.rs` files, its tests and
its `scripts/linux-gate.nix` (once the script has entered the clone's shell file, it enters the
commit's). Whoever can get a commit sent to the host can run commands as the host's account. So
the account must stay unprivileged (no sudo, no access to other people's files or secrets) and
the deploy key read-only; send it only commits you would run yourself.

The first run downloads the toolchain and libraries into the Nix store. Keep the clone on a
recent main (`git pull`): the script and shell file that run are the clone's, the gate is the
commit's. Raise the Nix pins in `scripts/linux-gate.nix` together with their hashes.

## Running the Windows check

On Windows with rustup, the Visual Studio C++ build tools (MSVC and a Windows SDK),
`git`, and, on ARM64, LLVM (`winget install LLVM.LLVM`, for the C code of `ring`),
in an elevated PowerShell (symbolic links):

```powershell
powershell -ExecutionPolicy Bypass -File scripts\check_engine_windows.ps1
```

It runs the same four steps as the Linux script, then the desktop client's three, and
first checks that the account can create symbolic links.

## Running them through VMPal

[VMPal](https://vmpal.com/docs/command-line) runs the check inside a VM from the
Mac, so the same commit is tested on every system:

```sh
scripts/vmpal_check_engine.sh linux   "Ubuntu VM 1"
scripts/vmpal_check_engine.sh windows "Windows VM 1"
```

The script sends the committed engine sources (`git archive HEAD`, so local changes
and `target/` stay out) and unpacks them into a fresh source folder named after the
commit, `soyeht-check/src-<short sha>` in the VM account's home, so a file that an
earlier commit had and this one deleted can never leak into a run. All runs share one
build folder, `soyeht-check/target` (`CARGO_TARGET_DIR`), so dependencies are built
once and a second run is incremental. Old `src-*` folders stay until someone deletes
them in the VM. Set `VMPAL_CLI` to use a VMPal command line other than the default
install path.

One-time VM setup. Take a snapshot first so the VM can return to a clean state:
`vmpal snapshot "<VM>" <name>`.

- Ubuntu: `apt-get install build-essential git curl cmake clang libwayland-dev libx11-dev
  libxcb1-dev libxkbcommon-dev libxkbcommon-x11-dev libxcursor-dev libxrandr-dev libxi-dev
  libfontconfig-dev libfreetype-dev libssl-dev libasound2-dev`, then rustup with the profile
  `minimal`.
- Windows (on a fresh VM, from an elevated `vmpal exec --admin`): `winget` is installed but not on
  the PATH of the exec session; run the `winget.exe` in
  `C:\Program Files\WindowsApps\Microsoft.DesktopAppInstaller_*`. Give it `--source winget`
  (the `msstore` source fails there with a certificate error), `--silent`,
  `--accept-package-agreements --accept-source-agreements --disable-interactivity`, and install
  `Git.Git`, `LLVM.LLVM` (ARM64, for the C code of `ring`), `Rustlang.Rustup` and
  `Microsoft.VisualStudio.2022.BuildTools` with
  `--override "--quiet --wait --norestart --nocache --add Microsoft.VisualStudio.Workload.VCTools
  --add Microsoft.VisualStudio.Component.VC.Tools.ARM64
  --add Microsoft.VisualStudio.Component.Windows11SDK.26100 --includeRecommended"` (about an
  hour). Then install the toolchain of `rust-toolchain.toml` once, so the check does not install
  it in the middle of a step (rustup writes progress to stderr, which PowerShell can turn into an
  error): `rustup toolchain install <channel> --profile minimal -c clippy -c rustfmt`. The host
  is `aarch64-pc-windows-msvc` on an ARM64 VM. The check needs symbolic links, so the VMPal exec
  must be elevated: the script runs it with `--admin`.

The scripts are deliberately not steps of `scripts/check_all.sh`, which stays the
single merge-gate list and runs on macOS. To make Linux and Windows gate steps later,
add two lines that call `scripts/vmpal_check_engine.sh linux "<VM>"` and
`... windows "<VM>"` (or run the two check scripts on Linux and Windows runners) to
`check_all.sh`, and update `test_gate_list.py` expectations together with them.
