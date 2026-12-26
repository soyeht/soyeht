# ADR 0194: A terminal harness's own record is rendered for the phone

- Status: accepted (the engine's part: binding by the session id Soyeht chooses, the reader, the
  wire and the decoders; the rest is in "Slices")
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
test runs every listed harness, so a decoder without fixtures fails. Claude Code, Codex,
Antigravity, Cursor Agent and Gemini CLI are line files and are in; OpenCode keeps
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
the engine lists a session only while the pane's harness process runs (and only with its
supervisor, which is how it knows), and runs the absolute path of the program it launched in the
pane, in the folder the harness was started in. The program starts with the engine process's values
for the names the supervisor hands a pane and the login shell's `PATH`, without the variables of
the pane's own launch configuration (`config.env`). With OpenCode 2.2.5 (a scratch home, a model
served on the loopback) a session of the terminal UI is in the server from its first prompt, is
found by a listing run from any folder, and an idle UI writes nothing to its terminal. A program
that is gone, too old to have the command or otherwise failing makes the view `unreadable` and is run less
and less often. A page too big for the byte budget is asked again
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

**Input goes to the terminal.** A message is a bracketed paste and Enter, an answer is the
option's own keys, `ESC` stops. The terminal is the one input, so a harness cannot tell who typed.

**The engine types the message, not the phone** (`pane.view.say`, contract 28, section 5). Typed
with `pane.input`, a message could reach a dialog that appeared after the phone's last read (or
while its input waited out a reconnect), and its Enter would choose the highlighted option: trust a
folder, allow a tool. So the engine types only when two things agree, and fails toward typing
nothing:

- it types only while it is told the harness **waits at its input prompt**: the last word of the
  process is the hook of a turn's end (`Stop`, or Claude Code's `StopFailure` for a turn an API
  error ended, written only for a release known to have it), or of a session start the harness was seen to run with its prompt up, and nothing
  was told or typed since. "No question is known to be open" was not enough: it typed into
  whatever screen had not been reported. A turn can also go on after its end, so Claude Code tells
  each tool and subagent that starts, at the price of one more hook run for each;
- and only while **the screen shows that prompt** and says no turn runs: its line at the left
  edge, not a numbered choice, ruled above and below for Claude Code, and for Codex, which rules
  nothing, with only its further rows and its footer under it; no footer of a dialog. Looking for
  the prompt, not for a dialog, is what refuses a dialog no hook told, one that outlived its turn,
  and every screen the engine does not know. A release that draws its prompt otherwise is typed for
  in the terminal until its screen is added. So the end of a turn ends every question asked in it,
  and the engine counts none past it;
- only for a harness Soyeht started with its hooks, whose dialog is in the harness table and whose
  prompt was seen to take a bracketed paste;
- the paste and the Enter are two writes in one input turn, and the whole check runs again between
  them. The Enter follows only a look at the screen that the pane has not written since and that
  shows the paste in the input line: a screen read before the harness drew, or one that changed
  while it was read, says nothing of what the Enter would land on. A withheld Enter leaves the
  text in the input line, which is recoverable; an Enter in a dialog is not. The pane then refuses
  messages (`input_left`) until that line is seen empty, and the engine types no key to clear it;
- it types at most once per key. A message is never replayed: one whose outcome is not known is
  answered `resync_required` and left to the person, because typing it again could be typing it
  into what is on the screen now.

An engine that starts again, as at every update, has forgotten what it was told, and a harness
waiting at its prompt runs no hook. For a harness the engine stored as one it started, in the
process it started, the screen says it as after an interrupt: the pane quiet, the prompt empty, no
turn. A phone that must first be given a turn in the raw terminal after every update could not rely
on sending messages; the price is that a screen the recognition takes for the prompt is trusted
without a hook, which is why the rule of the second harness's line is strict.

A busy harness is refused with `harness_busy`, which the client can retry, so a message written on
the phone while the agent works is sent when its turn ends. The wait has no time limit while the
view is shown and connected with the message and its "Don't send" on screen, as the harness's own
queued messages have none; anything else that ends it is said. No hook tells an interrupt, so after
one the screen says when the prompt is back, empty and with no turn running. It costs refusals that
are not needed: after a command that runs no turn or a draft at the computer, the phone waits for
the next turn end.

Seen in Claude Code 2.1.354, run on a Mac in a scratch home with a dummy key against a stand-in
model server on the loopback address, with `security`, the keychain and the person's own settings
denied to it:

- the `SessionStart` hook (`source` `startup`) did not run while the folder trust, the API key,
  the project MCP server or the Bypass Permissions screens were up; it ran once the prompt was up,
  with a key and not signed in. The sign-in method screen of a first run could not be reached with
  no network and was not seen. `/clear` ran it with `source` `clear`, at the prompt. `resume` and
  `compact` were not seen, so they do not count;
- bracketed paste is on at the prompt and also on the trust dialog. A paste alone submits nothing
  and a `CR` written after it, with no pause, submits it, a 16 KB one included;
- the permission dialog, and the menu of `AskUserQuestion`, are **drawn while the
  `PermissionRequest` hook still runs**. So having `pane.view.ask` wait for a message in flight
  would not keep the dialog off the screen, and the engine does not do it. Codex was not checked
  for this. After Esc at the menu neither `PostToolUse` nor `Stop` ran. The dialog that approves a
  plan also runs `PermissionRequest` (`ExitPlanMode`) while it is shown;
- `PreToolUse` runs before the `PermissionRequest` of the same call, and before a call to a
  subagent, and `SubagentStart` runs as that subagent starts.

Claude Code 2.1.354 and Codex 0.169.0, run on Linux in a scratch home against the same kind of
stand-in server, their screens kept as the `prompts` fixtures of `soyeht-transcript`:

- Claude Code's empty prompt is a row of `❯` and a no-break space at the left edge between two
  rules; Codex's is `›` and its placeholder at the left edge. While a turn runs the screen says
  `esc to interrupt`, cut short on a narrow Claude Code;
- an interrupt runs no hook. One that reaches Claude Code before its first answer puts the message
  back in the input line;
- a turn an API error ends runs `StopFailure` in Claude Code, not `Stop`. Codex ran no hook for it,
  so the phone waits for its next turn end;
- Claude Code shows a dialog at each start when `--settings` names a hook event it does not know.
  `StopFailure` is in its change log from 2.1.78, so it is written only for a release whose npm
  package says it is that or later. Of one installed another way the release is not read, and a
  turn an API error ends leaves it busy until Stop.

Codex 0.169.0 turns bracketed paste on at its prompt (same sandbox). When its start hook runs
against its own start screens was not seen, so its first message is typed in the terminal.

The alternative, a condition on `pane.input` (refuse when the view's `seq` moved), was rejected:
the raw terminal's input must not depend on the rendered view, the client would have to build the
paste, and a long message is taken by the terminal in several writes, whose rest the client would
send with no condition.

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
| Gemini CLI before 0.60.0 (run: 0.46.0, 0.59.0; from 0.60.0 see below) | the **system-defaults** file Soyeht writes, named by `GEMINI_CLI_SYSTEM_DEFAULTS_PATH`, with `hooks.SessionStart` (`timeout` in ms) | `session_id`, `transcript_path` (may be empty) | Run in a scratch home (`-p`, dummy key): payload `session_id`, `transcript_path`, `cwd`, `hook_event_name`, `timestamp`, `source`. The system-defaults scope has the lowest precedence, and the hooks of every scope are put together: with the person's own user hook beside it, a run fired both (checked by running with this variable, after the system-settings variable was found to be the highest-precedence scope and rejected). The variable also moves the place Gemini looks for the system-defaults file, so a machine where the variable is set, or a `system-defaults.json` sits beside the system settings, leaves the pane unbound and the file is not replaced |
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

### Gemini CLI from 0.60.0

Release 0.60.0 began to load a system-defaults or system-settings file only when the file and every
folder above it belong to root and nobody else can write them (`loadSystemFile` of the bundle, read
in 0.60.0 to 0.74.1; no variable or setting turns the check off). Anything else is skipped with
"Security Warning: Skipping system defaults file ... is not owned by root (uid 0)" at every start.
Run on 2026-12-21 (Linux, a scratch home, a dummy key, a stand-in model server on the loopback
address, the interactive screen in a pseudo-terminal), with the same user hooks and the same
defaults file in each:

| Release | Defaults file named by the variable | The person's own hooks |
| --- | --- | --- |
| 0.46.0, 0.59.0 | its `SessionStart`, `BeforeAgent` and `AfterAgent` hooks ran; no warning | ran |
| 0.60.0, 0.74.1 | none ran; the warning was on the screen | ran |

The other places a hook could come from, read in 0.74.1:

| Way | Why not |
| --- | --- |
| `GEMINI_CLI_SYSTEM_SETTINGS_PATH` | The same root check, and it would win over the person's settings |
| `GEMINI_CLI_HOME` pointing at a folder of Soyeht's | Moves the person's settings, sign-in, trusted folders and chat records with it |
| An extension with hooks (`--extensions`, `gemini extensions link`) | Extensions load only from the person's own folder, so it has to be written there; the flag only chooses among them by name |
| A project `.gemini/settings.json` | A file left in the person's repository |
| A flag for settings or hooks | There is none |
| A file of root's | Needs administrator rights |

So from 0.60.0 the pane's session is **given the id Soyeht chooses**, `--session-id <uuid>`, with no
variable and no file. Run on 0.46.0 and 0.74.1: the record was
`~/.gemini/tmp/<project>/chats/session-<time>-<first 8 of the id>.jsonl` with that `sessionId` in its
header, there was no warning, and the person's own hooks ran. A `/clear` in that pane (0.74.1) wrote
a new record under another id, which the view does not follow. No question is told on these
releases: that needs a hook.

Run through the engine itself the same day (a temporary test, not kept: the engine started each
release in a terminal pane, the message was typed by `pane.input` and the view read by
`pane.view.read`): on 0.46.0, 0.59.0, 0.60.0 and 0.74.1 the view was `live` with the message and
the reply, the person's own hook ran, no warning was on the screen, and the defaults file was
written for the first two only.

The release is read, at the launch, from the `package.json` of `@google/gemini-cli` above the program
the pane runs, with no program run (the launch is built under the Core lock). A program outside
such a folder (a version manager's shim, a wrapper script) is given neither the variable nor the
flag: the flag does not exist before 0.42.0 and the variable is warned about from 0.60.0, so the
pane starts as the program would by itself and is `unbound`, and the engine logs
`engine.harness_release_unknown`.

## How each harness tells its question

Slice 3 shows the question a harness waits on (contract 28, section 7). The hook of a harness says
a dialog is shown, and the engine, not the hook, knows the keys that dialog takes, so a hook with a
dialog event is all that is needed per harness. Each row with answers was run, not read: the real program, in a
scratch home with no login and a dummy key, against a stand-in model server on the loopback
address that asks for one tool call, in a pseudo-terminal; the payload is what the hook received
and the keys are what was typed at the dialog.

| Harness | Detection (per launch) | Answer typed | Verified |
| --- | --- | --- | --- |
| Claude Code 2.1.353 | `PermissionRequest` in `--settings`, beside the experiment's hook; settled by `PostToolUse`, `PostToolUseFailure`, `Stop`, `UserPromptSubmit`. Payload: `session_id`, `transcript_path`, `tool_name`, `tool_input`, `permission_suggestions`. | `1` Yes, Esc No, for `Bash` | The dialogs of a command ("Do you want to proceed?") and of a file written ("Do you want to create ...?") list Yes first and No last; `1` ran the tool and Esc ended it ("Interrupted"). Its other options (always allow, switch mode) vary with the tool and are not offered. The dialog of a file written takes the same keys, but its hook says only the path and never what is written, so it is shown with no answers (the person opens the terminal). Two tool calls in one reply (run, with the stand-in server answering two `Bash` calls at once): the dialogs came one at a time, and the second `PermissionRequest` fired after the first call's `PostToolUse` (45 ms later in the run). **Two subagents** (2.1.354, the stand-in server starting two, run in the background by default, each asking for one command): both `PermissionRequest` hooks fired 2 ms apart while only the first dialog was shown ("1 of 2"), and one that asked again did so while the other's was shown, so the question held is not always the one shown (their payloads carry `agent_id`; a request of the main agent queued behind one carries none). A command's dialog is the title "Bash command" under a rule, the command alone between two dashed rules, "Do you want to proceed?", "1. Yes" and, on the last row, "tab to amend … esc to cancel". A command of several rows or one that wraps is drawn otherwise, a tab is drawn as blanks, and a dialog taller than the screen loses its top. A command with a carriage return or an escape is refused before the person is asked, and a zero-width space is drawn as `<U+200B>` with a warning (2.1.354, run). `PermissionRequest` has no `tool_use_id`; `PostToolUse` has one. |
| Codex 0.169.0 | `PermissionRequest`, `PostToolUse`, `UserPromptSubmit`, `Stop` as `-c hooks.<Event>=...`, added to the person's own hooks (checked: all fire). Payload: `session_id`, `turn_id`, `transcript_path`, `tool_name` (`Bash`), `tool_input`. | `y` proceeds, Esc declines, for `Bash`; no Enter | The dialog names its hotkeys ("Yes, proceed (y)", "No, and tell Codex what to do differently (esc)"); `y` ran the command and Esc cancelled it. Codex asks the person once to trust hooks it has not seen: the new events ask again, once. **Two calls in one reply** (0.169.0, the stand-in server asking for two commands at once): both `PermissionRequest` hooks fired 1 ms apart while only the first dialog was shown, and the second, shown after `y`, was not told again. A command's dialog is "Would you like to run the following command?", a row `$ command` alone between blank rows, "1. Yes, proceed (y)" and, on the last row, "Press enter to confirm or esc to cancel". A command that wraps or has several rows adds rows, a tab and a carriage return are not drawn, and a long command is cut with "[… N lines]". |
| Gemini CLI before 0.60.0 (run: 0.46.0) | `Notification` in the system-defaults file (beside `SessionStart`): `notification_type` `ToolPermission`, `details.type` `exec` and `details.command` for the shell tool; settled by `AfterTool`, `AfterAgent` and, at the next prompt, `BeforeAgent`; a cancel sends neither of the first two. The payload names no tool: the engine takes `exec` for `run_shell_command` and any other kind (`edit`, `mcp`, `info`, ...) by its own name, which has no answers. | `1` allow once, Esc declines, for `run_shell_command`; no Enter | Verified as above. The shell dialog lists "Allow once" first and "No, suggest changes (esc)" last; `1` ran the command and Esc cancelled it. **Two calls in one reply**: both `Notification` hooks ran together (0 to 12 ms apart over five runs, in either order; 3 to 171 ms over twelve runs with the program and its hooks on two cores shared with sixteen busy loops) while the screen showed the first ("1 of 2"), and the second dialog told nothing again, and a hook can be late or fail, so the answers of this harness are held to its screen (below). Calls made to wait for the one before (`wait_for_previous`) are told one at a time, and the first of them still says "1 of 2". A command with a `dir_path` shows that folder neither in the dialog nor in the payload. 0.74.1 draws the same dialog (its screen is a fixture). From 0.60.0 no hook can be given at all ("Gemini CLI from 0.60.0" above), so such a pane shows no question. |
| Cursor Agent 2026.09.02 | None: its hooks run before a shell command, which does not say that a dialog is shown (a command may run unasked). The program maps another harness's `PermissionRequest` and `Notification` hooks to none of its own, and its hook documentation lists no such event. | none | **Read, not run** (it needs a login): the hook names in the installed program, and the documentation. The person opens the terminal. |
| OpenCode | None per launch: its questions are in its server's API, the source of its own slice. | none | Not run. The person opens the terminal. |
| Antigravity 1.6.1 | None: its hook events are `SessionStart`, `PreToolUse`, `PostToolUse`, `PreInvocation`, `PostInvocation` and `Stop`. None says a dialog is shown, and `PreToolUse` runs for a call whether or not the person is asked. | none | **Read, not run** (it needs a login): the program's help and the event names in it, and the hook documentation. The person opens the terminal. |

The item and the answer, whatever the harness:

- A question about a tool whose dialog the engine has not seen has **no answers**. Typing the
  keys of a dialog into another is the one thing this feature must never do: `1` is "Yes" in the
  dialog of a command and an option of a plan or a question in another.
- **Every answer is held to the screen.** A hook can tell a question before its dialog is shown
  (two calls of one reply, the requests of two subagents, the calls of Gemini CLI), and a hook can
  be late, lost or too long, so the question held is not always the one the harness asks, and its
  key would approve the other. The answers come 750 ms after the question is told at the earliest,
  once the screen shows that harness's dialog for exactly that line, looked for again when the pane
  writes; `pane.view.answer` checks the screen again. Each harness's dialog is data in its descriptor (`soyeht-transcript`, `ShownDialog`), with
  the real screens as fixtures: the dialogs of a file written or edited, a fetch and a question to
  the person take the same keys and match no line. The matchers read from the bottom of the screen
  or take the lowest question, so that what a model writes above a dialog is not the dialog.
  Where the command stands alone between blank rows, only what the dialog itself puts there may
  stand between its title and the command: that program draws the mark alone on an empty first
  line, so a longer command could otherwise end in the very line of another question, and a short
  pane shows no command at all (both run, both fixtures). It draws a tab, a carriage return and an
  escape as nothing, so after a question that could not be shown whole no question has answers until
  that call's tool ran or the turn ended, and with two such calls until the turn ended (their
  dialogs need not come in the order of their hooks). What is left: such a call whose hook was lost,
  or arrives only after the phone answered the question told for the line it reads as, cannot be
  known, and the key answers it. For Codex and Gemini CLI how a carriage return is drawn is read
  from their screen fixtures and was not measured on its own. Whether a subagent's question
  outlives the main agent's turn, whose end lifts every hold, was not measured. The id of a question is random, so a
  client cannot answer a question of a later start of the engine with an older one's id. A
  program writing to the pane's terminal can still draw those rows, as it can replace the question
  held (below). The screen is what the engine has taken in from the supervisor, and the key is
  written after the lock: a dialog that changes with no input in that window is not seen. What it
  costs: a matcher follows how one version of the program draws, and a new drawing gives no answers
  until it is read again. A look parses the newest output the engine holds in memory (256 KiB
  and at most a record more, no disk) into a grid of the pane's size. Under the Core lock it only
  copies the pointers to that output; the parsing is background work for the offer and offloaded
  work for the answer, applied only while the pane's output offset and size are those it read.
  Ordinary output took 5 to 55 ms from 200 x 50 to 1000 x 1000 cells (release build, a 56-core
  Linux host) and about 80 ms in an unoptimized build at 400 x 100, but each clear and each scroll
  costs what the grid holds: 256 KiB of clears took 1.1 s at 200 x 50 and, at 1000 x 1000, over
  three minutes by the 5.5 ms of one. A look therefore does not build a grid over 100,000 cells and
  gives up after 1 s, looking at the clock every 256 bytes; one that gave up offers no answer, and
  an answer it was for is refused as one to send again. One that ran out of time is taken at most
  three times for one output, each after twice the wait or the pane's rest when that is longer.
  The offer's looks share four background workers with the terminal, so after a look that took t
  a pane rests for 3t: one pane takes at most a quarter of one worker, and with the times of
  ordinary output above the looks stay 750 ms apart as before (contract 28, section 7).
- **Where the releases of the screens come from** (`captures.json` beside each harness's screens).
  Gemini CLI's 0.46.0 and 0.74.1 are drawn in those screens, and Codex's 0.169.0 in one of them.
  Claude Code's 2.1.354 is in none: the header that draws it was cut from each screen with the
  run's folder. It is the release installed for the capture run of 2026-12-22 (Linux x86_64, a
  scratch home, a stand-in model server), drawn in the header of every screen of that run that
  kept one (all but the command at 36 columns and the dialog taller than the screen), so the
  repository alone cannot check it. The 2.1.353 of the table of hooks above is not of that run.
- **A harness that tells its questions at once** (Gemini CLI: the questions of all the calls of a
  reply, in no order, one dialog shown at a time) holds more back: two told together, one that
  could not be read whole, or input that ended one holds back every answer until the turn ends
  (`AfterAgent`), the next begins (`BeforeAgent`) or the last one told ran (`AfterTool`; not when
  one of them could not be shown as drawn). Read in
  the program (0.46.0): `BeforeAgent` is awaited once for a prompt, before the model is asked, so
  every dialog told before it is over; subagents do not send it. A decline sends neither other
  event.
- A payload past the command's bound (64 KiB) still says what came whole at its start: the event,
  and for a tool that ran its name and input, which the harnesses write before its result.
- `AfterTool` starts the `soyeht` command and one request to the engine after every tool call of
  Gemini CLI, and the program waits for it (about 2 ms for the process itself in a release build on Linux, plus the request). It is what tells the engine a question is
  over while the turn goes on; without it the hold would last until the turn ends.
- The question is held until the harness's hook says it is over, or input reaches the pane, or its
  process ends, and an answer for a question that is not the one held types nothing. The checks
  fail toward typing nothing and showing the person's own terminal as the truth.
- Only a person's client or a paired device answers (`pane.view.answer`); an agent, a chief, and the
  pane's own process cannot. The hook is the pane's own process, like `pane.view.bind`, and the same
  trust: a command the harness runs holds the same binding (the variable is inherited, and the
  harnesses' own filters do not drop it: checked in both) and **can replace the question held with
  one of its own summary**: the phone would then show a command that is not the one on the
  screen, and an answer types the listed keys of the harness's dialog into the pane. Whether such a
  command reaches the engine's socket was run: a command of Claude Code runs with the engine's
  socket reachable by default (its sandbox is off unless the person turns it on); with the sandbox
  turned on it is refused (`Operation not permitted`), and so is a command of Codex in its default
  `workspace-write` sandbox. A person who runs the harness unsandboxed has a harness that can
  already do what the person can do in that pane, which the phone's yes does not add to. What the
  engine does against it is what it can see: the summary the phone shows is never cut (a line that
  was cut offers no answers), a `Write` offers none, and the hook says which call ended, so the
  late end of an earlier call does not end the next question.
- What is shown is all of what is allowed. A command is shown whole, as one plain line (no line break, control, format,
  invisible or direction-changing character) with the blanks collapsed, or its question has no answers and
  says `truncated`. A file written is shown by its
  path only, so it has no answers.
- What a terminal answers on its own to the harness's queries (the cursor position, the device
  attributes, a colour query), and the report of a window gaining or losing focus, do not end a
  question when they come through `pane.input`; any other byte does. No Soyeht client answers the
  device attributes query today: the Apple clients drop what their terminal emulator answers, on purpose,
  so that replayed output never types into a shell, and the screen parser of the Windows and Linux app and
  of Android has no handler for it (read, 2026-12-22). The one query the engine itself answers is that of
  ADR 0211.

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
  record Soyeht named stops growing; the view shows what that record held. `SessionStart` rebinds it
  (Gemini CLI from 0.60.0 runs no hook of Soyeht's, so its view stays on the record).
- Claude Code may refuse `--session-id` for an id that already has a record, so a pane's terminal
  must not be started again with the same argument list. Today a terminal harness that ended is not
  restarted by the engine (it becomes a dead pane), and a pane made again gets a new id; a feature
  that restarts one has to resume by the id instead.
- The permission question has no line in the records of Claude Code and Codex, so it comes from the
  hook (above). A call with no end stays `in_progress` whether or not a question is shown.
- A newer harness that writes a new kind of line shows in `ignoredRecords` before it shows as a
  missing item; the decoder learns the kind in one place.

- **Cadence.** A record that gave nothing new is looked at less often: the poll interval doubles for
  each empty step up to `renderedViewIdlePollMs`, and the first step that finds something takes it
  back. A source that costs a process per look (a served one, such as OpenCode's) rides on the same
  rule, one step further apart (twice the poll interval, then the idle one), only while the pane
  has written something since the last look; a silent pane is looked at again after
  `renderedViewServedIdleMs`, which catches what a harness gained without drawing it. Its looks are
  the tick's alone, each on a thread of its own, so no request waits for a process and no second
  one starts while the first runs. It names the program the engine launched for the pane by its
  absolute path, never by a lookup on `PATH`, and is not stepped once the pane's harness process
  is gone, so a look never starts the person's background service again.

## Slices

1. This change: the contract, the wire, `soyeht-transcript` with Claude Code and Codex, the
   engine's binding by session id, the read and the event, with tests.
2. The decoders of Antigravity, Cursor Agent and Gemini CLI (one file each); OpenCode's source.
   All done, the engine's following of OpenCode's session included.
3. The hook's `session_id` and `transcript_path` (`pane.view.bind`, done: the command, the engine's
   binding, and the launch of every harness of the registry above).
   Its question (`pane.view.ask`, `pane.view.answer`: done for Claude Code, Codex and Gemini CLI;
   the others have no hook that says a dialog is shown).
4. The size rule's engine part (done: `pane.size.claim` and `pane.size.release`, `sizedBy` on the
   pane, the restore when the person acts on the computer, when the device's last connection closes
   and when the engine starts).
5. The clients: the phone's conversation screen, the terminal/rendered switch and the input
   sequences in `x-clientPolicy` (done for the iPhone and the iPad, contract 28 section 11); the chip
   on the computer is done for the Mac.
