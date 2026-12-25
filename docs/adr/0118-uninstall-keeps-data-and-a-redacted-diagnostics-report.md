# ADR 0118: Uninstall keeps the data unless asked, and one redacted report goes into an issue

- Status: accepted
- Date: 2026-10-29

## Context

Two gaps stood between a working install and a launch. Nothing removed the login services, the
data or the supervisor in one step: `soyeht service uninstall` (ADR 0114) removed the
registration and kept the data, with deleting the data left to "the uninstaller to ask", which
did not exist. And a person whose Soyeht broke had nothing to send us: the logs are bounded,
rotating and free of paths (ADRs 0082, 0088, 0101), but nobody gathers them, and a log line can
still carry more than it should.

## Decision

**`soyeht uninstall [--delete-data [--yes]]`** is the command an uninstaller or a person runs,
beside the low-level `soyeht service uninstall`. It is the same `Manager::uninstall` of both
components, followed, when asked, by the deletion of the data. The data stays by default.
Deleting it needs the profile's name typed at a terminal prompt, or `--yes` for a script; `--yes`
alone is refused. It is a command of its own rather than a flag of `service uninstall` because it
is a person's decision about their data, with a prompt, and `service` stays the scriptable seam
with no data behaviour.

The deletion is irreversible, so it is built to be refused rather than wrong
(`soyeht_service::plan_removal`, then `Removal::execute`):

- **Only the profile's own folder.** The first version accepted any path with "next" in it, which
  would have deleted `~/nextcloud`. The directory must now equal, after canonicalizing both
  (`soyeht_platform::fs::canonicalize`), the folder `contracts/profiles.json` names below the
  system's folder for application data. A custom `--data-dir` is refused, whatever its name.
- **Canonical paths for every check.** The legacy and "next" guard, the home-folder check and
  the keep list read canonical paths, so a link in the path, or the home spelled another way,
  cannot defeat them; the canonical path is what is deleted. A data directory that is itself a
  link is refused. A link inside is removed, never followed (a link to a folder on Windows is
  removed as a folder).
- **Check, confirm, unregister, wait, delete.** The plan changes nothing and runs before the
  prompt and before any service is touched, so a refusal leaves the services registered. After
  unregistering, the command polls the endpoints for up to 15 seconds for the programs to stop;
  one that still answers (a copy the app started) keeps the data, and the message says the
  services are already unregistered and to run the command again.
- The data directory of another profile that lies inside this one (Dev inside prod) is kept.

**`soyeht diagnostics [--lines N]`** prints one Markdown report. It is the command line, not an
engine method, because the case that matters is an engine that does not run, and a wire method
would need the engine. The gathering lives in `soyeht_platform::diagnostics`, which every
client can call without a new layer: the report builder takes the facts the caller has
(version, profile, whether the programs run, the readiness items) and reads the profile's logs,
and `Redactor` takes out the home folder, the user name, the machine's name and addresses, every
path (an unquoted one through the blanks of its folder names), link and e-mail address, secret
fields (tokens, pairing codes, PINs, keys, sessions) and token-shaped runs, and keeps the ids of
panes and workspaces. The readiness family and item ids pass through it too. A client's "Copy diagnostics" action is the amendment below.

### Amendment (2026-10-30): the clients run the program

The Mac app and the Windows and Linux app put the report on the clipboard by running the
`soyeht` program that ships with them, `soyeht diagnostics`, with the profile and data directory
they resolved, and copying its standard output unchanged (contract 14, section 4). Not an engine
method, because the engine may be down. Not a call to `soyeht_platform::diagnostics::report` from
the Windows and Linux app, though it is Rust and could: the builder takes the facts the caller
gathers (whether each endpoint answers, the readiness items, the log names), and that gathering
is in `soyeht-cli`, so a library call would copy it into the client and the Mac would still need
the program. One program means the same text, one redaction, and no layer change: the Mac already
runs its bundled `soyeht` for `service` (ADR 0120), and the Windows and Linux app already starts
programs from its own folder (ADR 0102) and runs `curl` through the bounded runner (ADR 0122). A
client that cannot find the program says so, and a failure is said in one sentence and logged by
kind, never by message.

### Amendment (2026-12-21): the Mac app's own data goes too

The owner asked that an uninstall leave nothing. An inventory of what an install and a first run
create found that on a Mac `--delete-data` removed the data directory and kept what the app itself
writes: its settings (user defaults), the cookies and storage of its web panes, its caches and saved
window state, and the voice provider keys in the Keychain. The Windows and Linux app keeps all of
these inside the data directory, so the option already removed them there. It now removes them on a
Mac as well (`soyeht_service::remove_mac_app_data`, contract 13 section 7), only when the data
directory is the profile's own, so a test or a script with its own folder reaches none of the real
app's. `defaults` and `security` do not follow `HOME`, so they also need the home of the run to be
the one the user database names; what stayed is named in the report, and the exit status says it. The
keys are one Keychain service for both profiles and go with the last one. The dictation
models go with the data: the Mac keeps them in the data directory (ADR 0083). The ones an earlier
build put in the downloader's shared cache folder stay, because another application may share it; a
model's row offers to remove that copy. The question and the prompt now also name the project
folders, which are inside the data directory (and which the next but one amendment keeps). Not
verified on a Mac: `defaults delete` and `security
delete-generic-password` ran only against the recording stand-in.

### Amendment (2026-12-23): the paired machines

Remote machines (ADR 0178) made two more things an uninstall with its data has to remove: the access
this computer keeps to each paired machine, in the Keychain on a Mac and in `machines.json`
elsewhere, and this computer's entry in that machine's list of devices. The first goes with the
data. The second needs a connection as that device, which only a window makes: the window revokes on
every paired machine under one short deadline, after the command line has accepted the deletion, and
the command line, which has no such client, names the machines that still list this computer. A
machine that does not answer never holds the uninstall up. Contract 13, section 7, has the cases.

### Amendment (2026-12-21): a person uninstalls from the app

A person who is not at a terminal could remove Soyeht only on Windows. The Mac app and the Windows
and Linux app now offer "Uninstall Soyeht…", which asks "Keep my data" or "Delete my data" and runs
this command; the window adds `--detach --after PID` and `--remove-app` (contract 13 section 7).
Waiting is in the program, not in each window, because the window must be gone before the data is,
and one program waiting is one behaviour on every system. On Windows an installed copy opens the
installer's uninstaller instead, which already asks the same question, and the window closes once
it is open. Every client marks its window in the data directory (contract 13 section 7), so the command
can refuse while one is open. The words are
`x-clientPolicy.texts`, so both windows say the same. The Mac has it in the app menu; the Windows
and Linux app has it in the Setup page, which is where that app keeps what concerns this computer,
since it has no application menu of its own on those systems.

### Amendment (2026-12-21): the project folders are not deleted with the data

The folders under `projects` hold what the person and their agents wrote, so one press on "Delete my
data" must not take them. `--delete-data` now spares them, `--delete-projects` asks for them, and the
two sheets offer that as a box of its own, unticked, that names the folder, how many folders are in
it, and that it cannot be undone. The Windows installer's uninstaller keeps them and says where they
are. Whether that stays the default is an open decision.

### Amendment (2026-12-22): typed in a Soyeht terminal

A real run on Linux showed that `soyeht uninstall` typed in a Soyeht terminal did nothing: ending
the supervisor's unit ended the command with it, and the programs started again under the record of
an uninstall. The command now notices where it is, checks and asks there, and hands the work to a
run outside what it ends (a transient unit, or a session of its own); on Windows it cannot leave
the job and says to use another terminal. A service manager that cannot be reached changes
nothing there; outside a Soyeht terminal it stops no uninstall, which removes the unit files itself.
A failed uninstall removes its record (contract 13 section 7).

## Consequences

- A launch installer calls `soyeht uninstall`, and `--delete-data --yes` when the person ticked
  the box.
- `docs/contracts/14-diagnostics.md` lists what the report holds and what is removed. The
  redaction errs toward removing: a long mixed-case word, a two-folder relative path, or the words
  that follow an unquoted absolute path on its line are lost even when harmless. One token shape
  is kept on purpose: a ULID standing alone, like a UUID, because a pane id is more useful in an
  issue than the rare random key that looks like one, unless it follows a key prefix.
- The redaction does not remove a domain name without a local or tailnet suffix, a relative path
  with a single separator, the rest of a quoted path after a quote inside it, or short secrets in
  a field not named like one (contract 14 section 2 lists them). A secret field is told by the
  last word of its name, so `exitCode` and `sessionCount` stay. A text is cut at 2,400 characters
  before the scans, which re-read a line, so a huge log line cannot hang the command.
- A custom `--data-dir` cannot be deleted by `soyeht uninstall`. A test or a script that wants it
  gone deletes it itself.
- The report does not say whether the services are registered; that needs the service manager's
  tool, and `soyeht service status` answers it.

## Not verified

The service-manager command sequences of `uninstall` are the ones ADR 0114 tested against a
fake runner; no real `launchctl`, `systemctl` or `schtasks` ran for this change. Data deletion
was tested on the Mac with temporary folders (links, a listening socket, the nested Dev profile);
the Windows link removal compiles and has a test that runs only on Windows, which has not been
run, and Windows paths were tested as text for the redaction only.
