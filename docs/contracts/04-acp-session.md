# Contract 04 · Session with a harness over ACP

Status: SETTLED on 2026-09-10 (Caio's four decisions at the end).
Source: (internal analysis, outside the repository) (protocol and registry),
Claude Code ACP adapter, and how internally analyzed tools handle permission,
cancellation and recovery. Date: 2026-09-10. No names of other products.

## 1. What the contract promises

An agent-mode pane is an ACP session opened, fed and observed by the engine.
The engine is the client; the harness is a child process speaking line-delimited
JSON. Mac, Linux/Windows and iPhone never speak ACP; they receive engine events.
Raw terminal panes continue to exist and do not use this path.

## 2. Lifecycle, step by step

1. **Launch.** The engine reads the harness registry entry (command through
   npx, uvx or binary, with a hash when available) or user configuration, and
   opens the process with stdin/stdout pipes in the pane worktree's `cwd`.
   **The Claude adapter drives the person's Claude Code** (ADR 0137): when a `claude` is on the
   launch `PATH` and reports 2.1.283 or newer, the engine sets `CLAUDE_CODE_EXECUTABLE` to it in
   the adapter's environment, so the pane has the person's version, models and automatic
   subagents. Without one, or with an older one, the adapter keeps the Claude Code it bundles
   (the pinned adapter's is newer than the minimum). A launch that sets the variable itself keeps
   its choice. The engine logs `engine.agent_cli_chosen` with the choice and its kind of reason.
2. **`initialize`.** The engine sends `protocolVersion: 1` first (what the
   ecosystem answers today); if the agent responds 2, the engine speaks 2.
   It sends client capabilities (see §5) and the name “Soyeht”.
   It reads `authMethods`; if login is required, see §7.
3. **Probe.** Agent advertisements cannot be trusted. After `initialize`,
   the engine tests `session/list`, `session/resume` (or `session/load` in v1)
   and `session/set_config_option` once per fingerprint (harness + binary
   version + configuration), and stores actual results. It repeats when the
   fingerprint changes. Even with a stored result, if the operation fails at
   runtime, the engine applies §6's fallback (new session + notice). Never fails silently.
4. **`session/new`** with `cwd`. In slice 2, `mcpServers` is an empty list.
   Slice 3 adds Soyeht's own MCP (task tools, pane messaging, etc.) to this
   list so every ACP agent receives those tools without manual configuration.
   Store `sessionId` + `cwd` + harness + version in pane state.
5. **Options.** Read `configOptions` from the response (permission mode,
   model, effort) and apply the pane or task's requested values through
   `session/set_config_option` (contract 02).
6. **`session/prompt`.** User text, the task's first prompt, or the continuation
   package (contract 01), as content blocks. The agent responds “accepted”
   immediately; the result comes through notifications. Files attached to the
   prompt follow the text, one block each, in the richest form the agent's
   `initialize` `promptCapabilities` allow: `image` for PNG, JPEG, GIF and WebP,
   `audio`, an embedded text `resource`, and otherwise a `resource_link` to the
   file's absolute path, which every ACP v1 agent accepts. A file that would
   push the message past one ACP line is linked (ADR 0076).
7. **`session/update`.** An adapter may send an update before it answers `session/new`
   (it announces its commands without waiting), so the update names a session the engine
   does not know yet. While the pane's own `session/new` is open the engine holds those
   updates (at most 32) and applies them once the answer names the session; before the
   probe's session exists and after the probe, when the process is about to be replaced,
   it ignores them. Such an update never stops the pane. The engine stores everything in
   the pane transcript
   and forwards it to clients: message chunks, thoughts, tool calls and updates,
   plan, options changed by the agent, token usage and `state_update`. The turn
   ends when `idle` arrives with a `stopReason` (`end_turn`, `cancelled`,
   `max_tokens`, `refusal`…).

   **A refused model.** A turn that fails ends with `stopReason: error` and a
   `system` message that says why. When the provider refuses the pane's model, the
   message names it (`The agent refused model "M": reason`) and `model.list`
   keeps the refusal as `observedRefusal` of that model. Adapters report the
   refusal as a protocol error, or only as the text of a reply. The engine takes
   the second form for a refusal only when the turn wrote nothing but that one
   reply (besides thoughts and usage) and the reply is exactly the provider's
   sentence for the pane's selected model (`There's an issue with the selected
   model (ID). It may not exist or you may not have access to it…`, ID equal to
   the model's id); a reply that quotes or explains the sentence is an answer. It
   then ends that turn with `error` instead of `end_turn`. The engine never picks a model: a pane that names none uses the
   agent's own current value, so a default the account cannot use comes from the
   agent and shows as this refusal.

   **Subagents.** A harness can run subagents inside the turn. The engine
   follows the ACP subagent draft (agentclientprotocol/agent-client-protocol#1992),
   which the pinned Claude and Codex adapters implement: the parent session
   reports `subagent_spawned {subagentSessionId, name, task}` and
   `subagent_state_update {subagentSessionId, state}`, and each subagent's
   own updates arrive under its `subagentSessionId`. Each subagent becomes one
   transcript item, `kind: subagent`, whose `subagent` holds
   `{subagentId, name, task, status, model?, startedAt?, finishedAt?, summary?}`;
   `status` is `running` until the state update (`completed`, `failed`,
   `cancelled`, `disconnected`). The subagent's messages, thoughts, tool calls
   and plans are stored with `subagentId` and are never presented as the parent
   agent's own; a subagent that spawns another nests the same way. A subagent's
   usage, mode, configuration (but for its model, below) and prompt echo are not the
   pane's and are dropped. `summary` previews the subagent's last message when it finishes.
   `model` is set only when the harness reports it: the Claude adapter (0.100)
   reports it as the `model` option of the subagent's own session
   (`config_option_update`, the one part of a subagent's configuration the engine
   reads); older adapters put it on the spawning Agent call as
   `_meta.claudeCode.toolResponse.resolvedModel`, whose `agentId` names the
   subagent session. That call updates the row and never becomes a tool row.
   The Codex adapter reports it the same way from 2.x on (1.x reported none).
   Codex's collaboration `wait` calls on subagents the pane tracks never become
   tool rows either. The 1.x adapter marked them on every report
   (`_meta.codex.collaboration.tool: "wait"`); the 2.x adapter sends no such
   `_meta`: the first report is titled `wait` and carries
   `rawInput.senderThreadId` and `receiverThreadIds`, and a later report only
   the fields that changed (the report that ended the waits captured with
   2.6.0 had the status alone; one whose `agentsStates` changed would carry
   `rawInput` again). The engine reads either shape on the first report and
   then recognizes the call by its session and ID until a report says it
   ended. An empty `receiverThreadIds`
   counts as tied only while the pane tracks a subagent, and a wait naming a
   session it does not track stays a tool row, along with its later reports. Clients show a waiting status
   while the transcript ends in running subagent rows. Times are wall-clock
   times the engine observed live; a replay leaves them absent. Permission,
   file and terminal requests from a reported subagent session are accepted
   like the parent's; a subagent's permission request is presented from the
   tool call that subagent reported, and a persistent grant made for a
   subagent's request never covers the parent's requests, nor the reverse.
   **Background subagents.** A subagent the harness runs in the background
   (`run_in_background`) outlives the parent turn, and the adapter keeps
   reporting it after `pane.turn_ended`. The harness's notification of its end
   is handled as a further generation of the same subagent: a second row with
   the same name, whose task is the notification, announced and finished after
   the turn. Measured with the 0.100 adapter on Claude Code 2.1.312, for a
   command of 25 s: the first row completed 13 s after the prompt, the turn
   ended at 17 s, and the second row ran from 34 s to 39 s. A client shows a
   waiting status while any row is running (above).
   When the harness process ends, subagents still running
   are marked `disconnected`. An engine restart keeps the stored rows; a native
   `session/load` replaces them with what the adapter replays. Codex replays
   its subagents. Claude Code replayed neither the subagents nor their Agent
   calls up to the 0.77 adapter, so after its process restarted only the
   parent's messages returned; the 0.100 adapter announces replayed subagents
   too, and the engine's handling of that replay has not been measured against
   a real session.
8. **`session/request_permission`.** The agent asks with a title, what it wants
   to do, and options (`allow_once`, `allow_always`, `reject_once`, `reject_always`).
   The engine responds according to §4.
9. **`session/cancel`.** Notification. The engine waits for `idle` with
   `cancelled`; if it does not arrive within 10 s, kill the process and mark the pane. The engine
   sends `session/cancel` again every second until the prompt answers or the 10 s deadline passes,
   since an agent drops a cancel that reaches it before its turn has begun.
   A tool call that was running when its turn was cancelled ends `cancelled`, never `completed`:
   an adapter may report the command it has just interrupted as completed, so while a cancel is
   pending the engine keeps a call's status and sets the reported end aside until the turn says how
   it ended. A turn that ends cancelled gives that status to every call that had not ended when the
   cancel was sent; an agent that dropped the cancel and ran its turn to the end keeps what it
   reported.
   A session load replaces the stored transcript with the harness's own record, which may hold the
   interrupted command as completed: a call the stored transcript holds as `cancelled` stays
   `cancelled`, matched by its tool call id. An id that the transcript also holds as `completed` or
   `failed` names more than one call, and keeps what the replay says.
10. **Resume** (§6) and **close** (`session/close`, then terminate the process).

## 3. Prompt while the agent is busy

DECIDED (Caio, 2026-09-10): the engine queues it. If the user sends text during
a turn, the engine stores it and sends it when `idle` arrives. The pane shows
“1 queued”. With ⌘. the user cancels the current turn, and the queue is sent next.
(Only some harnesses support mid-turn “steering”; standard ACP does not promise
this, so we do not depend on it.)

Changed since: a cancel no longer sends the queue next. The queue waits for the person (addendum,
“Steer”).

## 4. Permission

The protocol has only one mechanism: the agent asks, the client responds.
The permission mode is the harness's own mode selector (ADR 0070, which
replaced the Yolo toggle on 2026-09-30). The Claude adapter announces
`default`, `acceptEdits`, `plan`, `auto` and `bypassPermissions`; the Codex
adapter announces `read-only`, `agent` and `agent-full-access`. The pane menu
shows those names; the harness decides which actions it asks about.

- Every request the agent sends becomes a `pane.permission_requested` event
  with title, details and options. It appears on Mac, iPhone and iPad. The
  first response wins; the engine answers the agent and notifies the other
  clients. No answer within 30 min: the engine responds `cancelled`, and the
  pane shows “waiting for your permission” in the attention inbox.
- An answer is for the request the person saw. A card that has just appeared, or that took the place
  of another one, takes no press for `approvalArmsMs` (`x-clientPolicy`): the second click of a double
  click would otherwise approve the next request in the same place. A press that began on one request
  never answers another. The trust of a folder (contract 18) and the approval of a device follow the
  same rule.
- An MCP tool request is shown as “Use <server> · <tool>” with each argument
  in full, whichever harness sends it (codex-acp: kind `execute` with
  `rawInput {server, tool, arguments}`; claude-acp: tool name
  `mcp__<server>__<tool>`). Pane ids of the same workspace show as pane names.
  codex-acp 1.11.0 sent only the tool call id, kind and status in the
  request (2.6.0 adds the title and `rawInput`); the engine judges every request on the tool call as last reported
  by `session/update` in the same prompt, overlaid with the request's own
  fields. An `execute` request with neither a command nor this shape is refused.
- A user's `allow_always` selection applies only to this pane (DECIDED,
  Caio 2026-09-10), and only to a request that is the same and is shown the
  same way (title, command, arguments and changes).
- Only an agent that announces no modes gets the engine's own `ask`,
  `accept_edits` and `allow_all` modes, enforced by answering its requests
  (`accept_edits`: `allow_once` for a file write within the worktree).

## 5. Capabilities the engine offers the agent

- `fs/read_text_file` and `fs/write_text_file`: yes, restricted to the pane
  worktree. A path may be any spelling of a file whose real path is inside it,
  also one through a link. Refuse the others with an error that names the
  worktree.
- `terminal/*` (the agent asks the client to run a command and read its output):
  **DECIDED (Caio, 2026-09-10): yes.** The command runs in a Soyeht terminal
  attached to the pane, and output appears as a terminal line within the conversation.
  This is what a terminal multiplexer does best; chat-only apps declare `terminal: false`.
- Elicitation (structured user questions): yes, becomes the same question event as permission.
- Subagents: yes, as `subagents: {}` (the ACP draft) and as the JetBrains AIR
  `_meta.jetbrains.air` capability `nativeSubagentSessions`. The published ACP
  TypeScript SDK drops the draft field while parsing `initialize`, so the
  pinned adapters only see the `_meta` form; without it they flatten subagent
  tool calls into the parent session (Claude) or omit subagent activity
  (Codex).

## 6. Resume after restart

The engine stores `sessionId` + `cwd` + harness + version. On startup:
- v2: `session/resume` without replay (the engine already has the transcript);
  request `replayFrom: start` only if the local transcript is corrupted.
- v1: `session/load` with the ID.
- On failure (method missing, ID not found, agent updated): `session/new` +
  contract 01's continuation package + system comment “native session lost;
  continuing with the latest messages”. Never fails silently. The package is the
  last messages of the pane's own transcript, queued ahead of the prompts that
  were already waiting, so the new session runs it first; a pane that had said
  nothing, or whose queue is full, gets the new session and the comment “native
  session lost; opening a new session”. The same recovery follows three forms of
  the failure, each seen from an adapter: the method is missing (`-32601`), the
  session is not found (`-32002`), and an internal error (`-32603`) whose
  `data.details` says no rollout was found for the thread, which an adapter gives
  for a session it opened and was never prompted in. `pane.session_lost` carries
  the adapter's message and detail as `reason`, reduced to printable characters
  and at most `modelRefusalReasonBytes` bytes (`maxLength` 4096 in the contract),
  since it can name a path and reaches every device.

## 7. Login

`authMethods` from `initialize`: `terminal` type = the engine opens the same
binary with login arguments in a raw terminal pane for the user to authenticate,
then relaunches the agent; `agent` type = `auth/login` through the protocol.
Until logged in, the pane shows “login required” with a button.

The command line of a sign-in terminal is the harness's command, the pinned package when the
command is a package runner, the catalogue entry's `terminalAuthPrefix` (empty for every entry but
one) and the method's `args`. The launch's own arguments (`--acp`) are not part of it. The prefix is
for a method whose `args` are an argument of a subcommand: the Antigravity command line (`agy`)
offers `["--login"]` and signs in with `agy acp --login`, and `agy --login` is refused by its
parser, so its entry has the prefix `["acp"]` (ADR 0192). The prefix comes from the catalogue,
never from the agent's answer.

An `agent` method that the person pressed is remembered for the harness, durably. Some
agents ask every process for it, so the engine sends the same `authenticate` request to each
new process of any pane of that harness, and to the candidate of a switch into it, before the
capability probe or the session (ADR 0098, ADR 0100). The method is sent only while the agent
still offers it as an `agent` method. A refusal, and signing out, forget it and the pane asks
again. Only the method id is stored.

A zero exit status from the login terminal is not proof of sign-in. The engine
closes that terminal, with `pane.auth_finished {ok: true}`, only after the
relaunched agent opens a session. If the command fails, is interrupted, or exits 0
while the agent still requires sign-in, the terminal and its output stay open for
review and `pane.auth_finished {ok: false, reason}` says what happened.

The login terminal is a plain supervisor-owned process. Only three things end it:
the person finishes it, the person cancels it (`pane.auth.cancel`, which closes
the terminal and its process) or closes its terminal, or the supervisor itself
stops. A second `pane.auth.start` while it runs returns the same terminal. The
agent process dying during a login does not end the login: when the login exits
0 the agent is restarted, whatever state it was in. The agent pane publishes the
state in `agent.login {phase: waiting|verifying|signing_out, terminalPaneId?}`
so every client shows a running sign-in, a sign-in being checked and a sign-out
in progress. Every ending of a sign-in without a sign-in says why in
`pane.auth_finished.reason`: failed or interrupted, terminal closed, cancelled,
or lost because the supervisor restarted. The engine writes an
`engine.sign_in_ended` log record with the exit code and cause.

### Waiting for sign-in

A pane that needs sign-in keeps the person's prompts. The prompts of the person
that cannot start are written to the transcript at once, followed by a `system`
message that says the agent waits for sign-in and that sending another prompt
checks again (one message for each batch of prompts recorded together). A queued
prompt is written once: starting it later does not repeat it. A reopened session
that is loaded replaces the transcript with the agent's replay, so a prompt that
had been written but did not start is written again when it starts. A prompt of
the person sent to such a pane, with no sign-in running, restarts the agent so
that it reports whether it still needs a sign-in; an automatic prompt only waits.
A sign-in repaired outside Soyeht (the person signed in with the agent's own
command) therefore recovers on the next prompt, without closing the pane, and
the queued prompts run in order. While a sign-in runs, a prompt only waits.

### Switching account and signing out

A pane that is signed in offers the same flow as an account switch:
`agent.reauthMethods` lists the terminal methods and `pane.auth.start` accepts
them. The running session is untouched while the person is in the browser. A
successful login restarts the agent, which reopens the same session with
`session/load`, so the history stays and the new account is used. A failed,
cancelled or lost switch leaves the session and its account as they were. The
engine refuses a switch or sign-out while a turn or configuration change runs
(`pane_busy`).

An agent that advertises `agentCapabilities.auth.logout` also gets
`agent.canSignOut` and `pane.auth.logout`: the engine sends ACP `logout`, then
restarts the agent, which reports that it needs a sign-in and offers the methods
again. The session id is kept for the next sign-in.

## 8. Derived pane state (input to contract 05)

`working` = between prompt acceptance and `idle`. From prompt acceptance until the
first parsed turn output, the pane quietly shows the durable elapsed wait. After
`noSignalSec` (90 seconds), `no_signal` escalates the presentation
without ending the turn. Parsed message/thought, tool, plan, agent request or final
response permanently clears the wait for that turn; a long turn that has started
streaming remains healthy. Usage, configuration, mode and unknown notifications do
not clear the wait: a three-minute capture of the observed wedge emitted catalogue
and accounting updates without producing turn output. This errs toward a
non-destructive notice; no automatic cancel or restart may be attached to it.
The parsed protocol activity decides the state; the clock decides only when the
same state is presented more urgently. An explicit permission or elicitation
request instead enters `waiting_for_you` and renders its question card, so a turn
blocked on the person is never reported as merely quiet.
Wall-clock sleep remains part of the elapsed wait because the prompt stayed active;
a backward clock jump clamps the display to zero. The person may keep waiting or
cancel; silence never cancels automatically. The one operation with a deadline of its own
is a harness switch (`harnessSwitchTimeoutSec`, 90 seconds, a separate limit that happens to equal
`noSignalSec`), and the deadline covers the start of the new agent and its first sign of work on
the package (R16), never the turn that follows: without that sign the switch is abandoned and the
original session restored, and until then the pane is
locked and the switch cannot be cancelled. The same `noSignalSec` threshold has
one meaning in both paths: the engine cannot confirm useful progress. Without an
active prompt that means no protocol signal; during a prompt it means no parsed
turn output, even when irrelevant protocol noise continues. “waiting for permission”
= open request; `idle` = `idle`; “cancelling”; “no signal” = live process,
open turn, no parsed turn activity for N s; `dead` = process exited.
`stopReason` and the last message feed the card's state phrase.

## 9. Client events

`pane.session_started {harness, version, options}`, `pane.update {...}` (one
per `session/update` type), `pane.turn_ended {stopReason}`,
`pane.permission_requested {requestId, title, options}`, `pane.permission_answered
{requestId, by: mac|iphone|rule}`, `pane.queued {n}`, `pane.queue.paused`,
`pane.queue.resumed`, `pane.session_lost {reason}`,
`pane.needs_login`.

## 10. Excluded scope

Raw terminal (another contract); `session/fork` (unstable); HTTP transport
(protocol draft); engine as an ACP server for clients (noted, not decided).

## Pending closed-choice questions

1. DECIDED: yes, the command appears and runs inside the pane.
2. DECIDED: queue.
3. DECIDED: “always allow” applies only to this pane; per-pane mode menu
   with the harness's own modes (ADR 0070).
4. DECIDED: probe once per binary version and store; runtime failure uses
   the fallback (new session + notice).

## Review applied (2026-09-10, findings R03, R04, R12, R14, R15, R16, R17, R25)

**R03 · v1 and v2 have different lifecycles; the engine normalizes both.**
| | ACP v1 (what the ecosystem speaks today) | ACP v2 |
|---|---|---|
| turn end | the `session/prompt` RESPONSE arrives at the end and carries `stopReason` | immediate empty response; end comes through a `session/update` state `idle` with `stopReason` |
| cancel | `session/cancel`; prompt response arrives with `stopReason: cancelled` | same, but `idle`/`cancelled` arrives through an update |
| resume | `session/load {sessionId, cwd}` (replays history through updates) | `session/resume {sessionId, cwd, replayFrom?}` |
| permission mode | `session/set_mode` OR configuration option | configuration option only |
| agent-requested files and terminal | `fs/*`, `terminal/*` exist | removed from the core (become extensions) |
| login | `authenticate` | `auth/login` |
Rule: the engine has ONE internal lifecycle (prompt accepted → working → ended with reason) and one adapter per version. In v1, “ended” = prompt response; never wait for `idle`. On v1 cancellation, wait up to 10 s for the prompt response before killing, sending `session/cancel` again every second meanwhile. The first delivery implements v1 fully; v2 only when a real harness responds 2 to `initialize`.

**R04 · reconnecting to a live harness is not resuming a session.** After engine restart (contract 07), the engine↔ptyd channel delivers: harness instance ID, generation and unanswered harness requests (permission, `fs/*`, `terminal/*`) with sequence numbers. The engine answers those pending requests from persisted state; a request with an ambiguous effect (e.g. write completed, response not sent) is marked for reconciliation and never blindly repeated. On this path the engine does NOT call `session/new` or `session/resume`. `session/resume` is only for a dead process (ptyd or machine restarted).

**R12 · states.** Single enum (contract 05 §1): `starting`, `working`, `idle`, `waiting_for_you`, `cancelling`, `no_signal`, `recovering`, `dead`, `unknown`. `waiting_for_you` exists only while a permission or elicitation request is open; never derived from silence. `no_signal` is a suspicion with source and confidence; it neither releases work nor clears an open request. A pane starts in `starting` and becomes `idle` once its agent session is open (`pane.session_started`) and no turn runs; it does not wait for a first turn.

**R14 · permission requests have identity and deadline.** Engine `requestId` (not the native ID), bound to generation and turn. The first valid response wins. On expiry (30 min), cancellation or session switch: the engine closes the request, responds `cancelled` to the harness and publishes `pane.permission_answered {result: expired|cancelled}`; the attention inbox shows “permission expired” with a “resume” action, never the old question.

**R15 · modes, accept edits, elicitation.** The mode menu shows a value only after the harness confirms it (ADR 0070). The engine's own accept edits, used only for agents without native modes, approves automatically only when the advertised option has `kind: allow_once` AND the request is recognizably a file write within the worktree; any doubt means asking. `allow_once` is the category (`kind`), not the literal ID. Elicitation (a question with fields) is a separate request with its own schema, never answered by any mode.

**R16 · switching, configuration and cancellation are serialized per pane.** During a harness switch: the prompt queue freezes; the continuation package includes the queue; the old harness is terminated only after the new one accepts the first prompt. ACP does not acknowledge a prompt (its response is the end of the whole turn), so the new agent has accepted the package at the first of these it sends after it: output of the turn (a message, a thought, a tool call, a plan, a subagent), a request to the engine, or the response itself when it is not an error (ADR 0226). Usage, configuration, mode and command updates are not acceptance. The switch commits there: `pane.harness_switch_done` and the reply go out, and the pane is `working` on the first turn of the new agent, which is a turn like any other (its output is in the transcript, its requests follow the pane's rules, the person can stop it, prompts queue behind it, and `pane.turn_ended` ends it). Without a package (nothing was said before the switch) it commits when the session is open and configured, and the pane is `idle`. Before the commit, an error response to the package, the end of the process, a request the new agent makes while its session is opened and configured, or `harnessSwitchTimeoutSec` with no sign fails the switch: the original process never stopped and goes on in its session, the queue is given back (`pane.harness_switch_failed {restored}`), and the package is never sent twice. What the new agent announced while it started (commands, usage, configuration, mode) is the pane's after the commit. The queued prompts the package carried leave the queue at the commit; when the first turn ends with an answer they are done, and when it ends in an error, a refusal or an interruption, or its process is lost, they return to the front of the queue in their order and the queue waits for the person (`pane.queue.paused` with the reason `interrupted`), since the agent may have acted on some of them. An engine restart before the commit restores the original session; after it, the pane is on the new agent and the turn goes on, or is recovered, as any turn a restart meets. `pane.config_changed` reports `sessionPreserved`.

**R17 · transcript = normalized messages, not raw notifications.** The engine records every accepted prompt (`user` role, `promptId`) and agent messages assembled from chunks (`assistant` role, `localId`, `generation`, `seq`, `complete`). **The person's message is always on screen.** From the moment the engine accepts a prompt until its turn ends, every client that shows the pane shows the message: in the waiting list while it waits, in the transcript from the start of its turn, never in both and never in neither, exactly once, and in the same place after a reload. It comes from the engine's stored row, never from a copy the client kept. The engine records the row once, in the commit that takes the prompt out of the queue, so before any output of the turn; what the adapter repeats of it during the turn, early, late or never, adds no message and moves none. No `pane.update` carries the row: the `pane.queued` and the `pane.updated` of that commit (its `agent.activePromptId` names the prompt) say that the turn started, and a client that shows the pane reads the transcript then, not at the first output or when the turn ends; a client that does not show it reads it when it does. Output that arrives before that read lands goes below the message. In a pane too short for everything, the notice that no output has arrived gives its room to the message, never the other way round: it is drawn whole, else in one row, else not at all, never cut, and it is not dropped while it holds the only control that stops the turn; a request that asks for an answer still comes first (not yet in the Windows and Linux client, whose transcript takes what its cards leave). A prompt whose row is written before its own turn starts, and that still waits, is the one exception: it is in the transcript and in the waiting list, where it can be removed (one that waits for sign-in, above the notice that explains the wait, and one that came back from a harness switch). The queued prompts that the package of a harness switch carries get their rows in the commit of the switch (R16), after its marker and in their order. A row written before the prompt's own turn starts (one of these, or one that waits for sign-in) has no `promptId`, because the prompt can still be in the queue, and the prompt gets no second row when it runs. A prompt that a switch gave its new agent, and whose turn ended without an answer, keeps its row and is again in the queue, where the person runs it or removes it; if the agent then asks for sign-in, the notice that explains the wait follows the row. A prompt queued by another pane through `agent.message` (an agent pane, or a terminal pane that presents its binding, in any workspace) keeps its sender as `agentMessage {paneId, name, harness, kind, workspaceName}` in the queue and the transcript, with `kind` `agent` or `terminal`; clients label the bubble with the sender's name, never "You". The `pane.queued` event of that prompt carries the same `agentMessage` and the recipient's `paneName`: for `messageFlowMs` the sender's header reads `→ <recipient>`, the recipient's reads `← <sender>` and its pane is lit without taking the focus (ADR 0188; an event older than that is a reconnect's replay and shows nothing; `vectors/agent-message-flow.json`). Only the prompt sent to the harness adds the header `[sender → recipient · m:ID]` and a newline before the words (ADR 0165), so no bubble shows it: the names are the panes' names reduced to one line of at most `agentNameChars` characters without `[`, `]`, `(`, `)`, `·`, `→` or `@`, the first character is always `[`, and `m:ID` is a short message id the engine resolves (`inReplyTo` of `agent.message`). The header carries no pane identifier and no reply route: the instructions and the tool descriptions of the pane's own `soyeht-workspace` MCP server say once that a prompt with this header is answered with `message_agent` to that name. The engine reduces the words and every name to printable characters, newline and tab (no control, format, private-use or unassigned code point), puts a space in front of a line of the words that is shaped like a header (only the first line of what a harness receives is one), and a reply (`inReplyTo`) goes to the pane that wrote the message it answers, in whatever workspace, otherwise a name that one pane of the sender's own workspace carries (an agent pane, or a terminal pane that runs a known harness) is that pane, while a name two panes carry across the workspaces is an error that lists them, never the first. A native replay of that prompt is folded back into the attributed form. A prompt from an agent is never queued into a pane whose current mode is full access (`forbidden_role`): what an agent sends is text it read somewhere, and a pane that approves everything would act on it with nothing left to ask. A message for the harness of a **terminal pane** joins no prompt queue: the engine reduces its words by the same rule and stores it in the table of terminal messages (contract 07 §2) in the order it accepts them, with no rule on the harness's mode, and answers a `delivery` and its `reason`. Nothing types it yet, so it stays `queued`, publishes no event and is in no transcript; contract 08 holds the bound, the size and the refusals. `session/load`/`resume` replay reconciles by identity (same generation and seq) or replaces the bounded section, never duplicates. `prompts/harness-switch.en.md` is rendered only from the body after `---`; single literal substitution of each `{{field}}`; if metadata alone exceeds 16,000 characters, error (never a package without a message).

**R25 · probing in a disposable session.** The §2.3 probe runs in its own session with valid parameters, a 10 s deadline and cleanup; results are classified as `worked | unsupported | unauthenticated | inconclusive`. Only proven `unsupported` or proven session loss triggers the fallback (new session + package); timeout or a parameter error does NOT restart a conversation.

## Addendum (2026-09-11, decided by Caio after the benchmark)
**Steer.** A message queued while the agent is busy (§3) can be promoted
by the user with the "Send now" action only after a disposable fingerprint
probe has proved a reviewed harness-specific steering operation. Standard
ACP v1 does not define that operation, so slice 2 exposes no steering method
or event and disables the action with the tooltip "this agent only reads new
messages between turns". The method and its `{promptId}` event
must be added together with the first proven adapter. The queue pauses by itself
when the user cancels the current turn (⌘.) with messages waiting, and shows "queue
paused because you interrupted" with a "Resume" button; nothing is sent until the user
resumes. An interruption holds only what already waits: a cancel while no turn runs
(`cancelling: false`) interrupts nothing, and a cancel with nothing queued holds nothing, so
the next message the person sends runs at once, as it does in the plain CLI. When the
person removes the last waiting message of a paused queue, the engine gives the queue back
(`pane.queue.resumed`), so an interruption never leaves an empty queue paused.
A harness switch the person asks for holds the queue while the new session starts and gives it
back when the switch ends, done or failed: `pane.queue.paused` and `pane.queue.resumed` both carry
the reason `harness_switch`, and the pause is not an interruption. A queue an interruption was
already holding stays paused through the switch, and the continuation package leaves its messages
queued: the person chose to hold them, so they wait for Resume and are not carried to the new
session. "The switch ends" is its commit or its failure, not the end of the new agent's first turn
(R16). Once no switch is in progress an empty queue is never left paused; if the switch ends
with nothing waiting, it publishes one `pane.queue.resumed`. The pane takes no prompt and no
`pane.queue.resume` until the switch ends, so the only pause with nothing waiting is a switch in
progress, and it draws no card on any client: "0 queued" with a Resume button that cannot work
would help no one.
Slice 2 events are `pane.queue.paused` and `pane.queue.resumed`.

Changed since: a cancel while no turn runs interrupts nothing only when none is about to begin
either. A `pane.cancel` that arrives after a prompt was queued and before its turn begins cancels
that prompt: it is not sent to the agent, it is recorded and ends as a cancelled turn does
(`pane.turn_ended` with the reason `cancelled`), the answer says `cancelling: true`, and the messages
behind it are held. So a `pane.cancel` meant for a turn that has just ended by itself takes the next
queued message, which stays in the transcript as cancelled. A prompt that waits for the person (a
paused queue, one a draft holds, a pane that needs sign-in or whose agent stopped) is not about to
begin, and the engine's own continuation package is not cancelled this way.

When the package is next and anything else waits behind it, the cancel holds the queue: nothing
leaves it, the answer says `cancelling: false`, and one `pane.queue.paused` tells the clients. A
restart of the engine does not end the hold. Resume sends the package first and then the rest, so
the new session has its context. A pane that needs sign-in and one whose agent stopped keep their
queue as it was. A draft does not: Stop holds the queue while the person writes too, or the work
would begin as soon as the draft runs out. The prompt a move starts its arrival with runs although
the queue is paused (contract 26, section 6.4).

The package is not a message that waits, so an interruption never leaves a queue paused with only
the package in it: a cancel then holds nothing, and when the person removes the last other message
of a paused queue, the engine gives the queue back and the package runs. No client lists, counts or
removes what the engine queued this way: `pane.queue.list` and `pane.queued` leave it out, and
`pane.queue.remove` with its id answers `removed: false`, as for an id that is not in the queue. The
`agent.queue` of a snapshot differs on purpose: it is what the pane still has to do and carries no
text, so it names the package too, and whoever waits for the pane to rest sees that a turn is still
to come.

**Context meter.** The agent pane header shows a small ring with the
fraction of the model's context window in use, only when the harness
reports both the used and the total (`usage` update with both fields).
When either is missing, nothing is drawn: no ring, no placeholder. The
ring turns to the `warning` token above 75 % and `danger` above 90 %.
Clicking it offers "Compact context" when the harness supports it
(contract 02 capability) and otherwise shows the numbers only.
