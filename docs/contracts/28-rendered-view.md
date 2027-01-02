# Contract 28 · The rendered view of a terminal pane

Status: v1, the engine's part (binding, reader, wire). Decision: ADR 0194. Systems: macOS, Windows,
Linux. The wire is in `contracts/protocol.json`: the method `pane.view.read`, the event
`pane.view.changed`, the methods `pane.view.bind`, `pane.view.ask`, `pane.view.answer` and
`pane.view.say`, the
types `RenderedItem`, `PaneViewPage`, `RenderedViewState` and the limits `renderedView*`. The reader is
`engine/soyeht-transcript`, and the engine's part is `engine/soyeht-engine/src/rendered_view`. The shared
Swift client's part (the state below the views) is section 10, and the iPhone's and iPad's screen is
section 11.

## 1. What the contract promises

A person runs a harness (Claude Code, Codex, OpenCode, Antigravity, Cursor Agent, Gemini CLI) in a
terminal pane on the computer. The computer shows the real terminal, always. A phone or an iPad
that is paired with the computer shows the **same session** as a conversation: the words in a
readable font the person chooses, the tools as one line each, a question as buttons. The raw
terminal is one tap away. What the person does on the phone is typed into the computer's terminal,
and the phone never makes the computer's window smaller (section 6).

The terminal stays the truth. The rendered view is a projection of the harness's own record of the
conversation; it never writes, and a harness that writes nothing has no view.

## 2. The items

`pane.view.read` answers `PaneViewPage`: a list of `RenderedItem`, oldest `seq` first. There are
five kinds:

| `kind` | What it is | Fields |
| --- | --- | --- |
| `user_message` | What the person typed. | `text` |
| `assistant_text` | A piece of the harness's reply. | `text` |
| `tool_call` | A call the harness made, one line, and how it ended. | `tool` (`title` the line, `kind` the harness's name for the tool, `status` `in_progress`, `completed` or `failed`) |
| `permission_request` | The harness waits for the person to allow a call. | `tool` (`pending`), `options` |
| `turn_end` | The harness stopped and waits. | `stopReason` (`end_turn`, `max_tokens`, `refusal`, `cancelled`, `error`) |

- `localId` is the harness's own id of the record, the same on every read. `seq` is the **version**
  of the item: `seq` goes up by one for every item that appears or changes in a pane's view. A tool
  call that ends comes again with the same `localId`, the new `status` and a higher `seq`. A client
  keeps what it holds, asks for the items above its newest `seq`, replaces by `localId`, and draws
  by `order`, the `seq` the item had when it first appeared.
- `text` is cut at `renderedViewItemBytes` at a character and marked `truncated`. A call's `title`
  is one line of at most 200 characters.
- The engine holds the newest `renderedViewWindowItems` items; `earlier` says there is history it
  does not hold (the record is longer, or the window let items go). Reading earlier history is not
  in this version.
- `ignoredRecords` counts what the engine read and did not use: a line that is not JSON, a line
  longer than `renderedViewLineBytes`, a kind of line the harness's decoder does not know. Bookkeeping
  the decoder knows and has nothing to draw for (token counts, titles) is not counted. A client may
  say "this view may be incomplete" when the number is above zero. The kinds a decoder knows are in
  its source, and a new kind of line from a newer harness is the first thing a decoder is taught.
- A page holds at most `limit` items (and `renderedViewPageItems`) and at most `renderedViewPageBytes`
  of items as they are sent, so one answer always fits a frame; it holds at least one. When it
  stops early `hasMore` is true, and the next read's `afterSeq` is the `seq` of the page's last
  item, not `lastSeq` (which would skip what the page left out). Without `hasMore`, `lastSeq` is
  the cursor.
- **A cursor is the pair `afterSeq` and `epoch`, and a client treats the two as opaque.** The `epoch`
  of a page names the instance of the view that numbered its items. A new view (the engine
  restarted, or the pane's session changed) gets a new `epoch` and numbers from 1, so a number
  alone from before could look valid. A view the engine lets go because nobody read it keeps its
  `epoch` and its numbers and says `reset`: a cursor from before it is told to take the page whole.
  A client sends back
  the `epoch` of the page its `afterSeq` came from; a read whose `epoch` is another, or absent, or
  whose `afterSeq` is above the newest `seq`, gets `reset` and the page from the start.
- `reset` is true when the engine started the view again after the `afterSeq` a client sent (the
  record was replaced or rewritten, for instance after the harness compacted or the person cleared
  it), and when the window let go an item that appeared after that `afterSeq`, which the client
  could not get any more: the client drops what it holds and takes the page whole.
- An item no harness record can tell is never invented: the harness's own text for a question about
  a tool is not in every record (section 3), and `permission_request` appears only for a harness
  whose record, or whose hook, carries it.

`state` of the page: `unbound` (the engine does not know which record is this pane's), `pending`
(it knows the session and the harness has not written the record yet, or the record went away),
`live`, `unreadable` (a folder of the harness or its record cannot be read, or the program that
lists a served conversation is gone or fails). `pane.view.changed` carries `paneId`, `state`
and `lastSeq`, is not stored, and is sent when `state` or `lastSeq` changed; a client reads
`pane.view.read` after its newest `seq` when it hears it. A client that draws a view reads at
least once in `renderedViewWatchSec`, or the engine stops following (section 4).

## 3. How a terminal pane is bound to a record

**The binding is never guessed.** The engine does not pick the newest file, the file in the pane's
folder, or the file whose title looks right: two panes in one folder would swap conversations, and a
wrong view is worse than none.

1. **Soyeht chooses the session id.** When Soyeht starts Claude Code in a terminal pane
   (`pane.create` with a harness), it passes `--session-id <uuid>`, which it made, and stores the id
   with the pane's launch. The record is the file the harness names by that id,
   `~/.claude/projects/<working directory>/<id>.jsonl`, found by the exact name. The id is checked as a
   session id (letters, digits and dashes), so it cannot name a path, and the file is read only when,
   with every link followed, it is inside the folder the harness keeps its records in.
2. **The harness's hook says which session it is** (`pane.view.bind`). A harness that names its own
   session (one Soyeht cannot give an id to), one the person started in a shell, and a session the
   person resumes or clears inside the pane say it from one of their hooks, by the command
   `soyeht __session-hook <registry id> [payload]`: the payload is the hook's JSON, on standard input or as the
   last argument, and carries the id of the session (`session_id`, `conversation_id`, `thread-id`...)
   and, when the harness says it, the path of its record (`transcript_path`). The command speaks
   for the pane whose binding is in its environment (ADR 0165), so a process of another pane cannot
   bind this one, and the engine refuses the method to every other connection.
   - The engine checks the harness is one it has a decoder for and the id is a session id. It finds
     the record by that id exactly as in 1, and **never reads the reported path**: when it has both,
     it only checks they are the same file, and the view is `unreadable` when they are not (a
     harness whose layout the engine does not know yet says so, and shows nothing of another file).
   - What it was told is kept in memory, for as long as the pane runs the process that told it. The
     harness tells again at its next hook (a start, a resume, a clear), so a restart of the engine
     is only a gap until then; a restart of the pane's process drops it.
   - A new session replaces the old one at once: the view starts again for it, and the clients are
     told with `pane.view.changed`.
   - `attemptId` names one run of the hook. The command tries its bind a second time when the first
     had no answer, with the same `attemptId`: the engine takes the first it hears and ignores the
     other, so a late copy changes nothing, also after the pane was bound again (it keeps the last
     4). A bind with another `attemptId` is another start, also of the session already bound: a
     harness started again after it ended in the middle of a turn is back at its prompt. A bind with
     none (a command that sends none) is read as before: a start of the session already bound, once
     the harness is past its start, says nothing new. The runs heard are in memory with the rest, so
     **a retry after a restart of the engine is taken as a new start**.
   - Soyeht gives every harness of the registry its way of telling, **for the launch of the pane
     only** and never by writing the person's own configuration (the table below, and ADR 0194,
     "How each harness tells its session"). The command above is what the hook calls.
   - The same launch gives Claude Code and Codex the Soyeht MCP server, so that they can message
     the other panes (ADR 0165, "A harness Soyeht starts in a terminal pane sends with no connection").
3. **The harness's own log says it** (the engine reads it; no wire method). A harness with no
   start hook and no id to give (Antigravity) is started with a log file of its own for the
   process (`--log-file`), and the engine reads the end of that file for the conversation the
   process creates, resumes or switches to. Only the id of a line that names the conversation the
   process works on is taken, as a whole word that is a session id; the newest such line wins, and
   a new one binds at once, as in 2.
4. Where a harness has a server that both the terminal and a second client talk to (OpenCode's API,
   Codex's app server), the binding is that server's session id, by the same rule. OpenCode's is
   the id of 1 (`--session ses_...`, which creates the session under it).

A pane whose harness the engine does not know, or with no id of the first kind, is `unbound` and the
engine looks for nothing.

**Which harnesses a person can start in a terminal.** `harness.list` marks with `startsInTerminal`
the ones whose pane would start bound: the engine has one of the ways below for it on this system
and finds the harness's own program (a package runner is not one). The hooks of one command line
are not given on Windows, so Codex and Cursor Agent are not marked there. `harness.list` does not
list Gemini CLI (ADR 0192). Once it is listed, its mark goes by its release (below): from 0.60.0 on
every system; before it, not on Windows nor on a machine with system defaults of its own; with a
release that cannot be read, never. The new-pane form offers every marked harness, in the agent
picker's order, whatever the state of its agent adapter (a terminal is where the person signs in),
and a plain shell, which is the default. An engine that does not say so is offered no harness. The
pane then says which harness runs in it (`Pane.terminalHarness`, ADR 0165), under the label the
pickers show, and the pane header names it.

| Harness | Registry id | Where the record is | Found by | Decoder |
| --- | --- | --- | --- | --- |
| Claude Code | `registry.claude-acp` | `~/.claude/projects/<folder>/<session>.jsonl` | the session id | done; binding: `--session-id` and a `SessionStart` hook given as `--settings` |
| Codex | `registry.codex-acp` | `~/.codex/sessions/<year>/<month>/<day>/rollout-<time>-<thread>.jsonl` | the thread id | done; binding: a `SessionStart` hook given as `-c hooks.SessionStart=...` for the launch (Codex asks the person once to trust it) |
| Antigravity | `registry.antigravity-acp` | `~/.gemini/antigravity/brain/<conversation>/.system_generated/logs/transcript.jsonl`, else the same under `~/.gemini/antigravity-cli/` | the conversation id | done; binding: the log of the process (3) |
| Cursor Agent | `registry.cursor` | a line file per chat in the harness's own folder of the working directory | the chat id | done; binding: a `sessionStart` hook of a plugin given as `--plugin-dir` for the launch |
| Gemini CLI | `registry.gemini` | `~/.gemini/tmp/<project>/chats/session-*.jsonl` | the session id | done; binding by release (below): from 0.60.0 Soyeht chooses the id (`--session-id`); before it, a `SessionStart` hook in a system-defaults file named by `GEMINI_CLI_SYSTEM_DEFAULTS_PATH` (the lowest-precedence scope; a machine with its own is left unbound) |
| OpenCode | `registry.opencode` | the server's API and its database, not a line file | the server's session id | done; binding: `--session ses_...`, listed by the program of the pane |

**Gemini CLI by release** (ADR 0194, "Gemini CLI from 0.60.0"). From 0.60.0 the program reads a
system-defaults file only when the file and every folder above it are root's, and warns about any
other, so Soyeht names none: the pane's session is given an id (`--session-id`). Such a pane does not
follow a `/clear` or a resume made inside it (the view keeps the record of the id), and shows no
question, which needs a hook. The release is read from the manifest of the installed package; a
program that is not inside it (a version manager's shim, a script) is given nothing and the pane is
`unbound`.

A harness read through its own program (OpenCode) is listed with
`opencode api GET /api/session/<id>/message?limit=N&order=desc`, under these rules:

- **The program of the pane.** The engine runs the absolute path it launched in the pane, never a
  name looked up on the `PATH`, in the folder the pane's harness was started in (left out when that
  folder is gone). The program starts with what a terminal started now is given, the variables of
  the login session included (ADR 0210), and the login shell's `PATH`, so that it reaches the same
  service as the pane's harness and a service it starts has the session too; the variables of the
  pane's own launch configuration (`config.env`) are not among them. On Linux the engine asks the
  user manager for the session, at most once in ten seconds for all its panes, whether it answers or
  not. One that hangs delays a pane's first listing by about two seconds, and the first listings of
  other panes wait behind it; the program then starts with the engine's own values, and the engine
  logs `ptyd.session_environment_unknown`.
- **Only while the process runs.** `opencode api` talks to the person's background service and
  starts it when it is not running. It runs only while a client reads, the engine has its
  supervisor and the pane's process is alive: a pane whose harness ended is never listed, so a
  look cannot keep the service alive or start it again. The items read stay while a client reads;
  once the engine lets the view go it cannot read it again, and it is `pending`.
- **Cadence.** A listing is a process, so it follows what the pane writes. A harness draws what its
  conversation gains: while the pane has written something since the last listing, the next one
  starts at twice `renderedViewPollMs` and backs off to `renderedViewIdlePollMs`; a pane that has
  written nothing is listed again only after `renderedViewServedIdleMs`, so a pane that sits idle
  on a screen costs one process in that time. A request never waits for a listing: it answers with
  what is held, the listing runs in the background on a thread of its own, and
  `pane.view.changed` brings the client back. A failing program is run less and less often
  whatever the pane writes, up to `renderedViewWatchSec`, and logged once per kind of failure.
- **Answers.** A server that answers `404` has no such session (yet): the view is `pending`. One
  that answers `429` or `5xx` (it is starting) leaves the view as it was, and is asked again. A
  program that is not there any more, one too old to have the command, or any other failure makes
  the view `unreadable`.
- **What it does not follow.** OpenCode has no hook, so a session the person starts or picks inside
  the pane is not followed: the view stays on the session the pane was started with. Its questions
  are not messages of the listing and are not shown (section 7).

The ids are the harness registry's own. A harness that is added
follows `engine/soyeht-transcript/src/harness/mod.rs`: one file, one line in the list, fixtures.

**What a record does not say.** A question about a tool (Claude Code's "allow this?") has no line
in the record until it is answered; Codex's exists only in its app server and hook. For these the
hook of the harness, installed for the pane's launch (ADR 0165), is the source: section 7 says how
the question becomes a `permission_request` item and how the phone answers it. A call with no end is
a `tool_call` that stays `in_progress`, whether or not a question about it is shown, until the
record says the turn was interrupted: a call still `in_progress` then is `failed`.

## 4. How the record is read

- **Off the Core lock** (ADR 0079). Looking for the record and reading its new bytes is work the
  engine copies the inputs of, does with no lock, and applies under it. A request for a pane whose
  record is a file runs such a step when the last one is older than `renderedViewPollMs`, and
  answers after it. While a client reads, the tick runs the step on that interval and sends
  `pane.view.changed`. A served conversation is stepped by the tick alone, on the cadence of
  section 3. A record nobody has read for `renderedViewWatchSec` is not followed, and a pane
  nobody reads costs nothing.
- **Bounded.** The first step reads the newest `renderedViewReadBytes` of the record, not its start
  (a record can be hundreds of megabytes); each step reads at most that, and a step that stopped at
  the limit is followed by another at once. A line longer than `renderedViewLineBytes` is skipped and
  counted. A half-written last line waits for its newline.
- **Tolerant.** A decoder never fails on a record it does not know: the line is counted and the
  reader goes on. A record that became shorter or whose last read bytes changed was replaced, and
  the view starts again (`reset`).
  A record that is gone is `pending` and looked for again by its name; one that cannot be read is
  `unreadable`, logged once per kind of failure (the kind, never a path).
- **Read-only.** The engine never writes a harness's record.

## 5. How the phone's input returns

The terminal is the one place input goes, so a harness sees the same bytes whoever typed them.

- **A message.** Bracketed paste around the text, then Enter: `ESC [ 2 0 0 ~`, the text,
  `ESC [ 2 0 1 ~`, then `CR`. The paste keeps a newline inside the text from sending it early.
  **The engine types it** (`pane.view.say`, below), not the client.
- **An answer to a question** (`permission_request`): `pane.view.answer` (section 7). The
  `optionId` of the option the person chose is the text typed into the pane: the hotkey the
  harness's own dialog names or a digit of its list, with no terminator (the keys of the dialogs
  that have answers take effect as they are typed, see ADR 0194). The client sends `optionId` and
  nothing else it made up, and it does not send it with `pane.input`, which would not know whether
  the question is still the one shown.
- **Stop.** `ESC` (the harness's own interrupt).
- The input is recorded and not repeated blindly like every typed input (ADR 0117). The sequences
  are `renderedInput` of `x-clientPolicy` (`pasteStart`, `pasteEnd`, `submit`, `interrupt`), so no
  client types an escape sequence by hand; the same ones serve the harnesses that have a view.
  A client leaves the other control characters of a message out (all but line breaks and tabs), so
  no text ends the paste or presses a key.
  What a message becomes is one rule with its cases in `contracts/vectors/rendered-input.json`,
  which the engine passes: CRLF and CR become LF, every control character (C0, DEL, C1) but LF and
  tab is left out, and the blanks at both ends go.
- **When a client types from a rendered view.** A message ends in `CR`, which a dialog takes as
  the choice it highlights, and a client does not see the screen. So a client sends a message only
  with `pane.view.say`, never with `pane.input`; against an engine that does not offer `view-say`,
  a client types no message from this view and says to type in the terminal. It sends the message
  or the stop key only when all of this holds, and otherwise types nothing and offers the
  terminal: the view is shown, `live` and its last read did not fail; nothing the engine told of it
  is still unread; no question waits; and the harness is one whose dialogs the engine reports
  (`renderedDialogHarnesses` of `x-clientPolicy`, which a test of `soyeht-transcript` holds to the
  harnesses with a dialog that every release the view shows tells) and is what runs in the pane's
  foreground (`Pane.terminalHarness`). Gemini CLI is left out although its questions are shown
  before 0.60.0: from that release its view is `live` and no question is ever told (section 3),
  and a client does not know the release. A view that is `pending` in particular takes no
  message: before its first record a harness may be asking to trust a folder or to sign in. A
  message also waits for the page to say `reportsQuestions` and `started`. A message longer than
  one piece of terminal input (`inputChunkBytes`) is refused whole, so no failure part way leaves
  a paste open.
- **Stop is a key, not a message.** It goes with `pane.input` under the rule above, against an
  older engine too: `ESC` chooses nothing that runs, though it does dismiss a menu or deny a
  dialog that no hook reported. It is offered while a message waits, whose text is still in the
  field. Stopping does not drop it: the message goes by itself once a page says the harness is
  back at its prompt. "Don't send" drops it.
- **One message at a time.** The client keeps the text in its field while it is on its way, and
  empties the field once the engine says it was typed whole. It gives each message one
  idempotency key, so a try after a lost connection or `pane_busy` types it once.
- **A message submitted after all.** A message that was not said to have arrived (its Enter
  withheld, cut short, left in the line, or an outcome nobody knows) may be submitted later: the
  person opens the terminal and presses Enter on it, say. When the view shows a message of the
  person that reads what the field's message is typed as, **after** the item the view ended at when
  that message was typed (for one that waited, when it went), the client empties the field and drops
  the notice, so a tap does not type it a second time. Another text leaves the field as it is. So
  does a view that cannot tell: one of another `epoch` (another conversation may hold the same
  words), one that no longer holds that item, and a field the person changed since. The item is
  found by its `localId`: a record read again numbers its items anew. One case is not told apart:
  the same words sent again before the view shows the first ones, when that second send ends in
  doubt. The first one's record may then empty the field although the second was never typed;
  nothing is typed twice.
- **A busy harness.** A message refused with `harness_busy` waits in its field, and the client sends
  it, with a new key, when a page says the harness is back at its prompt. There is **no time
  limit** while the view is shown and connected and the notice with "Don't send" is on screen: a
  message written during a turn goes at its end, as the harness's own queued messages do. So after
  a draft or a menu at the computer it waits until the next turn ends.
- **A wait that ends otherwise.** The person's own change of the field or "Don't send" drops the
  message with no word. A view that closes, a connection that drops, a view the engine starts
  again, a pane that ends or that no longer runs the program viewed give it up: the client says it
  was not sent, beside the field, until the field changes. A message on its way when one of these
  happens never starts to wait.
- **What a client says** of a refusal, of a message and of why it takes none are the sentences of
  `x-clientPolicy.texts`, the same in every client. A message whose Enter was withheld (`refused`)
  may be in the program's input line, and one cut short (`complete` false with no `refused`) is
  `texts.terminalNotTakingInput`: the two are not one.

### `pane.view.say`

A harness's dialog takes the Enter of a message as the choice of the option it highlights: a folder
trusted, a tool allowed. A client only knows what it last read, so the engine types the message,
and only **while what it was told says the harness waits at its input prompt and the pane's screen
shows that prompt**. `pane.view.say {paneId, epoch, afterSeq, text, idempotencyKey}` does that or
refuses. `epoch` and `afterSeq` are the cursor of the view the person was looking at. Only the
person's own client and a paired device may call it. An engine that has it offers the capability
`view-say`.

**On Windows** only Claude Code has the hooks this asks for (above), so only its view takes a
message. A harness that Soyeht starts is the pane's own process, with no shell behind it. Its
prompt was read there, empty and with a paste (contract 29, section 12.1). Its questions were as well:
on 2026-12-28 (2.1.354, build 26300) a command it asked for was allowed once and refused once
from the page.

**The premise.** The prompt takes a bracketed paste: the pasted text presses no key, and the Enter
that follows it submits the message. The harness table says for which harnesses that was seen
(`prompt.bracketed_paste`, `soyeht-transcript`). The paste mode alone is no sign of the prompt:
a trust dialog of Claude Code has it on too. The facts of `prompt` are recorded with the release
they were seen in (`prompt.seen_in`: Claude Code 2.1.354, Codex 0.179.0). The engine does not ask the
running program which release it is, and types for a later one all the same. Nor does it follow
whether the program has the paste mode on when a message is typed. With the mode off the
markers are still sent, followed by the Enter, and what reaches the screen is plain keys: most
parsers ignore the start and end markers, every character of the text is then a key, letters and
digits answer a dialog as they are typed, and a line feed acts as Enter in many screens. The
answer is still `complete: true`. Tracking the mode (rule 5 of ADR 0165) is not built.

**When the harness is known to wait at its prompt** (`idle` of the page), in the memory of the
engine, for the process the pane runs:

| What the engine is told or sees | `started` | `idle` |
| --- | --- | --- |
| nothing yet (a new process, or an engine that just started) | false | false |
| the screen of a harness found running when the engine started shows the empty prompt and no turn (below) | true | true |
| `pane.view.bind` with a `source` the harness table lists (`prompt.ready_starts`: Claude Code's `startup` and `clear`) | true | true |
| such a `pane.view.bind` again, of the session already bound, once `started` is true (`/clear` makes a new session) | true | unchanged |
| `pane.view.bind` with another `source` or none, or another session found in the harness's log | unchanged | false |
| the hook of a turn's end (`settled` with `turnEnded`: `Stop`, and Claude Code's `StopFailure`, which an API error ends a turn with, where it is written) | true | true |
| any other hook of the dialog (`asked`, `settled` for a tool that ran or a prompt sent) | true | false |
| the hook of a tool or a subagent that starts (`working`: Claude Code's `PreToolUse` and `SubagentStart`; it ends no question) | true | false |
| any input to the pane from a person, a device or an agent | unchanged | false |
| a message's look finds a screen that says a turn runs | unchanged | false |
| the screen after an interrupt, or after such a look (below), shows the empty prompt and no turn that runs | unchanged | true |

A focus, cursor, device or colour report that the terminal sends by itself is not input, nor is a
pointer that moves over the pane with no button held, or its wheel. A message the engine types is
input too. A change of `idle` is announced by `pane.view.changed`.

| Refused with | When | What a client does |
| --- | --- | --- |
| `terminal_only` | `reportsQuestions` or `started` of the page is false; the harness's prompt was not seen to take a paste; or the screen does not show its input prompt (a dialog, a menu, an empty screen, a shape the engine does not know, a pane too large to look at) | says "Type in the terminal" |
| `pane_busy` | the screen was not read in time, or changed each time it was read | sends it again; the same key may be used |
| `harness_busy` | `idle` of the page is false, or the screen says a turn runs | keeps the message in its field and sends it, with a new key, when a page says `idle` (above) |
| `input_left` | a message the engine pasted and did not submit may still be in the input line (below) | says that it is there, not sent, and what to do: open the terminal and press Enter to send it, or erase it |
| `stale_reference` | the process of the pane ended; a question is held; `epoch` is not the view's, the view started again since `afterSeq` or is not `live`; or a question appeared or changed after `afterSeq` | reads the view and shows it; the message stays in its field |
| `invalid_params` | nothing is left of the text, or what would be typed is longer than one input piece (`inputChunkBytes`) | says so |
| `ptyd_unavailable`, `stale_engine_generation` or `internal_error` | the supervisor refused the first write or could not be reached, or a step ran past its deadline | reads the view, which says whether it arrived; keeps the message in its field |
| `resync_required` | the outcome of this key is not known (it is being typed, a step of it ran past its deadline, or the engine ended while it was) | reads the view, which says whether it arrived; never sends it again by itself |

- **The screen is looked at before anything is typed**, whatever the hooks said: a dialog can be
  one no hook told (the folder's trust, a notice at start, a menu a person opened, a hook lost or
  late). The look is the bounded one of section 7, off the lock, and it asks for the input prompt
  of that harness, read from the program (`prompt.shown` of the harness table, Claude Code 2.1.354
  and Codex 0.169.0 and 0.179.0, with their screens as fixtures): the row that starts with the prompt's mark at
  the left edge, the last such row of the screen, which is not a numbered choice (`› 1. Yes`), with
  no footer of a dialog or a menu under it ("esc to cancel", "esc back" and the like). Claude
  Code's stands under a rule and over one, with nothing between them but the further rows of the
  line, and so does Codex's in 0.179.0. In 0.169.0 Codex draws no rules: under a line with no rule
  over it there may be only blank and indented rows: the
  further rows of the line right under it, and, parted by a blank row, no more than its footer of
  two rows (a list, a reply or other history drawn under a message the person sent before is not
  the prompt). Anything else is refused: the engine types into the prompt it knows, not into what it
  does not recognise. A release that draws its prompt another way is refused too
  (`terminal_only`), until the engine learns it. A screen that says a turn runs ("esc to
  interrupt", a spinner) is `harness_busy`, whatever the hooks said.
- **An empty line may show text.** Both programs write a placeholder where nothing was typed, and
  Claude Code also a suggestion of what to say next, in faint text with its own cursor drawn over
  the first character. A line that holds nothing else is read as empty: the mark alone, also when
  such a text goes on to further rows. Text a person typed is not faint; a draft of one letter
  under the cursor with faint text after it would read as empty too. The screens of the real
  programs (empty at the start, after a turn and after a draft was cleared, with a draft, and with
  a long paste, which each draws as a short mark in text that is not faint) are fixtures.
- **Two writes, checked twice.** The engine checks under the hold of the Core lock that takes the
  input's place in the order of the pane, writes the paste with no Enter, and writes the Enter, in
  the same turn so no other input goes between them, only when under one more hold of the lock:
  everything still allows it; **nothing was told or typed since the first check**; and a look at
  the screen **that the pane has not written since** shows the pasted message in the input line.
  That means the pane wrote after the paste, the input line reads otherwise than it did before
  it, and the screen is still the input prompt (a line that reads as a numbered choice only when
  it is how the message itself starts). A screen that does not show it yet, or that the pane
  wrote under, is looked at again after 50, 100, 200, 400 and 800 ms, for at most three seconds.
  Input of the pane, typed at the computer too, waits behind the message for that long: about
  four seconds at the most, with the two writes besides. When the check fails, no Enter is written
  and the answer is `{acceptedBytes, complete: false, refused}`, `refused` being `pane_busy` for a
  screen that changed under each look, `terminal_only` for one that does not show the message, and
  otherwise what was told or typed (`harness_busy`, `stale_reference`). `refused` says that the
  engine wrote no Enter, not that the text was never submitted: input that waited behind the
  message's turn, an Enter typed at the computer for one, submits it with what it finds in the
  input line. The engine writes its Enter **once**: a terminal with no room for it at that moment
  gets none (`complete` false, no `refused`), because a later try would come after the check.
- **A message left in the input line.** After a paste any byte of which may have reached the
  terminal and whose Enter did not go whole (withheld, no room, a part of the paste, an outcome
  nobody knows), the text may stand in the input line, where another message would be submitted
  with it. The engine refuses the pane's next message with `input_left` until one of two things:
  - it has **seen that line empty**: the look of a later message, or the looks after an interrupt;
  - **a prompt was submitted after a person typed into the pane**, whatever the screen draws: a
    `pane.input` of any client of theirs, the computer's keyboard or the phone's terminal, after
    the message was left, and then `pane.view.ask` with `promptSent`, which the hook of the
    program Soyeht started sends for `UserPromptSubmit` through that process's binding. A key
    alone forgets nothing (after an arrow or a letter the message still stands there, and the next
    one would be pasted onto it), and neither does a hook that arrives when nobody typed since.

  So a person who holds only the phone opens the terminal and presses Enter, which sends what is
  in the line, or erases the line there (`ctrl` then `u`, on either program) and sends from the
  field again; with a harness that has no such hook only the empty line counts. The engine never
  types a key to clear it. The record is in memory, with the rest of what the engine was told.
- **`reportsQuestions`** (of the page): Soyeht started the harness in the pane, so with its hooks,
  and every release of it that the view shows tells its dialog (`renderedDialogHarnesses`,
  section 7). A harness a person started and wired by hand may tell its session and no dialog. On Windows it is true for
  Claude Code only, the one that gets its hooks there.
- **`started`**: the harness is past the screens that ask to trust the folder, to approve something
  or to sign in, which no hook reports. A harness whose start hook was not seen to run after them
  (Codex, whose hook also runs only with the first prompt) has its first message typed in the
  terminal.
- **After an interrupt** no hook says the turn ended. So after an interrupt reaches the pane (the
  Stop of a client or the Esc of the computer, `renderedInput.interrupt`) the engine looks at the
  screen, 750 ms later and then as far apart, at most 8 times: once it shows the input prompt
  empty and nothing that says a turn runs ("esc to interrupt", a spinner), `idle` is true again.
  It does the same after a message's look found a turn running that the hooks had not told.
  A line that holds text keeps the pane busy: an interrupt before the first word of a reply puts
  the message back in Claude Code's input line, and another message typed there would be sent with
  it. The same is left (`harness_busy` until the next turn ends) after a command of the harness
  that runs no turn, after a draft or a menu at the computer, and, for Codex, after a turn that an
  API error ended (it runs no hook for that).
- **A turn an API error ends** runs `StopFailure` in Claude Code, not `Stop`. The engine writes
  that hook only for a release it knows to have it (2.1.78 or later, read from the program's npm
  package), because an older one shows a settings dialog at every start of a pane for an event it
  does not know. Of a release installed another way the version is not read: there such a turn
  leaves the harness busy until the person presses Stop.
- **After the engine restarts** nothing it was told is left, its processes go on, and a harness
  that waits at its prompt runs no hook to say so. So for each harness it had started (from what it
  stored of the pane: the harness, and the process it started it in), when that harness's dialogs
  are all told to the engine, **the screen says where it is**: while the view is read, once a read
  of that process was applied to the end of its output since the watch of the supervisor
  connected, nothing was announced since and no read is under way (the recorded screen may be an
  old one until then), and the pane has written nothing for 750 ms, a look asks what the look
  after an interrupt asks (the empty prompt, nothing that says a turn runs), and then `started`
  and `idle` are true. **With no watch** (an older supervisor, or the watch connection down)
  nothing says the screen is current, so there is no such look at all. A screen that says anything
  else (a dialog, a menu, a turn, a draft, a message left in the line) is looked at again after
  the pane next writes or a key is typed; meanwhile every message is `terminal_only`. A look that
  ended while output was not read yet or after something was told is taken again. The looks have
  the bounds of those for a question: between two the pane rests three times as long as the last
  took; one that ran out of time is taken again after a wait that doubles, and after three in a
  row the same screen is not looked at again; a screen of more than 100,000 cells is not looked at
  until the pane writes or changes size. The log says either once (`engine.view_start_unread`),
  and such a harness is known again at its next hook. A key typed while a look is under way takes
  the look back. The looks end at the first rest seen, at the first hook that says the harness is
  past its start (a turn's hook, a question, a start with its prompt up; not a `pane.view.bind` of
  another source), or when the process ends: nothing else ends them. The end of a turn may come
  while a dialog is still up
  (its question was asked before the restart and is forgotten), which the look of a message
  refuses. A pane made after the engine started is told of by its hooks only. The screen is the
  newest output the pane recorded, taken back into memory at the start: of a pane that records
  nothing the engine holds no screen until the program draws again, and every message is
  `terminal_only` until then.
- **A subagent in the background** goes on after the turn's end, and the tools it starts refuse
  the phone (`harness_busy`). The busy period ends by itself: when the subagent finishes or fails,
  the harness takes its result in a turn of its own, which ends with `Stop` (seen in Claude Code
  2.1.354). The hook of a subagent's end is not installed: the program also runs it for an agent
  of its own after a turn, with no start, and counting it would leave the pane at work.
- **Once.** A repeat of the key is answered with the first outcome and types nothing, whatever
  cursor it carries. A key whose outcome is not known is never typed again, however late: its
  record is not forgotten as that of other inputs is, but kept as long as a receipt (24 hours).
  The result is `{acceptedBytes, complete}`, with `refused` when the Enter was withheld. The
  terminal takes a long message in several writes, which the engine makes itself; a terminal that
  takes nothing for `terminalInputStallMs` is given up on (`complete` false: with `acceptedBytes`
  0 nothing was typed, the pane stays as it was and a new key may ask again; with a part typed,
  the prompt is unknown until a turn ends). A paste cut short is closed at
  once: what is left of a marker the terminal took a part of, and `pasteEnd` for a paste that was
  opened, written **once** so what the person types next is not taken as pasted text. Those bytes
  press no key. A terminal that takes none or part of them keeps the paste open, which the engine
  logs. When a failure typed nothing (the supervisor
  refused the first write, or the step ran past its deadline before it took the input), the pane
  stays as it was too.
- **What it cannot see.** These stay open:
  - **after the last check.** From that hold of the Core lock to the supervisor's write of the
    Enter the screen is not looked at again. The write waits behind the supervisor's other
    callers, a step that runs past its deadline does not recall it, and output the program wrote
    that the engine had not taken in by then was not seen: a dialog drawn there gets the Enter.
    Claude Code draws the permission dialog while its hook still runs;
  - **a turn that goes on after its end** was told (a `Stop` hook of the person's own that makes
    the harness continue, background work that wakes it with no prompt), while neither its screen
    nor a hook has said so yet: in Claude Code at the latest the start of its first tool or
    subagent, in Codex, which does not tell a start, the end of its first tool;
  - **a draft** typed at the computer stays in the input line, and the message is submitted with
    it;
  - **recognition.** The screen is read as text. Codex's line has no rules around it, so a list
    drawn under a message of the history that is all indented, right under it or in two rows after
    a blank one, with no footer the engine knows, reads as the prompt. A screen with a dialog's
    words or choices drawn another way than the fixtures show may be read as the prompt too. The
    second check asks that the input line reads otherwise than before the paste, not that it reads
    as the message: a program draws a long paste as a placeholder of its own.

## 6. The size of the terminal

The rendered view is the phone's main mode. It has no grid, so it has no size, and **it never
resizes the computer's terminal.** A paired device that opens a pane's rendered view changes nothing
about the pane.

The phone can show the raw terminal. It does not scale the computer's grid down (a small text the
person scrolls sideways to read is rejected). While the phone is in terminal mode and the person is
using it, **the pane is sized to the phone**: the phone says the columns and rows its screen
holds at a readable font, and the engine resizes the pane to them.

The engine records it, so it does not depend on the app that asked. The record is `sizedBy` of
the pane (`PaneSizedBy`), carried by the snapshot and by `pane.updated`:

- who sized it (`deviceId` and `name`), since when, and the size the pane had before (`cols`, `rows`);
- one record per pane. A second device that asks while the first holds the size is refused
  (`pane_busy`) until the first lets go or is taken back from. The same device asking again changes
  the size and keeps what the pane goes back to;
- only a paired device holds a size, and only on a terminal pane that no move has fenced; taking
  the size back always works, and a pane that closes holds no one's size.

`pane.size.claim {paneId, cols, rows, idempotencyKey}` sizes the pane to the phone (columns and rows
from 1 to 1000) and answers the size and the record. An answer replayed for a repeated request may carry a `sizedBy`
that has since ended: a client trusts the pane it has from `pane.updated` and the snapshot, not the
answer it was given before. `pane.size.release {paneId, idempotencyKey}`
gives the size back and answers it; it is also what **take back** on the computer calls, so any
human client may release, and releasing a pane nobody holds changes nothing.

It ends, and the engine restores the previous size at once (to the process too), when:

- the person comes back to the computer: `pane.input` or `pane.focus` on that pane from a client
  that is not the device that holds it;
- the phone leaves terminal mode for the rendered view or closes the pane, which it says with
  `pane.size.release`;
- the last connection of the device closes (the engine does not wait for the phone to say so);
- the engine starts: no device is connected then, so no claim outlives the engine.

While a device holds the size, a `pane.resize` from another client is the size the pane goes back
to: the pane keeps the holder's size, the answer says so, and `sizedBy.cols` and `sizedBy.rows`
become the new size. A `pane.resize` from the holder (a rotation) is the pane's size.

The computer shows a chip in the pane's header while another device holds `sizedBy` ("Sized by
<device>"); clicking it takes the size back.
It never scales the grid: the pane changes size and the program draws for the screen that shows it.

## 7. A question the harness waits on

A harness that asks its person to allow a tool shows a dialog in its terminal and writes nothing
of it to its record before the tool runs. Its hook says the dialog is there, the engine shows it as
a `permission_request` item, and the phone answers it.

- **Telling.** The hooks of the harness's dialog run the same command as its session hook,
  `soyeht __session-hook <registry id>`: for the event that shows the dialog it calls
  `pane.view.ask` with `event` `asked`, the harness's name of the tool (a harness whose hook names
  the kind of dialog and not the tool has it named from the kind, ADR 0194) and one line that says
  what the tool is asked to do (a command, a path); for an event after which the dialog is over (the
  tool ran, the turn ended, the person sent a prompt) it calls it with `settled`; for a tool or a
  subagent that starts it calls it with `working`, which ends no question (section 5). The method is the
  pane's own process's, as `pane.view.bind` is: the connection presents the pane's binding, and
  every other connection is refused.
- **The item.** An `asked` makes a `permission_request` item whose `tool` is `pending` and whose
  `options` are the answers of **that harness's dialog for that tool**, which only the engine
  knows (`engine/soyeht-transcript`, a harness's `dialog`): the hook says that a dialog is shown,
  never what keys it takes. A tool whose dialog the engine has not seen (an edit, a fetch, a tool of
  a server, a plan, a question put to the person) gets the item with **no options**: the person
  opens the terminal. So does a file written (`Write`), whose hook says only the path and not what
  is written, and so does **any question whose line was not shown whole**: the line is the one line
  of at most `renderedViewSummaryChars` characters the view shows (the blanks collapsed), and it must
  be **one plain line**: a line that holds a line break, a control or format character (an escape, a
  carriage return), an invisible or direction-changing one (zero-width, a direction override) or a
  blank other than a space or a tab reads as another thing than it runs (`echo ok #`, a line break and a
  command after it read as a comment). A longer line, one that is not plain, one the hook cut
  (`truncated`) and a missing one give an item with no options, and `truncated` set (for all but the
  missing one), because the person would be allowing what they did not read. A line with a tab has
  no options either: a dialog may draw it as nothing. Keys of one dialog are never typed into another, because a digit that is "Yes"
  in one is another option of the next. `options` has at most `renderedViewChoices` answers, each
  `optionId` at most `renderedViewChoiceKeysBytes` bytes and each name at most
  `renderedViewChoiceLabelChars` characters: an answer whose keys are too long is dropped whole,
  never cut.
- **One question at a time.** The engine holds one question per pane. It ends (the item becomes
  `completed`, with no options) when the hook says `settled`, when **any** input reaches the pane
  (`pane.input`, from the computer or a device; a focus report of the terminal, or a pointer that
  moves over the pane with no button held or its wheel, is not input of the person), when the
  process that asked ends, when the pane closes, or when another question is asked. The question
  lives in memory, like the session the harness told, and is shown again if the engine had let the
  view go.
- **Answering.** `pane.view.answer {paneId, itemId, optionId, idempotencyKey}` types `optionId`
  into the pane as `pane.input` does (the same receipt and ordering, ADR 0117), **only while
  `itemId` is the question held and `optionId` is one of its options**. The id of a question is
  never given twice, not by a later start of the engine either. A question that is over, or
  another one, is refused as `stale_reference`; a key the dialog does not offer is
  `invalid_params`. Nothing is typed in either case. Only the person's own client and a paired
  device may call it: an agent, a chief and a pane's own process are refused, so no program can
  answer a question for the person. A retry after the answer went in is refused as `stale_reference`
  too, whatever its key, the very key of the answer included (the client reads the view, which
  already says it is answered): the key of the answer is kept per question, so it is not a key of
  `pane.input` and is not found as one.
- **A message after a question.** `pane.view.say` is refused while a question is held, and after
  it until the harness says its turn ended (section 5). The `settled` of a turn's end carries
  `turnEnded`. That end ends every question asked, the ones asked while another was held included,
  so the engine keeps no other count of them for a message; a dialog that outlived it is refused by
  the look at the screen.
- **Held to the screen.** A hook can tell a question before its dialog is shown (two calls of one
  reply, the requests of two subagents, all the calls of a reply of Gemini CLI), and a hook can be
  late or lost, so the question held is not always the one the harness asks. Its answers are
  therefore held to what the pane's screen shows:
  - **Nothing to tap at first.** The options appear 750 ms after the question is told at the
    earliest, and only once the screen shows that harness's dialog for exactly that line. While the
    question is held the engine looks again each time the pane has written or changed size, at most
    that often; until the dialog is seen, the question is the terminal's.
  - **After a line not shown as drawn.** A program draws some hidden characters as nothing, so
    the dialog of such a call reads as another line. A question that replaces one that was cut,
    unread, had no line or held a tab has no options, nor has any after it, until that call's tool
    ran or the turn ended. When a second call is waited for and either line was not shown as
    drawn, only the end of the turn does.
  - **The screen at the answer.** `pane.view.answer` types only while the screen still shows that
    dialog for that line, else `stale_reference`. A screen that cannot be read in time, or that
    changes each time while it is read, is `pane_busy`: the same request can be sent again.
  - **A bounded look.** The screen is replayed outside the engine's lock, into a grid of the
    pane's size of at most 100,000 cells, within 1 s. The replay starts at a record boundary of the
    output the engine holds, at most one record further back than 256 KiB (or at the last gap), so
    what was drawn before that is blank. A larger pane, or output that takes longer (nothing but
    clears or scrolls), shows no line. The time is checked between slices of 256 bytes, so it can
    be passed by what one slice costs. A look is of the output and size the pane had: when either
    changed while it ran, it says nothing.
  - **A look that ran out of time** is taken again on the same output after 750 ms, 1.5 s and
    3 s, or the pane's rest when that is longer, and then only when the pane writes or is resized.
    The wait doubles with each look of the question in a row that ran out of time, whatever output
    it read, up to 6 s, which new output waits too; so the same output is looked at three times at
    most.
  - **What the looks take from the rest.** Looks run on the four background workers the engine
    shares with its other work (the terminal's drains and read-ahead, the views' reads of their
    records, moves and tasks among it), one look per pane at a time, each about 1 s at most. The
    looks of a pane start 750 ms apart at least, and after one that took t the pane is not looked
    at again for 3t, whichever question it holds by then. So the looks of one pane take at most a
    quarter of one worker, however it writes. With N questions held at once they take at most N/4
    workers: from 16 on, every worker can be busy with looks. Other work waits in line behind at
    most one look of each of those panes, about N/4 seconds at the worst. The look an answer
    takes is not one of these: it runs with the request.
  - **A dialog not seen** is said once in the log for the harness (`engine.view_dialog_not_seen`),
    after three looks that found none, counting the looks not taken because the pane had not
    changed. It is a notice and not a failure: a second question told while the dialog of the
    first is still up reaches it too.
  - **What "shows" means** is read from each program (ADR 0194): the line is the one row of the
    command in the dialog of a command, with the dialog's own question and first answer. Where the
    command stands alone between blank rows, only the rows the dialog itself puts there may stand
    between its title and the command, so the last row of a longer command is not read as the
    command. A command that wraps, has several rows, is cut or scrolled out of the screen, or is
    drawn otherwise than it is has no options, and no other dialog (a file written or
    edited, a fetch, a plan, a question to the person) shows a line. Gemini CLI's dialog must also
    start right under the top of its own box, and be the only one (it says `1 of 2` otherwise).
  - **What is left.** The screen is the output the engine has taken in from the supervisor, and the
    key is written after the engine's lock: a dialog that changes in that window with no input of
    the pane is not seen. The rows of a dialog can be drawn by a program writing to the pane's
    terminal, and the harness's own reply is text of a model that may draw such rows too; the
    dialogs are read from the bottom of the screen, or as the lowest question on it, so what stands
    above the real one is not it. Two requests for the very same line are one to the screen. No
    dialog shows the folder a command runs in, so neither does the phone. One call is past what
    the engine can know: a command its program draws as another line, whose hook was lost, or
    arrives only after the phone answered the question told for that line. Its dialog reads as
    that question, and the key answers it.
- **Told at once.** Gemini CLI tells the questions of all the calls of one reply together, in no
  order, and shows them one at a time. When two were told together, one could not be read whole, or
  input ended one, which dialog comes next is not known from the hooks: no question of the pane has
  options until the turn ends (`AfterAgent`), the person's next prompt starts one (`BeforeAgent`)
  or the tool of the last one told ran (`AfterTool`), unless one of them was a line not shown as
  drawn: then the tool's end is not enough.
- **A long payload.** A hook payload past 64 KiB is read for what came whole at its start: a turn's
  event, or a tool that ran with its name and input, ends its question as ever. One that may have
  been a question is told as a question with no line, which has no options.
- **What the engine does not know.** A process of the pane that is not the harness holds the same
  binding and **can replace the question held with its own summary** (the phone then shows a line
  that is not the one on the screen); the answers it could cause are the listed keys of the
  harness's dialog, typed into the pane it already runs in. Such a process can also bind as another
  harness (`pane.view.bind`) and ask with that harness's keys: the same trust limit, the same keys
  of a dialog typed into the same pane. A command a harness runs reaches the
  engine's socket unless the harness sandboxes it (checked: Claude Code's sandbox, when the person
  turns it on, and Codex's default one refuse the connection; ADR 0194). The hook must be the
  harness the pane runs: `pane.view.ask` with another harness's id is refused.
- **Which harnesses.** Claude Code, Codex and Gemini CLI before 0.60.0 with a readable release, the
  ones with a view and a dialog hook (from 0.60.0 Gemini CLI is given no hook, section 3).
  Cursor Agent and Antigravity have their view and no hook that says a dialog is shown, and OpenCode
  has no dialog hook for a launch: they show no question, and the person opens the terminal (ADR
  0194, "How each harness tells its question").

## 8. What is out of scope

- A view for a program that is not a known harness (a shell, a log): there is no record to read.
  The screen text of a pane, wrapped to the phone's width, is a different feature.
- Writing to a harness's record, resuming a session, or starting a harness in a mode with a
  second input channel: the terminal is the one input.
- Reading earlier history than the engine's window, and the images and the tool outputs of a call
  (the item says what ran and how it ended, not what it printed).
- The phone's screen: its design, fonts and colours are the clients' and use the palette.
- Agent panes (ACP), which are already conversations and have `pane.transcript`.

## 9. What a test shows

- `soyeht-transcript`: every listed harness has fixtures (synthetic records and the items they
  must give), the lookup by session name finds the right file and no other, a link out of the
  harness's folder is not read, and the reader starts at the newest bytes, waits for a half line,
  skips a long line, and starts again when the record is replaced.
- The view: versions, `order`, paging, the window, `reset`, the text limit, a question answered when
  its call ends.
- The engine: a pane with no id of Soyeht's is `unbound` whatever files exist, the record is found
  and followed, a client that stops reading stops the following, the clients are told when the view
  changes, and the same through a running engine (`tests/runtime/rendered_view.rs`).
- A served harness: its fixtures give what they say, only what changed is decoded, and the program
  runs with only the environment it is given, in the harness's folder while that is there
  (`soyeht-transcript`, `tests/served.rs`). The engine runs the program of the pane, lists a pane
  that writes nothing only on the slow interval and one that writes on the poll cadence, never
  after the client stopped reading, the process ended or with no supervisor, keeps the view on a
  `429`, backs off from a failing program (`rendered_view/tests/served.rs`), and through a running
  engine with a script in the harness's place follows the session until the process ends
  (`tests/runtime/rendered_view_served.rs`).
- The question: the hook's events become the item with the answers of that harness's dialog
  (Claude Code, Codex and Gemini CLI, from payloads the programs sent), an unknown tool gets none,
  as does a question that waits or whose line the screen does not show (screens of the real
  programs, `soyeht-transcript/tests/screens.rs`), and a question of Gemini CLI that was told with
  or after another or could not be read, an answer types its keys once and only while the question
  is held and the screen shows it, any input or a settling hook ends it,
  the keys of an answer are bounded and never cut, and the real `soyeht` command from a harness's
  own hook line does it through a running engine (`tests/runtime/rendered_view_questions.rs`,
  `terminal_launch.rs`).
- The message: typed whole and once per key into a terminal that takes it in pieces, refused with
  nothing typed for each row of the table of section 5, its Enter withheld when something happens
  between the check, the paste and the Enter, and its cases shared with the clients
  (`rendered_view/tests/say.rs`, `tests/runtime/rendered_view_say.rs`,
  `contracts/vectors/rendered-input.json`).

## 10. What a client keeps

The shared Swift client (`SoyehtClient`) keeps the view in `RenderedViewReplica`
(`EngineClient.renderedViews`), by the rules above; the views draw `renderedViews.view(of:)` and
never read the wire.

- **Who reads.** A view that shows a pane's rendered view calls `showRenderedView` and, when it goes,
  `hideRenderedView`; views are counted by owner, so two views of one pane never end each other's
  reading. A pane nobody shows is not read, and the client holds nothing of it: the items go with the
  last view, so what the screen does not show costs nothing however long the session is.
- **The cursor.** The replica sends the `afterSeq` and the `epoch` of the page it holds and reads
  nothing of either. It reads pages until `hasMore` is false, each after the `seq` of the last item
  of the page before it. A page with `reset`, or the first page of a view the client holds nothing
  of, replaces the items. A page of another `epoch` that is not a `reset` is not merged: the client
  drops what it holds and reads from the start, and gives a read up after three such restarts, which
  the next beat takes up.
- **A stale answer.** A page is applied against the cursor its read was sent with. When the view was
  hidden and shown again, or its pane was forgotten, while a read was in flight, the answer is dropped
  (a tail is not the new view) and the view is read from the start.
- **The items.** The replica replaces an item by its `localId` (never with an older `seq`), keeps
  them by `order`, and holds at most `renderedViewWindowItems`: it lets the oldest go and says
  `earlier`, as the engine does.
- **When it reads.** On the first show, after a connection is made, on `pane.view.changed` when its
  `lastSeq` or `state` is not what the view holds, and every `renderedViewKeepAliveMs` of
  `x-clientPolicy` while a view shows the pane (the engine stops following a record nobody has read
  for `renderedViewWatchSec`, and it says nothing when nothing changed). Reads of one pane do not
  pile up: one runs and one more waits for it.
- **Answers.** `answerRenderedQuestion` sends an option once per question: a second tap sends
  nothing, a `stale_reference` or `invalid_params` refusal ends the question for this device, and
  any other failure lets the person try again (the engine still types at most once). A question with
  `truncated` set, or ended, offers no option. A view the engine numbers again forgets the answers
  of the old one, which may name their questions alike.
- **Which face.** `PaneFacePolicy` says what a terminal pane shows on a phone or an iPad: the
  conversation when the engine knows the session (`live`, `pending`, or `unreadable` with items
  held), unless the person chose the terminal for that pane (`PaneFaceStore`, kept on the device);
  otherwise the terminal. A pane that runs a harness waits for the first answer before it shows
  either.
- **Typing.** `renderedMessageBlock` names what stops a view from sending a message and
  `renderedInputBlock` what stops it from typing the stop key (section 5); `sendRenderedMessage`
  and `interruptRenderedTurn` do nothing while theirs names something. `sendRenderedMessage` asks
  `pane.view.say`; what became of a message that is not in the pane is
  `renderedViews.message(of:)`, which the view says beside the field. A `pane.view.changed` while
  a message waits, or while a view that `reportsQuestions` is not `started`, reads the view even
  when its `state` and `lastSeq` did not change, since a harness found or back at its prompt
  changes neither.
- **The size.** `PaneSizeClaims` (`EngineClient.paneSizes`) claims the screen's grid while a view
  shows the terminal and releases it when the last one stops, one request at a time per pane. It
  releases nothing another device holds and asks a release that failed again until it goes
  through. It does not ask again for a size the computer took back until the person types, turns
  the device or shows the terminal again, and asks again after a new connection (the engine let the
  claim go with the old one).
- **What a view shows.** `RenderedView.status` is `loading` (nothing read yet), `unbound`, `pending`,
  `live`, `unreadable`, `unknown` (a state a later engine sends) or `unavailable` (the engine could not
  be asked and there is nothing to show); `mayBeIncomplete` is true when the engine ignored records.
  A failed read is the view's status and a log line by its kind, never an alert, and the beat asks again.
  A pane the engine refuses (`invalid_params`: not a terminal pane, or not a pane) is `unavailable`
  and its beat stops; only a new connection or a view shown again reads it.

## 11. The iPhone's and iPad's screen

The screen of one terminal pane (`PhonePaneDetail`) reads the pane's view while it is up and shows
the face `PaneFacePolicy` names. The face is taken once per visit (`PaneFaceLatch`), and after that
only the person changes it: a conversation that appears under a terminal in use only offers its
button in the navigation bar, and one whose binding is lost stays, with its notice and the way to
the terminal, so the computer's pane is never sized by itself. The button of the navigation bar is
remembered for the pane; "Type in the terminal" and "Show terminal" inside the conversation hold for
the visit.

- **The conversation** (`RenderedConversationView`) draws messages and tool calls with the rows and
  the Markdown of the agent conversation, in the active palette and the system's text size. A turn
  that ended any other way than `end_turn` is one quiet line. The question that waits is a card
  over the composer with its options; a question with none says to answer in the terminal and
  offers the button. `truncated` messages and `earlier` history say the terminal or the computer
  has the rest, and `mayBeIncomplete` says so.
- **The composer** sends a message to the pane and takes dictation, under the rule of section 5:
  when something blocks it, or a message was not typed, it says why, and offers "Type in the
  terminal" where the terminal would take it (`RenderedComposerState`). A message that waits says
  so and offers "Don't send". It offers stop while the pane's turn runs and nothing is typed.
- **The terminal** face sizes the pane to the screen (section 6) as soon as it appears, because a
  scaled-down grid of the computer's size is not readable on a phone, unless the person chose the
  computer's size in the pane's menu; it says which device holds the size when another does. That
  choice is the screen's own: a card of the pane board keeps following the computer unless asked
  there.
- Not drawn: the panes of a board and the watch (cards of a board show the terminal as before),
  thoughts (no item kind carries them), tool output, attachments in the composer, a choice of
  font or background for the conversation, and history older than the engine's window.
