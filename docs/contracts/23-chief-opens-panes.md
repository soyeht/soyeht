# Contract 23 · A chief opens panes

Status: v1, built; amended: any harness the person has set up (section 4.1). Decision: ADR 0182 and its amendment. Built on contract 03 (tasks, the chief and R24, the mode ceiling), contract 08 (roles
and the wire), contract 11 (`web.open`) and contract 19 (the avatar, whose pane is the workspace's
chief).

The chief of a workspace (its super-agent, the agent pane the person appointed with `pane.role.set`, an
avatar's pane included) can open panes in its own workspace by itself: another agent to work beside
it, a terminal, an editor on a file, a web page. The person sees each pane appear, and which agent
opened it. This contract says what the chief may open, where, and what bounds it.

## 1. What exists, and what this adds

| Kind | How a chief opens it |
|---|---|
| Agent pane for a task | `task.dispatch` and `task.create` with `dispatch` (contract 03): a worktree, a task, an executor. Unchanged. |
| Web pane | `web.open` (contract 11), which any agent pane holds, with its page rules. Unchanged: this contract adds no second way to open a page. |
| Agent pane with no task, terminal, editor | **`agent.pane.open`**, new. |

`pane.create` stays the person's: a chief that calls it is refused with `forbidden_role`, like any other
method outside its table (contract 08, section 2.4).

## 2. The method

`agent.pane.open {mode, harness?, name?, model?, effort?, permissionMode?, path?, workspaceId?,
idempotencyKey}` → `{paneId}`.

| `mode` | Opens | Needs | Takes |
|---|---|---|---|
| `agent` | an agent pane that runs `harness`, a worker (`pane.role.set` can make it a chief later, by the person) | `harness` | `name`, `model`, `effort`, `permissionMode` |
| `terminal` | a terminal in the workspace folder | | `name`; a `harness` is refused (section 4.2) |
| `editor` | the editor on a file of the workspace, as `pane.create` of that mode does | `path` | |

Fields the person's `pane.create` has and this has not: `cwd`, `cols`, `rows`, `acknowledgedPackage`,
`url`, `incognito`, `writingKind`, `writingSection`. A request that carries one has it ignored, and the
tool does not offer it. `mode` is not `web` and not `writing`: a page is `web.open`'s, and a writing
document is made by the person.

The reply is the one of `pane.create`, once the pane exists: an agent or terminal pane answers when the
supervisor has started its process (ADR 0126), an editor pane at once. A repeat of the same
`idempotencyKey` is the same pane. The pane is made by the same code as the person's, so it is stored,
recorded and recovered like theirs.

## 3. Who, and where

- Only a connection of role `chief` holds the method. A plain agent (`agent`), a terminal pane's binding
  and a person's client are refused with `forbidden_role` (a person has `pane.create`).
- The pane opens in the workspace of the chief's own pane. `workspaceId`, if given, must be that
  workspace: any other is `forbidden_role`. Nothing here reaches another workspace.
- The new agent pane is a worker with no standing of its own: it holds the methods of an agent (contract
  03) and the chief's other tools stay the chief's.
- The chief reads the catalogue to choose a harness: `harness.list` is open to it, read only, with the
  rest of the methods of its role (contract 08, section 2.4). It carries no path or credential. `rescan: true`,
  which reads the computer's environment again, is the person's: a chief that sends it is refused with
  `forbidden_role` and reads the answer the engine already holds.

## 4. What bounds it

1. **A harness the person has set up, by id or by name.** `harness` is a catalogue id (`registry.codex-acp`) or a name the catalogue holds for one harness: its name or its label, compared without case, punctuation or a trailing `code`, `cli`, `agent` or `acp` (`codex`, `Claude Code`, `opencode`, `cursor`). There is no second table: the names are the catalogue's own. A name no harness has, or that two have, is refused with `harness_unavailable` and the ids it could have meant. An agent pane runs any harness of the catalogue that
   `harness.list` shows with `setupState` `ready`: its program is found on this computer, and the
   last session the engine opened on it reached ready, so it was signed in. The chief is not limited to
   its own harness or to one that is running. A harness that is not listed, whose program is missing, or whose
   `setupState` is anything else (`sign_in`, `check_setup`, `not_checked`: nobody has started it, so nothing
   says it is signed in) is refused with `harness_unavailable`, before anything is counted or made.
   Setting a harness up and signing in is the person's: the chief cannot, and the call starts no
   download (item 3). Closing a pane, and a pane the ceiling of item 2 stops, leave the harness `ready`.
2. **A mode never above the chief's own.** An agent pane's `permissionMode` ranks at most the chief's
   mode, as a task's executor does (contract 03, R24), with one difference that is a decision of
   this contract: on another harness a mode at the chief's own rank counts as within it. A rank
   groups modes that differ on one harness (`default` and `acceptEdits` of the chief's harness are both
   `standard`), so on the chief's own harness an equal rank is still only the very same mode; on
   another harness no mode of the chief's is being compared, and the same rank is the same level of
   trust. A chief in its harness default therefore opens another harness in its standard modes, and in
   any mode below them (a plan or read-only mode). Whatever the rank, a mode that approves everything
   (full access) is the person's to give, and a mode with no announced kind stays as R24 says: only a
   chief in full access can start one. A request with no mode and no default of the harness takes the
   chief's own mode when the harness is the same, and the harness's own default otherwise. The pane
   keeps that ceiling for the sessions it opens later. The refusal is `forbidden_role`, and says which
   modes the chief may give. A mode is ranked by what a running agent of its harness announces (a
   pane the person closed still counts), and that is where this differs from a task: where the
   chief's harness or another that the engine knows has announced its modes, a mode above the ceiling,
   or a harness with no mode within it, is refused at the request, before anything is counted; where no
   agent of the harness is known (a harness that is set up and has no pane left), its modes cannot be
   ranked before a session opens, so the request is not refused for that, and counts. The pane is
   started with the chief's ceiling and held to it when its session opens (contract 03, R24, "When it
   is checked"): it is asked for the most permissive mode of its harness that stays within the ceiling
   and says so in its transcript, and when the harness has none the pane stops, says why and is dead.
   A mode above the chief's never runs, either way. A terminal pane takes no `harness`: `pane.create` of that mode runs the person's own CLI in
   the mode its configuration gives, which no ceiling here bounds, so the request is refused with `forbidden_role` before anything is counted or made. A chief that wants a harness opens an agent pane.
3. **No acknowledgement.** An agent that downloads an unchecked package starts only after a person
   acknowledged that exact package (ADR 0143). The request has no `acknowledgedPackage`.
4. **A workspace fills to a ceiling.** The call is refused with `invalid_params` while the workspace
   holds `chiefOpenPanesCeiling` open panes, of any kind. The limit on web panes of a workspace
   (`webPanesPerWorkspace`) is `web.open`'s own.
5. **A rate.** A chief may make as many calls as an agent may send messages: `agentMessagesPerWindow` in
   `agentMessageWindowSec`, counted by chief in its own key of the same table, and refused with
   `rate_limited` and the time to wait. A call counts once it passed the checks that need no process,
   whether or not the pane then opens. A repeat of a request by its key does not count again.

Points 3 and 4 hold for every way a chief makes a pane, not for `agent.pane.open` alone: a task it
dispatches (`task.dispatch`, or `task.create` with `dispatch`) opens a pane too, and is refused the same
way when the workspace is full or the window is used up. Both doors count in the same key, so a chief
that opens three panes and dispatches three tasks has used six calls of the window. A person's dispatch
is not held to either limit.

## 5. What the clients see

A chief-opened pane is announced by `pane.created`, the event every client draws for any new pane, and
the event's `actor` is the chief (`role` `chief`, its `paneId`). The pane is in the next snapshot. No
client has anything new to draw: the Mac, the iPhone and iPad, and the Windows and Linux app show it as
a pane the person opened. A client that wants to say who opened it reads `actor` of the event; the
engine keeps no other record of it.

The engine log gets `engine.chief_pane_opened` with the `mode` and nothing else.

## 6. The tool and the skill

The agent's MCP server offers the chief `open_pane {mode, harness?, name?, model?, effort?,
permissionMode?, path?}`, which calls the method, and `list_harnesses {limit?, cursor?}`, which
calls `harness.list` so the chief names a harness that is ready. Neither is offered to a plain agent or to a terminal
pane. Their descriptions are what the chief reads about when to use them; `engine/soyeht-skills/skills/
chief-panes/SKILL.md` is the longer guidance, for the harnesses that load skill folders (ADR 0075). The
guidance is text, not rules: the engine decides nothing about when a chief should open a pane. The
server's own instructions, which a harness shows its model whatever it does with tool lists and skills,
name `open_pane` and `list_harnesses` for a chief and for no other pane, so a chief does not conclude it
has no tool for it.

## 7. Not decided

Closing a pane the chief opened (the person closes it, and a worker pane ends with its task), moving or
laying out panes, typing into a pane the chief opened (a chief has no `pane.input`; it gives an agent
work with `agent.message` or a task), and a pane count per kind beyond the web panes' own.
