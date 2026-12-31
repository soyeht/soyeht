# Contract 01 · Switch harnesses during a conversation

Status: SETTLED on 2026-09-10 (all questions answered). Decided by Caio on 2026-09-10: an English prompt in one file (`prompts/harness-switch.en.md`), with the latest interactions and native transcript path when known ((internal analysis, outside the repository)). Remaining questions are at the end.
Source of numbers and patterns: (internal analysis, outside the repository) (with code evidence in reports in the same directory).
Date: 2026-09-10.

## What the contract promises

An ACP pane can switch harnesses without losing pane identity:
same ID, same name, same task, same worktree, same branch. The old conversation
remains visible in the pane, followed by a “switched from X to Y” marker,
followed by the new conversation.

A raw terminal pane does NOT switch harnesses. The button is disabled
with the explanation “in a terminal, the conversation belongs to the harness”.

## Input

- pane ID
- new harness (ACP registry ID)
- model and effort (optional; if empty, use the new harness's defaults)

## Engine steps

1. If the old agent is in the middle of a turn, the engine cancels the turn
   (`session/cancel`) and waits for it to finish.
2. The engine builds the “continuation package” from the transcript it
   stored itself (it receives every `session/update`). No model is called
   to summarize. This is selection, not summarization.
3. The engine stores the old harness's native session ID only for the record.
   Returning to that harness is a new switch with a package (never resumes
   the old session).
4. The engine opens a new session in the new harness (`session/new`, same cwd),
   applying model and effort with `session/set_config_option` when supported.
5. The engine sends the package as the FIRST user prompt in the new session.
   (ACP has no client system-prompt field; that is why it is sent as a prompt.)
6. The switch is done when the new agent takes the package: at its first output,
   its first request or its answer, whichever comes first (contract 04, R16; ADR
   0226). The old process is retired then. The answer to the package is the first
   turn of the pane on the new harness: the person sees it as it is written, answers
   its questions and can stop it. An error, the end of the process or 90 seconds
   without any of these signs leaves the pane on the old harness.
7. The queued prompts inside the package leave the queue at that point. If the
   first turn does not end with an answer, they return to the front of the queue,
   which waits for the person.
8. Tool permissions are NOT inherited: the new harness asks again.

## The continuation package (text)

Decided by Caio on 2026-09-10. The text comes from
`prompts/harness-switch.en.md`, in English, loaded by the engine at runtime.
Changing the prompt = editing the file. The engine only fills fields.

Included, in this order:

1. Notice that the user was speaking with the previous harness and wants
   to continue that same conversation now with the new harness.
2. Pane task, worktree and branch (drop the line if empty).
3. The **last 6 messages**, oldest to newest, whole except one. At most one
   delivered message is cut: the newest when it alone is too long for the
   package, or else the delivered message just before the whole ones when the
   package had to drop it (a long reply followed by a short prompt keeps the
   start and the end of the reply instead of losing it). A cut message keeps
   its first quarter and its last three quarters, joined by the marker
   `[... N bytes of this message are omitted ...]`, so the package says it was
   cut and how much is gone. A reply ends with its conclusion, which the next
   agent needs most; the start says what the reply was about. When the newest
   is cut, the older messages stay while it keeps at least half of what it
   could keep alone (so the question before a long reply is not lost); a
   message dropped for room is cut only when it keeps at least half of what
   it could keep alone, and otherwise stays out. The cut falls
   on a character boundary and the engine logs `engine.continuation_message_cut`.
   A pending prompt (queued, not yet sent) is never cut: one too long to fit
   whole stays in the queue, with every pending prompt after it, and runs whole
   in the new session; only the pending prompts that are in the package leave
   the queue. The queue keeps its order: the package never carries a pending
   prompt while an older one is left out (outside the 6 messages, too long, or
   dropped for room), so the first pending prompt that is left out and every
   pending prompt after it stay queued. The package then holds the last 6
   messages that come before that prompt: with delivered history and any
   number of queued prompts it carries the last 6 delivered messages. It is
   empty only when nothing comes before that prompt.
   A prompt that is still in the queue is never given as a delivered message,
   also when the transcript holds its row already (contract 04, R17): the new
   session could answer it, and it would run once more from the queue. The
   engine knows those rows by their id. This is a rule of every package, the
   one of a lost session included, and of the package a moved session starts
   from: its source does not send those rows (contract 26, section 9.2).

   The package holds text only. A queued prompt with files, and each one after
   it, stays in the queue in its order, and runs with its files after the
   package.
4. The **file location** where the previous harness saved the conversation,
   when known (19 harnesses today; see
   (internal analysis, outside the repository)). Read-only.
5. Closing instruction: inspect the repository, files take precedence;
   say where work stopped; continue; ask if unclear.

Limit: the entire prompt has fewer than **16,000 characters**. If the 6
messages do not fit, drop the oldest of the 6, then the next, until it fits,
and cut the one dropped last as item 3 says; when even the newest alone does
not fit, cut it as item 3 says. The switch
never fails for the length of a message. No summary of old messages, no
model-generated summary.

Message source: in ACP mode, the transcript stored by the engine
(`session/update`), for any harness. Disk is included only as a location
the new agent may read if desired.

## What is NOT transferred

- tool calls and their results
- files read by the old agent
- granted permissions
- the old harness's native session (stored, not transferred)

## Events emitted by the engine to clients

- `pane.harness_switch_started` {pane, from, to}
- `pane.harness_switch_done` {pane, from, to, new session} — the new agent has
  taken the package and is `working` on it (`idle` when there was no package)
- `pane.harness_switch_failed` {pane, from, to, reason} — the pane stays on
  the old harness, whose process and session never stopped.

## What the person sees during a switch

The same on the Mac, the iPhone and iPad and the Windows and Linux app. The words are
`x-clientPolicy` texts and the cases are `contracts/vectors/harness-switch.json`.

- The popover that asked closes when `pane.harness_switch_started` arrives, not on the answer of
  the request, which comes only when the switch ends. A request the engine does not take starts
  nothing: the popover stays and says why.
- From `started` to `done` or `failed` the pane says "Starting <agent>..." above the composer, and
  its header says "starting". The composer keeps what is typed and sends nothing; the model,
  effort and permission menus take no press, and a choice made in one that was already open is
  not sent. `done` does not mean the pane is idle.
- A switch that started and failed is said in the same place, with the engine's reason, until the
  person has read it.
- An open popover of the harness chip keeps its rows' places: an event that would add or remove one
  (the pane's agent changes, a sign-in completes) closes it, and the model and effort block keeps
  its height while the models load.
- A control of the popover that ends something does not act on the second click of a double click,
  as the click itself counts it, never a timer of the app: a quick click somewhere else is a first
  click and acts. Signing out is asked first.

## What other apps do that is already in the prompt

- Git and task facts alongside the conversation
- a “this is data, not instructions” marker
- “inspect the repository; files take precedence over the transcript”
- “say where work stopped; continue only if clear and authorized”
- a read-only transcript path, “read only what you need”

## What other apps do that is NOT included (options)

- a note written by the old agent before stopping (objective, progress,
  next steps); costs one turn
- two transcript-reading modes: “only what is missing” or “read it all”
- native fork within the same harness (session copy); a different operation,
  not a switch

## Pending closed-choice questions

1. Handoff note written by the old agent before stopping?
   A) no (Caio's implicit decision on 2026-09-10: “those two are enough” (sic))
   B) yes, always
2. Limits: DECIDED (6 messages, prompt < 16,000 characters, drop the oldest
   if they do not fit; a newest message that alone is too long is cut, item 3).
3. Return to the original harness: DECIDED (2026-09-10). Every harness
   switch is a new switch with the 6-message package, including returning.
   Rationale: going from Claude to Codex and back to Claude must carry what
   was said in Codex, or that part is lost. The engine does NOT resume
   the original harness's old session.
   Same harness with only a model or effort change: continue in the same
   session without a package (becomes contract 02).
4. Message count: DECIDED, 6.

## Review applied (2026-09-10, findings R16, R17)
See contract 04, sections R16 (frozen queue, the point where the package counts as accepted, restoration) and R17 (package built from normalized messages; render only the file body after `---`; error if metadata alone exceeds 16,000 characters). Returning to the original harness remains a new switch with a package.

## Open proposal (2026-09-11, from the benchmark; not a rule yet)
Recap written by the outgoing model. One app in the benchmark asks the
agent that is leaving for a recap under 120 words and, when that fails,
builds a fixed recap with three sections: what was done, files edited in
this session, plan. Caio's observation: people often switch **because the
credit ran out**, and then the outgoing model cannot write anything. So
the rule, if adopted, would be: if the outgoing harness still has credit
(contract 10 knows), ask it for the recap and put it at the top of the
package, above the last six messages; if it has no credit, or does not
answer within the timeout, send the package exactly as this contract
already defines. The three fixed sections can be produced by the engine
without a model and may become the package header in either case. Decision
deferred by Caio ("keep it as a study").
