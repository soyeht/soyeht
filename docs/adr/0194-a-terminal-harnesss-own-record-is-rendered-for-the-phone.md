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
  `soyeht __session-hook`. Soyeht installs that hook for Claude Code only; the others' hook
  configuration is the person's, or the step that connects the harnesses (ADR 0165). What the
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
   binding and Claude Code's `SessionStart`); its question: `permission_request` items.
4. The size rule's engine part (done: `pane.size.claim` and `pane.size.release`, `sizedBy` on the
   pane, the restore when the person acts on the computer, when the device's last connection closes
   and when the engine starts).
5. The clients: the phone's conversation screen and the terminal/rendered switch, the chip on the
   computer, the input sequences in `x-clientPolicy`.
