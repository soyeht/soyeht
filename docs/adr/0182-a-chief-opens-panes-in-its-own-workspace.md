# ADR 0182: A chief opens panes in its own workspace

- Status: accepted
- Date: 2026-12-11
- Builds on ADR 0166 (the avatar is the workspace's chief), ADR 0143 (an unchecked package needs a
  person's acknowledgement), ADR 0126 (a pane replies once its process started), ADR 0075 (skills),
  contract 03 (tasks, the chief and R24, the mode ceiling), contract 08 (roles) and contract 11 (`web.open`).

## Context

The product's promise is a super-agent per workspace, an avatar the person talks to. In the demo the
avatar opens the panes itself while the person talks to it: a terminal for the logs, another agent for
a side job, the file under discussion, a page. Until now the chief had two ways to start something: a
task it dispatches (an agent in a worktree, tied to a board task) and `web.open`. Every other pane was
the person's: `pane.create` is outside the table of an agent and of a chief.

## Decision

1. **A new method, `agent.pane.open`, held by role `chief` only** (contract 23). It opens an agent pane
   with a chosen harness, a terminal or an editor, in the workspace of the chief's own pane. A web
   page stays `web.open`, which already gives any agent pane the page rules (a signed-in session
   asks the person); one way to open a page is enough.
2. **Only the chief.** A plain agent is a worker for one task: it asks for work through `agent.message`
   and the board, and a worker that made panes would be a second chief without the appointment a
   person makes. This is the rule `task.dispatch` already has (contract 03).
3. **The workspace is the chief's, by construction.** The engine reads it from the bound pane. The
   request may name it, and any other id is `forbidden_role`.
4. **Bounded by what already bounds an agent.** An agent pane's mode follows the executor rule of
   contract 03, R24 (never above the chief's own, never full access, which stays a person's decision),
   no field acknowledges a package, a workspace holds a ceiling of panes
   (`chiefOpenPanesCeiling`), and the chief's calls take the rate of an agent's messages
   (`agentMessagesPerWindow` in `agentMessageWindowSec`). No approval screen is added: the person
   sees the pane appear and can close it, as with any pane.
5. **Attributed through the event every client already draws.** `pane.created` carries the chief as
   its `actor`. No client changes, and no field is added to `Pane`.

## Why a method of its own, not `pane.create` for the chief

`pane.create` has fields a program must not hold: `cwd` (any folder), `acknowledgedPackage` (a person's
consent), `cols` and `rows`, `writingKind`, and a `permissionMode` with no ceiling. Allowing it for the
chief would mean denying each of them one by one inside a method made for a person, and the next field
added to it would be open to the chief until someone remembered. The new method has only the fields a
chief may set, so what it cannot do is what its schema does not say. It opens the pane with the same
code as `pane.create` (`create_process_pane` for an agent or a terminal, the editor's own open for a
file): one way to make a pane, two doors with different keys. The cost is one method in the contract,
its two types and a tool.

## Why this is safe enough

- A chief can already start agents (`task.dispatch`) in modes within its own and open web panes; this
  adds the same reach without a task.
- It cannot start more than it holds: the mode ceiling, the package consent and the person-only full
  access are enforced where a task enforces them, by the same code. A harness in a terminal
  would start the person's own CLI in whatever mode its configuration gives, which none of them
  bounds, so a terminal pane takes no `harness` from a chief (`forbidden_role`); the chief opens an
  agent pane for it.
- It cannot type into what it opens: `pane.input` stays the person's. A shell it opens is a place for
  the person to look at, and an agent it opens takes work through `agent.message` or a task.
- The flood is bounded by the ceiling and the rate, and the person closes any pane.
- A program that is not bound as the chief (a plain agent, a terminal binding) is refused; a program
  that is not bound at all is the person's, with the person's `pane.create` (contract 08, section
  2.4).

## Not decided here

Closing, moving or arranging panes by a chief, a pane count per kind, and whether a worker may one day
ask its chief to open a pane for it.

## Amendment 2026-12-14: any harness the person has set up

The first version let a chief start its own harness or one already running, because a mode is ranked
by what a running agent of its harness announces and a harness nothing runs was refused. The demo
needs a chief that says "I'll open a Codex pane for the review" and does it, whether or not Codex runs.

Decision:

1. **The harness is any one of the catalogue that is ready.** `harness.list` says it (`setupState`
   `ready`: the program is found and the last session the engine opened on it reached ready, so it is signed
   in). A harness that is not installed, asks to sign in, failed its last start or was never started is
   refused with `harness_unavailable`. A chief does not sign a harness in, and a pane it opens starts no
   download: the acknowledgement of an unchecked package (ADR 0143) stays the person's.
   The harness is named by its catalogue id or by a name the catalogue holds for it (`codex`, `Claude Code`), because a model writes the second; a wrong name is refused with the ids to use. The check and the catalogue share one function (`setup_of` in `agents/catalog.rs`), so the two cannot disagree.
2. **The ceiling is the same, and is held by the pane.** A harness no agent runs cannot be ranked at the
   request. The request is then not refused for that, and the pane keeps the chief's ceiling
   (`agents::mode_ceiling`) and is held to it when its session opens: a mode above the chief's is replaced
   by the most permissive one within it, and a harness with none stops the pane. That mechanism already
   protects a task's executor, whose harness drops a mode it does not offer. The request is still refused up
   front whenever a running agent of the harness announces modes and none stays within the ceiling.
   Task dispatch (contract 03, R24) is unchanged: it still refuses a harness nothing runs.
3. **The chief reads the catalogue.** `harness.list`, read only, joins the methods of a chief (contract 08,
   section 2.4), and the MCP server offers it as `list_harnesses`, so the chief names a ready harness and
   says to the person when the one they want is not. Without it the chief would have to guess an id.
4. **A stop by the ceiling, and a closed pane, are not a fault of the harness.** The engine recorded any
   pane that ended `Faulted` as the harness needing a check of its setup, and closing a pane ended it that
   way. A person who closed their last pane of a harness would have found it `check_setup`, and so
   unavailable to a chief. A pane closed by a person, and one the ceiling stops, now leave the recorded
   setup as it was.

The person-visible signals are unchanged: the pane appears by `pane.created` with the chief as its `actor`
and shows its harness, the log line is `engine.chief_pane_opened` with the mode only, the person can close
it, and the pane count and the rate of contract 23 apply. Clients need no change.

Why not rank by the person's default mode, or let the chief ask for any mode and trust the harness: a
harness drops or renames modes, and a default the person set for one harness says nothing of another. The
ceiling at session open is the only check that sees the mode the harness really runs.

Consequence to know, reversed by the next amendment: with the rank rule of contract 03 a chief in a
standard mode could open no other harness.

## Amendment 2026-12-14 (second): an equal rank counts on another harness

The avatar's chief starts in its harness default, a standard mode. The first amendment's rule, that an
equal rank is allowed only as the very same mode of the very same harness, left that chief unable to open
a reviewer on any other harness: the request was refused, or the pane opened and stopped when its
session opened, having used a place in the chief's rate. The owner needs the default chief to open a
reviewer on another harness, so this is decided on the product side (and the owner can reverse it):

1. **A pane a chief opens may run, on another harness, in any mode whose announced kind is at or below the
   chief's own rank.** An equal rank counts there. A rank groups modes that differ on one harness, which
   is why the chief's own harness keeps the strict rule (the very same mode, or below); on another
   harness no mode of the chief's is being compared. A chief in a standard mode opens another harness in
   its standard modes and in any plan or read-only mode below them.
2. **Full access still never comes from a chief that is not itself full access**, and a mode with no
   announced kind stays as contract 03, R24 has it. A chief whose own mode has no announced kind has no
   rank to match, so the new rule does not apply to it.
3. **Task dispatch is unchanged.** The new rule belongs to the ceiling of a pane a chief opens
   (`ModeCeiling::of_opened_pane`); a task's executor keeps R24 as it was. Moving R24 the same way is its own
   decision.
4. **A refusal comes before anything is counted whenever the mode can be known**, which is the case
   when a running agent of the harness, or a pane of it the person closed, announced its modes. A harness
   with no such agent cannot be ranked until its session opens; that is the only case where a pane can
   still stop at session open, and it counts.
5. **The refusal says what to do.** It lists the modes of the harness the chief may give. When the
   mode refused is the harness's default and not one the chief named, it says to name one in
   `permissionMode`. A rescan of `harness.list` is the person's: a chief that asks for one is refused.
6. **A harness is its catalogue id.** A person-added entry that runs the same program as the chief's own
   is another harness, so the chief's pane on it counts as another harness, still within the same rank.
