# ADR 0151: An agent does not write a repository's .git folder

- Status: accepted. Extends ADR 0016 (the agent pane contract) and ADR 0143 (adapters start in the
  engine's folder).
- Date: 2026-11-07

## Context

An agent reads and writes text files through the engine (`fs/read_text_file`, `fs/write_text_file`),
confined to the pane's folder with no symlink followed. Inside that folder a repository's own control
folder was an ordinary target. What it holds is run by git later (hooks), names programs git starts
(configuration), or points a linked worktree at another repository (the `.git` file). The engine's
`accept_edits` policy approves an edit inside the folder without asking, so an agent allowed to edit
project files could reach code that runs outside every permission it was given.

## Decision

- **The engine refuses a write whose path has a `.git` component** below the pane's folder (a worktree may
  itself lie in a `.git` folder), at any depth, in any case, as
  Windows reads the name (`.git.`, `GIT~1`, and an NTFS stream, `.git::$INDEX_ALLOCATION`,
  `.git:x`; on Windows any name with a `:` is refused). The check is one function,
  `filesystem::is_repository_control`; the effect that carries out `fs/write_text_file` is where
  it applies, before the editor sees the path, and `permits_edit` (the automatic approval of
  `accept_edits`) says no for the same paths.
- **A refusal is not the generic failure.** The answer to the adapter carries the generated code of
  `invalid_params` (`error_code(&ErrorKind::InvalidParams)`), because the path is not one an agent may
  give. It is not `-32002`, the code of `unauthorized`, which an adapter reads as "session not found".
  `filesystem::write_with_key` refuses the same paths too, for any caller, and the effect gives that
  refusal the same code. The log gets one line, `engine.agent_write_refused` with `reason=git_folder`, so an agent
  that probes for a control folder inside the pane's folder is visible (one elsewhere is refused as any path
  outside, with no line). Reads are unchanged.
- **A write is also refused by its real path.** An agent may name a file by any spelling whose real path is
  inside the pane's folder: a project is often opened through a link (a synced folder on a Mac, for one),
  and the agent may know it by that name. So the path is resolved first, off the Core lock (ADR 0097), and what
  it leads to is what is checked, against the pane's folder and for a `.git` component. The answer and the line
  in the log are the same as for the name.
- **The resolved path is what is opened**, so a link that leads out of the folder is refused by every
  spelling. No link is followed on the way (what this does not cover is below). The path is resolved again right before a write. If it
  leads to another place by then, the write is refused with the same code and logged with `reason=moved`.
- **A path that does not lead into the pane's folder is refused, for a file the editor has open too**, and the
  answer names the folder, so that the agent can correct the path.

- **The folder is resolved too, and has to stay one place.** A pane may be stored with a folder that goes
  through a link: that of a task has the path the worktree tool gave. The place it leads to at the agent's
  first file request is kept in memory. When it leads to another one later, reads and writes are refused with
  the same code and logged with `reason=folder_moved` (`engine.agent_read_refused` for a read). The answer
  names the folder and says that its files are reached again in a new pane, which is the way out for a person
  who moved the project and left a link. A pane that is given another folder starts over.

## What this does not cover

- A folder that became another place before the agent's first file request since the engine started: the
  engine takes the place it finds then.
- Files the agent's own tools write (a shell, an adapter's editor): the engine does not see them.
  Their limits are the adapter's permissions.
- A folder that becomes a link in the short time between the last look at the path and the write. When the
  editor does not have the file open, the write fails on Linux and macOS, because each folder is opened from
  the root of the disk with no link followed. A file the editor has open is written by its path, and on
  Windows the folders are looked at one after the other: there such a link would be followed.
- A control folder with another name: `GIT_DIR`, a separate git directory inside the root that a
  `.git` file points to.
- A hook folder that is tracked in the repository (`.githooks`, `.husky`) which a setting points
  git to: it is an ordinary project file, and what makes git run it is a setting in `.git`, which
  is refused.
