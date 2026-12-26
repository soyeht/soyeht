# Contract 26 · Move a live agent session to another computer

Status: PROPOSED. The protocol of section 9 is in `contracts/protocol.json` (slice M2): the methods,
events, error code, limits, texts, client policy, secret names and the vector
`contracts/vectors/move.json`, with their generated forms. The engine is both ends of a move (slices M4
to M6) and lists `session-move` in its `capabilities` (slice M16, which turns the move on); each app
offers the move from the slice that gives it the sheet (section 13).
Decision: ADR 0187. Built on contract 22 (remote machines, which left this out of its version),
contract 01 (the continuation package), contract 04 (the ACP session and its resume, section 6),
contract 07 (what survives a restart), contract 03 (worktrees and tasks), contract 18 (project
trust) and contract 08 (roles, attachments and the wire). Worktrees: ADR 0029. Permission modes:
ADR 0070.

The `move` namespace is in the schema, so `scripts/check_doc_names.py` checks every name of the
family in this file against it, and the schema is what decides when this file and it differ (the
same arrangement as contract 17). Section 9.6 names the types the schema gives to what sections 7
and 9 describe. The limits and texts named here are `x-limits` and `x-clientPolicy` of
`contracts/protocol.json`.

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
- A **move** has an id, `moveId`, made by the carrier (lower-case letters, digits, `-` and `_`, so that
  it is one folder name on every system), and is seen by each engine as the same id.
- The **fence** is the state of the source pane from the moment the move starts until it ends: the
  agent is stopped, nothing is sent to it, nothing resumes it.
- The **arrival** is the pane the target makes: complete but not started.
- The **record** is what the source pane becomes when the move is done: its transcript and a card
  that says where the session went.
- The **old copy** is the source's folder after the move: the person's own checkout. The move never
  resets, cleans or deletes anything in it (section 5.5).
- A **repository key** (`repoKey`) is what the engine computes from the `origin` remote of a
  repository to decide what to show. It is the lowercase host, then the whole path with every
  segment kept (so subgroups of a hosting service work) and with `.git` and a trailing `/`
  removed, from a URL or from the `user@host:path` form, credentials dropped: `https://h/a/b/c.git`
  and `git@h:a/b/c.git` are both `h/a/b/c`. An origin that is a local path is the canonical path
  (`soyeht_platform::fs::canonicalize`) with the prefix `file:`, which is what a bare repository on
  one host gives. A host that is an alias of a person's SSH configuration cannot be resolved by
  an engine, and a fork has another origin; both have another key and are offered as "a different
  origin" (section 5.2), never refused outright. **A key is a hint**: the target recomputes its own
  and the proof of the same repository is git's (section 5.2).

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
| The conversation as the engine holds it (messages, with a marker "moved from {machine}") | yes | the **transcript** artifact, up to `moveTranscriptBytes`; the newest messages win when it is longer. Messages keep the engine's own order (its sequence, never the clock). Attachments travel as descriptions; their bytes stay (section 9.2) |
| The harness's own session, so the agent resumes with its own memory | when the harness can | the **native** artifact (section 6); otherwise the continuation package of contract 01 starts a new session |
| The branch, and the commits origin does not have | yes | the **git** artifact (section 5) |
| The changes of tracked files, staged or not, and the new files that are not ignored | yes | in the same git artifact, as commits under a reference the source makes for the move; the source's files and index are not touched |
| The pane: its name, its harness, its model and effort, and its permission mode | yes | in the manifest. The mode is carried by identifier only when the **target's** harness offers it with a kind that is not `full_access`, and never when it has no kind (section 6.3) |
| Prompts waiting in the pane's queue | yes | in the transcript artifact. They always arrive queued, paused and shown to the person, and run only when the person resumes the queue (section 6.4) |
| A draft the person typed and did not send | yes | in the transcript artifact |
| The place of the pane in a window | no | the arrival is placed by the target as any new pane of that workspace is. The source's window is not copied |
| Other panes of the workspace (terminals, editors, web panes) | no | one move is one agent pane. Moving a whole workspace is several moves, a later slice |
| A raw terminal pane | no | the process is the state. The sizes its output was written at (ADR 0224) are part of its output log and stay with it, and the arrival is an agent pane, whose output has none. The button is disabled with the words of contract 01, "In a terminal, the conversation belongs to the program that runs there" |
| Ignored files (build output, dependency folders, caches) and any file of a folder outside the repository | no | the person's own setup rebuilds them. The sheet shows the count that stayed |
| Files that look like secrets | **never** | section 5.4 |
| **Credentials, harness logins and secrets** | **never** | the harness on the target is signed in by the person on the target (section 7). The move carries no token, key, cookie, `.env` file or login file of the harness, and no environment variable of the pane |
| Permissions the person granted ("always allow this command") | no | as contract 01: the new agent asks again. A harness session file that holds such grants is not placed (section 6.2) |
| Tool calls and their results, in flight | no | a request for permission or an answer the agent was waiting for is cancelled by the fence and not carried |
| A task the pane owns, or helpers it started (contracts 03 and 17) | no, and the move is refused | `owns_task` and `has_helpers` (section 7). The board and the helpers belong to the source's engine; moving them is outside this version |
| Usage, readiness and settings | no | per engine (contract 22, section 7) |

The carried conversation and the carried files may contain whatever the agent printed or wrote,
secrets that were typed into the conversation included. The sheet says so in one line
(`moveDataNotice`): "The conversation and the changed files go to {machine}, over the connection
you already use to reach it."

## 5. The working tree

The rule is the one every other piece of Soyeht uses for git: the engine runs `git` with a deadline,
off the Core lock, with every hook and every configured program (filters, the file monitor, a
credential helper) switched off (ADR 0029). Three crates own the three jobs, and none of them reads
the protocol:

- **`soyeht-vcs`** gains one module, `carry`, with the git-only work: reading a folder into commits,
  the bundle, the checks of section 7.2, the safe apply, and the branch rules of section 5.3. It
  depends, as the crate may, on `soyeht-platform` and `soyeht-process` only. It takes every limit and
  name as an argument (`moveFileBytes`, the secret names, the byte limits), so it holds no number of
  this contract. It runs every git command through `soyeht-process`: `ReadOnlyGit` switches off the
  hooks, the file monitor and every filter program the repository's own configuration names, and
  the module adds no signing and no background upkeep. The filter drivers of the person's own global
  and system configuration (Git LFS) stay, as for every other use of `ReadOnlyGit`, so a tracked
  file under such a driver is read as that driver reads it. The commands that write the sender's
  files on the target (the clone, the apply) switch every driver off instead
  (`ReadOnlyGit::prepare_arrival`, section 5.2). Git, and the programs git starts (such a driver, a
  credential helper), are looked up on the launch `PATH` the engine passes in (ADR 0135), so one the
  person installed outside the system folders is found. The module has a runner of its own and does
  not use `CommandPort`, which is the editor's seam.
- **`soyeht-engine`** owns the worktree: it makes and removes the move's worktree through
  `tasks::worktree::WorktreePort` (`prepare_received` and `clean`, which run `wt`, ADR 0029), and passes the
  carry module the limits and names the generated `soyeht_protocol` code holds.
- **`soyeht-protocol`** holds the generated names, limits and secret names (section 5.4).

### 5.1 What the source captures

At `move.prepare`, once the agent is stopped, the engine reads the pane's folder and refuses, with
the reasons of section 7.2, a folder the move cannot carry exactly. The repository is the one that
contains the pane's folder; when the pane works in a subfolder of it, the move records the
subfolder's path relative to the repository root (never a `..` segment) and the arrival opens in
the same subfolder of its worktree, or at the root when the head has no such folder. Otherwise the
engine makes:

1. **The head.** The branch the pane works on, and its commit.
2. **The work.** What the tracked files hold beyond the head, and the untracked files that no ignore
   rule hides, written as commits with a temporary index. The source's working tree, real index and
   branch are never changed by this: the move reads the folder, it does not stash it. Two commits
   are made, one for the staged state and one for the files as they are on disk, so the target can
   put the index back as it was. The built-in line-ending conversion of the source stays on
   (`core.autocrlf`, `eol` and `text` attributes are not switched off), so the stored files are what
   `git add` would store, and the target's own settings decide how they are written there.
3. **The reference.** Both commits are kept under `refs/soyeht/move/<moveId>/` in the source's
   repository, which keeps them for `moveKeepDays` even if everything else goes wrong. This is the
   copy that makes "nothing is lost" true on the source side. A file that section 5.4 leaves behind
   is never written into these commits.
4. **The bundle.** A git bundle of the branch and those two references, minus what the source's
   remote-tracking references say origin already has. When origin has everything and nothing is
   uncommitted, there is no bundle: only the head travels.

The move never pushes. Origin is not told about it, and no credential of the source is used for
anything but reading the source's own folder.

**The end of the references.** An engine deletes the references of the moves it holds, on either
side, and of no other: `moveKeepDays` after the move's row was last written there, by that engine's
clock. That write is the move's last change of state, or a later note about it. No date of a commit
is read: the head of a branch may be old, and the clock of the other machine is not this one's. The
engine looks when it starts and at the first tick after each six hours, and only in the folders its
moves recorded: the folder a source captured (for a row from before that was recorded, the folder of
its workspace) and the project a target chose. A move that still reads its references (`preparing`,
`prepared` or `committing` on the source, `materializing` on the target) keeps them whatever its
age. References under an id the engine holds no row for are left alone, and nothing outside
`refs/soyeht/move/` and `refs/soyeht/moved/` is changed. Once the engine has deleted a move's
references it does not look for them again, unless the move's row is written again. A folder that
is gone or holds no repository is looked at again at the next look.

At `move.commit` the engine reads the folder again and compares it with what it captured (the head,
and the tree of the work). That read is git work, so it is done off the Core lock and `move.commit`
answers at once with `committing` (section 9.2). If anything differs, the source goes back to
`prepared` with the reason `changed_since_prepare` in `move.updated`, and the carrier asks the person
to try again, which is a new move. The
fence stops this pane's agent and nothing else: another pane of the workspace, another agent in the
same folder or the person's editor can still write, so `move.check` warns "Another pane works in this
folder" (`folder_shared`) before the move, and the check at commit is what keeps the carried state
honest.

### 5.2 What the target does

At `move.materialize`, the target:

1. Finds the repository. `move.target.check` lists the open workspaces whose folder has the same
   `repoKey` (section 2); it also lists, apart and marked as a different origin, the other
   workspaces over a git repository, with their origins shown. The person may choose one of those
   ("This is the same project", `confirmSameRepository`): a fork, or a host alias such as an SSH
   configuration's name for a server, has another key and is still the same project. **The key only
   chooses what to show. The proof is git's**: the target recomputes its own workspace's key and
   never trusts the manifest's, and the bundle is verified against the target's repository, which
   requires every commit it builds on to be there already (step 2). A bundle that builds on nothing
   (a full history) is not accepted for a repository the target already has; a repository the
   engine does not have open is `repository_not_found`, unless the person chose "Clone it there": a
   `move.receive` with `clone: true` and no `workspaceId` (section 5.6).
2. Makes sure it has the commits the bundle builds on, from the bundle or, for commits the bundle
   left out, from its own `origin` with its own credentials. The head must be reachable from a
   commit the target's repository already held or fetched itself. If it cannot be, the move is
   refused with `base_missing`.
3. Chooses the branch (section 5.3) and makes a **worktree** for it through
   `WorktreePort::prepare_received`, never in the person's existing checkout and never touching a dirty one. The worktree is named
   from the branch and `moveId`, and making it is idempotent by `moveId`.
4. Puts the carried commits in the new worktree and the index as it was, so the changes appear as
   they were on the source: tracked files modified, new files untracked, staged files staged.
   Before it writes, it refuses a tree whose paths cannot exist on this machine: two names that differ
   only by case on a case-insensitive file system, a component `.git` in any case, a control
   character, or a trailing dot or space (`unsafe_path`, with the first name).

Hooks, filters, the file monitor and every configured program are off for these steps; the
built-in line-ending conversion is on. "Filters" means every filter driver of every scope, the
person's global and system ones included, Git LFS among them (`smudge`, `clean` and `process` are
cleared, `required` is off and `submodule.recurse` is off): a carried `.gitattributes` would choose
which of them a file of the sender's goes to. So the clone, the checkout that makes the arrival's
worktree and the apply write each file as its blob holds it, and download nothing
(`GIT_LFS_SKIP_SMUDGE=1` says so again to `git-lfs`). What git does in that folder afterwards is
the person's own, with their own drivers.

A Git LFS file therefore arrives as a pointer. When the worktree holds one, the arrival carries the
`arrived` warning `lfs_pointers`, which tells the person to check the server with `git lfs env` and
then run `git lfs pull`; that runs with their own credentials, when they choose.

The project can name a server, so the warning's `subject` is the host (and port) its `.lfsconfig`
names, when the engine can tell it without doubt (`moveWarningLfsPointersFrom`). That name is what
the project's file asks for, and no more: the target's own git configuration can override it (an
`lfs.url`, a `url.<base>.insteadOf`), and the engine does not read that. The address itself, which
can carry a user or a token, is not sent.

The engine reads the file as git-lfs 3.7 does: `.lfsconfig` from the worktree, else from the index,
else from `HEAD`, with its includes, line by line, and only `lfs.url`, which git-lfs asks for every
remote. It names no host when `.lfsconfig` is not a regular file (git-lfs follows a link); when the
file has no `lfs.url`, a remote's own `lfsurl` included, since which remote is asked depends on the
branch; when the address has anything but printable ASCII, or a `%`; when it is not an `http`,
`https`, `ssh` or `git` URL or `user@host:path`, or has in brackets anything but an IPv6 address;
when it could be read as more than one host; or when the file cannot be read, which the engine
logs by its kind. Without a `lfs.url` git-lfs takes the server from a remote, which in a clone made
by the move is the address the sender gave; the words without a host (`moveWarningLfsPointers`) ask
for the same check.

The bundle is verified before it is read, and a reference outside `refs/soyeht/move/<moveId>/`
and the branch of section 5.3 is refused.

### 5.3 The branch, and the old copy

A branch that is checked out is never moved: `git worktree add` refuses it, and a person's normal
checkout is the person's. The rule is one table, read in order:

| On the target | The arrival lands on |
|---|---|
| no branch of that name | a new branch of that name at the head, in its own worktree |
| the branch exists, is checked out in no worktree, and is behind the head or equal to it | that branch, moved to the head with the old value checked (`update-ref`), in its own worktree |
| the branch is checked out anywhere (the person's normal checkout, another worktree), or it has commits the head does not have | a **move branch**, `soyeht/move/<name>/<first eight characters of moveId>`, at the head, in its own worktree. `<name>` is the branch's name with an earlier move's `soyeht/move/` prefix and its trailing `/<eight characters>` removed, so a second move of the same work is `soyeht/move/feat/x/<new id>`, never `soyeht/move/soyeht/move/...` |

The third row is the common case, and it never refuses: nothing is moved, reset or merged, and the
engine does not choose between two histories. The result says which branch the arrival is on and
why ("Arrived on the branch {branch} because {original} is in use here"), and the pane's name and
transcript say the same. Joining the two branches is the person's, with git, afterwards.

**Moving back.** The source's folder after a move is the person's checkout, with its branch checked
out and the old uncommitted changes still in its files. A move back is therefore the third row: the
work arrives on a move branch in a new worktree, and the old checkout is **never reset, cleaned or
touched**. What stays there is what the source's section 5.5 says. The sheet of the move back says
it, because the person will otherwise see the same changes twice: "{machine} still has the old
copy of these changes in {folder}. The moved work arrives in a new folder on the branch {branch}.
The old copy is yours to remove."

### 5.4 What is left behind, and what must not travel

- **Ignored files** stay. They are counted and the sheet says how many.
- **An untracked file over `moveFileBytes`** stays, and is listed by name. The person sees the list
  before the move and may go on, or stop and commit or move the file themselves.
- **A file whose name says it is a secret stays, always, and is listed**, and is never read into the
  commits of `refs/soyeht/move/<moveId>/` or the bundle, tracked or not. The names are compared
  without regard to case: `.env`, `.env.*`, `.envrc`, `.netrc`, `.npmrc`, `.pypirc`,
  `.git-credentials`, `id_*`, `*.pem`, `*.key`, `*.p12`, `*.pfx`, `*.jks`, `*.tfvars`, `credentials*`
  and `*.token`. For a tracked file of such a name the commit holds the head's version, so a change
  that was never committed does not leave the machine. Commits that are already made and unpushed are
  the person's history and go as they are.
- **The list is the engine's, not the clients'.** It is `x-moveSecretNames` in `contracts/protocol.json`,
  a section of its own beside `x-limits` and generated into `soyeht_protocol`, because the engine
  enforces it on both sides; a client only displays the names the engine returned. It is a rule on
  names and it cannot know a secret inside a file of the project. The sheet says: "These files look
  like secrets, so they stay here: {names}."
- **Other tracked files are never filtered.** A tracked file is in the repository's history; the move
  does not decide what the repository holds.
- **A symlink travels as a symlink**, and is never followed when files are written. A path that
  leaves the worktree (a `..` segment, an absolute path, a link that points outside) is refused as
  `unsafe_path` on the target.
- **The names listed** (in a manifest, a refusal or the sheet) are at most `moveListedFiles`, each cut
  to `moveListedNameBytes`, then "and {n} more".

### 5.5 What the source does with its copy

1. At the fence the pane's agent is stopped and the pane takes no more input (section 8).
2. At commit the pane becomes the **record**: its transcript stays readable, its composer is gone, a
   card says "Moved to {machine}, {time}" with the actions **Open there** and **Bring it back**.
3. The source's folder is not touched. The branch stays where it was, checked out; the tracked changes
   stay in the files, the untracked files stay, and so do the files that were left behind. Nothing
   there is reset, cleaned or deleted by a move, ever. The references of section 5.1 stay for
   `moveKeepDays`. Closing the record is an ordinary close, which says what the folder still holds
   ("This folder still has the old copy of the changes that moved. Removing it is up to you").
4. The engine writes `refs/soyeht/moved/<moveId>`, which points to the commit that holds the work
   (one object: its tree is the tree of the work, its parent the head), so a later look at the folder
   can say "these changes moved" without comparing files. The branch and the target are in the move's
   row in the store. The reference is a note for the person's sheets (section 5.3), not a rule that
   resets anything. A move with nothing uncommitted has no commit of the work and writes no note.

### 5.6 Cloning on the target

A target that has no workspace of the repository can be asked to clone it. `move.target.check` says
`cloneable` when the manifest's origin is the address of a remote repository (`https://`, `ssh://`,
`git://` or the `user@host:path` form) and never a path on the target, a `file:` address or a
transport that runs a program. The client then offers "Clone it there" in place of "Open it there
first", and sends `move.receive` with `clone: true` and no `workspaceId`; a `clone` with a
`workspaceId`, or neither, is `invalid_params`.

Nothing is cloned by `move.receive`. `move.materialize` does it, first, and only when the person
trusts the worktree (`trustWorktree`, section 7.1): the folder is the person's to trust, and the
project would be trusted with it. The target clones with **its own credentials and its own
configuration** through `soyeht_process::run` (a deadline, a bounded output, never under the Core
lock): `git clone` with no hooks from a template, no tags, no submodules, and only the protocols of
an address of a remote repository, and never a question to a person: no terminal prompt, no
credential manager window (`GCM_INTERACTIVE=never`), no ssh passphrase or host question (ssh runs in
batch mode), so a clone that needs one fails. Setting `GIT_SSH_COMMAND` replaces the person's
`core.sshCommand` for this command; ssh keeps its own configuration and agent. The progress phase is
`cloning`. The clone is made in a folder of the move's own beside the projects
(`projects/.soyeht-clone-<moveId>`), which is **recorded on the move's row** before git starts, and
it runs on a thread of its own, not one of the shared workers, because it may take as long as its
deadline. The folder takes the project's name (named from the repository's name by the rules of
`project.folder.create`: a number added when taken, the Windows device names, the length cap of
`projectFolderNameChars`) only when the clone is whole, by one rename in the same change that makes
the project, so a name is never free while a git that outlived an engine may still write under it.
A move that ends while its row names a folder no workspace owns (the move is `cancelled`, or the
engine stopped in the middle of the clone and its next start cancelled it as interrupted) removes
that folder, off the lock, so no stop leaves a half project behind. An engine that is killed or
crashes takes its git with it (ADR 0079), and a sweep at the start and every ten minutes removes the
folders of `projects/.soyeht-clone-*` whose move is not cloning, so a removal that failed is made
again. The new project is a workspace of the target, trusted as the person decided, and the arrival
goes on exactly as in section 5.2.

`move.cancel` does not end a move that is cloning (it answers that the move is working): the clone
ends by its own deadline, and a person who does not want it waits for that or stops the engine. The
room check of `move.target.check` covers the bytes of the move and not the size of the clone.

A clone that fails (no access, no network, the deadline, a folder that cannot be made) ends the move
as `cancelled` with the reason `clone_failed` ("{machine} couldn't clone the project. Check that it
can reach the origin with its own access, then move."), and leaves no folder behind.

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

All of these, or the move is `package` (never a refusal). **The source is not believed**: it may be
another person's machine or one that was taken over (contract 22, rule 7), so what the target places
is decided by the target's own adapter, not by the manifest.

1. the source's adapter lists the harness's session files for this pane, by an allow-list the
   adapter declares (its own session file or folder for this session id, nothing from its
   configuration or login folder), and the source checks that every listed file is inside that
   session's own folder and none is named like a credential;
2. **the target's adapter re-validates every name and path itself**: a file is placed only when it
   matches the pattern the target's adapter derives for this session id and this target folder.
   An absolute path, a `..` segment, a link (symbolic or hard), a device, a file larger than its
   cap, or a name the adapter does not list is refused, and the whole native artifact is dropped:
   the move becomes `package`;
3. **a session file that can hold permission grants ("always allow this command") is never placed**:
   the adapter declares which of its files can carry grants, and the move is `package` unless the
   adapter says it can place the file with the grants removed and checks that it did. Grants are
   decided on each machine (section 4);
4. the target's harness reports a version the adapter accepts for these files (`HarnessInfo.version`
   and `fingerprint`, from `harness.list`);
5. the files fit under `moveNativeBytes`;
6. the target's harness can name the session after the files are placed: the engine rewrites what
   the adapter says depends on the path (some harnesses file a session under the folder it ran in),
   and `session/resume` or `session/load` accepts it within `harnessSwitchTimeoutSec`.

If the harness refuses at step 6, the engine does what contract 04 section 6 already does for a
lost native session: it opens a new session with the package and says so in the pane
("native session lost; continuing with the latest messages"). The result says `package` and why.
For a session that a move placed, "refuses" is any failure of `session/load` except one that asks
the person to sign in (which is not about the session), a load that has not answered within
`harnessSwitchTimeoutSec`, and a harness that ends while it loads: the pane does not retry a session it was told is there, and the package
is queued ahead of the prompt that says to continue, so the new session meets both in that order.
When the load succeeds, the agent is told first that the conversation was moved and that its folder
and branch are now the ones of the arrival.

The version of the target's harness is the one reported by the last pane that started the same
program here (the launch and the digest of its file, as `harness.list` tells builds apart). Until a
pane of the harness has started on this machine the version is not known, and the move is `package`
with `native_version`. The placing of two starts of one move never runs at once, and files placed
for an agent that was not started (the start failed or ran out of time) are removed.

**The adapter's declaration** (`Layout` in the engine) is the folder that holds one folder for each
session of the harness, the files of a session folder by name (each `required` or not, and whether it
`grants`: can hold permission grants), what to fix in a file for the folder the session runs in now,
and the rule that says whether the target's version reads what the source's wrote. The only rule
today is that the two versions are the same text: no knowledge of how a harness numbers its releases
is needed, and a version that is not known on both sides is never accepted. The first harness is
Cursor (`registry.cursor`): `~/.cursor/acp-sessions/<session id>/` with `meta.json` (whose `cwd` is
rewritten), `store.db` and `store.db-wal`; its permission grants live in `cli-config.json`, outside
the session's folder, so no listed file holds them. Each further harness is one more declaration.

**The artifact** is the line `SOYEHT-NATIVE 1`, a line of JSON naming the adapter, the session id and
each file with its size, and the bytes of the files one after the other. The source packs only the
declared names of the session's own folder, opened without following a link, refusing a file with
another name or hard link, and leaves the artifact out (the move is `package`, `move.check` says
`nativeLikely` false) when a required file is missing or the files exceed `moveNativeBytes`. The
target reads the header against its own declaration: an adapter, session id, name, count, size or
duplicate that is not the declaration's refuses the artifact whole. It writes the files in a folder
of the move's own beside the sessions (`.soyeht-move-<moveId>`, owner-only), fixes what depends on
the folder, and renames the folder into place as the last step, so a session is there whole or not at
all. A session of that id that the target has is never replaced, and a harness with no folder of
sessions here is not given one. All of it runs off the Core lock.

**What the result says.** `move.start` places the files and then starts the agent with the placed
session's id, so the harness loads it as it does after any restart. The `started` event says
`native` when it was placed, and `package` with `reason` otherwise: `native_unsupported` (no
declaration for the harness here, or no native artifact), `native_version` (the version does not
read it), or `native_refused` (the artifact or the placing was refused). A harness that then cannot
load the session opens a new one, which the pane says; the move's row then carries the reason
`native_lost` and its continuation reads `package`, so no one is told the conversation has its own
memory when it has not.

### 6.3 Model, effort and permission mode

The manifest carries the model, the effort and the mode the source pane had, as the harness named
them. The target applies each with `session/set_config_option`, as `pane.create` does, and shows
what the harness confirmed. A model or effort that the target's harness does not offer is not
guessed: the harness's own default applies and the arrival says so.

**A mode is carried only when the target's own harness says it is safe to.** The kind of a mode
(`standard`, `plan`, `auto_review`, `full_access`) is read from the **target harness's** own
announcement of that identifier (ADR 0070), never from the manifest. The mode is applied when the
target's harness offers the same identifier and announces a kind for it that is not `full_access`. A
mode with no kind is unranked and is never carried (ADR 0070: the engine never guesses a rank), and
a mode the target does not offer is not guessed. In each of those cases the harness's preferred mode
applies, and the arrival says "Permissions are back to {mode} on {machine}. Change them here if
you want more." Permission to skip questions is decided per machine.

### 6.4 What runs when the agent arrives

**What the source sends never runs by itself.** The prompts that were waiting in the pane's queue
arrive in the target's queue **paused** (`queuePaused`) and shown, with their text, to the person;
they run only when the person presses resume, as for any paused queue. This holds whatever the
person chose below, because the queue is text from another machine.

A file attached to a prompt that waits does not move: the prompt arrives with a line that names the
files that stayed on the source, for the person and for the agent.

The sheet has one choice, **After the move: continue the work / wait for me**. It is "continue" when
the agent was in the middle of a turn and "wait" otherwise, and the person can change it. It is a
parameter of `move.start`, a request of the person, and not a field of the manifest.

- *Continue*: after the session is resumed (native) or opened (package), the **target's engine**
  queues one prompt of its own, fixed text, "The move interrupted your last turn. Continue where
  you stopped, if it is clear." It runs ahead of the paused queue; the queue stays paused.
- *Wait*: the agent is resumed and idle, and the person sends the next prompt or resumes the queue.

## 7. Preconditions, refusals and the words

The sheet checks the target as it opens (`move.target.check`) and the source before the person
presses Move (`move.check`), so the person sees the refusal before anything happens. Each refusal is
checked again by the step that needs it, because a day can pass between a look and a click.
A refusal is the error `move_refused` with a `moveReason` and the `side` it came from; the client
chooses its words from the reason (`x-clientPolicy.texts`, keys `moveRefusal<Reason>`). `{machine}`
and `{harness}` are filled by the client from the saved machine's name and the harness's name.

### 7.1 About the target

| Precondition | Where it is read | Reason | The person sees | Offered |
|---|---|---|---|---|
| The target is reachable. Both machines are paired or reachable over `ssh` (contract 22), and the carrier holds a live connection to each | the client's own state of each saved machine | none: the machine is listed but cannot be chosen | "{machine} can't be reached right now. Soyeht keeps trying." (`machineUnreachable`) | the machine's own state words of contract 22 |
| The target's engine offers this contract | `welcome`, the `capabilities` of the engine (`session-move`) | `engine_too_old` | "{machine} runs a version of Soyeht that can't receive a session. Update it there." | none |
| The same repository is there | `move.target.check`: the open workspaces of the target whose folder has this `repoKey`, and apart those over another origin | `repository_not_found` | "{machine} doesn't have this project open. Open it there first, then move." When a workspace there has another origin: "{machine} has a project with a different origin: {origin}. If it is the same project, choose it." | list the target's workspaces; for a different origin, "This is the same project" (`confirmSameRepository`; git still proves it, section 5.2); "Open on {machine}"; when `cloneable`, "Clone it there" (section 5.6) |
| The source has an `origin` remote to compare | `move.check` | `no_origin` | "This project has no origin remote, so Soyeht can't tell whether {machine} has the same one." | none |
| The commits the branch builds on can be had there | `move.materialize` (the target tries its own origin) | `base_missing` | "{machine} can't get the commits this branch is built on. Push the branch from {source}, then move." | "Try again" |
| The harness is installed there | `move.target.check`, from the target's `harness.list` (`setupState`) | `harness_not_installed` | "{harness} isn't installed on {machine}. Set it up there, then move." | "Open {machine}" |
| The harness is signed in there | the same (`sign_in`, `needs_login`) | `harness_needs_login` | "{harness} isn't signed in on {machine}. Sign in there. Logins never travel with a session." | sign-in on the machine's own screen (contract 22, section 7.4) |
| The project is trusted there | `move.target.check`, from the target's trust of the workspace's folder (contract 18) | `folder_not_trusted` | "You haven't trusted this folder on {machine} yet. Trust it there, then move." | "Trust on {machine}" where the carrier's role may decide it; on a Mac reached by `ssh`, the words of `machineSignedAppOnly` |
| The disk has room | `move.target.check` and `move.receive`, twice the manifest's bytes | `no_space` | "{machine} doesn't have room for this move." | none |
| A path is safe and valid there | `move.materialize` | `unsafe_path` | "A file in this move can't exist on {machine} ({name}): it would be written outside the project, or its name collides with another or is not allowed there. Nothing was changed." | none |
| The engine has room for another move | `move.receive` (at most `moveActive` open moves, both sides counted) | `too_many_moves` | "{machine} is busy with other moves. Wait for one to finish." | "Try again" |

**The project trusted there.** Contract 18 gives a folder to a decision of the person, and a new
worktree is a new folder with no answer. A move needs the **repository's folder** on the target to be
`trusted` before it starts, because the arriving files are code that was written elsewhere and the
agent will be run in them. This is the one place where an answer is carried to another folder
(contract 18, section 1 points here), and it is **a parameter, not a side effect**:
`move.materialize` takes `trustWorktree`, which the sheet sets only after it said "This copy will be
trusted on {machine}, like the folder it comes from". The engine records the answer for the
worktree as the person's decision, with `project.trust_changed` as for `project.trust.set` (it names
the workspaces that are open on the worktree's folder, which the arrival's own, on the repository,
is not, and no event is sent when none is), only when `trustWorktree` is true, the repository folder is `trusted`, and the role of the request may
decide trust (`human_device`, or `human_local` where the system can tell the person from another
program, contract 18, section 2). Otherwise it ignores the parameter. On a Mac reached by `ssh` the
carrier is not that role: the worktree is left `undecided` like any new folder, the arrival says
"This folder isn't trusted on {machine} yet, so its language features stay off until you trust it
there", and the move goes on. The answer is never inherited by any other folder, and a repository
folder that is `undecided` or `restricted` is `folder_not_trusted`. The owner decided
yes (decision D1, section 12), so `trustWorktree` stays. Had it been no, the parameter would go
and the worktree would always be `undecided`.

### 7.2 About the source

| Condition | Reason | The person sees |
|---|---|---|
| The pane is not an agent pane | `not_an_agent_pane` | "In a terminal, the conversation belongs to the program that runs there." |
| The pane's folder is not in a git repository | `no_repository` | "This agent isn't working in a git project, so there is no branch to move." |
| `HEAD` is detached | `detached_head` | "This project isn't on a branch. Check out a branch, then move." |
| The branch has no commit yet | `no_commits` | "This project has no commits yet, so there is no branch to move." |
| A rebase, merge, cherry-pick, revert or bisect is in progress | `git_busy` | "A {operation} is in progress here. Finish or abort it, then move." |
| Unresolved conflicts | `conflicts` | "Some files have unresolved conflicts. Resolve them, then move." |
| A folder with its own repository inside the project (untracked) | `nested_repository` | "{folder} is a separate git project inside this one. Soyeht can't move its files." |
| A submodule with changes or commits that exist only here | `submodule_unpushed` | "The submodule {name} has work that isn't pushed. Push it, then move." |
| Git LFS files not on the remote | `lfs_unpushed` | "Some large files managed by Git LFS aren't pushed. Push them, then move." |
| The work is over the limits | `too_large` | "This move is {size}, and a move carries up to {limit}. Push the branch and move again, or commit less." |
| The agent is in the middle of a turn | `turn_running` | "The agent is working. Stop its turn and move, or wait until it finishes." The sheet offers "Stop the turn and move" (`stopTurn`) |
| The pane owns a task of the workspace board | `owns_task` | "This agent owns a task on the board. Release the task first." |
| The pane has helpers (contract 17) | `has_helpers` | "This agent has helpers running. Let them finish or stop them first." |
| The folder changed between the capture and the commit | `changed_since_prepare` | "Files changed while the session was moving, so it stayed here. Try again." |
| The pane is already in a move, or is a record | `already_moving`, `already_moved` | "This session is already being moved." / "This session already moved to {machine}." |

**An agent with no process can move.** Its start may be pending, being tried again or given up.
None of these is a refusal: the conversation, the harness's session files and the work in the folder
are on the disk and in the store and not in the process, and a session whose agent cannot start here
is one the person may want to move. The fence ends the start that was owed, and the release asks for
one again (section 8.2).

A pane that waits on a permission request counts as a running turn; the request is cancelled by the
fence (section 8) and the sheet says so. `move.check` also warns, without refusing, when another
pane works in the same folder (`folder_shared`: "Another pane works in this folder. Its changes after
the move starts do not travel.").

## 8. Safety

### 8.1 One writer

1. **The fence comes first.** `move.prepare` cancels the turn (`session/cancel`, waiting up to
   `cancelTimeoutSec`; the same cancellation the harness switch uses), closes the agent through the
   supervisor, and records the fence in the store before it reads one byte of the folder. A fenced
   pane is never resumed by the recovery of contract 07 and never reopened on its own, including
   after the engine or the supervisor restarts. Everything the engine would do to a fenced pane is
   in the table below. The agent was stopped because its session leaves and not because it failed,
   so no step of a move, on either side, changes the `setupState` of its harness: a move back asks
   for it (section 7.1).
2. **The target starts nothing until the source has committed.** The order is fixed:
   the source is fenced (`prepared`), the target holds an arrival that is not running (`arrived`),
   the source commits (`committed`), and only then the target starts the agent (`started`). The
   engine of the target does not know about the source and cannot check this: the **carrier** is
   bound by it (section 10.1), and `move.start` carries the source's `commitSeq`, which the target
   keeps in the record of the move. A start with no `commitSeq` is refused.
3. **The only window with two live agents** is a person forcing a release on a source whose
   target has already started, while another client still holds an old view. Section 8.3 says how
   the carrier avoids it (it asks the target first, and a forced release waits `moveLeaseSec` after
   the commit) and how the person is told. An unexpected error after the commit never claims that
   nothing was lost: the carrier pauses at `nowhere` so the person decides.

**What happens to each call on a fenced pane** (from `preparing` until the move is `released`, and
for a record after `committed`, where it says so):

| Call or event | Answer |
|---|---|
| `pane.prompt`, `pane.input`, `pane.config.set`, `pane.draft` | `pane_busy`: "This session is moving to {machine}." A record answers "This session moved to {machine}." |
| `pane.close` | `pane_busy` while the move is open. On a record it is an ordinary close of the record (section 5.5) and does not touch the move |
| `pane.harness.switch` | `pane_busy` |
| `pane.rename`, `pane.resize`, `pane.focus`, reading the transcript or the stream | allowed |
| A task assigned to the pane (`task.dispatch`, `task.next`) | the pane is not offered as an owner. A task it already owned is `owns_task` at the check |
| `agent.message` to the pane | refused with `pane_busy`, and the sender is told "{name} is moving to another computer". `agent.list` marks the pane as moving, and a record as moved |
| Delegation (contract 17) | a fenced pane starts no helper, because no agent runs. `has_helpers` is checked again after the fence, and a helper found then releases the source |
| A restart of the engine or the supervisor | the fence holds (it is in the store); the pane is not resumed |
| Programs the agent started | the agent's own process and its children are ended with it by the supervisor. A program that detached from it is not tracked and is not ended: `move.check` cannot see it and the contract does not claim to |

### 8.2 States

Each engine keeps the move durable in its store (one row per `moveId`), so a restart changes
nothing, and publishes every change as `move.updated`.

A `moveId` is bound, at `move.prepare`, to its pane and, at `move.receive`, to the hash of its
manifest. A second request with the same `moveId` for another pane or another manifest is
`idempotency_conflict`; one with the same `idempotencyKey` returns what the first returned.

Source: `preparing` → `prepared` → `committing` → `committed`, or `released`.

| State | Meaning | Leaves by |
|---|---|---|
| `preparing` | fenced, packing | `prepared`, or `released` on a failure (a size over the limits found while packing is one: reason `too_large`) |
| `prepared` | the artifacts are ready and are being read; the agent is stopped | `move.commit` → `committing`; `move.cancel` → `released` |
| `committing` | the folder is being read again, off the Core lock; `move.cancel` is refused with `pane_busy`, and the carrier waits and asks again; a second `move.commit` answers `committing` | `committed`, or back to `prepared` with `changed_since_prepare` or `commit_failed` (the read failed or never ran); always by the engine itself (below) |
| `committed` | the point of no return for the source: the pane is the record, and `commitSeq` and the time of the commit are in its row. The old copy is intact | `move.cancel` after the target answered `cancelled` → `released` (Bring it back); `move.cancel` with `force` → `released` (forced) |
| `released` | the fence is lifted; the agent resumes as after a restart (contract 04, section 6), also when it had no process at the fence. A start that fails is tried again as any start is, and one that is given up says so on the pane and in the attention list | final |

A source that is `prepared` stays so until a person decides: it has no expiry, because releasing it
by itself could start the agent here while the target has the session.

A source is `committing` only while the read of its commit is running, and no carrier has to end
it. Every git command of the read has a deadline, and a read that fails gives `prepared` again. A
`committing` row that no read is under way for, such as one whose result the store would not take,
is written `prepared` with `commit_failed` by the engine: by its tick (within about a second, while
the engine has its supervisor link; a store that refuses the write is asked again with a pause that
grows to 4 s), by `move.commit` and `move.cancel` before they judge the move, and at the start of an
engine that stopped during the read. `move.status` and the snapshot only read, so they may say
`committing` until that write. A `move.commit` whose read cannot start answers the error, leaves
the move `prepared` and remembers nothing for its `idempotencyKey`, so a repeat of the request is a
new attempt.

One case still waits for a restart. A read the engine has taken on that never ends, because no
background worker ever runs it (every one is held by work that does not return) or because the disk
under the folder stops answering where no deadline reaches, counts as running: the row stays
`committing`, `move.cancel` is refused with `pane_busy`, and the next start of the engine gives it
back.

While the read runs, "Cancel the move" changes nothing on the source, however often it is pressed.
When the other computer has cancelled its part and the source still answers `pane_busy` after the
carrier's wait, it ends at the pause `movePausedCommitting`; section 8.3 has the other ends.

Target: `receiving` → `received` → `arrived` → `started`, or `cancelled`.

| State | Meaning | Leaves by |
|---|---|---|
| `receiving` | the manifest was accepted and the parts are arriving | `received` when every part is held and every hash matches; `cancelled` after `moveIdleHours` with no part |
| `received` | the artifacts are held | `move.materialize` → `arrived`; `cancelled` after `moveIdleHours` with no request |
| `arrived` | the worktree, the carried state and the pane exist; the agent is not running. It is listed as "arriving" to other clients, not as a live pane | `move.start` → `started`; `move.cancel` → `cancelled`; `moveStageDays` with no start → `cancelled` |
| `started` | the agent is running here. Final: no `move.cancel` | final |
| `cancelled` | the staging, the worktree and the pane the move made are removed (a worktree with changes in it is kept and the person is told, section 9.2, `move.worktree.clean`; the branch it made stays). The references `refs/soyeht/move/<moveId>/` stay for `moveKeepDays` from then (section 5.1). Reason `expired` when the engine did it | final |

A failure of any step before `committed` is, for the source, `released` with the reason, and for
the target `cancelled`. The carrier asks each engine for the other's end of it.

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
| The folder changed after the capture | `prepared` | `arrived` | `move.updated` says `prepared` with `changed_since_prepare`; the carrier cancels the target, then the source, and offers "Try again" (a new move) | nothing |
| The second read of the commit failed | `prepared` | `arrived` | `move.updated` says `prepared` with `commit_failed`; the carrier cancels the target, then the source, and offers "Try again" | nothing |
| The person cancels, or a step fails, before the commit, and the target does not answer (after `x-clientPolicy.move.partRetries` tries) or is busy (`pane_busy`, for example while cloning) | `prepared` | unknown | `move.cancel` on the source alone: `released`. The source never starts an uncommitted move, and the target's own cleanup (`moveIdleHours`, `moveStageDays`) drops what it holds. Any other error from the target is not ignored | nothing |
| The source cannot be reached for the commit | `prepared` | `arrived` | waits for it, shows "{source} isn't answering. The session hasn't moved." (`moveSourceSilent`) and keeps asking. The person can cancel (the target is cancelled first) | nothing |
| The source committed, the target does not answer the start | `committed` | `arrived` | keeps trying. The person can **Bring it back**: the carrier sends `move.cancel` to the **target** and releases the source only after the target's own answer is `cancelled`. If the answer is `started`, the move is done and the person is told; to go back they move it again. An unexpected error after the commit leaves the same pause (`nowhere`) and never says that nothing was lost | nothing; the session runs nowhere until one of them is chosen |
| The target started, the carrier lost its answer | `committed` | `started` | reads `move.status` of the target (`started`) and takes it as done | nothing |
| The target is unreachable and the person forces the source's release | `committed` → `released` (forced) | `arrived` | sends `move.cancel` with `force`; the carrier first looks at the target (a target that runs the session is not forced against; one that holds no move, `not_found`, leaves only the force and the carrier waits for nothing; one that already answered `cancelled` brings the session back with `targetCancelled` instead of forcing), and otherwise waits `forceReleaseAfterMs` after its last failed try (or its first, for a carrier that has just started); the **source engine** refuses it until `moveLeaseSec` has passed on its own clock since the commit; never sends `move.start` for that move; when the target is next reached, cancels the move there; says "If {machine} had started the session, it is still running there." | nothing on the source; a target that had started keeps its work |
| The harness refuses the native resume | `committed` | `started` as `package` | none: the session continues from the package and the pane says so | the harness's own memory; the last messages come through the package |
| Anyone sends `move.cancel` on the source of a `committed` move | `committed` | any | the engine refuses it unless it says `targetCancelled` (which the carrier sets only from the target's own `move.cancel` answer `cancelled`) or `force` (below) | nothing |

A source that is still `committing` answers a `move.cancel` with `pane_busy` until the commit ends
(section 8.1), and a target that is still busy with the move can answer its cancel the same way. The
carrier treats a `committing` source as a committed one for "Cancel the move": it asks the target to
cancel first, and then asks the source again for `x-clientPolicy.move.commitWaitMs`, since the
answer changes by itself. While it waits the sheet says which end it waits for: `moveWaitingSource`
("Waiting for {source} to finish the move.") for the source, `moveWaitingTarget` ("Waiting for
{machine} to finish.", filled with the target's name) for a target that answers `pane_busy`. When
the source is still busy after that, the pause says the source is still finishing the move
(`movePausedCommitting`), the target is already cancelled, and "Cancel the move" asks the source
again; a target still busy after the wait leaves the pause that says the cancel is not done there
yet (`movePausedCancelling`).

**A cancel the source does not take** leaves the source holding the move, so it never ends as a failure
with "Try again", which would begin another move of the same session:

- When the person cancels, the source is asked where the move is for `requestTimeoutMs` at most,
  counted from the first ask, and not until it answers. After that, or when the person gives up the
  wait, the pause says that the source did not answer (`movePausedCancellingHere`) and "Cancel the
  move" asks it again. "Finish" waits for the source until the person gives up.
- A source that answers and then does not answer its own `move.cancel` (after `partRetries` tries)
  leaves the same pause.
- One that answers its own cancel with `pane_busy`, because the commit began after it was read, leaves
  the pause that says it is still finishing the move (`movePausedCommitting`).
- A forced release (below) or a cancel of a committed source that the source does not take leaves
  the pause of a source that did not answer (`movePausedCancellingHere`), which offers the release
  rather than a cancel whether or not the other computer is in the window. An unexpected error while
  the source is still held at `prepared` also pauses so the person can cancel again, never saying
  that nothing was lost or offering to try a new move.

While an end does not answer, a running move names that end: "{machine} is not answering. Soyeht keeps
trying." (`moveUnreachable`), with the source's name when the source is the silent one. After a phase
before the start ("Stopping the agent" to "Setting it up on {machine}") a silent source is said with
`moveSourceSilent`, because the session cannot have started on the other computer yet. With no phase
told, as when the banner or the record opened the sheet, the session may have left the source already,
and the sheet does not say that it has not.

The source cannot check `targetCancelled`, because it does not know the target; it records it with
the client in the move's events. It is a rule for the carrier and a record for the review, not a
lock. A target that answers `not_found` (its data was removed) leaves only the forced release.

**A forced release** is `move.cancel` with `force: true` on a `committed` source, for a target that
cannot be asked. It is the one cancel the source judges by itself: the engine refuses it with
`move_refused` (`lease_running`) until `moveLeaseSec` has passed on **its own clock** since it wrote
`committed`, whatever the carrier's clock says, and when it accepts it records the release as forced
(`reason: forced` in `move.updated`, with the client). `force` makes `targetCancelled` unnecessary and
is refused on any state but `committed`.

**With no computer to ask.** The other computer of a move may not be a machine of the window at all: it
was removed, its engine was replaced, or another client made the move. The source then ends the move
without it:

- **Before the commit** "Cancel the move" is `move.cancel` on the source alone, with no try at the other
  end. The offer on a `committing` source is no promise that a cancel is sent: the button reads
  `move.status` first, and sends nothing while the source is still `committing` (the pause is
  `movePausedCommitting`), cancels when it is back at `prepared`, and cancels nothing when it is
  `committed` (the person is offered the release).
- **After the commit** "Release it here anyway" is the forced release above, and the client asks first
  (section 10.5). The carrier's own wait, `forceReleaseAfterMs`, applies only when there is a computer
  to try: here it would guard nothing, so it is skipped, and the source's lease is the only guard.
- **When the source refuses the release because its lease runs**, the person reads when it can be done:
  `moveReleaseIn`, with the time left in whole minutes, rounded up. The client counts it from the
  source's `at` of the commit (`Pane.move`) and `moveLeaseSec`; when there is no `at`, or its clock and
  the source's disagree so that the result is outside the lease, it says the whole lease.
- **When the source does not answer**, it is a cancel the source does not take (above), and the pause is
  `movePausedCancellingHere`. The `move.status` before the cancel is asked for `requestTimeoutMs`; the
  `move.cancel` itself, plain or with `force`, is tried `partRetries` more times, and nothing is read
  after it. The release sends no `move.status` first.

What the other computer still holds ends with its own cleanup. Nobody tells it, and the source never
learns whether it started the session.

### 8.4 Limits

All are `x-limits` of `contracts/protocol.json` and are generated; nothing types them.

| Limit | Value | Meaning |
|---|---|---|
| `moveBytes` | 96 MiB | all artifacts of one move together |
| `moveGitBytes` | 64 MiB | the git artifact: unpushed commits plus the carried work |
| `moveNativeBytes` | 24 MiB | the harness's session files. Over it, the move is `package` |
| `moveTranscriptBytes` | 8 MiB | the transcript artifact: messages, queue, draft; the oldest messages are left out first |
| `movePartBytes` | 1 MiB | one part: one attachment of one request or response |
| `moveParts` | 96 | parts of one artifact (`moveBytes` over `movePartBytes`) |
| `moveFileBytes` | 8 MiB | an untracked file larger than this stays behind |
| `moveListedFiles` | 200 | file names listed in a manifest, a refusal or the sheet |
| `moveListedNameBytes` | 256 | the longest name listed; a longer one is cut (so the list stays under `jsonBytes`) |
| `moveActive` | 2 | moves an engine has open at once (both sides count) |
| `moveIdleHours` | 24 | a `receiving` or `received` move with no request is cancelled |
| `moveStageDays` | 7 | an `arrived` move nobody started is cancelled |
| `moveLeaseSec` | 300 | the wait after a commit before the person may force a release |
| `movePushTimeoutSec` | 300 | how long a push of the branch may run (`move.push`); a client waits this and the margin |
| `moveKeepDays` | 30 | how long the references of a move stay |

**Why the part is 1 MiB.** A part comes from the source as the attachment of a response, and
`x-clientPolicy.responseAttachments` (`bytes` 4 MiB, `transfers` 4, `ageMs` 30000; contract 08,
"Attachments of a response") drops every transfer the client holds when the held bytes pass `bytes`. The carrier holds
at most `x-clientPolicy.move.partsInFlight` parts (2), so at most 2 MiB and two transfers are held,
inside the policy, which this contract does not change. A part must also finish within
`requestTimeoutMs` (12 s): 1 MiB needs about 0.7 Mbit/s, so a link slower than that cannot carry a
move, and the carrier says so after the first part rather than fail on the tenth.

**Sizes and the fence.** `move.check` estimates the move from the folder, and the sheet refuses an
estimate over `moveBytes` or `moveGitBytes` as `too_large` before anything is fenced. The exact
size is known only after packing, which is after the fence (section 8.1): a `move.prepare` that finds
it over a limit ends `released` with the reason `too_large` and the size, so nothing is lost, and
the words say what the person can do: push the branch (a push shrinks the bundle, because origin
then has the commits), or commit less. A transcript or a native artifact over its limit does not
refuse the move. The owner decided yes to decision
D3 (section 12): the sheet offers "Push the branch" next to a `too_large` refusal, and the push is
`move.push`, a request of its own (section 9.2). It is a step the person chose, visible while it
runs and never part of a move: the engine pushes the branch the pane has checked out to the branch
of the same name on `origin`, with the credentials the person's own git has on that computer. It
has the same access as a clone's (section 5.6): no terminal prompt, no credential manager window,
no ssh question, only the protocols of an address of a remote repository, and no hook, filter
program or other program the configuration or the repository names. Nothing is signed
(`push.gpgSign=false`), no tag follows the branch (`--no-follow-tags`) and the push is never forced,
so a branch that `origin` has moved elsewhere is refused and not replaced. It runs off the Core
lock, one at a time for a pane (a second is `pane_busy`). The reasons git has for refusing it before
it pushes stay what they are (`detached_head`, `no_origin`, `git_busy`, `no_repository`, `conflicts`);
any other failure, and the request's own deadline (`movePushTimeoutSec`, which a client waits too, with
the engine deadline margin, so it never gives up on a push that still runs; the pane stays busy until
the push ends), is the refusal `push_failed` ("The branch could not be pushed. ..."), whose words say nothing
of what git printed, since that can hold the origin's address with its credentials. Once it worked
the person asks again: the sheet reads the folder again and the bundle is smaller, because `origin`
now has the commits.

## 9. The wire

### 9.1 Roles and capability

Every `move.*` method is for `human_local` and `human_device`, like `pane.create`; an `agent` or a
`chief` gets `forbidden_role` (an agent cannot move itself in the first version; the owner decided yes to decision D4, so slice
M15 changes this: the agent asks through a card the person answers, and the move is still started
by the person's role), and none of them needs the signed app. The engine lists `session-move` in its `capabilities`,
always: what a move needs of the computer (space, a repository, a signed-in harness) is asked for each
move by the checks of section 7, not once by the capability. A client
offers "Move to..." for a pair of machines only when both list it.

### 9.2 Methods

All are proposed. Every mutation carries an `idempotencyKey` (`move.prepare`, `move.receive`,
`move.part.put`, `move.materialize`, `move.commit`, `move.start`, `move.cancel` and
`move.worktree.clean`). A method answers within `requestTimeoutMs`: the slow ones answer with the
state they started and end with `move.updated`.

**The peer.** `move.prepare` and `move.receive` carry `peer {engineId, name}`: the other machine, as
the carrier knows it from its saved machine and that engine's `welcome`. Each engine stores it with
the move and shows it ("Moved to {name}", "Moved here from {name}"). **The `engineId` is a claim**,
exactly as contract 22 says of any engine's id on the `ssh` route: neither engine can check it, the
carrier may be wrong or lying, and nothing is decided by it. The name is cleaned like every name
(contract 22, section 6), and a client drops it again before showing it.

| Method | On | Params | Result |
|---|---|---|---|
| `move.check` | source | `paneId` | `{movable, refusals, warnings, summary}`: the reasons of section 7.2, `folder_shared`, and the facts the sheet shows (branch, head, `repoKey`, the origin without credentials, counts of changed, new, ignored and left-behind files with their names, estimated bytes, harness, model, mode, whether the turn is running, whether a native move is likely) |
| `move.target.check` | target | `repoKey`, `origin`, `harness`, `estimatedBytes` | `{ready, refusals, workspaces, otherOrigins, moveBack?}`: each candidate workspace with its display folder, its trust, and the harness's state there; and those over another origin, with the origin. With `branch` (and `head`, and `moveId` for the name of a move branch) in the request, each workspace over the project also has `arrivesOn`: the branch the session would arrive on, which is a move branch when the branch is checked out there (an estimate while the target does not have `head`; the `branch` of `arrived` holds). With `branch` and `sourceEngineId`, `moveBack` is true when this engine sent a session of this repository and branch to that engine before, so the sheet can say "on a move back" |
| `move.prepare` | source | `paneId`, `moveId`, `peer`, `stopTurn?`, `idempotencyKey` | `{moveId, state: "preparing"}`. Ends with `move.updated` (`prepared`, with the **manifest**) |
| `move.part.get` | source | `moveId`, `artifact`, `index` | `{index, bytes, sha256, data}`; `data` is a response attachment of one part |
| `move.receive` | target | `moveId`, `manifest`, `peer`, `workspaceId` or `clone: true`, `confirmSameRepository?`, `idempotencyKey` | `{state: "receiving", missing}`: the parts it lacks |
| `move.part.put` | target | `moveId`, `artifact`, `index`, `sha256`, `data`, `idempotencyKey` | `{received, missing}` |
| `move.materialize` | target | `moveId`, `trustWorktree?`, `idempotencyKey` | `{state: "materializing"}`. Ends with `move.updated` (`arrived`, with `paneId`, `workspaceId`, the branch it is on and `warnings`) |
| `move.commit` | source | `moveId`, `idempotencyKey` | `{state: "committing"}`. The folder is read again off the Core lock; ends with `move.updated` (`committed`, with `commitSeq`) or, when the folder changed, `prepared` with `changed_since_prepare` |
| `move.start` | target | `moveId`, `commitSeq`, `continue`, `idempotencyKey` | `{state: "starting"}`. Ends with `move.updated` (`started`, with `continuation`, `reason?`) |
| `move.cancel` | either | `moveId`, `targetCancelled?`, `force?`, `idempotencyKey` | `{state}`. `force` is for a `committed` source only (section 8.3); `move_refused` with `lease_running` before `moveLeaseSec` |
| `move.push` | source | `paneId`, `idempotencyKey` | `{branch, head}`: pushes the pane's branch to `origin` by the same name, with the person's own credentials, never forced (section 8.4). `move_refused` with `push_failed`, with the reason git has before it pushes (`detached_head`, `no_origin`, `git_busy`, ...), or with the reason that says the pane cannot move (`not_an_agent_pane`, `already_moving`, `already_moved`); `pane_busy` while another push of the pane runs |
| `move.worktree.clean` | target | `moveId`, `idempotencyKey` | `{cleaned, reason?}`: removes the worktree the move made, through `WorktreePort::clean` and its refusals (a worktree with changes, one a process uses). It is needed because `task.worktree.clean` takes a `workspaceId` and a `taskId`, and a move's worktree has no task |
| `move.status` | either | `moveId?` | `{moves}`: every move this engine holds that is not final, or the named one |

The **manifest** is one object, at most `jsonBytes`, made by the source and read by the target:
the `moveId`; the `repoKey` (a hint, section 2) and the origin; the branch, the head and the
pane's subfolder of the repository; the artifacts (`git`, `transcript`, `native`) each with
`bytes`, `sha256`, `parts` and the `sha256` of every part; the pane (`name`, harness, model, effort,
mode); the harness version and fingerprint; the left-behind lists (at most `moveListedFiles` names of
`moveListedNameBytes`); the source's machine name and its time. The queue and the draft are not in
it: the queue can hold `promptQueueCount` prompts of `promptBytes`, which is more than `jsonBytes`,
so they travel in the **transcript** artifact. **The target treats the manifest as what a stranger
wrote**: it checks sizes, counts, hashes and the limits above against the parts, recomputes whatever
it can (the repository key, the kind of a mode, the placement of native files), and never lets the
manifest choose a path, a mode, a trust answer or whether anything runs.

The **transcript** artifact holds the messages, the queue and the draft. Messages are ordered by
the engine's own message sequence, which the target keeps (the source's clock is never used to
order or to compare), and are imported before the arrival's own first message. An attachment of a
message travels as its description only (name, type, size and a thumbnail within
`promptAttachmentThumbnailBytes`); its bytes stay on the source, and the imported message says
"attachment not carried". A prompt that goes in the queue goes only there: a row it has already
(contract 04, R17) stays on the source, because rows and prompts get new ids on the target, which
could not tell that the two are one message. It gets its row there when it runs.

The transcript artifact is one JSON document, `{"version": 1, "messages": [...], "queue": [...]}`,
and the git artifact is the bundle file `soyeht-vcs` writes (section 5.1); the commit ids of the
staged and the work-tree snapshots are in the bundle's refs, so the manifest does not repeat them.
The draft the pane holds is only a flag on the pane (`pane.draft` carries no text), so the transcript
has no draft text. Two answers the table above leaves implicit: a `committed` source no longer counts
toward `moveActive`, which limits the moves that are still being made, and `move.status` with a
`moveId` also answers for a move that is final, so a carrier that lost the answer to `move.cancel`
can still read `released`.

A part is read and written by index, so the carrier can resume: the target says what is `missing`.
`move.part.put` is idempotent by `(moveId, artifact, index)` and refuses a part whose hash differs
from the manifest's. An unknown `moveId`, or one the engine already finished, is `not_found`.

What the target answers, where the table above leaves room. `move.receive` for a `moveId` it
already holds, with the same manifest and any key, answers the state and the parts it lacks, so
a carrier that came back resumes where the copy stopped, and counts as a request for the wait of
`moveIdleHours`; a different manifest is `idempotency_conflict`, for ever, a cancelled move
included. A part is held only when its size is the one the manifest fixes (`movePartBytes`, the last
part shorter) and its hash is the manifest's; when the last part of an artifact arrives the
artifact is read whole against its `sha256`, and one that does not match is dropped and listed in
`missing` again. A harness whose `setupState` is anything but `ready` (`not_checked` included, for no
session of it has opened on that machine) is `harness_needs_login`, or `harness_not_installed` for
`not_installed`, so a move never commits to a machine that cannot start the agent. A manifest whose
size or hash is not the one way of writing it, or whose `subfolder` is not a path under the project, is
refused before anything is held (`invalid_params`, or `unsafe_path` for a path).

`move.materialize` answers `materializing` at once and the work (the bundle read, the paths checked,
the branch made, the worktree through `WorktreePort`, the work written into it) runs off the Core
lock; the event `arrived` carries the `paneId`, the `workspaceId`, the `branch` and the `warnings`,
or the move is `cancelled` with the reason the refusal gave (`unsafe_path`, `base_missing`,
`too_large`, or `failed`), and what the work made is taken away: the worktree, unless it holds
changes (it is then kept and the person is told), and the pane; the branch stays, as
`WorktreePort::clean` leaves every branch. Each step records what it made on the move's row when
it made it (the repository's folder, the branch the arrival is on, the worktree), and every removal
reads the row and nothing else: the cancel of the person, the failure of a step, the failure to
store the arrival and the recovery of a target that stopped all remove the same things whatever
became of the pane or the workspace. A step that cannot record what it made ends the move the same
way. One window is left: an engine that stops between the program making the worktree and the
record of it leaves a worktree the row does not name, and the removal then finds it by the branch
the first step recorded (it never removes the project's own folder). Closing the arrival's workspace or pane is the
person's and is not refused, and the move can still be cancelled afterwards. A target that stopped
while it was materializing cancels the move with the reason `interrupted`. The arrival is a pane that
nothing runs in: its `Pane.move` is `arrived`, its prompts, input, configuration and agent messages
are refused with "This session is arriving from {machine}", its conversation is the imported
transcript followed by a note that it moved here, and the prompts that were queued on the source are
queued paused. Warnings are `branch_in_use` (the arrival is on a move branch), `worktree_untrusted`
(`trustWorktree` was not given, or the caller may not decide it) and `lfs_pointers` (the worktree holds
Git LFS pointers, section 5.2). A pane never arrives in
`full_access`, nor in a mode its harness announces no kind for. `move.start` is asked after the
source committed, with its `commitSeq`; it answers `starting`, and the event `started` says the
`continuation`: `native` when the source sent the harness's session files and this machine placed
them (section 6.2), `package` otherwise, with the `reason` of section 6.2. A move that continued
native and whose harness could not load the session becomes `package` with the reason
`native_lost` (a `move.updated` of the final row). The handover prompt is `prompts/move-session.en.md`, queued ahead of everything else, and
the prompt "Continue where you stopped" follows it when the person's turn was interrupted
(`continue`). Cancelling an arrival closes its pane and removes its worktree through
`WorktreePort::clean`, which refuses one with changes: the worktree stays and the move's reason is
`worktree_kept`; `move.worktree.clean` removes it later, by name. The worktree is the one the move
recorded, or, when the engine stopped before it recorded it, the one the move's own branch is
checked out in, found by listing only (a worktree is never made to be removed) and removed only when
it is not the project's own folder (compared as the system names both). A listing that fails, or a
branch with no worktree, or one checked out in the project's own folder (which `move.worktree.clean` answers as refused), removes nothing and is never `worktree_kept`: that reason always means a
worktree that stayed. Not in this slice, and not told
by `arrived.warnings`: `model_not_offered`, `effort_not_offered` and `mode_not_carried` (the pane
starts in the harness's own model and effort).

### 9.3 Events

| Event | Durable | Carries |
|---|---|---|
| `move.updated` | yes | `moveId`, `side` (`source` or `target`), `state`, `paneId` (this engine's), `reason?`, `manifest?` (on `prepared`), `warnings?`, `continuation?` (`native` or `package`), and `peer`: the one the engine stored from the carrier (a claim), so the record and the arrival can say it |
| `move.progress` | no | `moveId`, `phase` (`stopping`, `packing`, `sending`, `cloning`, `unpacking`, `starting`), `done` and `total` in bytes. Sent by the engine that does the work, at most every `x-clientPolicy.move.progressMs`. The carrier's own `sending` count is what it draws; the engine's is for the other clients watching |

The pane carries the move into the snapshot: `Pane.move` is `{moveId, state, peer, at?}` while a move is
open on this pane (`at` is when it committed, on the source, or arrived, on the target, by that engine's clock, so a client that reconnects can still say "Moved to {machine} at {time}"), which is how the record and a fenced pane are drawn by a
client that was not there. The engine clears it when the move ends (`released`, `cancelled`, or `started`, when the agent starts and the arrival pane is an ordinary one), so what the arrival said of itself moves to `Pane.arrival`, which the engine writes in the same change and keeps for good, like the transcript's own line "Moved here from {machine}" that it stores with the arrival. `Pane.arrival` is `{moveId, peer, at?, continuation, warnings?}`: where the session came from, when the arrival was made (by the target's clock), `native` or `package`, and what the target warned of. The warnings wait on `Pane.move` while the arrival has not started (`PaneMove.warnings`) and pass to `Pane.arrival` when it does. The arrival card of section 10.2 is drawn from it, so a window that was not there, or that opens again, draws the same card; `move.updated` is not a source for it. The `moves` section of the snapshot lists the moves that are not final,
so a client that connects after a crash finds them.

### 9.4 Errors

One code is added to `x-errorCodes`: `move_refused`, whose `data` has `kind`, `moveReason` (a value of
`MoveRefusal`, an open enum of the reasons in sections 7.1 and 7.2, of which `engine_too_old` is the
client's own, read from the capabilities) and `side`. Everything else a
move can meet already has a code: `not_found`, `forbidden_role`, `pane_busy`, `idempotency_conflict`,
`disk_full`, `harness_unavailable`, `needs_login`, `git_unavailable`, `attachment_limit_exceeded`,
`stale_reference`, `internal_error`. A reason an older client has never heard of is shown with the
words of `moveRefusalOther`, never as a failure to decode.

### 9.5 Texts, secret names and client policy

`x-clientPolicy.texts` gains the keys named in this file (`moveMenu` and `moveNoComputers` (the
menu row, and why it is dimmed with no other computer), `moveThisComputer` (what the words call the
computer they are on while the client does not know its name), `moveAnotherComputer` (what such a
computer is called on the other one, which keeps the name), `moveChecking`, `moveReady` and
`moveCheckFailed` (a computer the sheet is asking, one that can receive the session, and one that did
not answer), `moveTrustNotice` (the line of section 7.1 the sheet says before "Move"), `moveTitle`,
`moveSheetMachine`, `moveSheetProject`, `moveDataNotice`, `moveContinueAfter`, `moveContinue`, `moveWait`,
`moveStopTurn`, `moveButton`, `moveProgress<Phase>`, `moveDone`, `moveRecord`, `moveOpenThere`,
`moveBringBack`, `moveArrived` (and `moveArrivedNoTime`, for an arrival whose time is not known),
`moveAgoNow` and `moveAgo` (how long before now a record or an arrival happened, `{duration}` being
the usage detail's span: "5m", "1h 30m"), `moveUnfinished`, `moveFinish`, `moveCancelled`, `moveClose`,
`moveSourceSilent`,
`moveNothingLost`, `moveForced` (the release by force, which does not say that nothing was lost),
`moveRefusal<Reason>`, and the ones section 9.6 adds: `moveWarning<Kind>`, `moveCancelMove`,
`moveDifferentOrigin`, `moveSameProject`, `movePushing`, `movePushBusy`, the pauses
`movePausedCommitting` and `movePausedCancellingHere`, and the waits `moveWaitingSource` and
`moveWaitingTarget`; and those of a move that waits with an end missing: `movePausedSourceAway`,
`movePausedComputerGone`, `moveNotInWindow`, `moveReleaseQuestion`, `moveReleaseKeep` and
`moveReleaseIn`), and `x-clientPolicy.move` holds the rules both carriers share:
`partsInFlight` (2), `partRetries` (3), `partPauseMs` (500: how long a part that failed waits before it is
asked for again), `progressMs` (250), `forceReleaseAfterMs` (120000: the
wait before the person may force a release, when there is a computer to try), `commitWaitMs` (30000: how long a cancel waits for a
source that is still `committing`), `retryPauseMs` (1000: how long the carrier waits before it asks an
engine again that did not answer or was busy) and `updateWaitMs` (1000: how long it waits for an event of
the move before it reads the engine's `move.status`), with the state of the carrier's steps in
`contracts/vectors/move.json`. The texts with `{machine}`, `{source}`, `{harness}`, `{size}` and `{limit}` are
filled by one shared function, tested by the vector, so the Mac, the Windows and Linux app and the
phone say the same sentence. `moveThisComputer` takes a capital where it opens the sentence ("This
computer doesn't offer the model ..."); a computer's own name is written as the person gave it.
`{source}` is the name this window gives the machine the session starts from: its own engine's name for
this computer, and the person's name for a saved machine, which can be the one in view. So a pause or a
refusal never calls the source "this computer" unless the client does not know its name (the
`sourceNamed` section of the vector).
How many moves a client keeps the time of, for the record's "Moved to {machine}, {time}", is
`x-clientPolicy.caps.heldMoveNotes` (32); the oldest is let go of past it.

**The secret names are not client policy.** `x-clientPolicy` is for rules the clients share. The
list of section 5.4 is a security rule the engine enforces on both sides, so it is a section of its
own, `x-moveSecretNames`, generated into `soyeht_protocol` like the limits, and read by the engine,
which passes it to `soyeht-vcs`. The clients see only the names the engine returns.

`contracts/vectors/move.json` holds the cases every client and engine passes: the repository keys
(section 2, with a subgroup, a `user@host:path` form, a local path and a host alias), the secret
names (with case), the words of each refusal, the banner of section 10.5 on each side, the warnings
that name a computer and, with the carriers (M7), the order of the carrier's steps and what it does
at each failure of section 8.3. That last part is the `carrier` section of the vector: a
scenario and cases that run on two scripted engines (what the person did, every call the carrier sent, in order, how
each part went, and how the move ended; the scripted engines keep the answer of each `idempotencyKey` as contract 08 R09 says, so a key reused for another request fails the case), which the Rust carrier passes (M7) and the Swift carrier passes (M9). The `alone` section is the move
whose other computer is not in the window (section 10.5). The engine
passes the secret names (the repository keys are passed from M3), and `contracts/test_move_rules.py` holds the words equal
to the texts and the names of the cases equal to the schema's.

### 9.6 The types of the schema

The schema names what sections 7 and 9 describe, and where it had to choose it chose as follows.

- **Parameters and results** are `Move<Method>Params` and `Move<Method>Result` for each method
  (`MoveCheckParams`, `MoveTargetCheckResult`, ...); `move.part.get` answers a `MovePart`, and
  `move.materialize`, `move.commit`, `move.start` and `move.cancel` answer a `MoveStateResult`
  (`{state}`). The events are `MoveUpdatedEvent` (durable) and `MoveProgressEvent` (live).
- **`MoveState`** is one open enum for both ends: `preparing`, `prepared`, `committing`,
  `committed`, `released`, `receiving`, `received`, `materializing`, `arrived`, `starting`,
  `started`, `cancelled` (`materializing` and `starting` are what those two methods answer).
  `MoveSide`, `MoveRefusal`, `MoveWarningKind`, `MoveArtifactKind`, `MovePhase` and
  `MoveContinuation` are the other enums; every one but `MoveSide` is open, so a client keeps a
  value a later engine adds and shows `moveRefusalOther` for a reason it does not know.
- **`MoveRefusal`** holds the reasons of sections 7.1 and 7.2, `clone_failed` (section 5.6), `push_failed` (section 8.4) and `lease_running` (section 8.3).
  `ErrorData` gains `moveReason` (a `MoveRefusal`; the name says which refusal it is, so a later kind of error can have its own) and `side`, which `move_refused` fills. A refusal
  that `move.check` or `move.target.check` found is a `MoveFinding`: the reason, and the `subject`,
  `size` and `limit` that fill `{operation}`, `{folder}`, `{name}`, `{size}` and `{limit}` in its
  words. `move.updated` and the `moves` section give `reason` as text: a `MoveRefusal`, or `forced`
  or `expired`, and from the source engine also `cancelled` (a `move.cancel` of a move that had not
  committed, or of a committed one after the target cancelled), `failed` (the packing failed for
  a reason of the engine's own) and `commit_failed` (the second read of a commit failed or never
  ran, so the move is `prepared` again). A refusal found while packing carries only its value: the sizes of a
  `too_large` are in the `move.check` finding.
- **A warning** is a `MoveWarning`: a `MoveWarningKind` and the values that fill its words. The
  kinds are `folder_shared` (section 7.2), `model_not_offered` and `effort_not_offered` (6.3),
  `mode_not_carried` (6.3, `subject` is the mode that applies), `worktree_untrusted` (7.1),
  `branch_in_use` (5.3, `subject` is the branch the arrival is on and `original` the one that is
  in use) and `lfs_pointers` (5.2). Each has its words in `x-clientPolicy.texts.moveWarning<Kind>`.
- **The words** of every `MoveRefusal`, `MoveWarningKind` and `MovePhase` are texts of
  `x-clientPolicy.texts` (`moveRefusal<Reason>`, `moveWarning<Kind>`, `moveProgress<Phase>`), and
  `contracts/generate.py` fails when one is missing or a word fills a value no move supplies. The
  vector holds the words each refusal comes out as, once filled.
- **Hashes** are `MoveHash`, 64 lower-case hexadecimal characters; the engine refuses another
  spelling. **A part** travels as an `AttachmentRef`: `move.part.get` answers it as the attachment
  of the response and `move.part.put` takes the frames before the request, so `move.part.put` is a
  method that takes attachments (`method_family::ATTACHMENTS`).
- **`MoveInfo`** is a move as `move.status` and the `moves` section list it, and `PaneMove` is
  `Pane.move`. `move.status` also carries the `manifest` of a move that is open on the source, from
  `prepared`, so a carrier that missed `move.updated` can read it and finish the copy; the `moves`
  section leaves it out, to keep a snapshot small. `SnapshotSection` is now an open enum, so a client that reads a snapshot keeps the
  pages of a section it does not know instead of failing, which lets an engine add the `moves`
  section.
- **The secret names** are `x-moveSecretNames`; `soyeht_protocol::move_rules::SECRET_NAMES` is the
  generated list, and a test holds it equal to the schema's and the names of section 5.4.

## 10. The clients

### 10.1 The carrier

One piece of the shared client for each stack runs a move (`MoveCarrier` in `apps/shared`, `move` in
`soyeht-client`), over the engine handles of contract 22 and nothing else. It is a state machine
that the vector fixes:

1. `move.check` on the source and `move.target.check` on the target; stop on a refusal and show it.
   The one exception is the source's `turn_running`: it is the refusal the sheet can lift (its
   "Stop the turn and move" is `stopTurn` of `move.prepare`), so the carrier keeps the check going
   and the sheet shows the facts with the choice.
2. Wait for the person's **Move**.
3. `move.prepare`, with the `peer` it knows for the target; wait for `prepared`; on a failure stop (the
   source released itself).
4. `move.receive` with the manifest and the `peer` it knows for the source; copy the parts the target lacks, `move.part.get` then
   `move.part.put`, with `partsInFlight` parts at once and the retries of section 8.3.
5. `move.materialize`, with `trustWorktree` as the sheet set it; wait for `arrived`.
6. `move.commit` on the source; wait for `move.updated` `committed` (it carries `commitSeq`).
   **The carrier never sends `move.start` before that event.**
7. `move.start` on the target, with the `commitSeq` and the person's `continue` choice; wait for
   `started`.
8. Show the result and, when the person asked, open the arrival.

At any failure it follows the table of section 8.3. Before it sends `move.start` it reads the source's
`move.status` again and does not send it if the source is not `committed`.

When a client connects and a move is not final on either machine, it shows the banner of section 10.5
and can finish it from the engines' states alone.

### 10.2 The Mac and the Windows and Linux app

- **Where.** "Move to..." in the pane's menu and in the command palette, on an agent pane that
  belongs to a machine whose engine offers `session-move`. It is disabled with the reason when it
  cannot work: on a terminal ("In a terminal, the conversation belongs to the program that runs
  there"), on a record ("Already moved to {machine}"), when there is no other machine
  ("Add another computer to move a session to it", with the action of contract 22), or when none of
  them can take it (below). The Windows and Linux app says the reason under the pointer, the Mac on a
  line under the item of the Pane menu. The rule and its sentences are the `menu` section of
  `contracts/vectors/move.json`, which both clients pass. While the machine in view is not connected the
  item is dimmed with no reason, which the window already shows.
- **Which computers the Windows and Linux app gives a move.** A move starts from **the machine in
  view**, whose pane it is, and that is not always the computer the window runs on: "Move to...", the
  banner of section 10.5 and "Bring it back" all take the machine in view as the source and every other
  machine of the window, this computer included, as a possible other end. Of each the window gives a
  move its engine handle, the engine id it recorded, its name (for this computer the name its engine
  gives in `welcome`, or `moveAnotherComputer` when it gives none, because the other end shows it on its
  own machine, while in this window the words say `moveThisComputer`; for any other the saved name;
  `peer` carries it), and the `capabilities` of its last snapshot. The machines given are those **whose
  engine the client has recorded** (contract 22, section 3): a paired one from its pairing link, one
  over `ssh` from the first time it answered, in this run or an earlier one. One it has no engine id for
  is not given, and of two machines that reach one engine only the one that holds it is. **A machine
  that dropped stays**: it is listed and cannot be chosen (section 7.1), it is asked again on "Check
  again", and a move with its other end there can still be brought back or released by force, which
  exists for a computer that does not answer. This and the next three points are of the Windows and
  Linux app, except the next one, which is of the Mac too; the Mac's are below them.
- **When a computer cannot take or give a session.** In the sheet, one that does not answer says
  `moveCheckFailed`, and one whose engine does not list `session-move` says
  `moveRefusalEngineTooOld`. The row of the menu is dimmed when no other machine is known to list
  it, with the reason: `moveNoComputers` when there is no other machine, `moveUnreachable` for one
  that has not answered since the window opened, else `moveRefusalEngineTooOld`. When it is the
  machine in view that does not list it, the row says `moveRefusalEngineTooOld` with its name.
- **Another machine comes into view.** An open move stays with the machine it starts from, like
  everything the window keeps for a machine's panes: its sheet leaves the screen, its carrier goes on, what
  the carrier says reaches it, and the sheet is there again, on the page it is on by then, when that machine
  is back in view. The sheet is not closed instead, because a pause is a decision the person still owes.
  The banner of section 10.5 leaves out a move this window carries, on both its ends, until the move is
  paused on a machine that is not in view: the person does not see its sheet, so the banner of the
  other end says that the move did not finish.
- **A computer changes its engine or is removed.** When the person confirms another engine on a
  machine (contract 22, section 3) or removes the machine, a sheet that lists it and has begun nothing
  closes, and a move to that machine is cancelled: carried on, it would go to an engine it was not
  begun with. If the cancel pauses, "Finish" is not offered: the person ends the move by cancelling
  again or releasing by force, neither of which needs that computer (section 8.3, "With no computer to
  ask"), or closes the sheet. A move between two other machines goes on with all its choices. In both
  cases "Try again" opens the sheet afresh, over the engines as they are, or closes it when no other
  machine is left. A move that starts on the machine ends with its old engine when that changed. The
  machine a move starts from has a rule of its own, which is the next point.
- **The machine a move starts from.** Its engine holds the session and is the one that finishes or
  cancels, and nobody could ask it from here once the machine is forgotten. So on the Mac, and in
  the Windows and Linux window, while a move that starts on it is open, and this window could finish
  or cancel it:
  - the machine **answers**: "Remove" says `machineRemoveMoveOpen` and changes nothing;
  - the machine is **away**: "Remove" asks its question with `machineRemoveMoveAway` added, Return
    never removes the machine, and removing it is a press of its own. A machine that never comes back
    is not kept in the list for ever;
  - the machine revoked this computer, or answers as another engine: the ordinary question, because
    nothing could be decided there any more.

  The Mac asks a paired machine to revoke this computer first, and reads the rule again if it did
  not: a move may have opened meanwhile. The Windows and Linux window removes only the machines
  reached by `ssh`, which have nothing to revoke. The cases are
  `contracts/vectors/machine-remove.json`, which both clients pass. An open move is one the machine's
  engine last told of; the Windows and Linux window adds the one it carries itself, which that engine
  may not have told of yet. Either client can cancel every open move that starts on the machine (section
  8.3, "With no computer to ask"), so every one counts, wherever its other end is. The question of the
  Windows and Linux window is the second press of the same button, and it answers what the first one
  showed: when the machine comes back or goes away in between, the press asks, or refuses, afresh. The
  second click of a double click, by the system's own interval, never removes a machine, with an open
  move or without.
- **The sheet of a paused move can always be closed**, whichever computer does not answer or has left
  the window, with its close button or with Escape. Escape does what the button does on every page of
  the sheet: on the Windows and Linux app a running move goes on behind its chip, and on the Mac, where
  that button is dimmed while a move runs, it does nothing then. No other key reaches a pane under the
  sheet, and no shortcut or menu item (paste, close the pane, split it) acts on one. On the Mac Return
  closes a paused sheet too: it is the key of its Close button.
  Closing a paused one cancels nothing on either end: the source's engine keeps the move (section
  8.2), and what the target holds waits for the person's answer or ends with the target's own cleanup
  (section 8.3). The banner or the record of section 10.5 shows the move after that and offers to end
  it. The sheet says what stays open and where in two cases:
  - the source does not answer: `movePausedSourceAway`. When it answers, the client finds the move again
    (section 10.5);
  - the other computer is not a machine of the window, because it was removed, its engine was replaced or
    another client made the move: `movePausedComputerGone`.
- **Which computers the Mac gives a move.** `MachineRegistry.moveRoute` (`apps/shared`) is the one
  source of "Move to…", of the banner of section 10.5 and its Finish, of "Bring it back" and of the
  name of the computer in view. The machine in view, whose pane it is, is the source, and every
  other machine of the window, this computer included, is a possible other end: a session of a
  remote machine moves here too. The machines given are those whose engine the client has recorded
  (contract 22, section 3), and of two that name one engine only the one whose connection stays. The
  views observe it, so a machine added while the window is open is offered as soon as it answers.
  - "Move to…" is enabled when the machine in view is connected and offers `session-move`, the pane
    is an agent's that is no record and has no open move, and at least one other machine has
    offered `session-move` since the window opened. When it is not, the Pane menu says why. The menu
    acts on the selected pane of any kind: one that is neither an agent's nor a terminal has no reason.
  - **A machine that dropped stays**, with what it last offered: the sheet says that it did not
    answer (`moveCheckFailed`) and asks it again, and a move with its other end there can still be
    finished, brought back or released by force. A machine that has not answered since the window
    opened is asked too: only an engine that answered without the capability is
    `engine_too_old`.
  - `peer` carries the name the person gave a saved machine, and for this computer the name its
    engine gives in `welcome`. When there is none it is `moveAnotherComputer`, because the other end
    shows it on its own machine; in this window the words still say `moveThisComputer`.
  - The Mac goes by the moves the machine's engine last told it (see "The machine a move starts
    from" above), so the rule holds after the sheet was closed, and after the app started again once
    the machine has answered.
  - A machine that is removed, or whose changed engine the person confirms, takes its handle with
    it: a move that is open on the old one is not carried to the new engine. Its sheet says that the
    computer does not answer while the move runs, and once it is paused that this window no longer
    reaches it (`movePausedComputerGone`), with what the source can do alone (section 10.5).
  - "Open there" is still dimmed on the Mac, with `moveOpenThereNotYet`: the person chooses the
    machine in the list of machines.
- **The sheet.** A list of the person's other machines, each with its state (ready, or the refusal of
  section 7.1 in words with its action). The one preselected is the first of the list that is ready,
  once those before it have answered, never the one that answers first (the `preselected` section of
  `contracts/vectors/move.json`, which both clients pass). Under the chosen one the project there (the
  workspace list `move.target.check` gave, the first match preselected, and the folder shown as the
  target's engine says it). Below, what goes: the branch, "{n} changed files, {m} new files, {size}";
  the conversation ("The conversation continues with its own memory" or "The last {n} messages are
  handed over", with `n` from `harnessContinuationMessages`; `native` or `package` as far as
  `move.check` can tell); what stays behind (ignored files counted, large and secret-looking files
  named); on a move back, the line of section 5.3 about the old copy; which branch the work will arrive
  on when the target already has it; the choice of section 6.4; and `moveDataNotice`. One primary
  button, **Move**; a secondary, **Cancel**. When the turn is running the sheet adds "Stop the turn and
  move".
- **Clone it there, Push the branch.** A target that has no project of the repository and answers
  `cloneable` is not a refusal: the project list there ends with **Clone it there** (`moveCloneIt`),
  chosen by itself when nothing else is there, and the move is sent with `clone` and no project
  (section 5.6); the trust notice is said as for any project. When a computer is refused for
  `too_large`, the first page and the page of that refusal carry **Push the branch** (`movePushIt`):
  it calls `move.push` on the source, the sheet says "Pushing the branch to its origin"
  (`movePushing`) until the source answers, and then asks every computer again, because the bundle
  is smaller. A push that did not work ends on `push_failed` with "Try again"; a push still running
  answers `pane_busy`, which says `movePushBusy`. The button is not offered a second time in the
  same sheet: a second push would not make the move smaller. The Windows and Linux app and the Mac
  offer both.
- **Progress.** The sheet becomes the progress: "Stopping the agent", "Packing the work", "Sending 12 of 40
  MB", "Setting it up on {machine}", "Starting the agent". A failure says what happened, then
  "Nothing was lost: the session is still here" (`moveNothingLost`) when the source is `released`, or
  "Try again" and "Cancel the move" when it is `prepared`. On the Windows and Linux app the sheet of a
  running move can be closed too: the pane's header carries a chip with the phase, which opens it
  again. The Mac has no chip: the sheet of a running move stays until the move ends or the person
  cancels, and the way back to a closed paused sheet is the banner or the record of the pane (section
  10.5).
- **The result.** The source pane turns into the record with **Open there** and **Bring it back**.
  The arrival, on the target, opens with the transcript up to the move, a marker "Moved here from
  {machine}, {time}", and a line that says `native` or `package`, what was left behind, any warning
  (a mode that was not carried, a model that was not offered), and whether the agent is working or
  waiting. All of it is read from `Pane.arrival` (section 9.3), which the engine keeps with the
  pane, so the card is the same after a restart of the window. It never takes the focus of a window
  that did not start the move.
- **Tokens.** The sheet's size, the chip and the card use the tokens of `contracts/design-tokens.json`
  (a sheet both clients draw is a token of a shared section); the interior of the pane is flat.
- **Left for later.** The Windows and Linux app does not yet have the command palette's
  "Move to..." entry, nor the action beside "Add another computer" (contract 22), and "Open there" on
  the record is drawn dimmed: its reason says to open the machine from the list of machines, or that
  the machine is not in this window. "Bring it back" works when the computer the session went to is a
  machine of the window: it opens the sheet on the record and cancels the move (section 8.3), and a
  pause over it can be closed, because the record is where the person finds the move again. When that
  computer is not in the window the record offers the release in its place (section 10.5).

### 10.3 The phone

A phone holds one computer's credential today (contract 22, section 9), and a move needs a carrier
with both machines. So in the first version (the owner decided yes to decision D2, section 12, and
slice M13 lets the phone start a move that a computer client carries, which changes this section):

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
with **Finish** (the carrier continues from the state, section 8.3, reading the manifest from
`move.status`) and **Cancel the move**. `{machine}` is the computer the move goes to, on both sides:
on the source it is the peer's name, and on the target, whose peer is where the session comes from,
it is the name of the target itself. A client that does not know that name says `moveThisComputer`
("this computer"). The `unfinished` cases of the vector fix both sides. The
engines never finish a move on their own, except the target's `moveStageDays` cleanup.

When the person chooses **Finish** from the banner, a source that is back at `prepared` with
`changed_since_prepare` or `commit_failed` is already over while the target is before `starting`:
the carrier cancels both ends and offers "Try again" without committing again (if the target is
`starting`, nothing is released and it pauses at `nowhere`). A step that is already under way
(`preparing` on the source, `materializing` or `starting` on the target) is waited for rather than
sent again; if the engine being waited for answers `not_found`, the wait ends (undoing before the
commit, or pausing at `nowhere` after it), and a target that goes back from `starting` to `arrived`
is started again once in a run, pausing at `nowhere` if it goes back a second time. When
a paused sheet closes, the client remembers the person's choices in memory for that move so **Finish**
keeps them. Otherwise, if **Finish** reaches a step that needs a choice the client does not have —
`move.receive` (before copying anything) or `move.materialize` on a `received` target — it pauses at
`cannot finish` (`movePausedCannotFinish`) so the person can cancel the move.

When the person cancels the wait of a client that is reading the move, or an unexpected error stops
the read, the move stays where it was and the client shows the pause that says so: a move the source
holds only `preparing` or `prepared` (or that the client has not yet read) waits at its copy, one the
source is known to hold `committing` or `committed` waits at the target that does not answer
(`nowhere`), and a move the source has `released`, or does not know, is cancelled. A client that was
reading the source to cancel the move says that the source did not answer (section 8.3).

The sheet of a paused move always closes (section 10.2), so the pane is where the person finds the
move again. The banner tells a move the source holds `preparing`, `prepared` or `committing`, and
reopens the sheet on that move's page. A move the source committed (the session runs nowhere, and a
committed source is the record) is found on the pane that became its record. Both stay on the pane
while the source does not answer, from the last thing it told, and on the Mac they say so
(`moveUnreachable`, with the source's name). On the Mac the banner is drawn over the window for the
selected pane, and the record is a card of the pane that a short pane never gives up (ADR 0190).

**What the banner and the record offer** depends on whether the other computer is a machine of the
window. One that is and does not answer still is, and the client asks it first. One that is not is
nobody the client can ask, and the source ends the move alone (section 8.3, "With no computer to ask"),
so nothing is offered while the source, which is the machine in view, does not answer.

| The source holds the move | The other computer is a machine of the window | It is not |
|---|---|---|
| `preparing`, `prepared` | Finish, Cancel the move | Cancel the move |
| `committing` | Finish, Cancel the move | Cancel the move, which reads the source again and sends nothing while it is `committing` |
| `committed` (the record) | Bring it back; the release by force is offered on the sheet, after that computer was asked | Release it here anyway |

The banner on the target's side only says that the move did not finish. A record that offers the
release says why in one line, `moveNotInWindow`, because the move may be an old one and the button would
be a surprise. The first press sends nothing. It asks `moveReleaseQuestion`, which says what may be true
and promises nothing, since the window cannot know whether the other computer started the session. The
answers are `moveReleaseKeep` ("Keep it as it is") and `moveForce`. The first is the one Return and
Escape give; the release cannot be undone, so it takes a press on its own button. No key goes past the
question to a pane under it: with the keyboard still in a composer, Return would send its message. The
same question comes before every such release, also from a paused sheet and also after the lease
refused one.

The rules of this part are the `alone` section of `contracts/vectors/move.json`: what each state
offers, the question, the time left, what a paused sheet offers and the carrier's calls. The Windows and
Linux app and the Mac pass it.

On the Windows and Linux app, while the sheet of a running move is hidden the pane's chip shows it
again, also when the source fell silent before it told a phase.

Known gap (slice M4 closes it): until `move.status` carries the manifest, a client that did not
receive the source's `move.updated` event `prepared` (it connected after it, and the event cursor
did not replay it) holds no manifest, and the carrier of the Windows and Linux app says so
(`Pause::CannotFinish`) when "Finish" needs it: the copy is the one step that does. The person can
still cancel the move, and a move whose target already holds the manifest (`arrived` or later) needs
it no more and finishes from the states alone. When the status gives the manifest, "Finish" works
from the engines' states alone, as the table of section 8.3 says.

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
  and listed); a move back (the old checkout is byte-for-byte untouched, the work arrives on a move branch in a new
  worktree); a branch that is checked out clean in the target's normal checkout (the move branch,
  the checkout untouched), a branch with extra commits there, a branch not checked out and behind the
  head (moved to the head); every refusal of section 7, one case each (the target's harness missing
  and unsigned are the adapter's setup states; trust is `undecided`); a repository over another
  origin (confirmed, and refused when git cannot prove it); names that collide by case; the folder
  changed between prepare and commit; every call of the fenced-pane table of section 8.1; an idle
  `receiving` move expiring; a `moveId` reused for another pane; a part dropped, a part with a wrong hash, a repeated step with the
  same key; the carrier killed after each state (the next client finishes it); the engine of either
  side restarted at each state; both machines' `move.status` after every step; the source's fence
  surviving a restart with the supervisor's recovery on; the native resume refused by the adapter
  (the package continues, the pane says so); the permission mode of kind `full_access` not carried.
- **A hostile source.** The test drives the target with a manifest it wrote by hand: a queue that must
  stay paused whatever `continue` says; a mode whose kind the manifest claims and the target's harness
  does not; a native file with `..`, an absolute path or a link; a session file that holds grants; a
  forged `repoKey`; a bundle that builds on nothing the target has; a part larger than
  `movePartBytes`. Each is refused or ignored, and nothing is written outside the move's worktree.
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

## 12. Outside this version, and open decisions

Moving a pane that owns a task or has helpers; moving a whole workspace in one gesture; a terminal
pane; moving several panes at once; cloning more than the one repository of the move; a move
without the carrier, engine to engine, or through a relay; resuming the harness's native session for
every harness (the first adapters are in section 13, the rest are slices of their own); moving more
than `moveBytes`; carrying credentials, logins or the permission mode `full_access`; keeping the old
and the new in step; and a phone that carries a move before it holds two machines.

**Four decisions were the owner's, and the owner has decided yes to all four.** The text above is
the first version, which is the smaller one: it is written for D1 and for "no" on D2, D3 and D4. Each
"yes" after D1 adds a slice in section 13 (M13, M14 and M15), and when one of them lands it changes the
text it names (sections 8.4, 9.1 and 10.3) in its own pull request, so the text and the code do not
disagree.

| # | Decision | Decided | In the first version | What the decision adds |
|---|---|---|---|---|
| D1 | The worktree a move makes takes the trust of the repository folder, as a decision the sheet states (section 7.1) | yes | `trustWorktree`, as written | nothing more |
| D2 | A phone may start a move that a computer client carries | yes | the phone only watches (section 10.3) | M13: a durable request on the phone's engine that a computer client connected to both machines offers to the person and carries |
| D3 | A move may push the branch for the person when the bundle is over the limit | yes | refused with the way out (section 8.4) | M14: the sheet offers "Push the branch" with the person's own git credentials on the source, a visible step, never silent |
| D4 | An agent may ask to be moved, with a card the person answers | yes | `forbidden_role` (section 9.1) | M15: a card in the agent's pane that names a machine; the person's answer starts the move |

**Open: the iPhone app shows none of the words of an arrival's warnings** (`arrived.warnings`,
`lfs_pointers` among them), so a person who reads the arrival there is not told. The Mac and the
Windows and Linux app show them.

The protocol slice (M2) holds only what the first version needs. A method, event, field or word that
M13, M14 or M15 needs is added by that slice, with its own entry in section 9 and in the vector.

## 13. Slices

Each is an agent-sized pull request, in the order of dependency. The sizes are agent-days of one
agent working alone; the review column is what `gate_plan.py` will say.

| # | Slice | Depends on | Size | Review | Proves |
|---|---|---|---|---|---|
| M1 | this contract, ADR 0187 and the change to contract 22's last line | none | 1 | optional | the documents pass `check_doc_names.py` and the layers check |
| M2 | **the protocol**: the twelve `move` methods (with `move.worktree.clean`), events, the error code, `Pane.move`, the `moves` section, the limits, the texts and `x-clientPolicy.move`, the `x-moveSecretNames` section and the change to `contracts/generate.py` that reads it and writes a `move_rules` module of `soyeht_protocol` (a list of case-insensitive name patterns, with its `--check` and a test that the generated list equals the contract's), the `capabilities` entry, the vector `contracts/vectors/move.json` with the repository keys, generated Rust, Swift, TypeScript and Python | M1 | 1.5 | required | `generate.py --check`, the doc-name check now reads the family, an old client reads an engine with the field |
| M3 | **`soyeht-vcs` carry module**: capture the work as commits without touching the folder, the bundle, the left-behind rules (ignored, large, secret names, case-insensitive), the git refusals of 7.2, the safe apply with the path and name checks, and the branch table of 5.3. Limits and names are arguments, so the crate holds no number of this contract and depends on `soyeht-platform` and `soyeht-process` only (`scripts/check_layers.py`). Real git in temporary folders | none: it takes its names and limits as arguments, so it runs in parallel with M2 | 3 | required (security) | the target's tree equals the source's, file for file and index for index; every refusal; no hook or program runs; the layers check still passes |
| M4 | **the engine, source side, and the two-engine rig**: `move.check`, `move.prepare`, `move.part.get`, `move.commit`, `move.cancel`, `move.status`, the fence and every row of its table (store migration, recovery that skips a fenced pane), the record pane, progress, events, offload of everything slow; and `scripts/e2e_move.py`'s rig: two `Services`, a bare origin and two clones, the scripted adapter, the `Hooks` methods, a carrier written in the test, with the source-side cases running | M2, M3 | 4 | required | the source's states and failure rows of 8.3; the fence survives a restart; never under the Core lock (`core_lock.rs`, `blocking_io_rule.rs`) |
| M5 | **the engine, target side**: `move.target.check`, `move.receive`, `move.part.put`, `move.materialize`, `move.start`, `move.worktree.clean`, the staging with its expiries, the worktree through `tasks::worktree::WorktreePort`, the trust parameter of 7.1, the transcript import, the arrival pane, the package continuation (`prompts/move-session.en.md`), the model, effort and mode rules of 6.3 and the queue rule of 6.4, and the hostile-manifest cases | M2, M3, M4 (the store row and the rig) | 3.5 | required | the target's states; the package path for every harness; the arrival never runs before `move.start`; the hostile-source cases of section 11 |
| M6 | **the two-engine cases**: the rest of section 11 on the rig of M4 (both sides together, every fault and restart point, moving back), the entry in `scripts/check_all.sh` and the gate plan, `docs/agent-acceptances.md` | M4, M5 | 1.5 | required (gate scripts) | the whole of section 11 on one host |
| M7 | **the Rust carrier**: `soyeht-client` `move`, the state machine, resume after reconnect, parts in flight, the vector, tests with two scripted engines | M2 | 2.5 | optional | the vector's order and failures, a lost connection, a crash of the carrier |
| M8 | **the Windows and Linux app**: "Move to...", the sheet, the machine and project pickers, progress chip, the record card, the arrival marker, "A move didn't finish", tokens | M7 | 2.5 | optional | the sheet states and words by the vector, at the app's smaller window too |
| M9 | **the shared Swift carrier** (`MoveCarrier`, the same vector) and **the Mac views** (the same sheet, thin over the carrier), plus the phone's read-only states | M2, M7 (the vector) | 4 (2 + 2) | optional | the same vector as M7; the Mac builds with the tokens; the iPhone shows the fence, the record and the arrival and holds no code that starts a program |
| M10 | **native resume**: the adapter trait for a harness's session files, the allow-list and the checks of 6.2, the path rewrite, and the first harness whose session is a single folder. Each further harness is one more slice | M5 | 2.5 for the first, 1 for each next | required (security) | a native move resumes with the harness's own memory; a harness version that does not fit falls back to the package; no file outside the session's folder, no credential name |
| M11 | **clone on the target**: `repository_not_found` becomes "Clone it there" with the target's own credentials, through `soyeht_process::run`, with a progress phase | M5 | 1.5 | required | a clean target with no workspace of the repository receives the move |
| M12 | **a phone as carrier**, when the phones hold several machines (contract 22, section 9) | M9 and that slice | 2 | optional | the vector on the phone, the metered-connection question |
| M13 to M15 | **in scope, the owner having said yes** to D2, D3 and D4 (section 12): M13 a phone starts a move that a computer client carries, M14 "Push the branch" on the sheet, M15 an agent asks to be moved with a card | M9 | 2, 1.5 and 1.5 | required | each decision's own acceptance |
| M16 | **the move turned on**: the engine lists `session-move` in `welcome` and the snapshot. Until then every client says the engine is too old to move a session | M4, M5, M6 | 0.25 | required | `welcome` and the snapshot list it; the two-engine cases pass |

The critical path is M3, M4, M5, M6: 3 + 4 + 3.5 + 1.5 = 12 agent-days in series, with M2 (1.5) running beside
M3 and finishing first. Review, rework and the gate on each of them (they are all `review: required`) make
it **14 to 17 calendar days**, with the carriers in parallel (M7 after M2, M8 and M9 after M7). The contract is complete for a
person with M2 to M9: all of the move, with the harness package. Native resume and cloning improve it
and come after. The total is 26.5 agent-days for M2 to M11, 28.5 with the phone, and 33.5 with the
three decisions of the owner (M13 to M15, 5 agent-days).
