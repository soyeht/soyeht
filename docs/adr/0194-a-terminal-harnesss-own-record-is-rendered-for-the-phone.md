# ADR 0194: A terminal harness's own record is rendered for the phone

- Status: accepted (the engine's part: binding by the session id Soyeht chooses, the reader, the
  wire and two decoders; the rest is in "Slices")
- Date: 2026-12-20
- Builds on ADR 0165 (the pane's binding and the harness a terminal runs), ADR 0079 (nothing blocks
  under the Core lock), ADR 0161 (the protocol only grows), ADR 0091 (no test backdoors) and contract
  28.

## Context

The owner runs a harness in a terminal pane on the computer and wants the phone or the iPad to show
the same session as a readable conversation, with the raw terminal one tap away. The old app
mirrored the terminal itself, so the phone's size and the computer's fought: shrinking the terminal
to the phone made the computer's window unreadable, and keeping the computer's size made the phone
need zoom and sideways scrolling.

A survey of the competitors (`benchmark/celular-renderizado-2026-12-20`) shows the one design that
gives the owner's experience: the computer keeps the terminal, and the phone reads the **harness's
own record of the conversation** and draws it, binding terminal and record by an id the tool set and
never by a guess; what the person types goes back as a paste and Enter; an option of a question goes
back as its key. Tools that share the terminal's size between the devices pay for it in unreadable
text, in the phone or on the computer.

## Decision

**A rendered view is a projection of the harness's record, bound by an id.** Soyeht starts Claude
Code in a terminal pane with a session id it chose, and finds the record by that exact name. A pane
with no such id is `unbound`. A hook's report (`pane.view.bind`: the session id, and the path as a cross-check, never read) is the
second source of a binding and covers a harness the person started or a session they resumed. Nothing is
bound by the time a file was written, a title or a working directory.

**One interface, one file per harness.** `soyeht-transcript` has a `Harness` descriptor (registry
id, how a session id finds the record, a `Decoder`), a `Draft` the decoder gives for each line, a
`Tail` that reads a record in bounded steps and a `View` that turns drafts into items with a
version. A new harness is one file in `harness/`, one line in the list and its fixtures; the fixture
test runs every listed harness, so a decoder without fixtures fails. Claude Code and Codex are in;
Antigravity, Cursor Agent and Gemini CLI are line files of the same kind and follow; OpenCode keeps
its conversation in a server and a database, so its source is a second kind of source behind the
same `Source` trait and the same `Draft`s: a `Listing`, which runs the harness's own program through
the bounded runner (`soyeht_process::run`, off the Core lock) to print the newest messages of the
session, decodes only the messages that changed since the last step, and starts the view again when
the listing does not follow from the last one (a rewind, or more new messages than one listing
holds), and also when a message other than the newest gains an item the view does not hold
(a reply that goes on after a message queued behind it): items are drawn by the `seq` they first
appeared with, so an item added later would draw after the messages that came after it, and the
listing has them in their places. It reads the page `{"data": [...]}` of the server's message route, never the database, so no
SQL is needed outside the store. A harness read this way is a `Served` entry, not a `Harness`: it has
no record file to find.
`opencode api` talks to the person's background service and starts it when it is not running, so
the binding slice must stop following when the pane's harness process is gone, and must run the
absolute path of the program the engine launched. A page too big for the byte budget is asked again
for half as many messages (30, 15, ... 1) and the smaller number is kept.

**The wire is one read and one hint.** `pane.view.read` returns a page of `RenderedItem` after a
`seq` (the version of an item: a call that ends comes again with a higher `seq`, replaced by
`localId`, drawn by `order`), and `pane.view.changed` says there is more. A client that polls
works; the event only saves it the wait. Both are additive (ADR 0161).

**Reading never holds the Core lock.** A step (look for the record, read the new bytes, decode) is
work that runs off the lock and is applied under it, as the foreground scan is: from the request
when it is due, and from the tick while a client reads. A record no one reads is not followed. The
reader is bounded in bytes, line length, items and text, and tolerant: an unknown record is counted
(`ignoredRecords`), never an error.

**Input goes to the terminal.** The phone sends `pane.input` bytes: a bracketed paste and Enter for a
message, the option's own keys for an answer, `ESC` to stop. The terminal is the one input, so a
harness cannot tell who typed.

**The phone never resizes the computer by default, and never shows a shrunken grid.** The rendered
view has no size. When the phone is in terminal mode the pane is sized to the phone at a readable
size, and the engine records who sized it and the previous size, and restores it when the person
returns to the computer, the phone leaves terminal mode or disconnects, or the person takes back.
The computer shows a chip. The contract states it (section 6); the methods come with the engine's
implementation in a following slice.

## How each harness tells its session

Every harness of the registry is started in a terminal pane with the one way it has of saying which
conversation it works on, given **for that launch only** (a flag, an environment variable or a
folder of Soyeht's own), never by editing a file of the person's. In order of preference: a
`SessionStart`-style hook (it fires at a start, a resume and a clear), then an id Soyeht chooses,
then a log of the process the engine reads. The hook command is always
`soyeht --data-dir <dir> __session-hook <registry id>`, which takes the harness's JSON on standard
input and speaks for the pane (ADR 0165); `terminal_harness/launch.rs` is the one place that builds
each launch. The versions and what was done to check each are those of 2026-12-20.

| Harness | Mechanism | Payload field read | Verified how |
| --- | --- | --- | --- |
| Claude Code 2.1.348 | `--settings` with a `SessionStart` hook, and `--session-id` | `session_id`, `transcript_path` | Run in a scratch home with a dummy key (`-p`): the hook fired at startup with `session_id`, `transcript_path`, `cwd`, `hook_event_name`, `source` |
| Codex 0.169.0 | `-c hooks.SessionStart=[{hooks=[{type="command",command="..."}]}]` | `session_id`, `transcript_path` (may be null) | Run in a scratch home, `exec` and the interactive screen in a pty: payload `session_id`, `transcript_path`, `cwd`, `hook_event_name`, `model`, `permission_mode`, `source` (`startup`, `resume`, `clear`, `compact`, `fork`), and the schema read from the program. **The override adds to the person's hooks, it does not replace them**: with one `SessionStart` hook in `config.toml` and another in `hooks.json` of the Codex home, a run with the override fired all three, and a run without it fired the two (checked by running). The hook is **trust-gated**: with no trust it did not fire (compared with and without); the first time the person sees "Hooks need review" and chooses to trust, Codex itself keeps the decision, and later launches do not ask. It fires when the first prompt is sent, not at the launch. Soyeht never bypasses the trust |
| Gemini CLI 0.46.0 | the **system-defaults** file Soyeht writes, named by `GEMINI_CLI_SYSTEM_DEFAULTS_PATH`, with `hooks.SessionStart` (`timeout` in ms) | `session_id`, `transcript_path` (may be empty) | Run in a scratch home (`-p`, dummy key): payload `session_id`, `transcript_path`, `cwd`, `hook_event_name`, `timestamp`, `source`. The system-defaults scope has the lowest precedence, and the hooks of every scope are put together: with the person's own user hook beside it, a run fired both (checked by running with this variable, after the system-settings variable was found to be the highest-precedence scope and rejected). The variable also moves the place Gemini looks for the system-defaults file, so a machine where the variable is set, or a `system-defaults.json` sits beside the system settings, leaves the pane unbound and the file is not replaced |
| Cursor Agent 2026.09.02 | a plugin folder Soyeht writes (`.cursor-plugin/plugin.json`, `hooks/hooks.json` with `sessionStart`), loaded by `--plugin-dir` | `conversation_id` (before `session_id`, which may differ), `transcript_path` | **Read, not run**: the program's help (`--plugin-dir` loads a local plugin for the launch), the plugin loader and the payload builder in the installed program (`conversation_id`, optional `session_id`, `hook_event_name`, `cursor_version`, `workspace_roots`, `transcript_path`, `generation_id`, `model`). The program refuses before any session without a login, so no payload was captured |
| OpenCode v2.2.5 | Soyeht chooses the id: `--session ses_<26 characters>` | none (no hook) | Run in a scratch home with `--standalone`: sessions were created under the chosen ids; an id without the `ses` prefix is refused. `is_session_id` allows `_` for these ids |
| Antigravity 1.1.27 | `--log-file <data>/harness-logs/<instance>.log`, read by the engine | none (no start hook) | The flag was run (the program wrote the file). The hook list of the program has no start event (`PreToolUse`, `PostToolUse`, `PreInvocation`, `PostInvocation`, `Stop`) and no per-launch way to add one, so the log is the source: its lines `Created conversation <id>`, `Streaming conversation <id>`, `Starting conversation update stream for <id>`, `Sending user message to conversation <id>` were seen in 15 logs of earlier print-mode runs. **Not verified**: an interactive session, `/clear` and a resume (no login, so no interactive log exists on this machine) |

Why these choices:

- Gemini has two system scopes: the enforced "system settings", which wins over the person's, and
  the "system defaults", which lose to everything. Soyeht uses the second only, so an
  administrator's sandbox, tool exclusions, MCP allow-list, authentication and telemetry are never
  overridden, and what the person exported is not replaced: the defaults are taken only on a
  machine that has none (neither the variable nor the file).
- Codex has a `notify` setting too, but a `-c` override would replace the person's own notify
  command, and it fires after a turn, not at a start. The `hooks` table adds to the person's, as
  checked.
- Antigravity's log is the weakest source: it is a log, not a contract. The id is taken only from a
  message of a line (what follows the source file and line the logger puts before it) that begins with the words that
  name the conversation the process works on, as a whole word that is a session id, and never a
  path; a version that words the lines differently makes the pane `unbound`, not wrong. The log is
  opened as a plain file (no link followed, a pipe refused without waiting), read from its end,
  emptied when it grows past 16 MiB, and removed when the pane closes.
- The hooks of Codex, Gemini and Cursor are one command line, quoted for the shell each runs it
  through. That quoting is proven on Unix only, so on Windows these three start with no hook and
  the pane is `unbound` until it is proven there. Claude Code's hook is an argument list and has no
  quoting; OpenCode and Antigravity have none.
- The environment variable Gemini reads is one more the supervisor must accept from the engine
  for a terminal (and for no other kind of process). A supervisor lists the `gemini-system-defaults`
  feature when it does; the engine leaves the variable out of a start it sends to one that does not,
  as it does for the pane binding, so a pane still runs and only its session goes untold.
- The Soyeht hook files are written once, owner-only, into the engine's data directory, and a launch
  that finds them equal leaves them alone.
- A hook that cannot reach the engine ends with `{}` and writes `cli.session_hook_ended`, with the
  kind of the refusal when the engine said no, to the command line's own rotating log (`logs/cli.log`
  of the data directory), because a hook's standard error is not kept anywhere. The engine logs a
  refused `pane.view.bind` (`engine.view_bind_refused`, when its kind changes).

## Where the reader lives

A new pure crate, `engine/soyeht-transcript`, in layer 3 with the other bounded domain crates
(`soyeht-web`, `soyeht-pane-state`, `soyeht-usage`): it depends only on `soyeht-protocol` (the item
types and the limits) and `soyeht-platform` (the canonical path), and it has no Core, no clock and
no wire handling. Alternatives:

- Inside `soyeht-engine`: it would put file formats of six harnesses in the crate that is already
  the largest, and a decoder could not be tested without the engine. Six agents writing one file
  each in a crate of its own conflict less and test in seconds.
- In `soyeht-pane-state`: that crate observes the screen of a pane to label its state; the record is
  another source and a different job.
- In the clients: the wire would then carry raw records and each client would decode them. The
  rules of a decoder are one rule, in one place.

`scripts/check_layers.py` lists the crate with the blocks.

## Alternatives considered

- **Reuse `TranscriptMessage`** (the agent pane's item). It has no permission request with keys, no
  version for an item that changes, and its `kind` set is the agent protocol's. The rendered item
  reuses `ToolCall`, `PermissionOption` and `TurnStopReason`, so a client's tool and button drawing
  is the same code.
- **Bind by the newest file in the pane's folder.** Two panes in one folder, or a session started
  by hand next to it, swap conversations. Rejected.
- **Read the screen text of the terminal and re-wrap it.** Right for a shell or a log, wrong for a
  full-screen interface, and it carries the borders and the redraws. A different feature.
- **Run the harness in its headless mode for the phone.** Two processes, not one session, and the
  terminal on the computer would no longer be the truth.
- **A scaled-down terminal grid on the phone, or one size for both.** The owner tried both in the
  old app: unreadable, or the computer made small. Rejected.

## Consequences

- A harness started by the person (not through `pane.create`) has no view until its hook calls
  `soyeht __session-hook`, and the person's own hooks are not edited by Soyeht (below). What the
  engine was told is kept in memory, so after an engine restart the view waits for the next hook.
- A session the person clears or resumes inside the pane changes the harness's session id, and the
  record Soyeht named stops growing; the view shows what that record held. `SessionStart` rebinds it.
- Claude Code may refuse `--session-id` for an id that already has a record, so a pane's terminal
  must not be started again with the same argument list. Today a terminal harness that ended is not
  restarted by the engine (it becomes a dead pane), and a pane made again gets a new id; a feature
  that restarts one has to resume by the id instead.
- The permission question has no line in the records of Claude Code and Codex, so it comes from the
  hook, in the hook slice. A call with no end is `in_progress` until then.
- A newer harness that writes a new kind of line shows in `ignoredRecords` before it shows as a
  missing item; the decoder learns the kind in one place.

- **Cadence.** A record that gave nothing new is looked at less often: the poll interval doubles for
  each empty step up to `renderedViewIdlePollMs`, and the first step that finds something takes it
  back. A source that costs a process per look (a served one, such as OpenCode's) rides on the same
  rule and must also name the program the engine launched for the pane by its absolute path, never
  by a lookup on `PATH`, and must not be stepped once the pane's harness process is gone, so a
  look can never start the person's background service again. The first such source states this in
  its own change.

## Slices

1. This change: the contract, the wire, `soyeht-transcript` with Claude Code and Codex, the
   engine's binding by session id, the read and the event, with tests.
2. The decoders of Antigravity, Cursor Agent and Gemini CLI (one file each); OpenCode's source.
3. The hook's `session_id` and `transcript_path` (`pane.view.bind`, done: the command, the engine's
   binding, and the launch of every harness of the registry above); its question:
   `permission_request` items.
4. The size rule's engine part (done: `pane.size.claim` and `pane.size.release`, `sizedBy` on the
   pane, the restore when the person acts on the computer, when the device's last connection closes
   and when the engine starts).
5. The clients: the phone's conversation screen and the terminal/rendered switch, the chip on the
   computer, the input sequences in `x-clientPolicy`.
