# Contract 29 · Messages to a terminal harness

Status: PROPOSED. A terminal harness can already send (`agent.message` with the pane's binding,
contract 08) and is listed by name (contract 05). No terminal pane receives, and nothing connects a
harness. Decision: ADR 0165 and its section "What replaced slices 3 and 4". Systems: macOS,
Windows, Linux. Built on contract 04 R17 (the attributed message, its header and the reduced text),
contract 05 (which harness a terminal pane runs), contract 08 (roles and the pane binding) and
contract 28 with ADR 0194 (the harness's hooks, its record, and the engine typing the phone's
message).

**The gate for typing an agent's message is defined here, in R11 to R13, and nowhere else.**
Contract 28 section 5 keeps the rules of the phone's message and points here for an agent's.

Three things this contract builds on are in open pull requests when it is written: the engine typing
a person's message in two checked writes (contract 28, section 5, pull request 534), the engine
reading the rows a pane's screen shows (pull request 545) and the engine following the record of a
harness that keeps it in a server (pull request 520).

The new methods, fields, event and limits are written in words or as field lists. Each lands in
`contracts/protocol.json` with the pull request that implements it, additively (ADR 0161), and from
then on the schema decides when this file and it differ. The limits are `x-limits`, and an engine
that receives offers the capability `terminal-messages`.

## 1. What the contract promises

**R1.** An agent in any pane (an agent pane, a harness in a terminal pane, the workspace's chief)
sends a message by name to a harness that runs in a terminal pane, with the same `agent.message`
method and `message_agent` tool as to an agent pane.

**R2.** A message is stored before its sender is answered. While the sender's pane exists, it is
told by a note when the message still waits after a minute, needs the person, or ended expired,
dismissed or closed. The status call answers for as long as the row is kept, also when nothing
could confirm the message.

**R3.** The engine types a message and its Enter only when it can tell that the harness waits at
its input prompt with nothing of the person's in the line. When it cannot tell, the message waits
or is held for the person. Nothing is typed blind, and nothing is typed over a draft the engine can
know of; section 14 says what it cannot.

## 2. Words

- The **recipient** is a terminal pane whose foreground program is a known harness (contract 05,
  "The harness a terminal pane runs"): Claude Code, Codex, OpenCode, Cursor Agent or Antigravity.
  Gemini CLI has a rendered view (contract 28) and is not a recipient.
- **Started by Soyeht** means the engine started the harness as the pane's own process
  (`pane.create` with a harness). When that harness exits, the pane's process ends, so no shell is
  left behind it to receive a paste.
- **Started by hand** means the person ran it in a pane's shell.
- A **connected** harness is one whose user-level configuration Soyeht wrote with the person's
  consent (section 6).
- A **turn hook** is a hook of the harness, given for that launch or written by the connection,
  that says a turn ended. A **prompt hook** says a prompt was sent. A process that was given
  neither has no turn hooks, whatever the same harness has on another system.
- The **record** is the harness's own record of the conversation, as the rendered view reads it.
- The **screen witness** is the engine's look at what the pane's screen shows (section 5).
- **`drafted`** is one bit per pane process: something was put into the input line that no prompt
  is known to have taken (R13).

## 3. Sending

**R4. Recipient and name.** A terminal pane that runs a shell or any other program is not a
recipient: a name or an id that reaches one answers `not_found` with the reason. A web pane is
refused as before. A name resolves as contract 04 R17 says, with terminal harnesses and agent
panes as candidates alike: the one pane of that name in the sender's own workspace, else the one in
all workspaces, and several are `invalid_params` that lists them. A reply (`inReplyTo`) goes to the
pane that wrote the message it answers, also when the replying pane is a terminal pane.

**R5. Limits on who sends what.** The rate of `agentMessagesPerWindow` (6) messages in
`agentMessageWindowSec` (60) per sender and recipient applies unchanged. A terminal recipient has
no full-access rule: the engine does not look for the harness's mode. The refusal into an agent
pane in full access (contract 04 R17) is unchanged.

**R6. The text.** The engine reduces the body and the names once, as for an agent pane, and builds
the header with the same function: `[sender → recipient · m:ID]`, a newline, then the body. The
names are the panes' names, with no workspace suffix. A line of the body shaped like a header gets
a space in front, and the tool instructions say that only the first line is the header. The message
id differs from every row of the inbox's table, not only the recipient's, and grows to 5
characters when 4 are crowded. A recipient with no connected `soyeht-mcp` gets one more line under
the header, `(reply: soyeht message NAME "...")`, with the sender's name; the engine makes sure
that command resolves inside a pane.

**R7. One input.** A message to a terminal harness is at most one terminal input: the header, the
reply line, the body, the paste markers and the Enter fit `terminalInputChunkBytes` (16384),
counted in UTF-8 bytes of the reduced text. A longer one is `invalid_params` with the limit in words
and nothing is stored; an agent told that writes a file and sends its path. The check counts the
longest header the message can get (R22), so an accepted message always fits. This cap is a
provisional choice for the owner (section 17).

**R8. Bound.** The inbox holds at most `terminalMessagesPending` (50) open messages for one
recipient, of which one sender holds at most `terminalMessagesPerSender` (10). **Open** is
`queued`, `typing`, `typed`, `handing` and `needs_you` (section 8). The next one is refused with
`pane_busy` and the count. The engine's own notes (R24) count toward neither.

**R9. Sending from a terminal harness.** A harness started from Soyeht's new-pane form gets the
Soyeht MCP server for that launch only, with no file of the person's edited, under the same server
name as in an agent pane: `--mcp-config` for Claude Code, and for Codex the `-c mcp_servers...`
overrides with `env_vars` naming the pane binding, which its server environment would otherwise
lack. The auto-mode environment entry of ADR 0165 goes into the same per-launch settings. A
connected harness started by hand has the entry the connection wrote. The others send with
`soyeht message` from their shell tool, which holds the binding. That way is promised for a harness
only once it is seen to work under the harness's **default** sandbox. Codex's default sandbox, and
Claude Code's when the person turns it on, refuse the engine's socket to a command (contract 28,
section 7), so those two send by their MCP server. The binding also grants the message status (W2),
for the pane's own messages.

**R10. Listing and tools.** `agent.list` says of each terminal harness whether it can receive, and
the reason when it cannot by itself. The tool descriptions say that queued is not delivered and
delivered is not read.

## 4. When the engine types

**R11. The gate.** A message is typed only when all of the following hold. The engine checks them
under the Core lock before the paste. Before the Enter it checks 1, 2 and 4 again, and that nothing
was told of the harness or put into the pane since the first check other than this message's own
paste.

1. The pane runs that harness: Soyeht started it and the pane still runs that process, or it is a
   connected harness started by hand whose written hooks have spoken since it came to the front (an
   engine restart forgets that they did). In both, the newest read of the pane's foreground program says that harness. Accepting and
   typing a message read the foreground anew, off the lock, when the last read is older than a
   second, and delivery does not need a connected app.
2. The harness is past the screens of its start and waits at its input prompt, and no question is
   held (contract 28, sections 5 and 7). Section 5 says what tells the engine so.
3. `drafted` is false. When the harness table holds an empty-prompt shape that applies to the
   release this process runs, the screen witness also matched in a look made for this attempt,
   after the newest input and the newest hook, with nothing told or typed since.
4. The harness table says that its prompt takes a bracketed paste (`soyeht-transcript`).

Condition 1 does not ask that the harness's question dialog is known to the engine. A harness with
turn hooks and no question hook is typed into only with the witness of condition 3; with no shape
for its release it is held (R18).

**R12. Two writes.** The engine writes the whole message as one bracketed paste with no Enter,
checks again as R11 says, and only then writes the Enter, both in one input turn of the pane, so no
other input's bytes go between them. When the second check fails, no Enter is written: the text
stays in the input line and the message is `needs_you`. A message is never typed unframed, the
engine builds the bytes, and no write holds the Core lock (ADR 0079). In a shell pane (a harness
started by hand) each of the two writes is made only if the supervisor finds, at the instant of the
write, that harness still in front (the guarded input of ADR 0165), so that no paste or Enter
reaches the shell; a supervisor without that guard types nothing into such a pane.

**R13. `drafted`.**

- Set by any input to the pane that is not a report the terminal sends by itself or a passive
  pointer (the classification of contract 28, section 5), whoever sends it, the engine's own paste
  included. No key is counted or interpreted.
- Cleared when the screen witness says the input line is empty, or by a start after which the
  harness waits at its prompt. A prompt hook clears it only when the newest input to the pane ended
  with the submit bytes (`renderedInput` `submit`) and none came after; otherwise the hook leaves it
  set and the engine looks (R16). No other byte is read.
- Not set by the first input after a question is told (`pane.view.answer` included): the dialog
  takes it.
- **Never cleared by the end of a turn**: what the person typed while the harness worked is still
  in the line when the turn ends.
- For a process that was already running when the engine started, it counts as set until one of
  the above clears it.

The hook command says which of its `settled` calls of `pane.view.ask` is a prompt sent, as an
additive field. `drafted` is one bit of the engine, and the phone's typed message honours it too.

## 5. How the engine knows the harness waits

**R14. Turn hooks.** For a process with turn hooks, the facts are those of contract 28, section 5:
a turn's end or a ready start says it waits; a question, a tool run, a prompt sent or any input
says it may not. The facts of a harness started by hand end when the foreground shows anything
else.

**R15. The screen witness.** The harness table holds, per harness, the shape of its **empty main
input line** and the marks of a **turn at work**, as data beside the dialog shapes of pull request
545. The look reads the rows the screen shows, under the same byte and time bounds, and it drops
the cells drawn as a placeholder, so it needs the cells' attributes and not only their text. A
shape names the releases it was verified on. For a harness whose turn hooks have spoken it also
applies to later releases of the same major version; for a harness without turn hooks it applies to
the named releases only. A program whose path carries no version matches no shape. A screen it does
not match, or one it could not read in its bounds, is not an empty prompt. A dialog, a menu, a
history search, an editor mode that does not insert, a trust screen, a turn at work, an external
editor, a shell and a row a tool printed to look like a prompt are never a match.

**R16. Re-arm (turn hooks).** After an engine restart, an interrupt, a command that ran no turn, or
a draft typed and deleted, no hook says the harness waits. While a message waits for the pane and
the harness is not known to wait or `drafted` is set, and no input came for `terminalQuietMs`
(2000), the engine looks once, and again only after the pane printed something new. A match sets
past its start, waiting and not `drafted`. **Before any hook of this process has spoken, R17
applies**: a harness whose hooks the person has not trusted is a harness with none.

**R17. No turn hooks.** A process with no turn hooks needs two witnesses: the newest item of its
record is a turn's end, read anew off the lock before typing (or its session is new and holds
nothing), and the screen shows the empty prompt with no mark of a turn at work. The record is read
only while a message waits, so the engine does not keep a harness's background service alive for
this (contract 28, section 3).

**R18. Held.** A harness the engine cannot type into safely, and that has no hand-over of section 7,
still receives. That is one with no verified shape for its release where R11 or R17 asks one, one
whose prompt was not seen to take a bracketed paste, and one **started by hand** with no written
hooks that have spoken: not connected, or connected with no hooks. The message is accepted, stored and shown on the pane, and the
person presses **Paste**, which writes the same bracketed paste with **no Enter**. Paste is refused
while a question is held, or when the foreground, read anew, does not show a harness; in a shell
pane it is written by the guarded write of R12 where the supervisor has it. The person may also press Paste or Dismiss on an open message of any terminal harness in the states R21
allows, and Dismiss all the messages of one sender at once. Only the person's own client and a
paired device may do either (the phone shows no strip at launch), and a repeat of the same request
pastes once.

## 6. Connect once

This is the consent of ADR 0165 (decision 5 and slice 7). It is what makes a harness the person
starts by hand bound, able to send and able to receive. A pane of the new-pane form keeps the
per-launch way (R9) and needs no connection.

**C1. One consent.** At install, or the first time Soyeht offers it, Soyeht looks for the installed
harnesses and shows one screen: each harness found (name, version, where), the exact files its
connection writes with the change to each, and one switch per harness. Nothing is written before
the person agrees. The consent is asked **once per harness, not per launch**, and it covers the
approval a harness asks for before it runs the server. A harness installed later is offered once.
Preferences keeps the list, to connect or disconnect.

**C2. What is written.** For Claude Code and Codex, one MCP server entry for `soyeht-mcp` (absolute
path, `--data-dir` for the profile, the server name of an agent pane; Codex's names `env_vars`) and
the hooks that run `soyeht __session-hook` for the session, a question, a prompt sent and a turn's
end, as a launch gives them; Claude Code also gets the auto-mode environment entry. Codex's hooks
are written on macOS and Linux only, until its hook line is proven on Windows. Cursor Agent gets the
MCP entry and its approval. **OpenCode gets no MCP entry**: its background service starts the
server, which would speak for whichever pane started the service (the spike); it sends with
`soyeht message`. Antigravity is not offered until its files are proven.

| Harness | Files, under the person's home (`%USERPROFILE%` on Windows) |
| --- | --- |
| Claude Code | `~/.claude.json` (server), `~/.claude/settings.json` (hooks, auto-mode entry) |
| Codex | `~/.codex/config.toml` (server), `~/.codex/hooks.json` (hooks), or those of `CODEX_HOME` |
| Cursor Agent | `~/.cursor/mcp.json`, and the file its own approval command writes |

The screen shows the real paths, which are pinned per harness version before it is offered. A
harness inside WSL is not connected.

**C3. How.** Each file is written atomically, keeping everything else in it, and a file that does
not parse is not written. The engine records, per harness, each file and the exact entry it added.
It never reads for change, edits or removes an entry, a file or an identifier of the older app
(`scripts/legacy_guard.py` names them). A server name already taken by the person or by another
profile is shown, and nothing is written over it.

**C4. Removal.** Disconnect removes what was recorded and nothing else; an entry the person edited
is shown and asked about. `soyeht uninstall` disconnects every connected harness first, with no
engine running, and **leaves nothing**: an edited entry that still runs a Soyeht program is removed
too, a file that Soyeht created and holds nothing else is deleted, and a file it cannot rewrite
makes the command fail and name it. `soyeht service uninstall` does not disconnect.

**C5. Quiet outside Soyeht.** A written hook runs the `soyeht` program, which exits 0 and prints
nothing when the environment holds no pane binding, when no engine answers within 1.5 s, and when
the program is gone (the written command survives that). Outside a terminal pane the server gives
no tools. So in an agent pane or a plain terminal nothing changes. A pane of the new-pane form in a
connected harness is told twice; a repeated fact changes nothing, and a message is taken once.

**C6. A connected harness started by hand** in a terminal pane is bound by the pane binding and its
session hook. Claude Code and Codex then send and receive: typed under the gate (R11, R12) and, for
Claude Code, handed over at a turn's end (section 7); before their hooks spoke they are held. Cursor
Agent sends and is held. OpenCode sends with `soyeht message` and is held.

**C7. Wire and clients.** Two methods of the harness family: **list the connections**, answering
`{harness, name, version?, connectable, connected, edited, files: [{path, change}]}` for each, and
**set one**, `{harness, connected, idempotencyKey}`, answering that item. The person's own client
sets; a paired device only reads; anything else is `forbidden_role`. The command line has
`soyeht harness connect`, `disconnect` and `status`. The consent screen is on the Mac and on the app
for Windows and Linux, and that it was offered is a setting. Consent is not a security boundary: a
program of the same user can write these files itself. It is there so that nothing is written
behind the person's back, and so that they see and can undo what is.

## 7. Delivery at a turn's end with no typing

This is Claude Code's channel of ADR 0165 (decision 3 and slice 6), for a Claude Code given the
hooks, by a launch or by the connection. It does not touch the input line, so a message arrives
while the person holds a draft.

**T1.** When a turn ends, the hook takes the oldest queued message of its pane and gives it to the
harness as the reason to continue. It takes before it tells the end, so the engine does not type at
an end the hand-over uses. When the person sends a prompt, the hook gives the message as added
context. The text is the header and body of R6. Nothing is typed.

**T2.** Two calls of the pane's own binding, and of no other connection. **Take**:
`{at, continuation}`, where `at` is a turn's end or a prompt sent, answering `{messageId, text}`
or nothing. It takes one message, only when none of the pane is in flight, and makes it `handing`
with a lease of `terminalLeaseSec` (10). **Acknowledge**: `{messageId}`, answering
`{messageId, state}`; the message is `delivered`. No acknowledgement in the lease is `needs_you`. A
message taken one way is never also typed.

**T3.** A turn that is itself the continuation of a turn this hook continued (`stop_hook_active`)
takes nothing, so a message never starts a chain of its own.

**T4.** After a message is handed over at a turn's end, the harness does not count as waiting until
an end told as that continuation, or an end after a later prompt.

**T5. Receiving check.** Before a paste into such a harness the engine records the digest of the
exact bytes with the attempt. The prompt hook compares: a prompt whose first line is the header of
the message just typed and whose text is not the message is blocked before the model sees it and
reported. A blocked prompt is no evidence under R22: the message is not delivered, and is typed
again within the same attempts. A prompt that does not begin with that header is never blocked:
it may hold the person's own words.

**T6.** The hook obeys C5. These behaviours are the harness's own, seen for a version, and the end
to end test pins them.

## 8. The inbox

**R19. Where.** One table in `soyeht-store` (`terminal_messages`: message id, recipient pane,
sender, the send's idempotency key, reduced text, time of acceptance, time of the last change,
state, attempts, input key) and one module of the engine. The prompt queue of agent panes is not
touched.

**R20. Order.** One queue per recipient, in the order the engine accepted the messages under the
Core lock, whoever sent them. One message is in flight per recipient, and the next is typed when
the harness waits again, so two senders take turns by arrival, one per turn of the recipient. The
engine does not poll: it tries at a turn-end hook, a prompt hook, a take or a bind, and for the
screen witness on the existing tick, at most one look a tick, while a message waits.

**R21. States.**

| State | Meaning |
| --- | --- |
| `queued` | Stored, not typed. A held message stays here. |
| `typing` | The attempt is recorded with its input's intent, in one commit (ADR 0117), and is being written. |
| `typed` | The Enter was written. |
| `handing` | A hook took it and has not acknowledged it (section 7). |
| `delivered` | The harness's prompt hook reported this message's header as its first line, its record holds a `user_message` that begins with it, or the hook that took it acknowledged it. |
| `unconfirmed` | The Enter was written and this harness has nothing that can confirm. |
| `needs_you` | The engine will not type it again: the Enter was withheld or its outcome is not known (so the text may be in the input line), only part of the paste went in, or the attempts ran out. |
| `pasted` | The person pressed Paste. |
| `expired` | Not delivered `terminalMessageTtlSec` (86400, 24 hours) after acceptance. |
| `dismissed` | The person pressed Dismiss. |
| `closed` | The pane closed, or the process the message waited for was replaced. |

`needs_you` here is a state of a message; contract 24 has a row state of the same name.

- `queued` → `typing` (the gate holds), `handing`, `pasted`, `needs_you` (a Paste that went in
  part), `dismissed`, `expired`, `closed`.
- `typing` → `queued` (the terminal took nothing), `typed`, `needs_you` (part pasted, Enter
  withheld, outcome unknown, engine restart), `closed`.
- `typed` → `delivered`; → `unconfirmed` at `terminalConfirmMs` (8000) where neither a hook nor a
  record can confirm; → `typing` again (R22); → `needs_you` when the attempts ran out, or when it
  is neither confirmed nor typed again `terminalTypedHoldSec` (60) after its Enter (reason: it may
  be in the input line); → `closed`.
- `handing` → `delivered`, `needs_you` (the lease ran out), `closed`.
- `needs_you` → `delivered` (the header is reported later), `pasted`, `dismissed`, `expired`,
  `closed`.
- `pasted` → `delivered`, `dismissed`, `expired`, `closed`.
- `delivered`, `unconfirmed`, `expired`, `dismissed` and `closed` are final. A later report of the
  header still makes `unconfirmed` and `expired` `delivered` while the row is kept.
- Paste is taken in `queued` and `needs_you`; Dismiss in `queued`, `needs_you` and `pasted`;
  elsewhere `stale_reference`.
- Only `typing`, `typed` and `handing` hold the queue.

An attempt of which the terminal took nothing, and one refused because the harness is busy, leave
the message `queued`. In a shell, the harness's exit does not end the pane's process: its messages
stay until Paste, Dismiss or expiry, and are never typed into the shell. A row is kept for
`terminalMessageTtlSec` after its last change of state, so its status can be asked and a reply to
it resolves.

**R22. Confirmation and retry.** The evidence is the header and only the header: the first line of
the prompt the hook saw, when it is a header (begins with `[`, bounded in length), or the start of a
`user_message` of the record. An id never confirms another message. A message whose header appears
anywhere in a later prompt or `user_message` is not typed again; only a first-line match makes it
`delivered`. The one exception is a prompt that T5 blocked. A `typed` message with no confirmation after `terminalConfirmMs` (8000) is typed again
when the gate holds again and the record, where there is one, read anew off the lock for this
retry, does not hold it, with `· repeat` in the header
(`[sender → recipient · m:ID · repeat]`), at most `terminalMessageAttempts` (3) in all. A hook can
confirm only once a hook of that process has spoken. A rare visible repeat is accepted over a
silent loss.

**Engine restart.** Rows survive. `queued` stays queued and waits for a hook or the screen witness.
`typing` with no recorded outcome becomes `needs_you`: it is never typed again by itself. `typed`
keeps its attempts and follows the same transitions, and `handing` becomes `needs_you` when its
lease has run out.

## 9. The wire

**W1. The send.** For a terminal recipient `agent.message` answers at once with `promptId` (the id
of the inbox row), `queued: true`, `messageId` (`m:XXXX`), `delivery` and `reason`. `delivery` is
an open string, absent for an agent recipient: `typing_now` (nothing known blocks), `waiting` or
`held`. `reason` is an open string: for `waiting` one of `busy`, `draft`, `question`, `starting` or
`behind` (an earlier message is ahead), or `turn_end` (only the hand-over of section 7 can take it
now); for `held` one of `by_hand`, `unverified` (no shape or no
proof for its release or system) or `no_paste`. A repeat by the same sender with the same
`idempotencyKey` answers the first result and stores nothing.

**W2. Status.** One method: `{messageId}`, accepting `m:F8C1` or `F8C1`. The sending pane's binding
or agent, or the person, may call it. It answers
`{messageId, promptId, recipient, state, delivery?, reason?, attempts, acceptedAt, changedAt, confirmable}`,
`recipient` being an `AgentMessageSource`. A row that is not the caller's, or is gone, is
`not_found`. The tool is `message_status` and the command `soyeht message status ID`.

**W3. Open messages.** `Pane` gets a list of at most `terminalMessagesPending` items, the open ones
before the `pasted`, each oldest first:
`{messageId, promptId, source, state, reason?, preview, acceptedAt, attempts}`, `source` being an
`AgentMessageSource` and `preview` the first `terminalMessagePreviewChars` (160) characters. One
event of the pane family carries `{paneId, message}` with the same item on every change of state,
final ones included; after a final one the item leaves the snapshot. The event is not stored: a
client that connects reads the snapshot.

**W4. Paste and Dismiss.** Two methods for the person's client and a paired device; anything else
is `forbidden_role`. Paste is `{paneId, messageId, idempotencyKey}` and answers
`{messageId, state, acceptedBytes, complete}`; a partial paste is `needs_you`. Dismiss is
`{paneId, idempotencyKey}` with either `messageId` or the sender's `sourcePaneId`, and answers
`{messageIds}`, the ones it ended. Refusals: `harness_busy` while a question is held,
`terminal_only` when the foreground is not a harness, `stale_reference` for a state that does not
take it.

**W5. Listing.** `AgentMessageSource` gets `canReceive` (boolean) and `reason` (open string, the
values of W1).

## 10. What the sender sees

**R23.** The answer of W1, and later the status of W2.

**R24. Notes.** One note per message at its first of `needs_you`, `expired`, `dismissed` and
`closed`; `unconfirmed` and `pasted` send none, the status says them. One more, once, when a
message is still `queued` `terminalEscalateSec` (60) after acceptance, with the reason. A note is
the engine's words with the recipient's name, the id and the reason ("m:F8C1 to NAME was not
delivered: the pane closed"), never the body. To an agent pane it is a prompt of the origin
automatic; to a terminal sender it is a message of its inbox under the header
`[Soyeht → NAME · m:ID]` with an id of its own. A note counts for neither the rate nor the bound,
and no note is written about a note.

## 11. What the person sees

**R25.** A strip on the recipient pane, only while a message waits, needs the person, or was pasted
and nothing has confirmed it: the sender, the preview, the reason, **Paste** and **Dismiss** where
R21 takes them, and Dismiss all from that sender when it has several. On a `needs_you` it says that the text may already be in the input line. It is flat, in
palette roles and shared tokens, and follows the snapshot and event of W3, so a client that
connects again shows it. A pane with a held or `needs_you` message counts in the needs-you list and
badge of contract 24. A delivered message is simply in the terminal (and a `user_message` in the
rendered view).

**R26.** At launch the strip is on the Mac and on the app for Windows and Linux. The phone and the
iPad show delivered messages in the conversation and nothing for waiting ones (a provisional choice
for the owner, section 17).

## 12. Per harness and per system at launch

This is what the contract aims at. A row is "automatic" only once its facts are seen on the real
program; until then it is held.

| Harness | Turn hooks | Prompt hook | How "waits" is known | Receives | Confirmed by | Sends | Verified by |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Claude Code | launch or connection, all three systems | yes | hooks, ready start, and the witness | typed, and handed over at a turn's end | the hand-over's acknowledgement, the prompt hook or the record | MCP server | a test VM with a stand-in model, all three systems |
| Codex | launch or connection, macOS and Linux, after the person trusts them once | yes, where hooks run | hooks and the witness; before a hook spoke, R17 | typed on macOS and Linux; **held on Windows** until the hook line is proven there | the prompt hook or the record | MCP server | a test VM with a stand-in model, macOS and Linux |
| OpenCode | none | no | record and witness | typed once its prompt shape is captured and its paste fact entered; held when started by hand | the record | `soyeht message` from its shell tool | a test VM in a scratch home |
| Cursor Agent | a launch could give them (read, never run) | not proven | not proven | held until captured | nothing proven | MCP server of the connection, not proven; else the reply line | a signed-in session on a test VM |
| Antigravity | none | no | record and witness; no interactive session seen | held until captured | the record, not proven | the reply line, under its default sandbox if seen | a signed-in session on a test VM |

On Windows the harnesses whose hook is one command line get none, so they have neither turn hooks
nor, for those bound by a hook, a record to read: the screen witness alone types nothing for them
(R17 asks for both), and they are held.

On Windows a bracketed paste passes through ConPTY to a program that reads VT input (the spike,
section 6, Windows 11 24H2), but non-ASCII characters pasted into the one harness measured there
arrived as other characters, the header's `→` and `·` among what that concerns. So automatic
delivery **by typing** on Windows is held until the header is seen to arrive there as it was
written. Until then a message there is `held` with the reason `unverified`, except for a Claude Code
with its hooks, which is `waiting` with the reason `turn_end` and takes it by the hand-over, so an
idle one receives only when the person next sends it a prompt. An older Windows console host is not
measured.

## 13. Security

1. Any pane may send to any pane, and the only limits are the rate (`agentMessagesPerWindow` in
   `agentMessageWindowSec`) and the inbox's bound with each sender's share.
2. A message is text another agent wrote, it reaches the harness as a prompt, and the harness's own
   approval prompts are the protection, as for anything the person pastes.
3. The engine types no message while a question is held, and only the person's own clients can
   answer a question, paste or dismiss a waiting message, or connect a harness.
4. The engine builds the bytes itself: reduced text, reduced names, a bracketed paste that begins
   with `[`.
5. There are no roles, round limits, loop caps or presets.

## 14. What the engine cannot see

These stay open, and the gate does not claim more:

- a dialog drawn before its hook reaches the engine gets the Enter if it appears between the second
  check and the Enter (contract 28, section 5);
- a turn that goes on after its end was told, and a screen no hook reports that opens by itself at
  the prompt, are typed into;
- for a release with no shape: a prompt held back by the harness while the person ended a later
  line with Enter that did not submit (a line continuation, a menu choice) is counted as sent;
- any program of a pane holds its binding, so it can take and acknowledge that pane's messages
  (contract 08, the same limit as for sending);
- in a pane whose harness Soyeht started, the foreground program is read, not guarded at the
  instant of the write.

## 15. Acceptance

A1. An agent pane, a terminal harness and a chief each reach a terminal harness by name, across
workspaces; a name two panes carry lists them; a shell and a web pane are refused with the reason;
a terminal pane replies by `inReplyTo`; a recipient with permissions off is accepted.

A2. A message sent while the recipient works is not typed before its turn's end. Two senders arrive
in the order the engine accepted them, one per turn.

A3. Each condition of R11, failing alone, leaves nothing typed. A draft typed while the harness
worked holds the message after the turn's end. The person queues a prompt while the harness works,
then types a draft: with a shape and without one, the message is not submitted with the draft, after
the queued prompt's hook and after its turn's end. Input between the paste and the Enter withholds
the Enter. The answer to a question sets no draft.

A4. Every captured screen that is not an empty prompt (dialog, trust screen, menu, history search,
mode line, draft, collapsed paste, turn at work, external editor, shell, a printed prompt-like row,
narrow widths) is refused by the witness, and so is another major release, and for a harness
without hooks any release not named, and a path with no version.

A5. In a pane Soyeht started, after an engine restart, an interrupt, a command with no turn and a
draft typed and deleted, a waiting message is delivered with no new turn, and the engine does not
poll. Before a hook of the
process spoke, the screen alone types nothing; with no turn hooks each witness alone types nothing,
and the record is not read while nothing waits. An accept and a delivery with no app connected read
the foreground anew.

A6. A message of the largest size arrives byte-identical after reduction; one byte more is refused;
the eleventh open message of one sender, the 51st of a recipient and the seventh in a minute are
refused. A hostile body (escape, paste end marker, carriage return, direction controls, a
header-like line) arrives reduced, the header-like line behind a space; the reply line is there
when no server is connected; two ids never collide.

A7. A swallowed Enter ends retried with `repeat` or `needs_you`, never more than three attempts; a
duplicate id never confirms another message; confirmation by hook and by record each work; a
partial paste, an unconfirmable harness and a harness that exits in a shell give their states; no
message is typed into a shell.

A8. An engine restart in each state gives the state section 8 names; the row answers status and
resolves a reply after a final state; a message is stored before the answer (the engine killed just
after it).

A9. The send's result and the status have the shapes of W1 and W2; another pane cannot read a
status; `agent.list` carries the fields of W5.

A10. A held message is shown with its reason and counted in needs-you; Paste writes it once with no
Enter, is refused while a question is held or with no harness in front; a paired device may call
Paste and Dismiss and no agent, chief or binding may; Dismiss all ends one sender's messages; the
snapshot and event show it again after a reconnect, on both apps.

A11. Notes: one for the first of `needs_you`, `expired`, `dismissed` and `closed`, one at 60
seconds for a waiting message, never the body, none about a note, none counted.

A12. Sending works per harness from a new-pane form pane and from a connected hand-started one,
and the shell-tool way under the harness's default sandbox; a launch changes no file of the
person's.

A13. Connect: nothing is written before consent; the files written are the ones shown; a file that
does not parse and a taken name are left alone; the older app's entries are untouched; Disconnect
and `soyeht uninstall` leave each file as before the connection, an edited entry included; the
written hooks are quiet outside a pane and with the program removed; an agent pane of a connected
harness shows one server and no hook message.

A14. Turn's end: a message arrives with a draft in the line, which is unchanged; one per turn; a
continued turn takes nothing; nothing is typed while the continuation runs; a lease with no
acknowledgement is `needs_you`; a prompt that differs from the message typed is blocked and one
that does not begin with its header never is.

A15. End to end with real programs, on macOS, a Linux VM and a Windows VM, per the table of section
12. A harness that needs a sign-in is named and fails the run that claims it; it is never skipped.

## 16. What else changes with it

Each is amended in the same pull request as the code that makes it true:

| Document | What | Carried by the pull request that |
| --- | --- | --- |
| Contract 08 (the messaging methods) | a terminal pane is a candidate for a name and can receive; the new methods and their roles | makes a terminal pane a recipient, and each that adds a method |
| Contract 04 R17 | the name rule counts terminal harnesses | makes a terminal pane a recipient |
| Contract 05 | its list of harnesses gains Antigravity, which the engine already knows | makes a terminal pane a recipient |
| Contract 17 | a terminal harness is no longer only listed | makes a terminal pane a recipient |
| Contract 24 | a terminal pane with a held or `needs_you` message is listed and counted | adds the open messages to the wire |
| Contract 28, section 5 | points to R11 to R13 for an agent's message; a turn may go on by a hand-over | builds the gate, and builds the hand-over |
| Contract 13 and ADR 0118 | uninstall disconnects the harnesses | builds the connection |

## 17. Provisional choices, and what changes from ADR 0165

For the owner to confirm:

- A message is capped at **one terminal input** (about 16 KiB) at launch; ADR 0165 had 60000 bytes.
- The waiting-message strip is on the **Mac and the app for Windows and Linux** at launch, not on
  the phone.
- **Connect once** (section 6) and **delivery at a turn's end with no typing** (section 7) are at
  launch, as he decided on 2026-11-14. He may move these two after launch; a harness started by
  hand would then be held with Paste.
- Cursor Agent and Antigravity ship **held** if no signed-in session is available to capture them.

Changed from ADR 0165 besides:

- One sender holds at most 10 of the 50 open messages of a recipient, and a name in a header carries
  no workspace.
- The screen alone no longer decides: hooks, or the record with the screen. So a harness started by
  hand with no hooks (all but Claude Code and Codex) is held with Paste.
- Codex's hooks are written by the connection at launch (ADR 0165 had them after), OpenCode gets no
  MCP entry, and Antigravity is new.
- No terminal model, profiles of 1000 screens or echo check. The guarded write stays for shell
  panes only.
- The watchdog (attention mark and notification) is replaced by the needs-you count, and there is no
  waiting count on tool results.
- A message is not kept across a replaced process (a restart of the pane, a harness switch): it is
  `closed`. It is kept across an engine restart.
- **Deliver now** is called Paste.

## 18. After launch

Bodies up to `agentMessageBytes`, the strip on the phone and the iPad, several waiting messages in
one paste, and a channel with no typing for harnesses other than Claude Code.
