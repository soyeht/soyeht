# Contract 26 · Move a live agent session to another computer

Status: PROPOSED. Nothing in this file exists in the engine, the protocol or the clients yet.
Decision: ADR 0187. Built on contract 22 (remote machines, which left this out of its version),
contract 01 (the continuation package), contract 04 (the ACP session and its resume, section 6),
contract 07 (what survives a restart), contract 03 (worktrees and tasks), contract 18 (project
trust) and contract 08 (roles, attachments and the wire). Worktrees: ADR 0029. Permission modes:
ADR 0070.

Every method, event, error code, limit and text of the `move` family is new, and so are the fields
of the objects of section 9. The `move` namespace is new, so `scripts/check_doc_names.py` does not
read these names until the first one lands in `contracts/protocol.json`; from then on it checks every
one of them, and this file must then match the schema (the same arrangement as contract 17). The
names of other families (`pane.create`, `project.trust.set`, `harness.list`, ...) exist today. The
limits and texts named here are the ones the slices of section 13 add to `contracts/protocol.json`,
and their values are proposals until then.

## 1. What the contract promises

A person working with an agent on one computer can choose "Move to..." on that agent's pane, choose
another of their computers, and carry on there. The agent that was running here stops; an agent of
the same kind starts there, in a copy of the same repository on the same branch, with the changes
that had not been committed, with the conversation, and with the pane's name, model and permission
mode. The pane here stays as a read-only record that says where the session went. At no point do two
agents work on the session at once, and if any step fails the session is still here, as it was.

It is a move of one pane of one agent. It is not a copy (the source stops), not a sync (nothing is
kept in step afterwards), and not a way to move a login: the other computer's harness is signed in
by the person, there.

The move can go either way between any two machines of contract 22 that run an engine with this
contract, and back again.

## 2. Words

- The **source** is the machine the pane is on, and the **target** the machine it goes to. Both are
  engines; each is a **machine** of contract 22.
- The **carrier** is the client that holds a connection to both and runs the move (section 3).
- A **move** has an id, `moveId`, made by the carrier, and is seen by each engine as the same id.
- The **fence** is the state of the source pane from the moment the move starts until it ends: the
  agent is stopped, nothing is sent to it, nothing resumes it.
- The **arrival** is the pane the target makes: complete but not started.
- The **record** is what the source pane becomes when the move is done: its transcript and a card
  that says where the session went.
- The **old copy** is the source's folder after the move. The move never deletes it.
- A **repository key** (`repoKey`) is the credential-free, lowercase `host/owner/name` of the
  `origin` remote of a repository, the same for its `ssh` and `https` forms and with `.git` removed.
  Two folders are the same repository when their keys are equal (section 5.1).

## 3. Rules that do not change

All of contract 22, section 2, still holds. In particular:

1. **The engines do not know each other.** The target never connects to the source or the other way
   round. The carrier reads from one engine and writes to the other, with the same methods and the
   same roles as for any other request (contract 22, rule 1). The cost is that the bytes of a move
   pass through the carrier; the limits of section 8.4 are chosen for that.
2. **An id belongs to its machine.** The arrival has a new `paneId`, and a `workspaceId`, of the
   target. The source keeps its own. Nothing of the move names an id of one machine to the other;
   `moveId` is the one shared value, and neither engine treats it as proof of anything.
3. **Trust and credentials are per machine.** A move never carries a credential, a harness login or
   a decision of trust (section 4). The target asks its own questions of its own machine.
4. **The protocol only grows** (ADR 0161). An engine without this contract is a valid remote engine
   that cannot be a source or a target; the client says so (section 7, `engine_too_old`).
5. **A mutation has an idempotency key**, and every step of a move can be repeated with the same
   key and answers as it did.
6. **Nothing slow runs under the Core lock** (ADR 0079). Git, hashing, copying and the harness's
   start are done off the lock, and a method that would outlast `requestTimeoutMs` answers at once
   with the state it started and finishes in the background (section 9.2).

## 4. What moves, and what does not

| What | Moves? | How |
|---|---|---|
| The conversation as the engine holds it (messages, with a marker "moved from {machine}") | yes | the **transcript** artifact, up to `moveTranscriptBytes`; the newest messages win when it is longer |
| The harness's own session, so the agent resumes with its own memory | when the harness can | the **native** artifact (section 6); otherwise the continuation package of contract 01 starts a new session |
| The branch, and the commits origin does not have | yes | the **git** artifact (section 5) |
| The changes of tracked files, staged or not, and the new files that are not ignored | yes | in the same git artifact, as commits under a reference the source makes for the move; the source's files and index are not touched |
| The pane: its name, its harness, its model and effort, and its permission mode | yes | in the manifest. The mode is carried by identifier when the target's harness offers it, and never when its kind is `full_access` (section 6.3) |
| Prompts waiting in the pane's queue | yes | in the manifest. They arrive queued and paused, and run in order when the person says the agent may continue (section 6.4) |
| A draft the person typed and did not send | yes | in the manifest |
| The place of the pane in a window | no | the arrival is placed by the target as any new pane of that workspace is. The source's window is not copied |
| Other panes of the workspace (terminals, editors, web panes) | no | one move is one agent pane. Moving a whole workspace is several moves, a later slice |
| A raw terminal pane | no | the process is the state. The button is disabled with the words of contract 01, "In a terminal, the conversation belongs to the program that runs there" |
| Ignored files (build output, dependency folders, caches) and any file of a folder outside the repository | no | the person's own setup rebuilds them. The sheet shows the count that stayed |
| Files that look like secrets | **never** | section 5.4 |
| **Credentials, harness logins and secrets** | **never** | the harness on the target is signed in by the person on the target (section 7). The move carries no token, key, cookie, `.env` file or login file of the harness, and no environment variable of the pane |
| Permissions the person granted ("always allow this command") | no | as contract 01: the new agent asks again |
| Tool calls and their results, in flight | no | a request for permission or an answer the agent was waiting for is cancelled by the fence and not carried |
| A task the pane owns, or helpers it started (contracts 03 and 17) | no, and the move is refused | `owns_task` and `has_helpers` (section 7). The board and the helpers belong to the source's engine; moving them is outside this version |
| Usage, readiness and settings | no | per engine (contract 22, section 7) |

The carried conversation and the carried files may contain whatever the agent printed or wrote,
secrets that were typed into the conversation included. The sheet says so in one line
(`moveDataNotice`): "The conversation and the changed files go to {machine}, over the connection
you already use to reach it."

## 5. The working tree

The rule is the one every other piece of Soyeht uses for git: the engine runs `git` through
`soyeht_process::run`, with a deadline, off the Core lock, with every hook, filter and configured
command switched off (ADR 0029), and the code that knows git lives in `soyeht-vcs`.

### 5.1 What the source captures

At `move.prepare`, once the agent is stopped, the engine reads the pane's folder and refuses, with
the reasons of section 7, a folder the move cannot carry exactly. Otherwise it makes:

1. **The head.** The branch the pane works on, and its commit.
2. **The work.** What the tracked files hold beyond the head, and the untracked files that no ignore
   rule hides, written as commits with a temporary index. The source's working tree, real index and
   branch are never changed by this: the move reads the folder, it does not stash it. Two commits
   are made, one for the staged state and one for the files as they are on disk, so the target can
   put the index back as it was.
3. **The reference.** Both commits are kept under `refs/soyeht/move/<moveId>/` in the source's
   repository, which keeps them for `moveKeepDays` even if everything else goes wrong. This is the
   copy that makes "nothing is lost" true on the source side.
4. **The bundle.** A git bundle of the branch and those two references, minus what the source's
   remote-tracking references say origin already has. When origin has everything and nothing is
   uncommitted, there is no bundle: only the head and the key travel.

The move never pushes. Origin is not told about it, and no credential of the source is used for
anything but reading the source's own folder.

### 5.2 What the target does

At `move.materialize`, the target:

1. Finds the repository: an open workspace whose folder has the same `repoKey`, chosen in the
   sheet from the list `move.target.check` gave (a repository the engine does not have open is
   `repository_not_found` in this version; cloning is a later slice, section 13).
2. Makes sure it has the commits the bundle builds on, from the bundle or, for commits the bundle
   left out, from its own `origin` with its own credentials. If it cannot, it refuses with
   `base_missing`.
3. Makes a **worktree** for the branch through the worktree port of ADR 0029, never in the person's
   existing checkout, and never touching a dirty one. The worktree is named from the branch and
   `moveId`, and making it is idempotent by `moveId`.
4. Puts the carried commits in the new worktree and the index as it was, so the changes appear as
   they were on the source: tracked files modified, new files untracked, staged files staged.
5. Aligns the branch (section 5.3).

Hooks, filters (so a Git LFS pointer arrives as a pointer, and the arrival's first message says to
run `git lfs pull`, which the person's own machine does with its own credentials), the file
monitor and every configured command are off for these steps. The bundle is verified before it is
read, and a reference outside `refs/soyeht/move/<moveId>/` and the branch is refused.

### 5.3 The branch, and the old copy

- If the target has no branch of that name, it makes one at the head.
- If it has one that is behind the head, or equal to it, it moves it to the head.
- If it has one with commits the head does not have, the move is refused: `branch_diverged` ("{machine}
  has commits on this branch that this computer does not. Move or merge them first."). The move
  does not choose between two histories.
- If the branch is already checked out in a worktree there with changes that are not an **old copy**
  (below), the move is refused: `branch_in_use`.
- An **old copy** is a worktree of this branch whose changes are exactly the tree some earlier move
  from this machine recorded under `refs/soyeht/moved/<branch>`. It is what moving a session back to
  where it came from finds. The engine may reset it for the new arrival, after keeping its state
  under a reference of the new move; it is never reset on a guess.

### 5.4 What is left behind, and what must not travel

- **Ignored files** stay. They are counted and the sheet says how many.
- **An untracked file over `moveFileBytes`** stays, and is listed by name (at most `moveListedFiles`
  names, then "and {n} more"). The person sees the list before the move and may go on, or stop and
  commit or move the file themselves.
- **A file whose name says it is a secret stays, always, and is listed**: `.env` and `.env.*`, a file
  named `id_*`, `*.pem`, `*.key`, `*.p12`, `credentials*`, `*.token`, `.netrc`, `.npmrc`, `.pypirc`.
  The list is `x-clientPolicy.move.secretNames`, the same for both engines. It is a rule on names
  and it cannot know a secret that sits inside a file of the project: a secret that is already
  committed is in the history origin has, as it always was. The sheet says: "These files look like
  secrets, so they stay here: {names}."
- **Tracked files are never filtered.** A tracked file is in the repository's history; the move does
  not decide what the repository holds.
- **A symlink travels as a symlink**, and is never followed when files are written. A path that
  leaves the worktree (a `..` segment, an absolute path, a link that points outside) is refused as
  `unsafe_path` on the target.

### 5.5 What the source does with its copy

1. At the fence the pane's agent is stopped and the pane takes no more input (section 8).
2. At commit the pane becomes the **record**: its transcript stays readable, its composer is gone, a
   card says "Moved to {machine}, {time}" with the actions **Open there** and **Bring it back**.
3. The source's folder is not touched. The branch stays where it was, the changes stay in the
   files, and the references of section 5.1 stay for `moveKeepDays`. Closing the record is an
   ordinary close, which says what the folder still holds ("This folder still has the old copy of
   the changes that moved. Removing it is up to you") and offers no more than the cleanup of
   contract 03, `task.worktree.clean`, with its own refusals.
4. The engine writes `refs/soyeht/moved/<branch>` with the commit the branch was at, and the
   tree of the work, which is how a later move back recognises the old copy (section 5.3).

## 6. The conversation

### 6.1 The two ways to continue

A move continues the conversation in one of two ways, and says which (`continuation` in the result
of `move.start`):

- **`native`**: the harness's own session, resumed on the target. The target starts the harness
  exactly as contract 04, section 6, does after a restart: `session/resume` (or `session/load`) with
  the stored session id and the working folder. The move's job is only to put the harness's session
  files where that call will find them.
- **`package`**: a new session in the same harness (or the same kind of harness the target offers)
  opened with the continuation package of contract 01: the last `harnessContinuationMessages`
  messages, within `harnessContinuationBytes`, cut the way contract 01 says, plus the pane's task,
  branch and folder, and a closing line for a moved session: "This conversation was moved from
  another computer. The files here are the ones that were there, including changes that were not
  committed. Inspect them, say where work stopped, and continue only if it is clear."

The package is built from the transcript the engine stored itself, so it exists for every harness.
Native resume exists only for a harness whose adapter declares how its session is stored.

### 6.2 When the move is native

All of these, or the move is `package` (never a refusal):

1. the source's adapter lists the harness's session files for this pane, by an allow-list the
   adapter declares (its own session file or folder for this session id, nothing from its
   configuration or login folder), and the engine checks that every listed file is inside that
   session's own folder and none is named like a credential;
2. the target's harness reports a version the adapter accepts for these files (`HarnessInfo.version`
   and `fingerprint`, from `harness.list`);
3. the files fit under `moveNativeBytes`;
4. the target's harness can name the session after the files are placed: the engine rewrites what
   the adapter says depends on the path (some harnesses file a session under the folder it ran in),
   and `session/resume` or `session/load` accepts it within `harnessSwitchTimeoutSec`.

If the harness refuses at step 4, the engine does what contract 04 section 6 already does for a
lost native session: it opens a new session with the package and says so in the pane
("native session lost; continuing with the latest messages"). The result says `package` and why.

### 6.3 Model, effort and permission mode

The manifest carries the model, the effort and the mode the source pane had, as the harness named
them. The target applies each with `session/set_config_option`, as `pane.create` does, and shows
what the harness confirmed. A model or effort that the target's harness does not offer is not
guessed: the harness's own default applies and the arrival says so. A mode is carried only when the
target's harness offers the same identifier and its kind is not `full_access`: a pane that was
running with every permission question off arrives in the harness's preferred mode, and the
arrival says "Permissions are back to {mode} on this computer. Change them here if you want more."
Permission to skip questions is decided per machine (ADR 0070).

### 6.4 What runs when the agent arrives

The agent does not start working on its own unless the person said it may. The sheet has one choice,
**After the move: continue the work / wait for me**. It is "continue" when the agent was in the
middle of a turn and "wait" otherwise, and the person can change it.

- *Continue*: after the session is resumed (native) or opened (package), the engine queues one
  prompt, "The move interrupted your last turn. Continue where you stopped, if it is clear." The
  pending prompts of the pane's queue come after it, in their order.
- *Wait*: the agent is resumed and idle, the queue arrives with `queuePaused` set, and the person
  presses resume as for any paused queue.

## 7. Preconditions, refusals and the words

The sheet checks the target as it opens (`move.target.check`) and the source before the person
presses Move (`move.check`), so the person sees the refusal before anything happens. Each refusal is
checked again by the step that needs it, because a day can pass between a look and a click.
A refusal is the error `move_refused` with a `reason` and the `side` it came from; the client
chooses its words from the reason (`x-clientPolicy.texts`, keys `moveRefusal<Reason>`). `{machine}`
and `{harness}` are filled by the client from the saved machine's name and the harness's name.

### 7.1 About the target

| Precondition | Where it is read | Reason | The person sees | Offered |
|---|---|---|---|---|
| The target is reachable. Both machines are paired or reachable over `ssh` (contract 22), and the carrier holds a live connection to each | the client's own state of each saved machine | none: the machine is listed but cannot be chosen | "{machine} can't be reached right now. Soyeht keeps trying." (`machineUnreachable`) | the machine's own state words of contract 22 |
| The target's engine offers this contract | `welcome`, the `capabilities` of the engine (`session-move`) | `engine_too_old` | "{machine} runs a version of Soyeht that can't receive a session. Update it there." | none |
| The same repository is there | `move.target.check`: the open workspaces of the target whose folder has this `repoKey` | `repository_not_found` | "{machine} doesn't have this project open. Open it there first, then move." | list the target's workspaces; "Open on {machine}" |
| The source has an `origin` remote to compare | `move.check` | `no_origin` | "This project has no origin remote, so Soyeht can't tell whether {machine} has the same one." | none |
| The commits the branch builds on can be had there | `move.materialize` (the target tries its own origin) | `base_missing` | "{machine} can't get the commits this branch is built on. Push the branch from this computer, then move." | "Try again" |
| The harness is installed there | `move.target.check`, from the target's `harness.list` (`setupState`) | `harness_not_installed` | "{harness} isn't installed on {machine}. Set it up there, then move." | "Open {machine}" |
| The harness is signed in there | the same (`sign_in`, `needs_login`) | `harness_needs_login` | "{harness} isn't signed in on {machine}. Sign in there. Logins never travel with a session." | sign-in on the machine's own screen (contract 22, section 7.4) |
| The project is trusted there | `move.target.check`, from the target's trust of the workspace's folder (contract 18) | `folder_not_trusted` | "You haven't trusted this folder on {machine} yet. Trust it there, then move." | "Trust on {machine}" where the carrier's role may decide it; on a Mac reached by `ssh`, the words of `machineSignedAppOnly` |
| The branch is free there | `move.materialize` | `branch_diverged`, `branch_in_use` | section 5.3 | none |
| The disk has room | `move.target.check` and `move.receive`, twice the manifest's bytes | `no_space` | "{machine} doesn't have room for this move." | none |
| A path is safe | `move.materialize` | `unsafe_path` | "A file in this move would be written outside the project, so {machine} refused it. Nothing was changed." | none |
| One move at a time per engine | `move.receive` | `too_many_moves` | "{machine} is already receiving a session. Wait for it to finish." | "Try again" |

**The project trusted there.** Contract 18 gives a folder to a decision of the person, and a new
worktree is a new folder with no answer. A move needs the **repository's folder** on the target to be
`trusted` before it starts, because the arriving files are code that was written elsewhere and the
agent will be run in them. The worktree the move makes takes the same answer as the folder it is a
worktree of, recorded by the engine at `move.materialize` as the person's own decision (the sheet
said so: "This copy will be trusted on {machine}, like the folder it comes from"), with
`project.trust_changed` as for any trust decision. It is recorded only on a request of a role that
may decide trust (`human_device`, or `human_local` where the system can tell the person from another
program, contract 18, section 2). On a Mac reached by `ssh` the carrier is not that role: the
worktree is left `undecided` like any new folder, the arrival says "This folder isn't trusted on
{machine} yet, so its language features stay off until you trust it there", and the move goes on.
The answer is never inherited by any other folder, and a repository folder that is `undecided` or
`restricted` is `folder_not_trusted`.

### 7.2 About the source

| Condition | Reason | The person sees |
|---|---|---|
| The pane is not an agent pane | `not_an_agent_pane` | "In a terminal, the conversation belongs to the program that runs there." |
| The pane's folder is not in a git repository | `no_repository` | "This agent isn't working in a git project, so there is no branch to move." |
| `HEAD` is detached | `detached_head` | "This project isn't on a branch. Check out a branch, then move." |
| A rebase, merge, cherry-pick, revert or bisect is in progress | `git_busy` | "A {operation} is in progress here. Finish or abort it, then move." |
| Unresolved conflicts | `conflicts` | "Some files have unresolved conflicts. Resolve them, then move." |
| A folder with its own repository inside the project (untracked) | `nested_repository` | "{folder} is a separate git project inside this one. Soyeht can't move its files." |
| A submodule with changes or commits that exist only here | `submodule_unpushed` | "The submodule {name} has work that isn't pushed. Push it, then move." |
| Git LFS files not on the remote | `lfs_unpushed` | "Some large files managed by Git LFS aren't pushed. Push them, then move." |
| The work is over the limits | `too_large` | "This move is {size}, and a move carries up to {limit}. Push the branch and move again, or commit less." |
| The agent is in the middle of a turn | `turn_running` | "The agent is working. Stop its turn and move, or wait until it finishes." The sheet offers "Stop the turn and move" (`stopTurn`) |
| The pane owns a task of the workspace board | `owns_task` | "This agent owns a task on the board. Release the task first." |
| The pane has helpers (contract 17) | `has_helpers` | "This agent has helpers running. Let them finish or stop them first." |
| The pane is already in a move, or is a record | `already_moving`, `already_moved` | "This session is already being moved." / "This session already moved to {machine}." |

A pane that waits on a permission request counts as a running turn; the request is cancelled by the
fence (section 8) and the sheet says so.

## 8. Safety

### 8.1 One writer

1. **The fence comes first.** `move.prepare` cancels the turn (`session/cancel`, waiting up to
   `cancelTimeoutSec`; the same cancellation the harness switch uses), closes the agent through the
   supervisor, and records the fence in the store before it reads one byte of the folder. From then
   the engine refuses `pane.prompt`, `pane.input`, `pane.config.set` and a resume of the pane
   (`pane_busy`), including after the engine or the supervisor restarts: a fenced pane is never
   resumed by the recovery of contract 07 and never reopened on its own.
2. **The target starts nothing until the source has committed.** The order is fixed:
   the source is fenced (`prepared`), the target holds an arrival that is not running (`arrived`),
   the source commits (`committed`), and only then the target starts the agent (`started`). The
   engine of the target does not know about the source and cannot check this: the **carrier** is
   bound by it (section 10.1), and `move.start` carries the source's `commitSeq`, which the target
   keeps in the record of the move. A start with no `commitSeq` is refused.
3. **The only window with two live agents** is a person forcing a release on a source whose
   target has already started, while another client still holds an old view. Section 8.3 says how
   the carrier avoids it and how the person is told.

### 8.2 States

Each engine keeps the move durable in its store (one row per `moveId`), so a restart changes
nothing, and publishes every change as `move.updated`.

Source: `preparing` → `prepared` → `committed`, or `released`.

| State | Meaning | Leaves by |
|---|---|---|
| `preparing` | fenced, packing | `prepared`, or `released` on a failure |
| `prepared` | the artifacts are ready and are being read; the agent is stopped | `move.commit` → `committed`; `move.cancel` → `released` |
| `committed` | the point of no return for the source: the pane is the record. The old copy is intact | `move.cancel` with proof the target never started → `released` (Bring it back) |
| `released` | the fence is lifted; the agent resumes as after a restart (contract 04, section 6) | final |

Target: `receiving` → `received` → `arrived` → `started`, or `cancelled`.

| State | Meaning | Leaves by |
|---|---|---|
| `receiving` | the manifest was accepted and the parts are arriving | `received` when every part is held and every hash matches |
| `received` | the artifacts are held | `move.materialize` → `arrived` |
| `arrived` | the worktree, the carried state and the pane exist; the agent is not running. Nothing is visible to other clients as a live pane (it is listed as "arriving") | `move.start` → `started`; `move.cancel` → `cancelled`; `moveStageDays` with no start → `cancelled` |
| `started` | the agent is running here. Final: no `move.cancel` | final |
| `cancelled` | the staging, the worktree and the pane the move made are removed. The references `refs/soyeht/move/<moveId>/` stay for `moveKeepDays` | final |

A failure of any step before `committed` is, for the source, `released` with the reason, and for
the target `cancelled`. The carrier asks each engine for the other's end of it. A step that is
repeated with its idempotency key returns what the first one returned.

### 8.3 Failure halfway, and what is lost

The carrier keeps the move in memory, and each engine keeps it durably. After a crash of the
carrier, the next client that connects to either machine finds the move with `move.status` (and
in the `moves` section of the snapshot) and finishes it by this table.

| What happened | Source | Target | What the carrier does | Lost |
|---|---|---|---|---|
| The target refuses (a precondition fails) | `prepared` | none, or `cancelled` | `move.cancel` on the source: `released` | nothing; the session resumes here |
| A part fails or the connection to either machine drops during the copy | `prepared` | `receiving` | resends the parts the target says it lacks (`missing`), as many times as `x-clientPolicy.move.partRetries` allows, then asks the person: "Try again" or "Cancel" | nothing |
| The hash of the whole artifact is wrong | `prepared` | `receiving` | resends that artifact once, then cancels both | nothing |
| `move.materialize` fails | `prepared` | `cancelled` | `move.cancel` on the source | nothing |
| The carrier or its machine crashes anywhere before `committed` | `prepared` | `receiving`, `received` or `arrived` | the next client that connects shows "A move didn't finish" and the person chooses Finish or Cancel the move (section 10.5) | nothing |
| The source cannot be reached for the commit | `prepared` | `arrived` | waits for it, shows "{source} isn't answering. The session hasn't moved." and keeps asking. The person can cancel (the target is cancelled first) | nothing |
| The source committed, the target does not answer the start | `committed` | `arrived` | keeps trying. The person can **Bring it back**: the carrier first reads the target's `move.status`: if it is `arrived`, it cancels it there, and only then releases the source | nothing; the session runs nowhere until one of them is chosen |
| The target started, the carrier lost its answer | `committed` | `started` | reads `move.status` of the target (`started`) and takes it as done | nothing |
| The target is unreachable and the person forces the source's release | `committed` → `released` (forced) | `arrived` | never sends `move.start` for that move; when the target is next reached, cancels the move there; says "If {machine} had started the session, it is still running there." | nothing on the source; a target that had started keeps its work |
| The harness refuses the native resume | `committed` | `started` as `package` | none: the session continues from the package and the pane says so | the harness's own memory; the last messages come through the package |
| Anyone sends `move.cancel` on the source of a `committed` move | `committed` | any | the engine refuses it unless it says `targetCancelled` (below) | nothing |

`move.cancel` on a `committed` source needs the target's word: the carrier sends the target's
`move.status` result (`cancelled`, `expired` or unknown to it) as `targetCancelled`. The source
does not check it, because it cannot; it records it, with the client, in the move's events. This is
a rule for the carrier and a record for the review, not a lock.

### 8.4 Limits

All are `x-limits` of `contracts/protocol.json` and are generated; nothing types them.

| Limit | Value | Meaning |
|---|---|---|
| `moveBytes` | 96 MiB | all artifacts of one move together |
| `moveGitBytes` | 64 MiB | the git artifact: unpushed commits plus the carried work |
| `moveNativeBytes` | 24 MiB | the harness's session files. Over it, the move is `package` |
| `moveTranscriptBytes` | 8 MiB | the engine's transcript; the oldest messages are left out first |
| `movePartBytes` | 4 MiB | one part: one attachment of one request, below `promptAttachmentBytes` |
| `moveParts` | 32 | parts of one artifact |
| `moveFileBytes` | 8 MiB | an untracked file larger than this stays behind |
| `moveListedFiles` | 200 | file names listed in a manifest, a refusal or the sheet |
| `moveActive` | 2 | moves an engine has open at once (both sides count) |
| `moveKeepDays` | 30 | how long the references of a move stay |
| `moveStageDays` | 7 | an `arrived` move nobody started is cancelled |

The sizes are the carrier's burden: a part is read from one engine and written to the other, and the
carrier holds at most `x-clientPolicy.move.partsInFlight` of them. Over `moveBytes`, or a git
artifact over `moveGitBytes`, the move is refused as `too_large` with the size, before anything is
fenced, and the words say what the person can do: push the branch (a push shrinks the bundle,
because origin then has the commits), or commit less. A transcript or a native artifact over its
limit does not refuse the move.

## 9. The wire

### 9.1 Roles and capability

Every `move.*` method is for `human_local` and `human_device`, like `pane.create`; an `agent` or a
`chief` gets `forbidden_role` (an agent cannot move itself in this version), and none of them needs
the signed app. The engine lists `session-move` in its `capabilities`. A client offers "Move to..."
for a pair of machines only when both list it.

### 9.2 Methods

All are proposed. Mutations carry an `idempotencyKey`. A method answers within `requestTimeoutMs`:
the slow ones answer with the state they started and end with `move.updated`.

| Method | On | Params | Result |
|---|---|---|---|
| `move.check` | source | `paneId` | `{movable, refusals, summary}`: the reasons of section 7.2, and the facts the sheet shows (branch, head, `repoKey`, counts of changed, new, ignored and left-behind files with their names, estimated bytes, harness, model, mode, whether the turn is running, whether a native move is likely) |
| `move.target.check` | target | `repoKey`, `harness`, `estimatedBytes` | `{ready, refusals, workspaces}`: each candidate workspace with its display folder, its trust, and the harness's state there |
| `move.prepare` | source | `paneId`, `moveId`, `stopTurn?`, `continueAfter` | `{moveId, state: "preparing"}`. Ends with `move.updated` (`prepared`, with the **manifest**) |
| `move.part.get` | source | `moveId`, `artifact`, `index` | `{index, bytes, sha256, data}`; `data` is a response attachment of one part |
| `move.receive` | target | `moveId`, `manifest`, `workspaceId`, `idempotencyKey` | `{state: "receiving", missing}`: the parts it lacks |
| `move.part.put` | target | `moveId`, `artifact`, `index`, `sha256`, `data` (an attachment of one part) | `{received, missing}` |
| `move.materialize` | target | `moveId`, `idempotencyKey` | `{state: "materializing"}`. Ends with `move.updated` (`arrived`, with `paneId`, `workspaceId` and `warnings`) |
| `move.commit` | source | `moveId`, `idempotencyKey` | `{state: "committed", commitSeq}` |
| `move.start` | target | `moveId`, `commitSeq`, `idempotencyKey` | `{state: "starting"}`. Ends with `move.updated` (`started`, with `continuation`, `reason?`) |
| `move.cancel` | either | `moveId`, `targetCancelled?`, `idempotencyKey` | `{state}` |
| `move.status` | either | `moveId?` | `{moves}`: every move this engine holds that is not final, or the named one |

The **manifest** is one object, at most `jsonBytes`, made by the source and read by the target: the
`moveId`; the `repoKey`; the branch and head; the artifacts (`git`, `transcript`, `native`) each
with `bytes`, `sha256`, `parts` and the `sha256` of every part; the pane (`name`, harness, model,
effort, mode and its kind, queue, draft); the continuation hints (`continueAfter`, `nativeFiles`
presence, the harness version and fingerprint); the left-behind lists; the source's machine name,
cleaned like every name (contract 22, section 6), and its time. The engine checks it against the
parts: sizes, counts, hashes and the limits above.

A part is read and written by index, so the carrier can resume: the target says what is `missing`.
`move.part.put` is idempotent by `(moveId, artifact, index)` and refuses a part whose hash differs
from the manifest's. An unknown `moveId`, or one the engine already finished, is `not_found`.

### 9.3 Events

| Event | Durable | Carries |
|---|---|---|
| `move.updated` | yes | `moveId`, `side` (`source` or `target`), `state`, `paneId` (this engine's), `reason?`, `manifest?` (on `prepared`), `warnings?`, `continuation?` (`native` or `package`) and `peer?`: the other machine's cleaned name, so the record and the arrival can say it |
| `move.progress` | no | `moveId`, `phase` (`stopping`, `packing`, `sending`, `unpacking`, `starting`), `done` and `total` in bytes. Sent by the engine that does the work, at most every `x-clientPolicy.move.progressMs`. The carrier's own `sending` count is what it draws; the engine's is for the other clients watching |

The pane carries the move into the snapshot: `Pane.move` is `{moveId, state, peer}` while a move is
open or finished on this pane, which is how the record, a fenced pane and an arrival are drawn by a
client that was not there. The `moves` section of the snapshot lists the moves that are not final,
so a client that connects after a crash finds them.

### 9.4 Errors

One code is added to `x-errorCodes`: `move_refused`, whose `data` has `kind`, `reason` (a value of
`MoveRefusal`, an open enum of the reasons in sections 7.1 and 7.2, of which `engine_too_old` is the
client's own, read from the capabilities) and `side`. Everything else a
move can meet already has a code: `not_found`, `forbidden_role`, `pane_busy`, `idempotency_conflict`,
`disk_full`, `harness_unavailable`, `needs_login`, `git_unavailable`, `attachment_limit_exceeded`,
`stale_reference`, `internal_error`. A reason an older client has never heard of is shown with the
words of `moveRefusalOther`, never as a failure to decode.

### 9.5 Texts and client policy

`x-clientPolicy.texts` gains the keys named in this file (`moveTitle`, `moveSheetMachine`,
`moveSheetProject`, `moveDataNotice`, `moveContinueAfter`, `moveContinue`, `moveWait`,
`moveStopTurn`, `moveButton`, `moveProgress<Phase>`, `moveDone`, `moveRecord`, `moveOpenThere`,
`moveBringBack`, `moveArrived`, `moveUnfinished`, `moveFinish`, `moveCancelled`, `moveNothingLost`,
`moveRefusal<Reason>`), and `x-clientPolicy.move` holds the rules both carriers share:
`secretNames` (section 5.4), `partsInFlight` (2), `partRetries` (3), `progressMs` (250),
`forceReleaseAfterMs` (120000: the wait before the person may force a release), and the state of the
carrier's steps in `contracts/vectors/move.json`. The texts with `{machine}`, `{harness}`, `{size}`
and `{limit}` are filled by one shared function, tested by the vector, so the Mac, the Windows and
Linux app and the phone say the same sentence.

`contracts/vectors/move.json` holds the cases every client and engine passes: the repository keys
(section 2), the order of the carrier's steps and what it does at each failure of section 8.3, the
secret names, and the words of each refusal.

## 10. The clients

### 10.1 The carrier

One piece of the shared client for each stack runs a move (`MoveCarrier` in `apps/shared`, `move` in
`soyeht-client`), over the engine handles of contract 22 and nothing else. It is a state machine
that the vector fixes:

1. `move.check` on the source and `move.target.check` on the target; stop on a refusal and show it.
2. Wait for the person's **Move**.
3. `move.prepare`; wait for `prepared`; on a failure stop (the source released itself).
4. `move.receive` with the manifest; copy the parts the target lacks, `move.part.get` then
   `move.part.put`, with `partsInFlight` parts at once and the retries of section 8.3.
5. `move.materialize`; wait for `arrived`.
6. `move.commit` on the source. **The carrier never sends `move.start` before this answers.**
7. `move.start` on the target, with the `commitSeq`; wait for `started`.
8. Show the result and, when the person asked, open the arrival.

At any failure it follows the table of section 8.3. Before it sends `move.start` it reads the source's
`move.status` again and does not send it if the source is not `committed`.

When a client connects and a move is not final on either machine, it shows the banner of section 10.5
and can finish it from the engines' states alone.

### 10.2 The Mac and the Windows and Linux app

- **Where.** "Move to..." in the pane's menu and in the command palette, on an agent pane that
  belongs to a machine whose engine offers `session-move`. It is disabled with the reason when it
  cannot work: on a terminal ("In a terminal, the conversation belongs to the program that runs
  there"), on a record ("Already moved to {machine}"), when there is no other machine with the
  capability ("Add another computer to move a session to it", with the action of contract 22).
- **The sheet.** A list of the person's other machines, each with its state (ready, or the refusal
  of section 7.1 in words with its action), and under the chosen one the project there (the
  workspace list `move.target.check` gave, the first match preselected, and the folder shown as
  the target's engine says it). Below, what goes: the branch, "{n} changed files, {m} new files,
  {size}"; the conversation ("The conversation continues with its own memory" or "The last six
  messages are handed over", `native` or `package` as far as `move.check` can tell); what stays
  behind (ignored files counted, large and secret-looking files named); the choice of section 6.4;
  and `moveDataNotice`. One primary button, **Move**; a secondary, **Cancel**. When the turn is
  running the sheet adds "Stop the turn and move".
- **Progress.** The sheet becomes the progress, and the pane's header carries a chip with the phase
  so the person can close the sheet: "Stopping the agent", "Packing the work", "Sending 12 of 40
  MB", "Setting it up on {machine}", "Starting the agent". A failure says what happened, then
  "Nothing was lost: the session is still here" (`moveNothingLost`) when the source is `released`, or
  "Try again" and "Cancel the move" when it is `prepared`.
- **The result.** The source pane turns into the record with **Open there** and **Bring it back**.
  The arrival, on the target, opens with the transcript up to the move, a marker "Moved here from
  {machine}, {time}", and a line that says `native` or `package`, what was left behind, any warning
  (a mode that was not carried, a model that was not offered), and whether the agent is working or
  waiting. It never takes the focus of a window that did not start the move.
- **Tokens.** The sheet's size, the chip and the card use the tokens of `contracts/design-tokens.json`
  (a sheet both clients draw is a token of a shared section); the interior of the pane is flat.

### 10.3 The phone

A phone holds one computer's credential today (contract 22, section 9), and a move needs a carrier
with both machines. So in this version:

- the phone shows what a move leaves in the panes it sees: the fence ("Moving to {machine}..." with
  the phase, from `move.progress`), the record with its words, and the arrival with its marker. It
  can cancel a move that is `prepared` on the machine it holds;
- it shows no "Move to..." until it holds two machines; the same carrier then runs on it, with the
  size told first and a question before it sends over a connection the system marks as metered;
- the phone is also where the person is most likely to see "A move didn't finish" (section 10.5): it
  can say so and finish nothing, and the banner says which computer to open.

### 10.4 Words while it runs

The phases are the words above; none of them says "uploading" or "syncing", because nothing is kept
in step afterwards. The pane on the source is dim and read-only from `prepared` on, and a message
sent to it by the person is refused with "This session is moving to {machine}."

### 10.5 A move that did not finish

When a client connects (or a machine comes back) and finds a move that is not final, it shows, on
the pane and in the list of the machine, `moveUnfinished`: "A move to {machine} didn't finish."
with **Finish** (the carrier continues from the state, section 8.3) and **Cancel the move**. The
engines never finish a move on their own, except the target's `moveStageDays` cleanup.

## 11. How it is tested

The engine and the carriers each pass the vector of section 9.5. The end-to-end run uses two real
engines on one host, which is the arrangement of the engine's other end-to-end suites with a second
disposable pair of services:

- `scripts/e2e_move.py` builds two `Services` (the class of `scripts/e2e.py`: each is a supervisor and
  an engine with its own data folder, socket and service identity), a bare repository as `origin`
  and a clone of it for each machine, and, for the harness, the scripted adapter of the other agent
  suites. A third connection plays the carrier, speaking the wire of this contract.
- **The cases:** the whole move with a clean branch; with staged, unstaged and new files (the target's
  `git status` equals the source's before, file for file and index for index); with unpushed
  commits; with a secret-looking file, an ignored file and a file over `moveFileBytes` (left behind
  and listed); a move back (the old copy rule); every refusal of section 7, one case each (the
  target's harness missing and unsigned are the adapter's setup states; trust is `undecided`); a
  branch diverged on the target; a part dropped, a part with a wrong hash, a repeated step with the
  same key; the carrier killed after each state (the next client finishes it); the engine of either
  side restarted at each state; both machines' `move.status` after every step; the source's fence
  surviving a restart with the supervisor's recovery on; the native resume refused by the adapter
  (the package continues, the pane says so); the permission mode of kind `full_access` not carried.
- **Faults** are injected through a method added to `soyeht_engine::hooks::Hooks` and implemented in
  `test_hooks::FileHooks` (ADR 0091), never by a marker in production code: drop part *n*, fail
  `move.materialize`, delay the commit, refuse the native resume.
- **The checks that must hold in every case:** the source's files are byte-for-byte what they were
  (a hash of the folder before and after); at most one of the two agents ever runs (the test's
  adapter records every start and stop, and the test asserts no overlap); no credential, login or
  environment variable reaches the target (the adapter's configuration folder on the source holds a
  marker that must not exist on the target); the target ends `started` or `cancelled`, the source
  `committed` or `released`, and never one of each in the pairs section 8.3 does not allow.
- **In the clients:** the carrier of each stack against two scripted engines, with the vector's
  failures; the sheet's states and words by the shared vector; the Mac and the Windows and Linux
  app through their own view tests.
- **On the VMs:** an acceptance run from a Mac to a Linux machine over `ssh`, and from a Mac to a
  paired Mac (when a second one is available), recorded in a dated report.

## 12. Outside this version

Moving a pane that owns a task or has helpers; moving a whole workspace in one gesture; a terminal
pane; moving several panes at once; cloning the repository on the target (section 13); pushing the
branch for the person; a move without the carrier, engine to engine, or through a relay; resuming
the harness's native session for every harness (the first adapters are in section 13, the rest are
slices of their own); moving more than `moveBytes`; carrying credentials, logins or the permission
mode `full_access`; an agent asking to be moved; keeping the old and the new in step; and a
phone that carries a move before it holds two machines.

## 13. Slices

Each is an agent-sized pull request, in the order of dependency. The sizes are agent-days of one
agent working alone; the review column is what `gate_plan.py` will say.

| # | Slice | Depends on | Size | Review | Proves |
|---|---|---|---|---|---|
| M1 | this contract, ADR 0187 and the change to contract 22's last line | none | 1 | optional | the documents pass `check_doc_names.py` and the layers check |
| M2 | **the protocol**: the `move` methods, events, the error code, `Pane.move`, the `moves` section, the limits, the texts and `x-clientPolicy.move`, `capabilities` entry, the vector `contracts/vectors/move.json` with the repository keys, generated Rust, Swift, TypeScript and Python | M1 | 1.5 | required | `generate.py --check`, the doc-name check now reads the family, an old client reads an engine with the field |
| M3 | **`soyeht-vcs` carry**: capture the work as commits without touching the folder, the bundle, the left-behind rules (ignored, large, secret names), the git refusals of 7.2, the safe apply, the branch alignment and the old copy rule, the worktree port call. Real git in temporary folders | M2 (the names) | 3 | required (security) | the target's tree equals the source's, file for file and index for index; every refusal; no hook or filter runs |
| M4 | **the engine, source side**: `move.check`, `move.prepare`, `move.part.get`, `move.commit`, `move.cancel`, `move.status`, the fence (store migration, recovery that skips a fenced pane), the record pane, progress, events, offload of everything slow | M2, M3 | 3 | required | the source's states and failure rows of 8.3; the fence survives a restart; never under the Core lock (`core_lock.rs`, `blocking_io_rule.rs`) |
| M5 | **the engine, target side**: `move.target.check`, `move.receive`, `move.part.put`, `move.materialize`, `move.start`, the staging with its expiry, the trust carry of section 7.1, the transcript import, the arrival pane, the package continuation (`prompts/move-session.en.md`) and the model, effort and mode rules of 6.3, 6.4 | M2, M3, M4 (the store row) | 3.5 | required | the target's states; the package path for every harness; the arrival never runs before `move.start` |
| M6 | **the two-engine run**: `scripts/e2e_move.py`, the hook methods, the cases and checks of section 11, the entry in `scripts/check_all.sh` and the gate plan, `docs/agent-acceptances.md` | M4, M5 | 2 | required (gate scripts) | the whole of section 11 on one host |
| M7 | **the Rust carrier**: `soyeht-client` `move`, the state machine, resume after reconnect, parts in flight, the vector, tests with two scripted engines | M2 | 2.5 | optional | the vector's order and failures, a lost connection, a crash of the carrier |
| M8 | **the Windows and Linux app**: "Move to...", the sheet, the machine and project pickers, progress chip, the record card, the arrival marker, "A move didn't finish", tokens | M7 | 2.5 | optional | the sheet states and words by the vector, at the app's smaller window too |
| M9 | **the shared Swift carrier** (`MoveCarrier`, the same vector) and **the Mac views** (the same sheet, thin over the carrier), plus the phone's read-only states | M2, M7 (the vector) | 4 (2 + 2) | optional | the same vector as M7; the Mac builds with the tokens; the iPhone shows the fence, the record and the arrival and holds no code that starts a program |
| M10 | **native resume**: the adapter trait for a harness's session files, the allow-list and the checks of 6.2, the path rewrite, and the first harness whose session is a single folder. Each further harness is one more slice | M5 | 2.5 for the first, 1 for each next | required (security) | a native move resumes with the harness's own memory; a harness version that does not fit falls back to the package; no file outside the session's folder, no credential name |
| M11 | **clone on the target**: `repository_not_found` becomes "Clone it there" with the target's own credentials, through `soyeht_process::run`, with a progress phase | M5 | 1.5 | required | a clean target with no workspace of the repository receives the move |
| M12 | **a phone as carrier**, when the phones hold several machines (contract 22, section 9) | M9 and that slice | 2 | optional | the vector on the phone, the metered-connection question |

The critical path is M2, M3, M4, M5, M6, which with the carriers in parallel (M7 after M2, M8 and M9
after M7) is about twelve calendar days with three agents. The contract is complete for a person
with M2 to M9: all of the move, with the harness package. Native resume and cloning improve it and
come after. The total is 26 agent-days for M2 to M11, and 28 with the phone.
