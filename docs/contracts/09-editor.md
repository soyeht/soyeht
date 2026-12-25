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
   in one box. Double Shift is two taps of Shift alone, the second pressed within
   0.35 s of the first. A tap lasts no longer than that. Any other key, modifier,
   mouse button or scroll during a tap or between the two ends it, so capitals
   and shortcuts never open the box. Caps Lock may be on.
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
9e. The caret stays where the person's last edit, click or jump put it, as a line and column of
    the file. A reload reads a full page, so it holds the lines an edit added; when the file got
    too short for the page, its last page is read, and a caret whose line is gone is at the end
    of the file. While the loaded page does not hold the caret's line, a key is never done at the
    place the view draws the caret instead: in the code view and in a writing pane it waits until
    the caret's page is read and is done there. When that page does not come, or more than 1,000 keys wait for it,
    the client says once that not everything typed was added.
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
    `limits.diagnosticMessageChars` characters is cut to that many, the last one a `…`. Errors come
    first in the list, then warnings, then the rest, so a list too long to send loses the least
    important items; one that cannot be read is left out alone. The engine's log has the number lost.
    A file with more than 1 MiB of text is not given to its server, which goes on with the other
    files; a language request about it answers `file_too_large`. A file that grows past that while
    it is open is closed in the server, and opened there again when it is small enough.
    A message of a server that is over 1 MiB, or no JSON, costs only itself: the request it answers,
    if there is one, answers `harness_unavailable`, and the server goes on. A length over 64 MiB is
    taken for a broken header: the server is stopped, and the next edit, status or language request
    starts it again.
13. The same LSP provides go to definition, references and the symbol list.
    The symbol list has the symbols inside others too, each after the one that holds it, whichever
    form the server answers in. A kind the clients have no name for is given as the nearest one, or
    as `variable`: it never costs the file its list. A name over `limits.fileSymbolNameChars`
    characters is cut to that many. A list too long to send, of symbols or of references, keeps its
    start.

**File and disk**
14. Autosave (500 ms debounce); unsaved text survives engine and app restarts
    (draft stored in the database). A save that cannot reach the disk is told to the
    clients with its reason (`file.save_failed`, `saveFailure` of the file: the file is
    gone, permission denied, the disk is full, or another cause); the pane shows it with a
    button that saves again (`file.save`, which also creates a file that is gone). The engine
    keeps the draft and retries with a growing wait (ADR 0107).
14a. Text typed without a connection to the engine stays in the pane and in the client, and the
    next connection sends it, with the revision it was typed on and the same idempotency key, so
    an edit whose answer was lost is made once. The client holds it in memory only: until the
    engine has it, quitting the app loses it. The page, the scroll position, the caret and the
    keyboard stay where they were; the status bar says that there is no connection, with no
    dialog, and the header says "saved" only of text the engine has and wrote to the disk.
    - The caret can be off the page the pane has, which no connection can bring (item 9e). A key
      then has no place: it is not typed and not kept for later, no dialog opens, and the status
      bar says that a click in the text gives it one, for as long as both are true. The click, or
      an arrow key, puts the caret on that page and typing goes on as above. An editor pane asks
      for no other page while there is no connection or typing is paused.
    - When the file changed on disk under a draft meanwhile, the conflict of item 15 comes first:
      what was typed before the person saw it waits for their choice, and is part of their draft.
    - When the engine refuses the edits, the text stays on screen, the header says "not saved",
      and typing is paused: the text can be scrolled, selected and copied without the engine.
      Return, Enter, Tab and Shift+Tab do nothing and leave the keyboard in the text, in a
      writing document too, and a key or a menu that edits by itself (the Return, Tab and element
      menu of a screenplay) makes no edit. A page the person scrolls to is taken only when it
      holds every edit the engine does not have, so what was refused is always on the page the
      pane shows; a command that needs another page (9c, 9d) sends the edits once more when they had
      no answer, and says that they are held when that page cannot be shown. One line in the pane
      says why and offers to load the current text (`Cmd+Shift+Delete` in the text,
      `Ctrl+Shift+Backspace` on Linux and Windows), which is the only thing that discards what was
      typed. It asks once first, and Return and Escape keep the
      text; the discard shows the same lines of the current text. When that text cannot be loaded,
      as without a connection, nothing is discarded and the client says so.
      After `stale_version` (the file changed and there was no draft) and `not_found` the text
      the edits were typed on is gone, so that is the only offer. After any other reason, such
      as `disk_full`, the line has the engine's words and offers to try again too, which sends
      the edits once for each press.
    - Only an answer of the engine is a refusal: after a connection that ends, or an answer that
      does not come in time, the edits are sent again. An answer the client cannot read is told
      once, and the next keystroke, a save, a command that changes the text (format, revert,
      undo, a review, a replacement in the file or the project), or the close of the pane sends
      the edits again. Such a command runs only once the engine has every edit.
    - The client keeps up to `x-clientPolicy.caps.editorUnsentBytes` (4 MiB) of typed text and
      edits for each file. The keystroke that reaches it is kept, and typing is paused: the
      text can be selected and copied, and typing comes back by itself once the edits are sent.
      A line says what they wait for: the connection, the engine, or the choice of item 15.
      Nothing was refused, so there is nothing to try again or to discard; with no keystroke to
      send them, edits whose answer could not be read are sent again by themselves, each try
      after a longer wait.
    - A pane with text the engine never got does not close without a connection: the client says
      that its last changes are not in the file yet, and to close it again when it is connected
      and has sent them. With a connection the close sends them first, and what stops it is
      said, naming the discard only where the pane offers one. When its edits wait for a choice
      or were refused the client asks first, and only an answer to a question that named the
      file closes it without them. A yes to a file that no longer needs that question sends its
      edits and then closes. When the edits still get no answer the client can use on a
      connection that is up, the pane stays the first time, and the next close asks the same
      question. A keystroke, an edit the engine takes, or a new connection starts that over.
      An editor tab whose file is in conflict with the disk asks before it closes, also with
      nothing missing; its draft stays. A tab whose close waits for its edits stays on screen,
      and the next one takes over when it closes. The Windows and Linux app calls a waiting close
      off, saying nothing, when a key types or deletes text, or undoes or redoes an edit; moving
      the caret does not. The Mac follows; until then it waits for the edits on their way, the
      new keys included, and then closes. A question on screen follows the state on the Mac, and goes when nothing is left to ask; the
      Windows and Linux app waits for the answer. When a workspace's close stops, the Mac names
      the first file that holds it and the Windows and Linux app names all of them. The cases are
      in `contracts/vectors/editor-close.json`.
    - A pane that the engine or another client closes takes its unsent edits with it, and the
      client says so, with the file; files that go one after the other are named in one line.
    - While the engine lacks text typed in the preview tab of a workspace, a file opened there as
      a preview opens as a permanent tab, so that no preview takes the place of that text. A tab
      the client does not know to be permanent counts as the preview. The Windows and Linux app
      also pins the tab (`file.open` of its path, not as a preview) before the first edit typed
      in it is sent, so that a file previewed by another client does not take its place. Not
      covered: text typed without a connection, and an engine that does not answer the pin,
      where a preview that another client opens in the same workspace still takes the place of
      the tab.
    - The Windows and Linux app does not quit with this text while no engine has it without
      asking: from its shortcut or menu, its close button or the window system's own close. It sends
      the text first, for at most `x-clientPolicy.timeouts.machineProbeMs`, and quits when all of it
      arrived, or when there was none. An edit the engine refuses in that time has not arrived, and is
      not dropped, in a writing document either; one refused before the request is not sent again.
      Text an input method is still composing is committed first. Otherwise one question over the
      window gives the engine's words for what it refused and names the files
      (`x-clientPolicy.caps.quitFilesNamed` of them, then how many more; files that share a name each
      behind its folder). Keeping the app open is the primary answer, given by Return and Escape; only
      the button that says so quits and loses the text, so the app can always be quit. Removing a saved
      machine, and going on with a changed engine of one, say which files of that machine lose their
      changes; a removal sends them first, in the same time, and the change of engine asks for a second
      press. Not covered: signing out, restarting or shutting down the computer, and ending the
      process. Windows and Linux then end the app without asking. The question's words and what each
      send leads to are the cases of `contracts/vectors/quit-unsent-edits.json`, for every client that
      asks.
    - The pane of a writing document shows no conflict: its draft goes on over one. When its
      file changed under it (`stale_version`), the Windows and Linux app pauses it as an editor
      pane: the text stays, and one line under the page offers to load the current text; the Mac
      drops that edit as any other. Any other edit the engine refuses is told and dropped, with
      what was typed after it. The pane then shows the text the engine has, also when the
      refusal left the file at the same revision (`disk_full`), and takes no key until that text
      is on screen: a key typed on the refused one would go to the wrong place. A close of the
      pane or of its workspace that waited for the edit is not made. When that text cannot be
      read, as after `not_found` or when no answer comes within `requestTimeoutMs`, the pane keeps
      what it shows, to be selected and copied, and typing is paused: the person is told so, with
      the reason, then and again at each key after the read failed. While the page is still being
      read a key is not taken either, and nothing is said. A read that got no answer is made again
      by itself, and a key, the choice of the pane or the next connection asks again too; the
      Windows and Linux app asks again only at a key or the next connection. The pause and its
      message end when the text is read.
14b. The pane of a writing document holds one page of at most `editorViewportLines` lines, and
    says which lines those are when the document has more. "The end", "the start" and "all" mean
    the document, not the page:
    - Going to the end or the start (`Cmd+Down`, `Cmd+Up`) reads the page of that end when the
      pane does not have it, and puts the caret there. Go to Line does the same for its line, and
      moves the caret at once when the page has it. When the page cannot be read the caret stays and
      the person is told.
    - An edit or a format of all the text of the page, as after Select All, changes nothing while
      the document has more, and a selection does not extend to an end the page does not have. The
      person is told which lines are loaded. A copy of all of it is made, and says which lines it
      has.
    - On the Mac a text or a screenplay that is scrolled near the end of its page reads the next
      one, as the code view does (9c). The line at the top of the view stays where it is on screen
      when the page changes. The scroll bar is that of the document: lines that are not loaded
      count with the average height of the page that is, so it moves a little when a page comes,
      and never because of a key. The other writing panes (presentations, the iPhone and the iPad)
      show the page of the caret.
      A scene of the list, and a slide on the Mac, is a jump as in 9c: the caret goes to its first
      line, so it is the page of the caret that is read.
    - A writing pane has no status bar: without a connection, a key for a caret that is not on
      the page is not typed, and the client says so at each key.
    - A page does not replace text that is being composed. On the Mac an accent of a dead key and
      the text of an input method stay in the pane until the composition ends, and are then one
      edit, after the selection they replace is deleted. The edit goes to the caret's place (9e) in
      the page that waited.
    - A pane that is loaded again (chosen again, a new connection) stays on its page.
    - A screenplay past `writingElements` or `writingScenes`, for which the engine gives no
      structure, says so with those limits in place of the page, and so does a presentation past
      `writingSlides`. One that passes them while it is open keeps its page, and the line under it
      says that it will not open again, until a count succeeds. Neither is an alert.
    - The count of words, scenes or slides follows the writing (`writing.structure`): it is asked
      for when the text has been still for `x-clientPolicy.writing.countStillMs`, and once in
      `countEveryMs` while it never is, never more often. It goes between two writes, which do not
      wait for its answer, so a count that is late or fails stops no key. The engine counts beside
      its writes and refuses (`stale_version`) the count of a text that changed meanwhile. So while
      keys wait to be written a count may not succeed: the one that does comes when the last of
      them is written, within `countEveryMs`. The cases are `counting` of `contracts/vectors/writing.json`.
15. Reload when the file changes on disk (engine watcher): the view follows
    and marks the changed lines; if you changed the file too, show a conflict
    with both versions, never overwrite silently. Whatever ends the conflict
    first puts the text it replaces in the local history. `file.save` with
    `keep` (`draft` or `disk`) is the person's choice between the two. It names
    both texts as the person saw them, `baseRevision` for the draft and
    `diskRevision` for the disk, and is refused as `stale_version`, with nothing
    changed, when either changed since or the conflict has ended. Either choice
    is told to every client with `file.changed_on_disk`, on which a client reads
    the file again and finds it without a conflict. So a client
    that lost the answer sends the choice again without an idempotency key (the
    method is no `mutation` in the contract: that flag asks for a key), and on
    `stale_version` reads the file again and says `editorConflictChanged`. An
    engine that takes `keep` lists `conflict-choice` in its `capabilities`. For
    one that does not, by its latest greeting, a client sends no `keep` and
    shows `editorConflictNotTaken` in place of the choices (ADR 0047).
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
