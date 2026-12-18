# ADR 0187: A live session moves to another computer, carried by the client

- Status: proposed, and to be built by slices (contract 26, section 13). This change is the contract
  and this decision; nothing is built.
- Date: 2026-12-15
- Builds on contract 22 and ADRs 0178 to 0180 (a window holds several engines; the engines do not
  know each other), contract 01 (the continuation package), contract 04 section 6 (resume after a
  restart), contract 07, contract 18 and ADR 0150 (project trust), ADR 0029 (worktrees), ADR 0070
  (permission modes), ADR 0079 (nothing slow under the Core lock) and ADR 0091 (test hooks).
- Reverses the last line of contract 22, section 10 ("moving a running pane from one machine to
  another"), and the sentence of ADR 0178's consequences that says a pane cannot move between
  machines.

## Context

A person with a laptop and a server starts an agent on the laptop and wants it on the server before
they close the lid: the server is always on, has the GPUs, and keeps running when the laptop sleeps.
Today the only way is to open a new pane there, copy the changes by hand and explain the work again.
Other coding-agent apps now do this. One agent orchestrator stops the agent, saves the branch and
the uncommitted work as references, exports the harness's own transcript, and resumes it on the
other computer in three steps (prepare, receive, commit); its first version works for one harness.
A second coding-agent app moves a thread between machines it has linked, refuses a repository it
cannot carry exactly (Git LFS not pushed, a dirty submodule, a bundle over 50 MiB), leaves a
read-only copy behind with a "continues on" banner, and lets an agent ask for the move while the
person decides. What both do well is the order (stop first, copy, switch) and the refusals. What
neither gives is a move that works for every harness, because both lean on the harness's own
session format.

Soyeht's position is different in three ways that decide the design.

- **The engines do not know each other** (contract 22, rule 1; ADR 0178). A client holds one
  connection per engine, and nothing is copied or kept in step between them. A move must not turn
  the engines into peers.
- **The conversation already has a portable form.** The engine stores every message of every agent
  pane itself and builds the continuation package of contract 01 from it, for any harness. A moved
  session can always continue from that package. The harness's own session is an improvement, not
  a requirement.
- **The person's trust is per machine.** A project folder is trusted by the person on each machine
  (ADR 0150), a harness is signed in on each machine, and a paired device or an `ssh` client does
  not get what only the signed app on a Mac may do.

## Options

1. **Engine to engine.** The source connects to the target and pushes. It needs the source to hold
   a credential for the target, a second kind of connection in the engine, and an answer to "which
   machines does this engine know", all of which ADR 0178 refused for good reasons. It is also the
   shape that makes a compromised machine able to push a session at another.
2. **Through origin.** The source pushes the branch and the uncommitted work to a reference on the
   person's git remote, the target fetches it. It needs no copy of bytes, but it writes to a
   shared system the person did not ask to touch, with a credential, and it fails for a repository
   with no remote the person may push to and for work the person does not want in the remote. It
   is also the only place where "nothing is lost" rests on someone else's server.
3. **A hub or a relay** that both machines talk to. It is a new service for a feature that two
   computers of one person can do over the connections they already have.
4. **The client carries.** The client already holds an authenticated connection to each engine
   (ADR 0178), speaks the same methods to both, and is where the person is. Each engine exposes a
   few methods for its own side of a move, and the client moves the bytes between them.

## Decision

**Option 4.** The details are contract 26; the decisions that carry its weight are these.

1. **The carrier is a client, and the engines stay unaware.** A move is a short protocol between
   one client and two engines (`move.check`, `move.target.check`, `move.prepare`, `move.part.get`, `move.receive`,
   `move.part.put`, `move.materialize`, `move.commit`, `move.start`, `move.cancel`,
   `move.worktree.clean`, `move.status`). Each engine keeps its half of the move durably under a `moveId`, so a client
   that crashes is replaced by the next one that connects. The price is that the bytes pass through
   the carrier, so a move has a size limit (96 MiB in all) that is chosen for a laptop on a hotel
   network, and a phone is a carrier only when it holds two machines.
2. **One writer, by the order of the steps.** The source stops the agent and records a fence before
   it reads a byte; the target builds an arrival that is not running; the source commits; only then
   does the target start. The target cannot see the source, so the rule binds the carrier and is
   carried in the protocol by the source's `commitSeq`, which `move.start` must present. A failure
   before the commit releases the source and removes the arrival, and a failure after the commit
   leaves the session runnable from the arrival or, by the person's choice and the target's word,
   from the source. The one way to get two agents is a person forcing a release on a source whose
   target has already started, while another client has an old view; the carrier does not do it
   unasked, and the contract says how the person is told. The engines also never believe each other:
   the source learns who the target is only as a claim the carrier passes (`peer`), and the target
   treats the whole manifest as what a stranger wrote (section 9.2 of the contract).
3. **The working tree travels as git, and the source's files are never touched.** The engine
   writes the uncommitted work as commits with a temporary index, keeps them under a reference of
   the move for 30 days, and sends a bundle of what origin does not have. It does not stash, reset,
   push or delete. The old copy stays where it was. That is the whole answer to "what happens to
   the source copy": it stays, it is marked as moved, and the person removes it. The refusals are
   the ones both competitors found and some more (a rebase in progress, conflicts, a nested
   repository, unpushed submodule work and Git LFS files, a detached head), because a commit cannot
   carry those exactly. On the target nothing that is checked out is ever moved: a branch that is
   checked out anywhere (the person's own checkout is the usual case) is not touched, and the work
   arrives on a move-named branch in a worktree of its own, so a move back does not reset the old
   checkout either. Where the code lives: the git-only work is a new module of `soyeht-vcs`, which
   takes its limits as arguments and keeps its two dependencies; the worktree is the engine's, through
   `tasks::worktree::WorktreePort`; the names and limits are generated into `soyeht-protocol`.
4. **Secrets and logins never move, by rule and by name.** No credential, no harness login, no
   environment variable and no permission grant. Ignored files stay. Untracked files whose names
   say they are secrets stay and are listed. The harness on the target is signed in by the person
   on the target, and a move that finds it unsigned is refused with words that say so. The
   conversation itself can hold anything the agent printed; the sheet says it goes.
5. **The conversation is resumed natively where the adapter can, and by the package everywhere.**
   The engine puts the harness's own session files where the harness will look for them and starts
   it as it does after a restart (contract 04, section 6); when any step of that fails, it opens a
   new session with the package of contract 01, the same fallback that recovery already has. A move
   is therefore never refused for the harness, and the first release works for all of them. Native
   resume is a trait each adapter declares, with an allow-list of files, and arrives harness by
   harness (slice M10).
6. **Permission and trust are the target's.** A permission mode is carried by identifier when the
   target's harness offers it, and never when its kind is `full_access`; the permission that skips
   every question is decided on each machine (ADR 0070). The target's repository folder must be
   trusted there already; the worktree the move makes takes that answer as the person's decision,
   which the sheet states and `move.materialize` takes as a parameter, and never in any other case
   (an amendment of contract 18's "no inheritance" for this one case, section 7.1 of contract 26, and
   decision D1 below). Where the carrier's role cannot
   decide trust (a Mac reached by `ssh`), the worktree is left undecided and the move goes on.
7. **Nothing the engine does for this is slow under the Core lock**, and every step is idempotent
   by `moveId` and the call's key, so a repeated step is the same step.

## What this costs and what it leaves open

- **A new family of twelve methods, two events and one error code**, all optional and additive
  (ADR 0161). An older engine is a machine that cannot be moved to or from, and says so with a
  capability, `session-move`.
- **A new durable row per move** in the store of each engine and a fence the recovery of contract 07
  must respect. These are the parts that need a second reviewer: the store, the recovery and the
  new git code, which is security-sensitive because it writes files from another machine.
- **A size limit that the competitors also have** and that pushing the branch removes. A move that
  carries more than 96 MiB is refused with the number and the way out, and the carrier does not
  chunk past it. A later decision may let the engines reach each other through a relay, which would
  bring back a narrow part of option 3.
- **Moves of a pane that owns a task or has helpers are refused.** The board and the helpers belong
  to the source's engine, and moving them is a larger decision (contracts 03 and 17).
- **A phone does not carry a move** until it holds two machines (contract 22, section 9). It shows
  every state of a move and can cancel one that is prepared.
- **The harness's memory may be lost on the way** (a version that does not fit, a session folder
  the adapter cannot place). The package keeps the last messages and the files; the contract does
  not hide the difference, because the pane says `native` or `package`.
- **Moving back is a move**, and the old checkout is never reset: the work arrives on a move branch in
  a new worktree, and the sheet says that the old copy of the changes is still where it was
  (contract 26, section 5.3), so the person is not surprised by seeing the same changes twice.
- **Cloning the repository on the target** is a later slice. In the first release the person opens
  the project on the target first, which is what contract 22's other features also ask.
- **Four decisions were the owner's, and the owner decided yes to all four** (contract 26, section 12).
  The contract's text is the first version, written for the first and for the smaller version of the
  other three; each yes after D1 is a slice that changes the text it names.
  - **D1.** The worktree a move makes takes the trust of the repository folder, stated on the sheet.
    Yes; the first version has it.
  - **D2.** A phone may start a move that a computer client carries. Yes: slice M13 adds a durable
    request and a carrier that offers it; until then the phone only watches.
  - **D3.** A move may push the branch for the person when the bundle is over the limit. Yes: slice M14
    adds a visible "Push the branch" step with the person's own credentials; until then the move is
    refused with the way out.
  - **D4.** An agent may ask to be moved, with a card the person answers. Yes: slice M15 adds the
    card; until then an agent gets `forbidden_role`.
