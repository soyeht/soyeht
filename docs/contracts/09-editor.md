# Contract 09 · Editor (code pane)

Status: CLOSED on 2026-09-11 (feature list decided). Design: screen 11 in
`design/soyeht-desktop.pen`. Colors are provided separately and must not be
changed here.

## 1. What it is
A third pane type next to "terminal" and "agent": `mode: "editor"`. It opens
files from the workspace worktree. The engine owns the file (reads, writes,
watches the disk, keeps history); the app renders and edits.

## 2. Non-negotiable requirement: speed
- Native Swift rendering, no web view. Text and highlighting are drawn per
  visible viewport, never for the whole file at once.
- Targets measured in CI on the reference Mac: open a 100k-line file in
  < 150 ms; keystroke-to-pixel latency < 16 ms (one frame); 60 fps scrolling
  in a 100k-line file; project search over 1 GB in < 1 s.
- Large files are handled in pieces (rope or piece table); highlighting is
  incremental (tree-sitter); never reparse the whole file per keystroke.

## 3. v1 features (closed list)
**Navigation**
1. Command palette (`Cmd+Shift+P`) and open file by name (`Cmd+P`), fuzzy.
2. "Search everywhere" (double Shift): files, symbols, commands and settings
   in one box.
3. Project-wide search with replace, results grouped by file, click goes to
   the line.
4. Go to definition (`Cmd+click`) and find references.
5. File symbol list (functions, types) inside "search everywhere".
6. Go to line N.
6a. Project panel: the workspace folder as a lazy tree that respects
    `.gitignore` (toggle to show ignored files, `.git` hidden), opens on click,
    creates, renames and deletes (to the system trash) entries confined to the
    workspace, reveals the active file, works from the keyboard and follows
    disk changes. Closable, reorderable tabs with one preview tab (ADR 0072): a
    single click on a file previews it in an italic tab that the next preview
    replaces; a double click, Return, `Cmd+P`, a link or the first edit keeps it.
    The italic face is bundled (`JetBrainsMono-Italic.ttf`), since a Mac
    without the family installed has none.
    A file that is not UTF-8 text, or is over the size limit, opens no tab: the
    pane says "Binary file, can't be shown." or that the file is too large, in
    place of the text, with no dialog (ADR 0094).

**Editing**
7. Syntax highlighting (tree-sitter) for Rust, Swift, TypeScript, Python,
   JSON, Markdown and shell; plain text for everything else.
8. Multi-cursor: `Cmd+D` selects the next occurrence, `Opt+click` adds a cursor.
9. Auto-close brackets and quotes, auto-indent, toggle line comment (`Cmd+/`).
9a. Undo and redo (`Cmd+Z`, `Cmd+Shift+Z`, Vim `u`) over an engine-owned,
    per-file history shared by every paired client; paste, cut, drag and drop
    and input-method composition reach the engine like typing (ADR 0071).
9b. In-file find and replace (`Cmd+F`, `Cmd+Option+F`, `Cmd+G`,
    `Cmd+Shift+G`, Escape) over the whole file with case, whole-word and
    regex toggles, a match count, and Replace All as one undo step (ADR 0073).
10. VS Code keybindings by default.
11. Vim mode (optional, off by default): normal/insert/visual, common motions
    and operators; ex commands limited to `:w`, `:q`, `:e`, `:%s`.

**Language**
12. Inline errors and warnings (underline plus hover message) from language
    servers (LSP): rust-analyzer, sourcekit-lsp, the TypeScript language
    server and pyright, one per language, launched and supervised by the
    engine (under the process supervisor, like any pane process). A folder the person has not
    trusted starts only the servers that cannot run the folder's files, and says why for the
    others (contract 18). A server is needed while its workspace has an open editor pane of
    its language or work for it is unfinished (a write not yet confirmed, a request not yet
    answered; closing a file ends the requests about it). One that stops being needed keeps running
    for `limits.lspIdleGraceMs`, so an editor opened again within it uses the same process, then it
    is stopped; closing the workspace or withdrawing the folder's trust stops it at once, and a
    restarted engine starts none that nothing needs. A server that keeps failing is started
    again with a growing wait, and a language request answers `harness_unavailable` while it
    waits. With no process supervisor a language request answers `ptyd_unavailable`.
13. The same LSP provides go to definition, references and the symbol list.

**File and disk**
14. Autosave (500 ms debounce); unsaved text survives engine and app restarts
    (draft stored in the database). A save that cannot reach the disk is told to the
    clients with its reason (`file.save_failed`, `saveFailure` of the file: the file is
    gone, permission denied, the disk is full, or another cause); the pane shows it with a
    button that saves again (`file.save`, which also creates a file that is gone). The engine
    keeps the draft and retries with a growing wait (ADR 0107).
15. Reload when the file changes on disk (engine watcher): the view follows
    and marks the changed lines; if you changed the file too, show a conflict
    with both versions, never overwrite silently. Before choosing, the person can read the disk
    version: `file.read` with `source: "disk"` answers it a page at a time (at most
    `editorViewportLines` lines, fewer when long lines fill the answer) and counts no lines of
    that text, so a client asks for the page after the last line it holds and takes the
    `invalid_params` of it as the end. The view is read-only, holds one page, shows no text of
    an older `diskRevision` than the client was told of, offers another try when a read fails,
    and goes away when the conflict ends. The Windows and Linux app shows it in place of the
    text, with the choice above it. Whatever ends the conflict
    first puts the text it replaces in the local history. `file.save` with
    `keep` (`draft` or `disk`) is the person's choice between the two. It names
    both texts as the person saw them, `baseRevision` for the draft and
    `diskRevision` for the disk, and is refused as `stale_version`, with nothing
    changed, when either changed since or the conflict has ended. Either choice
    is told to every client with `file.changed_on_disk`, on which a client reads
    the file again and finds it without a conflict. So a client
    that lost the answer sends the choice again without an idempotency key (the
    method is no `mutation` in the contract: that flag asks for a key), and on
    `stale_version` reads the file again and, when the conflict is still open,
    says `editorConflictChanged`. An
    engine that takes `keep` lists `conflict-choice` in its `capabilities`. For
    one that does not, by its latest greeting, a client sends no `keep` and
    shows `editorConflictNotTaken` in place of the choices (ADR 0047). Until the person
    chooses, the pane says that the draft is not saved. The editor offers the
    choice where the two versions are compared; a writing pane, in its banner.
16. Local history for every file, even without git: every write becomes a
    version in the engine, with who wrote it (you or which agent); "restore
    this version".
17. Markdown preview beside the file, shown only when the text area holds the lines at their
    floor, the divider and the narrowest preview (574 pt with the reference fonts; both
    clients pass the `editorPreview` cases of `contracts/vectors/pane-layout.json`).

**Git and diff**
18. Gutter bars: added, changed and deleted lines relative to git.
19. Side-by-side diff and per-line blame.

**The agent as a participant**
20. Who edited: every hunk written by an agent is marked with its name (gutter
    and a chip such as "aria · 2 min ago"); while the agent edits, its cursor
    is shown live.
21. Review hunk by hunk: the agent's diff shows accept and reject per hunk;
    reject reverts only that hunk.
22. A comment on a line goes straight to the owning agent pane as a change
    request (same mechanism as CI feedback in contract 03 §6), and the task
    card switches to "system's turn".
23. File paths become links everywhere: agent conversation, terminal output,
    CI errors; clicking opens the editor at that line (and column).

## 4. Out of v1
Code completion, refactoring (mass rename, extract method), debugger,
minimap, code folding, dark theme (colors come separately), human-to-human
collaboration, extensions.

## 5. Changes to other contracts
- 08 (engine and clients): methods `file.open|read|write|watch|history|
  revert|undo|redo|save|search|find|replace|symbols|definition|references|diagnostics|diff|format`,
  `project.tree.list|watch`, `project.entry.create|rename|delete`,
  `editor.tabs.list|move`, `editor.review.accept|reject|comment`, `lsp.status`;
  events `file.changed_on_disk`, `file.saved {by}`, `file.save_failed {fileId, reason}`,
  `file.conflict`, `lsp.diagnostics`, `editor.agent_cursor`, `editor.review_requested`,
  `editor.tabs_updated`, `project.entry_renamed`, `project.tree_changed`.
  `file.changed_on_disk` says that the disk text the file is based on is another one. It is also
  sent when a person ends a conflict: by keeping the disk text, and by keeping the draft, then
  with the same revision and no `changedLines`. A client sends the edits it still holds, reads
  the file again and drops the conflict it showed.
  `file.open` and `pane.create` with `mode: "editor"` (`soyeht pane create --editor`) take a
  `path` relative to the workspace or an absolute path inside it; a path outside is refused.
- 07 (persistence): unsaved drafts and per-file version history in the
  database, capped per file (for example 200 versions or 50 MiB) with a
  clear button.
- 03 (tasks): an editor comment is a change request on the task.
- 05 (pane state): agent file edits feed the state phrase ("editing screen.rs").

## 6. Place in the slice plan
Slice 4, "Editor and app bar", right after tasks (3), together with
contract 10. Slice 5 is the browser (contract 11); the earlier slices shift
after it: 6 harness switch · 7 raw terminal and the experiment · 8 full
iPhone · 9 Linux and Windows · 10 production.
Order inside the slice: buffer + highlighting + save/reload/history →
palette/open/search → LSP (definition, references, symbols, diagnostics) →
diff/git → agent (marks, review, comments, links) → Markdown → Vim → app bar
and usage rings.
