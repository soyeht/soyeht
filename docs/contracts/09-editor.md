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
- While no language server runs for a file, a key makes one durable write, once
  the file is noted: the draft. The engine stores once that the file is open for
  the server, not each revision of it, and tells the server the text it has when
  the server is ready.
  `lsp.status` stores nothing when it finds nothing new.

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
   JSON and shell; plain text for everything else. Markdown is plain text here,
   in the code pane and in a writing document: the engine never parses it, so a
   key costs the same however long the prose is.
8. Multi-cursor: `Cmd+D` selects the next occurrence, `Opt+click` adds a cursor.
9. Auto-close brackets and quotes, auto-indent, toggle line comment (`Cmd+/`).
9a. Undo and redo (`Cmd+Z`, `Cmd+Shift+Z`, Vim `u`) over an engine-owned,
    per-file history shared by every paired client; paste, cut, drag and drop
    and input-method composition reach the engine like typing (ADR 0071).
9b. In-file find and replace (`Cmd+F`, `Cmd+Option+F`, `Cmd+G`,
    `Cmd+Shift+G`, Escape) over the whole file with case, whole-word and
    regex toggles, a match count, and Replace All as one undo step (ADR 0073).
9c. The view follows the caret after typing, deleting, pasting and Vim motions (in a visual
    selection, the end being moved; with several carets, the first). Without soft wrap (the
    default, ADR 0074) a long line scrolls sideways; with View > Soft Wrap (`Cmd+Option+Z`) it
    wraps at the width of the text area; either way within what the project panel and the
    Markdown preview leave of the pane. Go to Line and Go to Symbol count lines in the whole
    file: the page that holds the line is read when the loaded one does not, and the view
    scrolls to it. A page a command asks for (a line, a symbol, a find jump, undo, redo,
    Replace All) is never overtaken by one that only follows the scroll position, which is
    dropped until the jump has landed; between two of a kind the later wins, and a key or a
    change that overtook one asks it again, as for the reload after a save, a change or a write.
    The caret lands at the line's start; a number past the end names the last line; an entry
    that is not a line number, or a page that cannot be read, leaves the caret where it was.
    Before Return the palette says which line it will be (the last one, for a number past the
    end of a file whose length is known), or that the entry is no line number; an empty entry
    says nothing.
9d. Start and end of the file. `Cmd+Up` and `Cmd+Down`, their `Shift` forms and, in normal
    mode, Vim's `gg` and `G` mean the whole file, not the part loaded: the page that holds that
    end is read, and only that page. Vim's visual `G` and the operator forms (`dG`, `yG`, `cG`)
    stop at the text held. A `Shift` move keeps the end of the selection that the text view's own
    move would keep. A selection is held by one page (`limits.editorViewportLines` lines): it is
    read with the last full page of the file (the first, going up), and when the other end lies
    farther than that, the status line says how many lines were selected.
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
    One long message never costs the file its other errors: a message over
    `limits.diagnosticMessageChars` characters is cut to that many, the last one a `…`, and a
    list too long to send loses items from its end, with the number lost in the engine's log.
    A file with more than 1 MiB of text is not given to its server, which goes on with the other
    files; a language request about it answers `file_too_large`.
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
    with both versions, never overwrite silently.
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
  `file.open` and `pane.create` with `mode: "editor"` (`soyeht pane create --editor`) take a
  `path` relative to the workspace or an absolute path inside it; a path outside is refused.
  A `project.entry.delete` that takes long is answered after a few seconds with `stale_version`,
  whose message says that the entry is still being deleted, and goes on. While it runs, a
  watched folder inside it that loses entries is in a `project.tree_changed`, and a create, rename or other delete
  that touches the entry is refused as `stale_version`. When it ends, the folder that held the
  entry is in a `project.tree_changed` and the tabs of the files removed close (`pane.closed`,
  `editor.tabs_updated`); when it fails, neither happens for the entry, which is still there (ADR 0097).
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
