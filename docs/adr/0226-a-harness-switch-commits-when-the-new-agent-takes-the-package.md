# ADR 0226: A harness switch commits when the new agent takes the package

- Status: accepted
- Date: 2026-12-24

## Context

ADR 0067 keeps the old process and session "until the candidate accepts its first prompt", and says
that "only that acknowledgement commits the new harness". The first prompt is the continuation
package. The engine took the response to `session/prompt` as the acknowledgement, but in ACP that
response is the end of the whole turn. So a switch lasted as long as the new agent's first turn:

- a switch took 44 seconds with nothing on the screen, and what the new agent said and did in that
  time was thrown away;
- a permission, a file read or a terminal the new agent asked for in that turn failed the switch
  as unexpected traffic;
- `harnessSwitchTimeoutSec` ran on during the turn and could restore the old agent while the new
  one was visibly at work;
- the command list an agent announces once, when its session opens, was lost.

## Decision

1. **The new agent has taken the package at its first sign of work on it**: output of the turn
   (`Update::is_turn_output`, the classification that already tells a working agent from a silent
   one), a request, or the response itself when it is not an error. ACP has no earlier
   acknowledgement, and an agent whose credentials or quota are refused answers with an error before
   any of these. Usage, configuration, mode and command updates are not signs:
   a wedged adapter sends them.
2. **The switch commits there.** `pane.harness_switch_done` and the reply go out, the old process is
   retired, and the pane is `working`. The turn is the pane's: the call was sent with the identity of
   a prompt of the pane, so its driver finds the turn running and needs no second path for it.
3. **The driver starts reading at the end of what the switch took in.** The switch looks at the
   records that follow the package and consumes none, so the first words, or the first request, reach
   the pane as any record does.
4. **What the new agent announced while it started is kept.** Configuration and mode apply to the
   candidate at once, so the options asked for and the mode ceiling are weighed against the session
   as it is. The other updates wait, within the bound of the updates held before `session/new` is
   answered, and are applied at the commit.
5. **Before the commit nothing changed.** An error response, the end of the process (also in the
   read that holds output), a request while the session is opened and configured, or the deadline
   restores the old agent. Once the read with the last answer of that handshake has been taken in,
   what the new agent sends counts as a sign, also in the moment before the package is written to it:
   the two cannot be told apart in what was read, and an agent that speaks by itself then is at work.
   The deadline is looked at after the output that was read, so an agent that began in time is not
   given up for being read late. It never ends a turn that has begun.
6. **The queued prompts in the package are held until the turn that answers it ends** (`carried` in
   the stored state of the agent; a state without it carries none, and there is no migration). They
   leave the queue at the commit, or they would run twice. A turn that ends with an answer has
   answered them. An error, a refusal, an interruption or a lost process puts them back at the front
   of the queue in their order, and the queue waits for the person: the agent may have acted on some of
   them, and running them again is the person's choice. They count against the queue's limit
   meanwhile. The commit writes them to the transcript after the marker, so the person sees them
   while the new agent works on them (contract 04, R17); one that comes back keeps that row and gets
   no second one when it runs. A later package leaves that row out while the prompt still waits
   (contract 01), so no session is given it as delivered before it runs.
7. **An engine restart** finds the switch either before the commit, and restores the old agent, or
   after it, with an ordinary pane of the new agent whose turn is running.
8. **The answer to the package is in the transcript, also after a native replay.** Replay hid it, as
   the switch had thrown it away. The package itself stays hidden behind the handover marker.

9. **Each stage of a switch has a log line** (`engine.harness_switch_stage`: the process started,
   `initialize` answered, `authenticate` answered when it is asked, the session created, the package
   sent, accepted), and a failure its own (`engine.harness_switch_failed`, with the kind). Each has the
   time since the stage before (`durationMs`) and since the switch began (`totalMs`), which is after
   the program of the new harness was found and read, and nothing else: a warm switch still takes
   tens of seconds, and nothing said where.

No method, event, field or error code changes, only the moment the events go out.

## Trade-offs

- A new agent that fails after its first sign (no quota in the middle of its first answer) leaves
  the pane on the new agent with an error, where it used to come back to the old one. The person has
  seen it start, the old conversation is in the transcript, and switching back is one switch.
- The words for a held queue are those of an interruption, whatever ended the first turn. They tell
  the person what to do, and the transcript says what happened to the turn.
- No `pane.queued` event says that the prompts in the package left the queue. The clients read the
  pane again on `pane.harness_switch_done`, and the queue with it.
- After the switch is stored, the engine still hands the new agent's output to the pane. An error there
  would be taken for a failed switch and retire the process the pane now runs on. Nothing is known to
  cause one: the output is placed at the end the pane has at that moment.
- ADR 0067 says a task dispatch to a live pane uses this transaction. No dispatch path uses it today
  (a dispatch opens its own pane); one that did would have to expect a pane that is `working` on the
  package when the switch is done, and to queue its own prompt behind that turn.
