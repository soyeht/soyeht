# Contract 29 · Messages to a terminal harness

Status: PROPOSED. A terminal harness can already send (`agent.message` with the pane's binding, contract 08),
is listed by name (contract 05) and is taken as a recipient. Revised on 2026-12-22: Soyeht writes nothing
into the person's harness configuration, and a harness started by hand tells its state by itself (section 6).
Decision: ADR 0165, its sections "What replaced slices 3 and 4" and "Nothing is written into the person's
files", ADR 0205, ADR 0211 and ADR 0223. Systems: macOS, Windows, Linux. Built on contract 04 R17 (the attributed
message, its header and the reduced text), contract 05 (which harness a terminal pane runs, and the state it
reports), contract 08 (roles and the pane binding) and contract 28 with ADR 0194 (the harness's hooks, its
record, and the engine typing the phone's message).

**The gate for typing an agent's message is defined here, in R11 to R13 and section 6, and nowhere else.**
Contract 28 section 5 keeps the rules of the phone's message and points here for an agent's.

**Built**, of what this contract needs: the engine reads the state a harness reports (contract 05, section 3.1) and
answers the harness that reports only after an answer (ADR 0211; not on Windows). It reads the version of a harness
installed with npm (contract 05, "The version") and the rows a pane's screen shows (contract 28, section 7), and it
follows the record of a harness that keeps it in a server (contract 28, section 3). The supervisor has the guarded
write (ADR 0205), and a harness that Soyeht starts has the message tools (R9). A sender that the shared server of a
harness runs is refused (H6, ADR 0223; not on Windows). The needs-you list of the Mac, and of the Windows and Linux
app, lists a terminal harness by the state it reports (contract 24, section 1.1). The engine stores a message for a
terminal pane before it answers the sender (R19), in the order of acceptance, with a bound for the pane and one for
each sender (contract 08), and keeps it across a restart. It types the message into a harness
that Soyeht started and whose turns and questions the hooks tell (R11, R12): at once when the harness waits, else at
the turn's end or when the screen shows the empty prompt again (R16), one message for each turn (R20). On macOS and
Linux it also types into a harness started by hand in a verified shell (`zsh` 5.9+ or `bash` 5.3+, H10) when H2
holds, with guarded writes (ADR 0205), the second foreground and screen check before Enter (H3), confirmation by a
`working` report to `unconfirmed` or `needs_you` (H4), the sender reasons of H5, the limit of one write (H9: a
longer text is refused with the limit in words before it is stored), and queued messages kept across
exits for a later run of the same harness (Claude Code, Codex, OpenCode and Antigravity have prompt shapes and
bracketed-paste proof).
The engine offers the capability `terminal-messages`: the snapshot's `Pane.terminalMessages` carries the open and the
pasted messages, `pane.message` tells every change, the person pastes or dismisses with `pane.message.paste` and
`pane.message.dismiss` (R18, W4), `agent.message.status` (`message_status` in `soyeht-mcp`, `soyeht message status ID`)
says what became of a message (W2), and a sender gets a note at `needs_you`, `expired`, `dismissed` and `closed`, and
when the message is still `queued` after `terminalEscalateSec` (R24). The Mac app and the Windows and Linux app show
the strip (R25).

Three points of the built part are simpler than the rules below. A message is `delivered` at the first prompt hook
after its Enter (or after `pane.message.paste` for a harness Soyeht started), without a comparison of the header
(R22): any other input before that Enter withholds it. With no such hook within 8 seconds it is `unconfirmed`; it is
not typed again (R22), and after an engine restart a `typed` one is `unconfirmed` too. The engine keeps no bit
`drafted` (R13): before each paste it looks whether the input line is empty, and never in the 2 seconds after an
input. A screen that did not change is looked at again after 30 seconds (R16).

Two points of a harness started by hand are looser than its rules. No list of releases is kept (R15): a release
that draws its input line in another way matches nothing, so its message waits. A shell started inside the pane's
shell is not seen (H10): between it and the paste stands only the guarded write, which a harness that ends in that
moment still passes.

OpenCode and Antigravity get no hooks from Soyeht, and on Windows neither does Codex (contract 28, section 5), so one
that Soyeht started there is typed into by the rules of a harness started by hand, H2 to H4, with what it reports of itself. Its
pane runs the harness and no shell, so H10 asks nothing of it. After an engine restart its message is held until it
reports again, at its next turn (R16). Antigravity on Windows is held: it was not measured there. A harness started by
hand on Windows is held, and the person pastes: no shell there was seen to keep a paste on its line (section 12.2).

A look replays the newest 256 KiB of the output. OpenCode draws again only what changed, so a turn that writes more
than that leaves its input line out of the look. A program draws all of its screen at a new size: when a look for a
waiting message does not find the input line at rest in such output, the engine gives the terminal one row less and, 100 ms later, its
row back, at most once for each 256 KiB. The pane's size does not change, and no client is told.

A message for a harness with no message tools carries the line that says how to answer (R6, H6), on macOS and Linux:
OpenCode and Antigravity, whoever started them, and Claude Code started by hand. On Windows only OpenCode's carries it.

**Not built:** the other Soyeht-started harnesses without turn hooks (R17), the
hand-over at a turn's end (section 7), the retry (R22), typing into a harness started by hand on
Windows and the check of H6 there for the others, and the rest of this contract.

The new methods, fields, event, limits, error codes and reason values are written in words or as field lists.
Each lands in `contracts/protocol.json` with the code that implements it, additively (ADR 0161;
`harness_busy` and `terminal_only` came with `pane.view.say`), and from then on the schema decides when this
file and it differ. The limits are `x-limits`, and an engine that receives offers the capability
`terminal-messages`.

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
- A **report** is what a harness writes into its own terminal to say its state (contract 05, section 3.1).
- A **turn hook** is a hook of the harness, given for that launch, that says a turn ended. A **prompt
  hook** says a prompt was sent. A process that was given neither has no turn hooks, whatever the same
  harness has on another system.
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
names are the panes' names, with no workspace suffix. A line of the body shaped like a header, or like the reply line
below, gets a space in front, and the tool instructions say that only the first line is the header. The message
id differs from every row of the inbox's table, not only the recipient's, and grows to 5
characters when 4 are crowded. A recipient with no connected `soyeht-mcp` gets one more line under
the header, `(reply: PROGRAM message m:ID '...')`, where that way was seen to work for the harness (R9, H6).
`PROGRAM` is the whole path of `soyeht`, with the `--data-dir` of this engine, so
the line needs nothing of what the pane's shell sets. On Windows it is written for PowerShell, which OpenCode runs its commands in. It names the message and no pane: the engine knows who sent it, and no
name has to be quoted for a shell. Where the way was not seen, and in a note of the engine's own, the line is left out.

**R7. One input.** A message to a terminal harness is at most one terminal input: the header, the
reply line, the body, the paste markers and the Enter fit `inputChunkBytes` of `x-clientPolicy` (16384),
counted in UTF-8 bytes of the reduced text. A longer one is `invalid_params` with the limit in words
and nothing is stored; an agent told that writes a file and sends its path. The check counts the
longest header the message can get (R22), so an accepted message always fits. This cap is a
choice of the project (section 17). A harness known only by its reports has a smaller one (H9).

**R8. Bound.** The inbox holds at most `terminalMessagesPending` (50) open messages for one
recipient, of which one sender holds at most `terminalMessagesPerSender` (10). **Open** is
`queued`, `typing`, `typed`, `handed` and `needs_you` (section 8). The next one is refused with
`pane_busy` and the count. The engine's own notes (R24) count toward neither.

**R9. Sending from a terminal harness.** A harness started from Soyeht's new-pane form gets the Soyeht MCP
server for that launch only, with no file of the person's edited, under the same server name as in an agent
pane (built; run on Linux): `--mcp-config` for Claude Code, and for Codex the `-c
mcp_servers...` overrides with `env_vars` naming the pane binding, which its server environment would
otherwise lack. Codex is also started without its shared server (`--no-daemon`), when the installed release is known to
have the option: from 0.156.0, by its path or its package; with no known release the option is left out, since an
earlier one would refuse to start (ADR 0223). The auto-mode environment entry of ADR 0165 goes into the same
per-launch settings. The others, and every harness started by hand (H6), can only send with `soyeht message` from
their shell tool, which holds the binding. That way is promised for a harness only once it is seen to work under the harness's
**default** sandbox. Codex's default sandbox, and Claude Code's when the person turns it on, refuse the
engine's socket to a command (contract 28, section 7), so those two send by their MCP server when Soyeht
started them. The binding also grants the message status (W2), for the pane's own messages.

**R10. Listing and tools.** `agent.list` says of each terminal harness whether it can receive, and
the reason when it cannot by itself. The tool descriptions say that queued is not delivered and
delivered is not read.

## 4. When the engine types

**R11. The gate.** A message is typed only when all of the following hold. The engine checks them
under the Core lock before the paste. Before the Enter it checks 1, 2 and 4 again, and that nothing
was told of the harness or put into the pane since the first check other than this message's own
paste.

1. The pane runs that harness: Soyeht started it and the pane still runs that process, or the person
   started it by hand and H2 holds. In both, the newest read of the pane's foreground program
   says that harness. Accepting and typing a message read the foreground anew, off the lock, when
   the last read is older than a second, and delivery does not need a connected app.
2. The harness is past the screens of its start and waits at its input prompt, and no question is
   held (contract 28, sections 5 and 7). Section 5 says what tells the engine so, and section 6 for one
   started by hand.
3. `drafted` is false. When the harness table holds an empty-prompt shape that applies to the
   release this process runs, the screen witness also matched in a look made for this attempt,
   after the newest input and the newest hook, with nothing told or typed since.
4. The harness table says that its prompt takes a bracketed paste (`soyeht-transcript`).

Condition 2 does not ask that the harness's question dialog is known to the engine. A harness with
turn hooks and no question hook is typed into only with the witness of condition 3; with no shape
for its release it is held (R18). For a harness started by hand, H2 and H3 say what these conditions
become, and the look is never left out.

**R12. Two writes.** The engine writes the whole message as one bracketed paste with no Enter, checks again as
R11 says, and only then writes the Enter, both in one input turn of the pane, so no other input's bytes go
between them. **The input turn is taken first, and "no input since the look" is checked inside it**, just
before the paste: a key that came between the check and the paste can open an editor, which the harness starts
in its own group and no guard refuses. When the second check fails, no Enter is written: the text stays in the
input line and the message is `needs_you`. A message is never typed unframed, the engine builds the bytes, and
no write holds the Core lock (ADR 0079). In a shell pane (a harness started by hand) each of the two writes
names the foreground process group it expects (on Windows, the process of the pane's job), and the supervisor
writes it only if that still holds at the instant of the write (ADR 0205); a supervisor without that guard
types nothing into such a pane. The guard makes the moment in which a shell could get the text small and does
not close it (section 14). The terminal may take a long paste in several writes, each guarded apart. After a
refusal the engine writes no more of the text and no Enter, closes a paste it left open by the rule of ADR
0205, and the message is `needs_you`. When the terminal had taken any of the text, the strip says that text
may be at the prompt, and to look before pressing Enter.

**R13. `drafted`.**

- Set by any input to the pane that is not a report the terminal sends by itself or a passive
  pointer (the classification of contract 28, section 5), whoever sends it, the engine's own paste
  included. No key is counted or interpreted.
- Cleared when the screen witness says the input line is empty, or by a start after which the
  harness waits at its prompt. A prompt hook clears it only when the newest input to the pane ended
  with the submit bytes (`renderedInput` `submit`) and none came after; otherwise the hook leaves it
  set and the engine looks (R16). No other byte is read. For a harness started by hand only the
  look clears it.
- Not set by the engine's answer to a harness that asks if its reports are read (ADR 0211).
- Not set by the first input after a question is told (`pane.view.answer` included): the dialog
  takes it.
- **Never cleared by the end of a turn**: what the person typed while the harness worked is still
  in the line when the turn ends.
- For a process that was already running when the engine started, it counts as set until one of
  the above clears it. So it does for a harness started by hand, until the first look.

The hook command says which of its `settled` calls of `pane.view.ask` is a prompt sent, as an
additive field. `drafted` is one bit of the engine, and the phone's typed message honours it too.

## 5. How the engine knows the harness waits

**R14. Turn hooks.** For a process Soyeht started with turn hooks, the facts are those of contract 28, section 5:
a turn's end or a ready start says it waits; a question, a tool run, a prompt sent or any input
says it may not. A harness started by hand has none; its facts are its reports (H1), and they end when
the foreground shows anything else.

**R15. The screen witness.** The harness table holds, per harness, the shape of its **empty main
input line** and the marks of a **turn at work**, as data beside the dialog shapes the engine
already reads. The look reads the rows the screen shows, under the bounds contract 28 sets for a look (section 7),
and it drops the cells drawn as a placeholder, so it needs the cells' attributes and not only their text. A shape names the
releases it was verified on. For a harness whose turn hooks have spoken it also applies to later releases of the
same major version; for a harness without turn hooks it applies to the named releases only. The release comes from
how the program is installed and never from running it: a versioned path, or, for an npm install, the
`package.json` in the folder where the harness's install layout ends (contract 05, "The version"; measured on Linux
only). A program with neither matches no shape. A screen it does not match, or one it could not read in its bounds, is not an empty prompt. A dialog, a menu, a history search, an editor mode that does not
insert, a trust screen, a turn at work, an external editor, a shell and a row a tool printed to look like a prompt
are never a match.

**R16. Re-arm (turn hooks).** After an engine restart, an interrupt, a command that ran no turn, or
a draft typed and deleted, no hook says the harness waits. While a message waits for the pane and
the harness is not known to wait or `drafted` is set, and no input came for `terminalQuietMs`
(2000), the engine looks once, and again only after the pane printed something new. A match sets
past its start, waiting and not `drafted`. **Before any hook of this process has spoken, R17
applies**: a harness whose hooks the person has not trusted is a harness with none. For a harness started by
hand the look is made by the same rule while a message waits and its newest report says it waits. After an
engine restart no report is known, one printed while the engine was away included (contract 05, section 3.1),
so its message is held until the harness reports again.

**R17. No turn hooks.** A process Soyeht started with no turn hooks needs two witnesses: the newest item of its
record is a turn's end, read anew off the lock before typing (or its session is new and holds
nothing), and the screen shows the empty prompt with no mark of a turn at work. The record is read
only while a message waits, so the engine does not keep a harness's background service alive for
this (contract 28, section 3). For one started by hand the newest report takes the place of the record (H2).

**R18. Held.** A harness the engine cannot type into safely, and that has no hand-over of section 7, still
receives. That is one with no verified shape for its release where R11 or R17 asks one, one whose prompt was
not seen to take a bracketed paste, and one **started by hand** with no live report (H5). The message is
accepted, stored and shown on the pane, and the person presses **Paste**, which writes the same bracketed
paste with **no Enter**. Paste is refused while a question is held, while the engine
types another one into the pane, or when the foreground, read anew, does not show a harness; in a shell pane it is written by the guarded write of R12 where the supervisor has it. The
person may also press Paste or Dismiss on an open message of any terminal harness in the states R21 allows,
and Dismiss all the messages of one sender at once. Only the person's own client and a paired device may do
either (the phone shows no strip at launch), and a repeat of the same request pastes once.

## 6. A harness started by hand

The person types the harness's name in a pane's shell. **Soyeht installs nothing for it and writes nothing
into the person's files.** An earlier text of this section connected a harness once, by writing hook entries
and a tool server into its user-level configuration after one consent. That is not built for the
launch: the owner read a description of a way that writes nothing into the person's files and said that it looks
more user friendly, and the harnesses were measured reporting their state with nothing installed. Its rules C1
to C13 are retired by this revision, and their numbers are not used again; the owner confirms or reverses it
(section 17, ADR 0165).

A harness opened from the new-pane form is not concerned: it gets its hooks and its tool server for that
launch only (R9), and stays the way with everything. This section says what a hand-started one can do
without them.

| | Opened from the new-pane form | Started by hand |
| --- | --- | --- |
| The engine knows when it waits | its hooks, and the screen | its own status reports, and the screen |
| Receives | typed, or handed at a turn's end | typed when H2 holds, else held for Paste |
| "Delivered" can be confirmed | yes (R22) | no (H4) |
| Sends | the message tools | `soyeht message` from its shell tool (H6) |
| Its question on the phone | shown; answered there where contract 28 offers answers | "needs you", and the terminal (H7) |
| Conversation view on the phone | yes | no, the raw terminal (H8) |

**H1. How its state is known.** By the reports the harness itself writes into its terminal, as contract 05,
section 3.1 reads them, and as ADR 0211 makes one harness start to write them. The **newest report** below is
the state those rules give for the process in front: tied to that process, and dropped when it leaves the
foreground. A report is one witness more and **never the only one**. In the measurement one program's report
came 0.9 s before the screen showed what it told.

**H2. When a message is typed.** These are the conditions of R11 for such a pane, and all must hold.

1. The foreground program is the harness the message was accepted for, by a read made for this attempt. A
   later run of the same harness in that pane counts, with reports of its own. While none runs, the message
   waits.
2. Its newest report is `idle` or `done`, no `blocked` report is live, and no question is held. `error`, no
   report at all, and a report read before the Enter of the last message typed there do not count.
3. No input reached the pane for `terminalQuietMs`, and a look made for this attempt, after the newest input
   and the newest report, matched the harness's empty input line with no mark of a turn at work (R15). The
   match clears `drafted`. Here a look is **always** needed: with no shape for this release the message is
   held.
4. The harness table says that its prompt takes a bracketed paste.
5. The supervisor has the guarded write of ADR 0205.
6. The shell behind the harness is one that keeps a paste on its line (H10).

Condition 1 also holds for a dead harness behind a person's own `node` wrapper that stays alive (contract 05, section
3.1). The launchers of npm end with the harness, so there is no rule for it. Then only the look at the screen can
withhold the message, and it may not (section 14).

**H3. Before the Enter** the engine reads the foreground anew and looks again. The same process must be in
front. No report since the first check may say anything but `idle` or `done` (one program answers the first
key at its prompt with `idle` in place of `done`, so that change alone is no reason to stop). No other input
may have come. The look must **match**, as in R15: it shows the harness's main input line, with no mark of a
turn at work. The shape is the one of the first look without the demand that the line is empty, since it now
holds this message; the form in which the harness draws a collapsed paste is part of that shape. A screen that
does not match, a dialog nobody knows included, withholds the Enter. When one of these fails, no Enter is
written and the message is `needs_you` (R12).

**H4. After the Enter.** Nothing tells the engine which prompt this harness took, so a message typed here is
never `delivered`. In the measurement each program reported `working` within 0.3 s of a prompt it took. So:

- a `working` report of that process within `terminalConfirmMs` after the Enter makes the message
  `unconfirmed`: a turn began, and nothing proves with which text;
- none in that time makes it `needs_you`, with the reason that it may still be in the input line. The first
  `working` report after that, with no input in between, makes it `unconfirmed`. The note to the sender (R24) says
  that it **may not have been** delivered;
- it is never typed again by itself. A repeat needs proof that the first did not land (R22), and there is none;
- a message the person pasted ends `unconfirmed` too, when the next turn begins after it, so the strip goes.

The status says `confirmable: false` for all of them.

The next message waits for a report that says the harness waits, told after this Enter. A turn may start and end
in one read of the output: each step of it counts.

**H5. Otherwise it is held** (R18), and the person presses Paste. A held message is still `queued`: when H2 comes
to hold, for instance at the first report, the engine types it. In the words of W1 the sender is told, by the
first row that applies:

| What the engine knows of the harness | `delivery` | `reason` |
| --- | --- | --- |
| the harness has left, and the shell or another program is in front | `waiting` | a new value, `not_running` |
| the supervisor has no guarded write | `held` | `by_hand` |
| no live report: it does not report, was not answered (ADR 0211), or the engine restarted | `held` | `by_hand` |
| its prompt was not seen to take a paste | `held` | `no_paste` |
| no shape of its input line for this release, no known release, or a system not measured yet | `held` | `unverified` |
| the shell behind it is not in the list of H10 | `held` | `unverified` |
| an earlier message is ahead | `waiting` | `behind` |
| `blocked` | `waiting` | `question` |
| `working`, or `error` | `waiting` | `busy` |
| `idle` or `done`, and input since that report | `waiting` | `draft` |
| `idle` or `done`, and no input since | `typing_now` | |

**One value is new.** None of the reasons of W1 is true of a message whose harness has left: `starting` says that a
harness is there and not past its start. The message waits for a later run of the same harness in that pane, until
it expires, and it is never shown as held for Paste, which would answer `terminal_only`: the strip then offers
only Dismiss. A **new** message to such a pane is `not_found` (R4). The other values keep the meanings they have.

**Paste is not refused by a `blocked` report alone**, which any program can print: the engine then looks, and
refuses Paste (`harness_busy`) when the screen shows a dialog the table knows, or cannot be read.

**A harness started through the person's own shell script gets no messages**, even while it runs: the engine sees the
script's shell and not the harness (contract 05, section 3.1; Linux only, 6 of 6). The pane is then no recipient: it
is not listed, a message to its name is `not_found` (R4), and there is nothing to paste. A script that ends in `exec`
and the harness's name is recognised as usual (6 of 6).

**H6. How it sends.** It has no message tools. The reply line under the header of a message it receives tells
it how (R6). It runs that with its own shell tool, under its own approval prompt. Seen on 2026-12-29: OpenCode 2.2.5
on Linux with a stand-in model, opened by Soyeht and started by hand beside it, each answer under its own pane's
name; Claude Code 2.1.354 on Linux with a stand-in model, started by hand, once the person said yes to the command; and
Antigravity 1.6.5 on macOS with a signed-in session, opened by Soyeht, whose answer reached a second one started by
hand. Antigravity's sandbox refuses the engine's socket, so it asks the person to run the command outside of it, once
for each command unless they allow more. The three programs are given the line on the other of the two systems before a
run there. On Windows (build 26300 on ARM) two OpenCode panes opened by Soyeht, with a stand-in model, asked and answered
each under its own name, through Windows PowerShell 5.1, which drops the double quotes inside a text and splits it there:
`soyeht message m:ID` joins the words again. No run has shown that the model of Claude Code or OpenCode chooses to follow it. Codex is not told
(below). It needs all of these:

- **the pane binding in the command's environment.** The engine gives it to every terminal pane, and the shell tool of
  Claude Code, Codex and OpenCode was seen to pass it on (macOS, Claude Code 2.1.325, Codex 0.169.0, OpenCode
  2.2.5). **In plain `codex` it is the binding of another pane.** The first `codex` starts a background
  server that keeps the environment of its own pane and runs the commands of every pane. A command in a second pane
  carried the first pane's binding, 23 of 23 runs, and after the first pane was closed the commands of the second and
  of a new third pane still carried the **closed** pane's, 23 of 23 each (Codex 0.179.0, Linux only). The server
  outlived every `codex`. With `codex --no-daemon` each command had its own pane's, 6 of 6. So Codex is not told to
  reply this way, and **a binding found in the environment of a command that plain `codex` runs does not say who is
  speaking**: it is refused where the engine can read the sender's parents (below). What does tell the pane of such a
  Codex is its own report, written into that pane's terminal by the `codex` that runs there: 368 of 368 came in the
  right pane. By contract 08 the engine answers the binding of a closed pane with `unauthorized`; that was not tried,
  and no message was sent from such a command;
- **the engine's socket.** Codex's default sandbox refuses it to a command, and so does Claude Code's when the
  person turns that on (contract 28, section 7). So a Codex with its default sandbox cannot send, and nothing
  in this contract changes that;
- **the program `soyeht`.** The line names it by its whole path. Changed since: the engine was to put the folder of its
  programs first in the `PATH` of a pane, which a login shell can change (`path_helper -s` of macOS moved such a
  folder to the end, and a login `bash` on NixOS removed it);
- **the harness's consent.** Claude Code in its auto mode judges the command, and nothing tells it here that such
  messages are the person's own set-up (ADR 0165, "Messaging in Claude Code's auto mode").

**A sender below a shared server is refused (built, macOS and Linux; ADR 0223).** Before it accepts `agent.message` from
a terminal pane's binding, the engine reads the parents of the process that connected, all of them up to the pane's own
process. When one is the server that a harness shares between panes, the answer is `sender_unidentified`: nothing is
stored, and the message says to start the harness with its option for that (`codex --no-daemon`). The message tools of
such a harness are refused as well, since the server starts them too. The same kind answers a sender that is no longer
the process that connected or whose parents changed while they were read, with a text that says to try again, and one
whose parents the system does not show, with a text that says so. A sender whose parent has already ended is accepted,
as every program that detached from its pane is: the system does not say who started it (section 14). On Windows the
engine's endpoint names no process, so nothing is checked there and such a message is accepted under the name its
binding gives. On every system the binding itself is checked again after each wait of a message: a pane that runs
another process by the time its message would be stored or queued is answered `unauthorized` (contract 08).
`agent.list` is not checked again: it answers one listing with the pane as it was before the terminals were read, and
nothing is attributed to that pane.

The reply line is written only for a harness and system where a run has shown it to work. For the others the
message carries no reply line, and `agent.list` still says that they receive.

**H7. Its questions.** A report says that a dialog is up and of what kind, not what it asks. So the pane is
listed as needing the person (contract 24, section 1.1), and opening it shows the terminal, where they
answer. There is no answer button on the phone or anywhere else.

**H8. No conversation view.** The rendered view of contract 28 needs the harness's session, and nothing tells the
engine the session of a hand-started one. The pane is `unbound`, and the phone shows its raw terminal. It is
not guessed from the newest file. What would add this, and the tools, is listed in section 18.

**H9. How long a message may be.** The whole paste (markers, header, reply line and body) is at most **1022
bytes**, on every system, under a limit of its own; the Enter is apart. That is what a terminal of macOS took in
one write when nobody was reading (ADR 0205), and a message that goes in as one write is the one of which a
shell that keeps pastes runs nothing by itself. **One write matters more than the shell's settings**: the rest
of a paste whose start marker the harness had already read ran its first line by itself in 200 of 200 tries, in
zsh and bash, with their bracketed paste on and off (Linux only, zsh 5.9.1, bash 5.3). Linux took about 11 KB,
but one number is one rule for the sender. A longer message is `invalid_params` with the limit in words, as in
R7, and the agent sends the path of a file. The terminal may still hold unread bytes and take the paste in
parts, so R12 stays.

**H10. Which shell is behind it.** When the harness ends in the moment around the write, its shell gets the
text. So the engine types only when the pane's own shell is one **seen to keep a paste on its line**, and the
harness was started from that shell itself. Seen (ADR 0205): **`zsh` 5.9 and `bash` 5.3**. Not in the list:
`dash`, seen to run the lines; the `bash` 3.2 of macOS, which ADR 0205 says does the same; `bash` 5.0, not run
(by its documentation bracketed paste is off by default there); `fish`, `cmd.exe`, PowerShell and any other
shell, not run. A later release of the same major version of a listed shell counts. A shell with no known
version, or one started inside another, does not. With any other shell the message is held for Paste with the
reason `unverified`. On macOS a pane whose profile names no command starts the system's `zsh`. The engine may
ask the pane's shell for its version by running it once with `--version`: it is the program Soyeht itself starts
there, unlike a harness. Each further shell or release joins the list when a run has seen it.

**The shell's own switch of bracketed paste does not replace the list.** The engine could see it: zsh and bash write
`ESC [ ? 2004 h` at each prompt and `ESC [ ? 2004 l` before each command, and dash never does (Linux only, zsh 5.9.1,
bash 5.3, dash 0.5.13). But it answers another question. With the mode turned off both shells still kept a marked
paste on the line, 240 of 240, as with it on, 160 of 160, so the engine would refuse shells that are safe. Reading it
right also takes an exact rule, since a harness writes the same sequences, and any program can forge them. `dash`
stays outside the list: a marked paste that ended in a line break ran its second line, 40 of 40.

## 7. A turn's end with no typing

Only for a harness Soyeht started, whose launch gave it the hooks: Claude Code; Codex if the probe of the
turn-end hand-back confirms that it acts on the same answer. The other harnesses follow their own
probes. It does not touch the input line, so a message arrives while the person holds a draft.

**T1. The hand-over.** The hook that says a turn ended already calls `pane.view.ask`. The answer to
that call gets one optional member: the oldest `queued` message of the pane, as the header and body
of R6. The engine gives it only when the caller's binding is the pane's current process, no question
is held, the message is the head of the queue (R20) and its text fits what the harness documents for
hook text (for Claude Code at most 10,000 characters, until the probe of the turn-end hand-back
shows that the form used takes more; a longer one waits to be typed). **`drafted` and "waits at its
prompt" are not asked**: nothing is typed. The message becomes `handed` in the same commit as the
answer, so it is recorded before it leaves (ADR 0117). The command prints the harness's documented
answer, which keeps the turn going with that text, and exits 0. Which of the documented forms is
printed is decided by the same probe.

**T2. Confirmation.** No prompt hook fires for a continued turn. The evidence is the next hook of
that process that can only follow one (a tool hook, or a turn's end that says the turn was already
continued), or the record showing the text. Then the message is `delivered`.

**T3. No sign.** With none `terminalConfirmMs` (8000) after the answer, the message returns to
`queued` with one attempt used and `· repeat` in its header, and goes by whichever way is next
allowed, handed or typed, within `terminalMessageAttempts`. A sign that comes later still makes it
`delivered`, and it is not sent again; a turn's end applies its evidence before it takes a message.

**T4. No round counting.** One message is handed per turn's end, the queue is finite, and what
enters it is bounded by the rate of R5. The engine counts no rounds and does not refuse a message
because the turn was already a continuation. The only cap is the harness's own, and a message it
cuts off is sent at the next chance (T3).

**T5. After a hand-over** the harness does not count as waiting until a turn's end told after it,
or the screen witness says so (R16).

**T6.** The first thing the hook command does is read the pane binding. With none it exits 0 at once: no output,
no log, no socket and no read of its input. Inside a pane it keeps its deadline of 5 seconds and ends quietly
when no engine answers. These behaviours are the harness's own, seen for a version, and the
end to end test pins them. Whether the model acts on a message that arrives as hook text, and
whether Claude Code's auto mode lets the reply through, is decided by a signed-in run; the auto-mode
entry describes the header arriving both as a prompt and as hook text.

## 8. The inbox

**R19. Where.** One table in `soyeht-store` (`terminal_messages`: message id, recipient pane,
sender, the send's idempotency key, reduced text, time of acceptance, time of the last change,
state, attempts, input key) and one module of the engine. The prompt queue of agent panes is not
touched.

**R20. Order.** One queue per recipient, in the order the engine accepted the messages under the
Core lock, whoever sent them. One message is in flight per recipient, and the next is typed when
the harness waits again, so two senders take turns by arrival, one per turn of the recipient. In a
shell, a queued message for a harness that left (`not_running`, H5) holds up none for the harness
that runs there now. The engine does not poll: it tries at a turn-end hook, a prompt hook, a report or a bind, and for the
screen witness on the existing tick, at most one look a tick, while a message waits.

**R21. States.**

| State | Meaning |
| --- | --- |
| `queued` | Stored, not typed. A held message stays here. |
| `typing` | The attempt is recorded with its input's intent, in one commit (ADR 0117), and is being written. |
| `typed` | The Enter was written. |
| `handed` | The engine gave it to a turn-end hook and has no sign yet that the turn went on (section 7). |
| `delivered` | The harness's prompt hook reported this message's header as its first line, its record holds a `user_message` that begins with it, or a hand-over was confirmed (T2). |
| `unconfirmed` | The Enter was written and this harness has nothing that can confirm. For one started by hand, a turn began after it (H4). |
| `needs_you` | The engine will not type it again: the Enter was withheld or its outcome is not known (so the text may be in the input line), only part of the paste went in, or the attempts ran out. |
| `pasted` | The person pressed Paste. |
| `expired` | Not delivered `terminalMessageTtlSec` (86400, 24 hours) after acceptance. |
| `dismissed` | The person pressed Dismiss. |
| `closed` | The pane closed, or the process the message waited for was replaced. For a harness started by hand that process is the pane's **shell**, not the harness. |

`needs_you` here is a state of a message; contract 24 has a row state of the same name.

- `queued` → `typing` (the gate holds), `handed`, `pasted`, `needs_you` (a Paste that went in
  part), `delivered` (a late sign of an earlier attempt), `dismissed`, `expired`, `closed`.
- `typing` → `queued` (the terminal took nothing), `typed`, `needs_you` (part pasted, Enter
  withheld, outcome unknown, engine restart), `closed`.
- `typed` → `delivered`; → `unconfirmed` at `terminalConfirmMs` (8000) where neither a hook nor a
  record can confirm (for a harness started by hand H4 decides, and it is never typed again);
  → `typing` again (R22); → `needs_you` when the attempts ran out, or when it
  is neither confirmed nor typed again `terminalTypedHoldSec` (60) after its Enter (reason: it may
  be in the input line); → `closed`.
- `handed` → `delivered`; → `queued` when no sign came (T3); → `needs_you` when the attempts ran
  out; → `closed`.
- `needs_you` → `delivered` (the header is reported later), `unconfirmed` (H4), `dismissed`, `expired`, `closed`.
- `pasted` → `delivered`, `unconfirmed` (a harness started by hand, H4), `dismissed`, `expired`, `closed`.
- `delivered`, `unconfirmed`, `expired`, `dismissed` and `closed` are final. A later report of the
  header still makes `unconfirmed` and `expired` `delivered` while the row is kept.
- Paste is taken in `queued` (not while no harness is in front, H5), and one of a message already `pasted` is
  answered so and writes nothing; Dismiss in `queued`, `needs_you` and `pasted`; elsewhere `stale_reference`.
- Only `typing`, `typed` and `handed` hold the queue. A `handed` message resolves within
  `terminalConfirmMs`, so expiry is applied to it only once it is `queued` again, and it sends no
  note.

An attempt of which the terminal took nothing, and one refused because the harness is busy, leave the message
`queued`. In a shell, the harness's exit does not end the pane's process: its messages wait for a later run of
the same harness there, Dismiss or expiry (H5), and are never typed into the shell. A row is kept for
`terminalMessageTtlSec` after its last change of state, so its status can be asked and a reply to it resolves.

**R22. Confirmation and retry.** The evidence is the header and only the header: the first line of the prompt
the hook saw, when it is a header (begins with `[`, bounded in length), or the start of a `user_message` of
the record. An id never confirms another message. A message whose header appears anywhere in a later prompt or
`user_message` is not typed again; only a first-line match makes it `delivered`. A `typed` message with no
confirmation after `terminalConfirmMs` (8000) is typed again when the gate holds again and the record, where
there is one, read anew off the lock for this retry, does not hold it, with `· repeat` in the header
(`[sender → recipient · m:ID · repeat]`), at most `terminalMessageAttempts` (3) in all. A hook can confirm only once a
hook of that process has spoken. A rare visible repeat is accepted over a silent loss.

**Engine restart.** Rows survive. `queued` stays queued and waits for a hook or the screen witness.
`typing` with no recorded outcome becomes `needs_you`: it is never typed again by itself. `typed`
and `handed` keep their attempts and follow the same transitions.

## 9. The wire

**W1. The send.** For a terminal recipient `agent.message` answers at once with `promptId` (the id
of the inbox row), `queued: true`, `messageId` (`m:XXXX`), `delivery` and `reason`. `delivery` is
an open string, absent for an agent recipient: `typing_now` (nothing known blocks), `waiting` or
`held`. `reason` is an open string: for `waiting` one of `busy`, `draft`, `question`, `starting` or
`behind` (an earlier message is ahead), `not_running` (the harness has left the pane, or another runs in it now, H5; only in the status of W2 and
the item of W3: a new message goes to the harness that runs now, and is `not_found` where none does), or
`turn_end` (only the hand-over of section 7 can take it now); for `held` one of `by_hand`, `unverified` (no shape or no
proof for its release or system) or `no_paste`. A repeat by the same sender with the same
`idempotencyKey` answers the first result and stores nothing.

A sender in a terminal pane that the engine cannot tie to its pane is refused with `sender_unidentified` (H6), for a
recipient of either kind.

**W2. Status.** One method: `{messageId}`, accepting `m:F8C1` or `F8C1`. The sending pane's binding or agent,
or the person, may call it. It answers `{messageId, promptId, recipient, state, delivery?, reason?, attempts,
acceptedAt, changedAt, confirmable}`, `recipient` being an `AgentMessageSource`. A row that is not the
caller's, or is gone, is `not_found`. The tool is `message_status` and the command `soyeht message status ID`.

**W3. Open messages.** `Pane` gets a list of at most `terminalMessagesPending` items, the open ones before the
`pasted`, each oldest first: `{messageId, promptId, source, state, reason?, preview, acceptedAt, attempts}`,
`source` being an `AgentMessageSource` and `preview` the first `terminalMessagePreviewChars` (160) characters.
One event of the pane family carries `{paneId, message}` with the same item on every change of state, final
ones included; after a final one the item leaves the snapshot. The event is not stored: a client that connects
reads the snapshot.

**W4. Paste and Dismiss.** Two methods for the person's client and a paired device; anything else
is `forbidden_role`. Paste is `{paneId, messageId, idempotencyKey}` and answers
`{messageId, state, acceptedBytes, complete}`; a partial paste is `needs_you`. Dismiss is
`{paneId, idempotencyKey}` with either `messageId` or the sender's `sourcePaneId`, and answers
`{messageIds}`, the ones it ended. Refusals: `harness_busy` while a question is held
or the engine types another message,
`terminal_only` when the foreground is not a harness, `stale_reference` for a state that does not
take it.

**W5. Listing.** `AgentListItem`, the item of `agent.list`, gets `canReceive` (boolean) and `reason` (open
string, the values of W1).

## 10. What the sender sees

**R23.** The answer of W1, and later the status of W2.

**R24. Notes.** One note per message at its first of `needs_you`, `expired`, `dismissed` and `closed`;
`unconfirmed` and `pasted` send none, the status says them. One more, once, when a message is still `queued`
`terminalEscalateSec` (60) after acceptance, with the reason. A note is the engine's words with the
recipient's name, the id and the reason ("m:F8C1 to NAME was not delivered: the pane closed"; for H4 "may not
have been delivered"), never the body. To an agent pane it is a prompt of the origin automatic; to a terminal
sender it is a message of its inbox under the header `[Soyeht → NAME · m:ID]` with an id of its own. A note
counts for neither the rate nor the bound, and no note is written about a note. A terminal pane holds at
most `terminalMessagesPerSender` open notes; when another arrives, the oldest `queued` note expires to make
room, or the new note is dropped when none is `queued`.

## 11. What the person sees

**R25.** A strip on the recipient pane, only while a message waits, needs the person, or was pasted
and nothing has confirmed it: the sender, the preview, the reason, **Paste** and **Dismiss** where
R21 takes them, and Dismiss all from that sender when it has several. On a `needs_you` that came
from typing it says that the text may already be in the input line. It is flat, in palette roles and
shared tokens, and follows the snapshot and event of W3, so a client that connects again shows it. A
pane with a held or `needs_you` message counts in the needs-you list and badge of contract 24. A
delivered message is simply in the terminal (and a `user_message` in the rendered view).

**R26.** At launch the strip is on the Mac and on the app for Windows and Linux. The phone and the
iPad show delivered messages in the conversation and nothing for waiting ones (a choice of the
project, section 17).

## 12. Per harness and per system at launch

This is what the contract aims at. A row is "automatic" only once its facts are seen on the real
program; until then it is held, and the person pastes.

### 12.1 Opened from the new-pane form

| Harness | Turn hooks | Prompt hook | How "waits" is known | Receives | Confirmed by | Sends | Verified by |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Claude Code | its launch, all three systems | yes | hooks, ready start, and the witness | typed; handed over at a turn's end, on Windows once the probe below passes there | a sign of the continued turn, the prompt hook or the record | MCP server | a test VM with a stand-in model, all three systems |
| Codex | its launch, macOS and Linux, after the person trusts them once | yes, where hooks run | hooks and the witness; before a hook spoke, R17 | typed, on Windows by its reports; handed over on macOS and Linux if the hand-back probe confirms it | the prompt hook or the record; on Windows nothing, so `unconfirmed` (H4) | MCP server | a test VM with a stand-in model, macOS and Linux |
| OpenCode | none | no | its reports and the witness | typed | nothing, so `unconfirmed` (H4) | `soyeht message` from its shell tool, once seen | a test VM in a scratch home |
| Cursor Agent | a launch could give them (read, never run) | not proven | not proven | held until captured | nothing proven | not proven | a signed-in session on a test VM |
| Antigravity | none | no | its reports, once answered (ADR 0211), and the witness | typed; on Windows held until measured | nothing, so `unconfirmed` (H4) | `soyeht message`, under its default sandbox if seen | started by hand and opened by Soyeht on macOS, signed in (2026-12-28) |

On Windows the harnesses whose hook is one command line get none, so they have neither turn hooks
nor, for those bound by a hook, a record to read. The screen witness alone types nothing for them
(R17 asks for both). Codex reports its state, which takes the place of the record; one that reports
nothing is held.

On Windows a bracketed paste passes through ConPTY to a program that reads VT input (the spike, section 6,
Windows 11 24H2). The header's `→` and `·` were once seen to arrive there as other characters. On 2026-12-22
that was not reproduced: typed and pasted through the real engine on build 26300, they reached Claude Code
2.1.296 and OpenCode 1.18.30 as written, and the first result was probably the rig's (same document,
"Correction"). On 2026-12-28 whole messages were typed under the gate, on build 26300 (ARM) with a stand-in model,
into Claude Code 2.1.354 and Codex 0.179.0 that Soyeht had started: at the empty prompt, at the end of a turn that ran
when the message came, and, with a draft in the input line, only once the draft was gone. Each arrived whole, `→` and
`·` included, and one Enter submitted it. Build 26100, an x64 machine and an older Windows console host are not
measured. **If the probe of the turn-end hand-back passes on Windows** (it was run on another system), it is enabled
there as well.

### 12.2 Started by hand

**Seen** means the measurement of 2026-12-22 on Linux saw it in a real Soyeht pane (Claude Code 2.1.354, Codex
0.179.0, OpenCode 2.2.5). It saw the reports. It typed no message, so no "receives" is automatic yet: each opens
with the run named beside it, for that harness, release and system. "Delivered" is confirmed for none of them
(H4), and none is handed a message at a turn's end. **A harness installed with npm** has no version in its path:
the engine reads it from its package (R15). Measured on Linux only: every global install is recognised; Codex
installed in a project and started behind a relative link, and all three under `npx`, are not, and such a pane is no
recipient (contract 05, "How the npm installs look"). For every row the pane's shell must also be in the list of
H10. The rows on `PATH` were written before the line named the program by its path (H6).

| Harness and system | State comes from | Receives | Sends (H6) | Held until |
| --- | --- | --- | --- | --- |
| Claude Code, Linux | its reports, once answered (ADR 0211): **seen**, with the foreground check and the guard | typed (H2) | `soyeht message`: not seen | its empty-prompt shape is captured, and A17 and A18 pass with it |
| Codex, Linux | its reports, no answer needed: **seen**, plain `codex` included: each pane gets only its own (contract 05, section 3.1) | typed (H2) | no: its default sandbox refuses the socket, and a command of plain `codex` carries another pane's binding and is refused (H6) | its shape is captured, and A18 passes with it |
| OpenCode, Linux | its reports, no answer needed: **seen** | typed (H2) | `soyeht message`: not seen | nothing: A18 passes with it (2026-12-28, a stand-in model) |
| the same three, macOS | the same reports, **not run** there | held | as on Linux, once `soyeht` is on the `PATH` | the same reports are seen in a real pane on macOS, then as on Linux |
| Claude Code, Windows | nothing: it asks, and the engine does not answer there (ADR 0211) | held, `by_hand` | not seen, once `soyeht` is on the `PATH` | the answer of ADR 0211 is measured there, then W below |
| Codex, Windows | its reports: **seen** through the console, byte for byte | held | as on Linux | point 5 of W below |
| OpenCode, Windows | its reports, no answer needed: **seen** through the console, when Soyeht started it (2.2.5, build 26300 on ARM) | started by Soyeht, typed; by hand, held | started by Soyeht: **seen** (H6) | nothing when Soyeht starts it: at rest, with a draft, during a turn and after a long one it was typed as the rules say (2026-12-28, a stand-in model); W below for one started by hand |
| Antigravity, macOS | its reports, once answered (ADR 0211): **seen** (1.6.4) | typed (H2) | not seen | nothing: at rest, with a draft and during a turn it was typed as the rules say (2026-12-28, a signed-in session) |
| Antigravity, Linux | the same reports, **not run** there | typed (H2), before a run there: the program and its screens are the same, and without its reports it is held | not seen | nothing |
| Antigravity, Windows | nothing: it asks, and the engine does not answer there | held, `by_hand` | not seen | as Claude Code, Windows |
| Cursor Agent, every system | nobody has seen it report | held, `by_hand` | not proven | a signed-in session shows whether it reports |

**W, what the measurement on Windows must show**, on builds 26100 and 26300:

1. the reports of the real program reach the engine byte for byte, with both endings;
2. when the harness is killed, exits, or leaves its place to another program, the read of the pane's job says so
   and the report is dropped (there is no foreground group on Windows);
3. the screen witness matches the input line as it is drawn there, empty and with a paste, and refuses the
   screens of A4;
4. a message typed under H2 and H3 arrives whole, its `→` and `·` included, and is submitted by its Enter;
5. what `cmd.exe` and PowerShell do with a paste that reaches them because the harness has just ended. Only one
   that keeps it on its line joins the list of H10.

Until then a message to a harness started by hand on Windows is `held` with the reason `unverified`, or `by_hand`
when it does not report.

Measured on 2026-12-28 on build 26300 (ARM) only: Codex 0.179.0 passes point 1 with the ending it uses (`ESC \`), and
the input lines of Claude Code 2.1.354 and Codex 0.179.0 pass point 3 empty, with a paste and with a draft. On point 5,
`cmd.exe` and Windows PowerShell 5.1 both **run the first line** of a paste of two lines, so neither joins the list.
Point 2, PowerShell 7 and build 26100 are not measured.

## 13. Security

1. Any pane may send to any pane, and the only limits are the rate (`agentMessagesPerWindow` in
   `agentMessageWindowSec`) and the inbox's bound with each sender's share.
2. A message is text another agent wrote, it reaches the harness as a prompt, and the harness's own
   approval prompts are the protection, as for anything the person pastes.
3. The engine types no message while a question is held, and only the person's own clients can
   answer a question, or paste or dismiss a waiting message.
4. The engine builds the bytes itself: reduced text, reduced names, a bracketed paste that begins
   with `[`.
5. There are no roles, round limits, loop caps or presets.
6. **A report proves nothing.** Any program of the pane, a file it shows or a remote machine can print one. A false
   `idle` or `done` can at most make the engine **look** at the screen and the foreground, and it types only
   when both agree. A false `working` or `blocked` holds the message, which the person can paste. A report
   never answers, approves or runs anything, and what it says in words is dropped (contract 05, section 3.1).
7. The answer of ADR 0211 is the engine's own fixed bytes, written only to a harness that needs it, so a program
   that prints the question cannot make the engine type anything else. A process gets one try while the engine
   remembers it: the engine remembers the last 16 processes it tried in the pane, and none after a restart. An
   older process that asks again can be answered again.
8. The check of a sender's parents (H6) is a guard against mistakes, not against attacks: a program of the pane that
   wants to pass it only has to detach. It grants nothing, and the engine keeps and logs nothing of what it read.

## 14. What the engine cannot see

These stay open, and the gate does not claim more:

- a dialog drawn before its hook reaches the engine gets the Enter if it appears between the second
  check and the Enter (contract 28, section 5);
- a turn that goes on after its end was told, and a screen no hook reports that opens by itself at
  the prompt, are typed into;
- for a release with no shape: a prompt held back by the harness while the person ended a later
  line with Enter that did not submit (a line continuation, a menu choice) is counted as sent;
- any program of a pane holds its binding, so it can make the turn-end call and be given that
  pane's next message (contract 08, the same limit as for sending);
- in a pane whose harness Soyeht started, the foreground program is read, not guarded at the
  instant of the write;
- in a shell pane, a harness that ends or is suspended in the moment around the guarded write leaves what was
  already written to the shell (ADR 0205). A message that went in as one write waits at the prompt of the shells
  of H10, and **the person's next Enter runs it**; the strip is all there is against that. If the terminal still
  held unread bytes and took the message in parts, a later part has its complete lines run at once;
- a message **the person pastes** has no shell check: with a shell outside the list of H10, a harness that ends in
  that moment leaves the shell complete lines, which it runs;
- a shell of the list of H10 whose key bindings the person changed (vi mode, a widget for pastes, the paste binding
  removed) or whose prompt a framework draws was not run, and may not keep a paste. Turning bracketed paste off is no
  such case: the shells kept it (H10);
- a dead harness behind a person's own `node` wrapper that stays alive passes for a living one, the guard included. If
  its last report was `idle` or `done` and its last screen still shows an empty input line, it gets a whole message
  **and its Enter**; when the wrapper ends the shell gets both, and the Enter runs the lines. By reasoning, not run;
- a command of plain `codex` that carries another pane's binding is refused (H6), but not when its parent has ended by
  then, as in `soyeht message ... &` in a shell that ends at once: it then speaks under that pane's name. So does a
  program in a `tmux` whose server was started from another pane (by reasoning, not run). On Windows no such command is refused;
- the guard names the process that leads the terminal, not the one that reads it: a program the harness starts
  in the harness's own group can take the text, and only the look and the check inside the input turn speak against
  it. On Windows any process of the pane passes the guard;
- a dialog whose report reaches the engine after the Enter, and which the last look did not yet show, gets the
  Enter;
- a harness under a runner that leads the terminal (`npx`, `script`, a container, `ssh`, `tmux`) is not known to
  be one: the pane is no recipient and shows no state. `npx` was seen for the three harnesses (Linux only), and a
  plain shell script of the person's is one of these too (H5).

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

A5. In a pane Soyeht started, after an engine restart, an interrupt, a command with no turn and a draft typed
and deleted, a waiting message is delivered with no new turn, and the engine does not poll. Before a hook of
the process spoke, the screen alone types nothing; with no turn hooks each witness alone types nothing, and
the record is not read while nothing waits. An accept and a delivery with no app connected read the foreground
anew.

A6. A message of the largest size arrives byte-identical after reduction; one byte more is refused, with the
limit of H9 for a harness started by hand and that of R7 for the others;
the eleventh open message of one sender, the 51st of a recipient and the seventh in a minute are
refused. A hostile body (escape, paste end marker, carriage return, direction controls, a
header-like line) arrives reduced, the header-like line behind a space; the reply line is there
where that way was seen to work, and only there; two ids never collide.

A7. A swallowed Enter ends retried with `repeat` or `needs_you`, never more than three attempts; a
duplicate id never confirms another message; confirmation by hook and by record each work; a
partial paste, an unconfirmable harness and a harness that exits in a shell give their states; no
message is typed into a shell, also when a hand-typed harness exits between the paste and the
Enter.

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

A12. Sending works per harness from a new-pane form pane, and the shell-tool way under the harness's default
sandbox. For a harness started by hand, a run of the reply line on each system it is written for shows the
answer arriving **under that pane's own name**, also with a second pane of the same harness open. No launch and
no message changes a file of the person's.

A13. Retired with the connection.

A14. Turn's end: with a draft in the line a message is handed and nothing is written to the
terminal; only the head of the queue, none while a question is held, a text over the size waits to
be typed; a hand-back the harness ignores is delivered later with `repeat`; a late sign confirms and
nothing is sent twice; a restart in `handed`; messages keep being handed in continued turns.

A15. End to end with real programs, on macOS, a Linux VM and a Windows VM, per the table of section
12. A harness that needs a sign-in is named and fails the run that claims it; it is never skipped.

A16. Reports, by shared vectors and with the real programs: a sequence cut at every byte, both endings, a
cancelled one and one too long; one `id` over the limit drops the least recently changed; a report that comes
before the engine knows the harness is applied after the read, and one read late, after an engine restart, is not;
each row of the table of contract 05, section 3.1; a `blocked` under an `id` with an `idle` root; a report with a
foreign `app`, one with none and one with no harness in front change nothing. Killed, suspended, exited with no
word, and replaced by another harness: the state becomes `unknown`, also with no app connected. A loop that prints
reports makes at most one event a second. No `msg` or `title` is in the store, an event or a log.

A17. The answer of ADR 0211: the harness that needs it reports after it; no shell gets it, a nested one included,
whether or not the terminal is in raw mode; a second question of the same process, one the engine reads late, and
a supervisor without the guarded write get nothing; it marks no draft, ends no question and never lands inside a
paste of the engine or between it and its Enter. A thousand questions in a second cost one read of the
foreground. On Windows nothing is written, until the measurement of ADR 0211 changes that.

A18. A harness started by hand: each condition of H2, failing alone, types nothing, a forged `idle` with a
turn at work, a draft, a dialog and a shell in front among them. A report that turns to `blocked` or
`working`, another program in front, input between the paste and the Enter, or a screen that no shape matches
withholds the Enter, and `idle` in place of `done` does not. A key between the look and the paste stops the
paste. After the Enter, a `working` report ends in `unconfirmed` and none in `needs_you`, and neither is typed
again. A held message is typed when the harness first reports that it waits. Paste works with no report. The
harness killed between the paste and the Enter: no Enter reaches the shell, and the strip says that text may
be at the prompt. With no file written in the person's home by Soyeht from start to end.

A19. The rules without an end to end run of their own, and the kind of test that covers each:

| Rule | Covered by |
| --- | --- |
| each row of H5, and its order | unit, a table over the pure function that answers W1; the row of a harness that has left also in the engine integration tests: a second run of it gets the message |
| H4: `unconfirmed` for a pasted message, and after `needs_you` | unit, the inbox's state machine |
| H7 and contract 24, section 1.1 | the shared cases of `contracts/vectors/needs-you.json`, passed by the Mac and the app for Windows and Linux. No answer control: the row of a terminal and the row of an agent are one type (`NeedsYouRow` in Swift, `needs_you::Row` in Rust) that carries no request and no answer, and the view of each client draws only what a row carries and gives it one action, to open its pane. Units: both kinds of row come from one list with the engine's phrase, on both clients (`theRowOfATerminalSaysTheEnginesPhraseInThePlaceOfItsPane`, `the_row_of_a_terminal_says_the_engines_phrase_in_the_place_of_its_pane`), and choosing one opens its pane, in the app for Windows and Linux (`choosing_the_row_of_a_terminal_opens_its_pane`); on the Mac that is the row view's only closure and has no test of its own |
| H8 | engine integration: a hand-started harness is `unbound` with files of its session on disk; the phone's view model shows the raw terminal |
| R15 and contract 05, "The version", for an npm install | unit, over recorded install layouts of each system (the manifest where the layout ends and not the nearest one, a link that is followed, a relative link, a manifest that is missing or cut short, which give no version); no program is run |
| H9 and H10 | unit, at the limit and one byte over, and over shells and versions, an unknown one included |
| R12, closing an open paste | engine integration, with a supervisor that takes each count of bytes of the table of ADR 0205 and then refuses: the bytes owed, once, and nothing else |
| R20, no polling for a hand-started pane | engine integration, counting looks and foreground reads while a message waits and the pane is quiet: none |
| R26 | view tests of each client: the strip on the Mac and the app for Windows and Linux, none on the phone and the iPad |
| T6 | the hook command run with no binding (exit 0, no output, no file, no connection) and with an engine that never answers (ends within 5 s), on three systems |

A20. A sender below the shared server of a harness, directly and with shells in between, is refused with
`sender_unidentified` and stores nothing; one in the pane's own shell, one whose harness was started without the
server, and one that detached are accepted. Unit, over a tree of processes that stands in for the computer's, and
engine integration with a stand-in for the server. With the real harness: not run yet.

## 16. What else changes with it

Each is amended in the same pull request as the code that makes it true:

| Document | What | Carried by the pull request that |
| --- | --- | --- |
| Contract 08 (the messaging methods) | a terminal pane is a candidate for a name and can receive; the new methods and their roles | makes a terminal pane a recipient, and each that adds a method |
| Contract 04 R17 | the name rule counts terminal harnesses | makes a terminal pane a recipient |
| Contract 05 | its list of harnesses gains Antigravity, which the engine already knows | makes a terminal pane a recipient |
| The start of this contract | what is built moves out of "Not built" | builds any part of it |
| Contract 05, section 3.1 | done: it says "built" | reads the reports (built) |
| Contract 05, "The version" | done: it says what is read and when | reads an npm install's version (built) |
| Contract 08, `agent.message` and its error kinds | done: `sender_unidentified` | refuses a sender below a shared server (built) |
| ADR 0211 | done: it says "built", and not on Windows | writes the answer (built) |
| Contract 17 | a terminal harness is no longer only listed | makes a terminal pane a recipient |
| The reasons of W1 in the schema | `not_running` | stores the messages |
| Contract 24, section 1.1, all but its messages | done: it says "built" on the Mac, and on Windows and Linux | lists terminal panes (built) |
| Contract 24, section 1.1, "A message that waits for the person" | written with this contract; it loses "not built" | adds the open messages to the wire |
| Contract 28, section 5 | points to R11 to R13 for an agent's message; a turn may go on by a hand-over | builds the gate, and builds the hand-over |

## 17. Provisional choices, and what changes from ADR 0165

**Open, for the owner:**

- **The connection of a harness is not built for the launch.** The project decided it on 2026-12-22, on the
  preference he stated and on the measurement (section 6, ADR 0165). He confirms or reverses it. While it stands,
  Soyeht writes nothing into the person's harness configuration: there is no consent screen, no `soyeht harness`
  command, no record to repair and nothing of it to uninstall.
- **The command of the harness's name on the pane's `PATH`** (section 18).

**Decided by the project:**

- A message is capped at **one terminal input** (about 16 KiB) at launch; ADR 0165 had 60000 bytes. For a
  harness started by hand the cap is **1022 bytes**, so that it goes in as one write (H9).
- A message is typed into a harness started by hand only with a shell seen to keep a paste on its line (H10).
- A message typed into such a harness is **never shown as delivered** (H4).
- `soyeht` reaches the `PATH` of a pane because the engine puts its own programs' folder first in the pane's
  environment (H6).
- The waiting-message strip is on the **Mac and the app for Windows and Linux** at launch, not on
  the phone.
- **A turn's end with no typing** (section 7) is at launch, as the owner decided on 2026-11-14.
- Cursor Agent ships **held** if no signed-in session is available to capture it. Antigravity was captured.

Changed from ADR 0165 besides:

- One sender holds at most 10 of the 50 open messages of a recipient, and a name in a header carries
  no workspace.
- The screen alone no longer decides: hooks, or the record with the screen, or, for a harness started by
  hand, its own report with the screen.
- A turn's end hands the message in the answer to the call the hook already makes: there is no pull,
  acknowledgement or lease, nothing is handed when a prompt is sent, and a continued turn is not
  refused a message.
- There is no check of the exact bytes that blocks a clipped paste: the header is the evidence.
- The hook's deadline inside a pane is 5 seconds, not 1.5.
- Codex gets its hooks with its launch from the new-pane form (ADR 0165 had them after launch), OpenCode gets
  no MCP entry, and Antigravity is new.
- No terminal model, profiles of 1000 screens or echo check. The guarded write stays for shell
  panes only.
- The watchdog (attention mark and notification) is replaced by the needs-you count, and there is no
  waiting count on tool results.
- A message is not kept across a replaced process (a restart of the pane, or a harness switch in a pane that
  Soyeht started): it is `closed`. For a harness started by hand the process is the pane's shell (R21), so another
  harness started there closes nothing. It is kept across an engine restart.
- **Deliver now** is called Paste.

## 18. After launch

Bodies up to `agentMessageBytes`, the strip on the phone and the iPad, several waiting messages in one paste,
a turn's end with no typing for the harnesses whose probes had not passed, and the state and messages of a
harness in `ssh` or `tmux`.

**Open decision of the owner: a command of the harness's name, first on the pane's `PATH`**, that starts the
real program with the per-launch hooks when the person types its name. Whether it is built, for the launch or
after it, is his choice. It writes nothing into their files. For a harness started by hand it would add what
section 6 lacks: its session and so the conversation view, its questions, a confirmed delivery, the hand-over at
a turn's end and the message tools. Nothing here is designed for it. Measured on Linux with real programs and on
Windows with stand-ins, it has these limits:

- a login shell can move it out of first place: the `path_helper` of macOS, run alone, puts it last, and a login
  `bash` on NixOS removes it, so it needs a step after the shell's own start files, which was not tried;
- an alias or function with a full path, a full path typed, and a start file that puts another folder first go
  past it; on Windows it must be an `.exe`, since a script form damages arguments or is blocked;
- Claude Code drops its hooks when the person passes their own `--settings`; Codex stops until the person trusts the
  hooks, and then writes that trust into its own file; OpenCode runs none when its background service was already up;
- it costs about 8 ms for each start.
