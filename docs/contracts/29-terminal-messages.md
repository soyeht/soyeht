# Contract 29 · Messages to a terminal harness

Status: PROPOSED. Sections 3 to 8 are not built. A terminal harness can already send
(`agent.message` with the pane's binding, contract 08) and is listed by name (contract 05), but no
terminal pane receives. Decision: ADR 0165 and its section "What replaced slices 3 and 4". Systems:
macOS, Windows, Linux. Built on contract 04 R17 (the attributed message, its header and the
reduced text), contract 05 (which harness a terminal pane runs), contract 08 (roles and the pane
binding) and contract 28 with ADR 0194 (the harness's hooks, its record, and the engine typing the
phone's message).

Three things this contract builds on are in open pull requests when it is written: the engine typing
a person's message in two checked writes (contract 28, section 5, pull request 534), the engine
reading the rows a pane's screen shows (pull request 545) and the engine following the record of a
harness that keeps it in a server (pull request 520).

The new methods, fields, event and limits are described in words. Each lands in
`contracts/protocol.json` with the pull request that implements it, additively (ADR 0161), and from
then on the schema decides when this file and it differ.

## 1. What the contract promises

**R1.** An agent in any pane (an agent pane, a harness in a terminal pane, the workspace's chief)
sends a message by name to a harness that runs in a terminal pane, with the same `agent.message`
method and `message_agent` tool as to an agent pane.

**R2.** A message is stored before its sender is answered. It ends delivered, or its sender is told
that it was not.

**R3.** The engine types a message and its Enter only when it can tell that the harness waits at
its input prompt with nothing of the person's in the line. When it cannot tell, the message waits
or is held for the person. Nothing is typed blind, and nothing is typed over a draft the engine
can know of; section 11 says what it cannot.

## 2. Words

- The **recipient** is a terminal pane whose foreground program is a known harness (contract 05,
  "The harness a terminal pane runs"): Claude Code, Codex, OpenCode, Cursor Agent or Antigravity.
- **Started by Soyeht** means the engine started the harness as the pane's own process
  (`pane.create` with a harness). When that harness exits, the pane's process ends, so no shell is
  left behind it to receive a paste.
- A **turn hook** is a hook of the harness, given for that launch, that says a turn ended. A
  **prompt hook** says a prompt was sent. A harness that was given neither by the launch has no
  turn hooks, whatever the same harness has on another system.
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

**R5. Limits on who sends what.** The limit of 6 messages a minute per sender and recipient applies
unchanged. A terminal recipient has no full-access rule: the engine does not look for the
harness's mode. The refusal into an agent pane in full access (contract 04 R17) is unchanged.

**R6. The text.** The engine reduces the body and the names once, as for an agent pane, and builds
the header with the same function: `[sender → recipient · m:ID]`, a newline, then the body. The
names are the panes' names, with no workspace suffix. The message id differs from that of every
message the inbox holds for the recipient. A recipient with no connected `soyeht-mcp` gets one more
line under the header, `(reply: soyeht message NAME "...")`, with the sender's name; the engine
makes sure that command resolves inside a pane.

**R7. One input.** A message to a terminal harness is at most one terminal input: the header, the
reply line, the body, the paste markers and the Enter fit `terminalInputChunkBytes` (16384 bytes).
A longer one is `invalid_params` with the limit in words and nothing is stored; an agent told that
writes a file and sends its path. The check counts the longest header the message can get (R22), so
an accepted message always fits. This cap is a provisional choice for the owner (section 13).

**R8. Bound.** The inbox holds at most `terminalMessagesPending` (50) open messages for one
recipient (the states `queued`, `typing`, `typed` and `needs_you` of section 6). The next one is
refused with `pane_busy` and the count.

**R9. Sending from a terminal harness.** A harness Soyeht starts gets the Soyeht MCP server for that
launch only, with no file of the person's edited, under the same server name as in an agent pane:
`--mcp-config` for Claude Code, and for Codex the `-c mcp_servers...` overrides with `env_vars`
naming the pane binding, which its server environment would otherwise lack. The auto-mode
environment entry of ADR 0165 goes into the same per-launch settings. The other harnesses send with
`soyeht message` from their shell tool, which holds the binding. The binding also grants the
message status of R23, for the pane's own messages.

**R10. Listing and tools.** `agent.list` says of each terminal harness whether it can receive, and
the reason when it has something to say ("held until the person pastes it"). The tool descriptions
say that queued is not delivered and delivered is not read.

## 4. When the engine types

**R11. The gate.** A message is typed only when all of the following hold. The engine checks them
under the Core lock before the paste, and again before the Enter.

1. Soyeht started the harness in this pane, the pane still runs that process, and the newest read of
   the pane's foreground program says that harness.
2. The harness is past the screens of its start and waits at its input prompt, and no question is
   held (contract 28, sections 5 and 7). Section 5 says what tells the engine so.
3. `drafted` is false.
4. The harness table says that its prompt takes a bracketed paste (`soyeht-transcript`).

Condition 1 does not ask that the harness's question dialog is known to the engine, which contract
28 asks of the phone's message: a harness with no question hook is protected by the screen witness.

**R12. Two writes.** The engine writes the whole message as one bracketed paste with no Enter,
checks the gate again, and only then writes the Enter, both in one input turn of the pane, so no
other input's bytes go between them. When anything was told of the harness or typed into the pane
between the two checks, no Enter is written: the text stays in the input line and the message is
`needs_you`. A message is never typed unframed, the engine builds the bytes, and no write holds the
Core lock (ADR 0079).

**R13. `drafted`.**

- Set by any input to the pane that is not a report the terminal sends by itself or a passive
  pointer (the classification of contract 28, section 5), whoever sends it, the engine's own paste
  included. No key is counted or interpreted.
- Cleared when the harness's prompt hook says a prompt was sent, when the screen witness says the
  input line is empty, or by a start after which the harness waits at its prompt.
- **Never cleared by the end of a turn**: what the person typed while the harness worked is still
  in the line when the turn ends.
- For a process that was already running when the engine started, it counts as set until one of
  the above clears it.

The hook command says which of its `settled` calls of `pane.view.ask` is a prompt sent, as an
additive field. The phone's typed message keeps its own rules (contract 28); if it comes to
honour `drafted` too, contract 28 changes in that pull request.

## 5. How the engine knows the harness waits

**R14. Turn hooks.** For a harness with turn hooks, the facts are those of contract 28, section 5:
a turn's end or a ready start says it waits; a question, a tool run, a prompt sent or any input
says it may not.

**R15. The screen witness.** The harness table holds, per harness, the shape of its **empty main
input line** and the marks of a **turn at work**, as data beside the dialog shapes of pull request
545. The look reads the rows the screen shows, under the same byte and time bounds, and it drops
the cells drawn as a placeholder, so it needs the cells' attributes and not only their text. A
shape names the releases it was verified on; for another release, or a program whose path carries
no version, it matches nothing. A screen it does not match, or one it could not read in its bounds,
is not an empty prompt. A dialog, a menu, a history search, an editor mode that does not insert, a
trust screen, a turn at work and a row a tool printed to look like a prompt are never a match.

**R16. Re-arm (turn hooks).** After an engine restart, an interrupt, a command that ran no turn, or
a draft typed and deleted, no hook says the harness waits. While a message waits for the pane and
the harness is not known to wait or `drafted` is set, and no input came for `terminalQuietMs`
(2000), the engine looks once, and again only after the pane printed something new. A match sets
past its start, waiting and not `drafted`.

**R17. No turn hooks.** A harness Soyeht started with no turn hooks needs two witnesses: the newest
item of its record is a turn's end, read anew off the lock before typing (or its session is new and
holds nothing), and the screen shows the empty prompt with no mark of a turn at work. The record is
read only while a message waits, so the engine does not keep a harness's background service alive
for this (contract 28, section 3).

**R18. Held.** A harness the engine cannot type into safely still receives. That is one with no
verified shape for its release and no turn hooks, one whose prompt was not seen to take a
bracketed paste, and one **the person started by hand in a shell**, which has none of Soyeht's
hooks (a provisional choice for the owner, section 13). The message is accepted, stored and shown
on the pane, and the person presses **Paste**, which writes the same bracketed paste with **no
Enter**. Paste is refused while a question is held, or when the newest read of the foreground does
not show a harness. The person may also press Paste or Dismiss on any open message of any terminal
harness. Only the person's own client and a paired device may do either, and a repeat of the same
request pastes once.

## 6. The inbox

**R19. Where.** One table in `soyeht-store` (`terminal_messages`: message id, recipient pane, sender,
reduced text, time of acceptance, state, attempts, input key) and one module of the engine. The
prompt queue of agent panes is not touched.

**R20. Order.** One queue per recipient, in the order the engine accepted the messages under the
Core lock, whoever sent them. One message is in flight per recipient, and the next is typed when
the harness waits again, so two senders take turns by arrival, one per turn of the recipient. The
engine does not poll: it tries at a turn-end hook, a prompt hook or a bind, and for the screen
witness on the existing tick while a message waits.

**R21. States.**

| State | Meaning |
| --- | --- |
| `queued` | Stored, not typed. A held message stays here. |
| `typing` | The attempt is recorded with its input's intent, in one commit (ADR 0117), and is being written. |
| `typed` | The Enter was written. |
| `delivered` | The harness's prompt hook reported this message's header, or its record holds a `user_message` that begins with it. |
| `needs_you` | The engine will not type it again: the Enter was withheld or its outcome is not known (so the text may be in the input line), only part of the paste went in, or the attempts ran out. |
| `pasted` | The person pressed Paste. It becomes `delivered` if the harness later reports the header. |
| `expired` | Not delivered `terminalMessageTtlSec` (86400, 24 hours) after acceptance. |
| `dismissed` | The person pressed Dismiss. |
| `closed` | The pane closed, or the process the message waited for was replaced. |

An attempt of which the terminal took nothing, and one refused because the harness is busy, leave
the message `queued`. In a shell, the harness's exit does not end the pane's process: its messages
stay until Paste, Dismiss or expiry, and are never typed. A message's row is kept until
`terminalMessageTtlSec` after acceptance whatever its state, so its status can be asked and a reply
to it resolves.

**R22. Confirmation and retry.** The evidence is the header and only the header: the first line of
the prompt the hook saw, when it is a header (begins with `[`, bounded in length), or the start of a
`user_message` of the record. An id never confirms another message. A `typed` message with no
confirmation after `terminalConfirmMs` (8000) is typed again when the gate holds again and the
record, where there is one, does not hold it, with `· repeat` in the header
(`[sender → recipient · m:ID · repeat]`), at most `terminalMessageAttempts` (3) in all; then it is
`needs_you`. A hook can confirm only once a hook of that process has spoken (a harness may be
waiting for the person to trust them). Where neither a hook nor a record can confirm, `typed` is
final and is reported as "typed, not confirmed". A rare visible repeat is accepted over a silent
loss.

**Engine restart.** Rows survive. `queued` stays queued and waits for a hook or the screen witness.
`typing` with no recorded outcome becomes `needs_you`: it is never typed again by itself, and both
sides are told. `typed` keeps its attempts and is confirmed or retried by the same rules.

## 7. What the sender sees

**R23.** `agent.message` answers at once with `promptId`, `queued: true`, `messageId` and a
delivery value: `queued`, `held` (the person must paste it) or `waiting`, with a reason (`busy`,
`draft`, `question`, `starting`; the list is open). The sender asks the state later with one method
for its own messages, the `message_status` tool or `soyeht message status ID`.

**R24.** Every end that is not `delivered` (`needs_you`, `pasted` or `typed` that nothing confirms,
`expired`, `dismissed`, `closed`) puts a short engine note in the sender's own queue ("m:F8C1 to
NAME was not delivered: the pane closed"): an agent pane's prompt queue with the origin automatic,
or a terminal sender's inbox. The note is the engine's words with the recipient's name, the id and
the reason, never the body, and a note that does not arrive gets no note of its own.

## 8. What the person sees

**R25.** A strip on the recipient pane, only while a message waits or needs the person: the sender,
the first `terminalMessagePreviewChars` (160) characters, the reason, **Paste** and **Dismiss**. It
is flat, in palette roles and shared tokens. The open messages are carried by the snapshot and an
event, so a client that connects again shows them. A delivered message is simply in the terminal
(and a `user_message` in the rendered view).

**R26.** At launch the strip is on the Mac and on the app for Windows and Linux. The phone and the
iPad show delivered messages in the conversation and nothing for waiting ones (a provisional choice
for the owner, section 13).

## 9. Per harness and per system at launch

This is what the contract aims at. A row is "automatic" only once its facts are seen on the real
program; until then it is held.

| Harness | How "waits" is known | Receives | Sends | Verified by |
| --- | --- | --- | --- | --- |
| Claude Code | hooks of the launch (an argument list, so on Windows too), ready start seen | automatic | MCP server of the launch | a test VM with a stand-in model, all three systems |
| Codex | hooks of the launch on macOS and Linux, after the person trusts them once; its first message after its first turn, or sooner by the screen witness | automatic on macOS and Linux; **held on Windows** until the hook line is proven there | MCP server of the launch with `env_vars` | a test VM with a stand-in model, macOS and Linux |
| OpenCode | no hooks: record and screen witness | automatic once its prompt shape is captured and its paste fact entered | `soyeht message` from its shell tool (its MCP server cannot know the pane) | a test VM in a scratch home |
| Cursor Agent | hooks of the launch could carry turns (read, never run) | held until captured, then automatic | the reply line; MCP not proven | a signed-in session on a test VM |
| Antigravity | no hooks: record and screen witness; no interactive session seen | held until captured | the reply line | a signed-in session on a test VM |

On Windows the harnesses whose hook is one command line start with none, so they have neither turn
hooks nor, for those bound by a hook, a record to read: the screen witness alone types nothing for
them (R17 asks for both), and they are held.

On Windows a bracketed paste passes through ConPTY to a program that reads VT input (the spike,
section 6, Windows 11 24H2). Open: non-ASCII characters pasted into the one harness measured there
arrived as other characters. It concerns the header's `→` and `·` and any accented text, and is
fixed or stated before Windows ships. An older Windows console host is not measured.

## 10. Security

1. Any pane may send to any pane, and the only limit is 6 messages a minute per sender and recipient.
2. A message is text another agent wrote, it reaches the harness as a prompt, and the harness's own
   approval prompts are the protection, as for anything the person pastes.
3. The engine types no message while a question is held, and only the person's own clients can
   answer a question, paste a waiting message or dismiss it.
4. The engine builds the bytes itself: reduced text, reduced names, a bracketed paste that begins
   with `[`.
5. There are no roles, round limits, loop caps or presets.

## 11. What the engine cannot see

These stay open, and the gate does not claim more:

- a dialog drawn before its hook reaches the engine gets the Enter if it appears between the second
  check and the Enter (contract 28, section 5);
- a turn that goes on after its end was told, and a screen no hook reports that opens by itself at
  the prompt, are typed into;
- what the person types between an Enter and the harness's prompt hook, or before a prompt the
  harness held back begins, is counted as sent, and a later message can submit it with its own
  Enter;
- the foreground program is read, not guarded at the instant of the write.

## 12. Acceptance

A1. An agent pane, a terminal harness and a chief each reach a terminal harness by name, across
workspaces; a name two panes carry lists them; a shell and a web pane are refused with the reason.

A2. A message sent while the recipient works is typed at its turn's end and not before. Two senders
arrive in the order the engine accepted them, one per turn.

A3. Each condition of R11, failing alone, leaves nothing typed. A draft typed while the harness
worked holds the message after the turn's end, and a prompt sent lets it go. Input between the
paste and the Enter withholds the Enter.

A4. Every captured screen that is not an empty prompt (dialog, trust screen, menu, history search,
mode line, draft, collapsed paste, turn at work, a printed prompt-like row, narrow widths) is
refused by the witness; after an engine restart, and after a draft typed and deleted, a waiting
message is delivered with no new turn.

A5. A message of the largest size arrives byte-identical; one byte more is refused; the 51st open
message and the seventh in a minute are refused.

A6. A swallowed Enter is retried once with `repeat`, never more than three attempts in all; a
duplicate id never confirms another message.

A7. An engine restart in each state gives the state section 6 names; a closed pane, expiry and
Dismiss each reach the sender as a note.

A8. A held message is shown with its reason, Paste writes it once with no Enter, and no agent, chief
or pane binding can call Paste or Dismiss.

A9. End to end with real programs, on macOS, a Linux VM and a Windows VM, per the table of section
9. A harness that needs a sign-in is named and fails the run that claims it; it is never skipped.

## 13. Provisional choices, for the owner to confirm

- A harness the person started by hand in a shell is **held, with a Paste button**, at launch.
  Automatic delivery is for a harness started from Soyeht's new-pane form, which the apps and the
  command line have to offer.
- A message is capped at **one terminal input** (about 16 KiB) at launch.
- The waiting-message strip is on the **Mac and the app for Windows and Linux** at launch, not on
  the phone.
- There is **no consent screen** that writes a harness's user-level configuration, and **no channel
  that hands a message to a harness's hook without typing**, at launch. ADR 0165 had both at launch.
- Cursor Agent and Antigravity ship **held** if no signed-in session is available to capture them.

## 14. After launch

The channel at a turn's end with no typing (it reaches a harness while the person holds a draft),
the one consent that connects a hand-started harness, bodies up to `agentMessageBytes`, the strip on
the phone and the iPad, and several waiting messages in one paste.
