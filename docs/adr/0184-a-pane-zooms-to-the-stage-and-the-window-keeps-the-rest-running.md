# ADR 0184: A pane zooms to the stage, and the rest keep running

- Status: accepted
- Date: 2026-12-14
- Builds on ADR 0183 (the pane keys are one table in the contract).

## Context

The older Soyeht app zoomed the focused pane to the whole window with Shift-Command-Z and left the
zoom with Escape. The rewrite had no such state, so ADR 0183 left the key out.

## Decision

1. **One more entry in the table.** `paneShortcuts.zoomPane` is the key `z`: Command and Shift on
   the Mac, Control and Shift on Windows and Linux, like the other pane keys. The same key turns the
   zoom on and off.
2. **A zoom is a state of the window, not of the arrangement.** While it is on, the stage draws the
   focused pane alone at the size of the stage. The stored arrangement is not touched, the other
   panes keep running undrawn (their terminals and conversations go on, and their engine streams
   are not closed), and leaving the zoom draws the arrangement again.
3. **The rules are `contracts/vectors/pane-zoom.json`, passed by both clients** (`PaneZoom`,
   `soyeht_client::pane_zoom`). The zoom follows the focus (the arrows and the next and previous
   keys show the pane they reach), and it ends when nothing has the focus, when a pane is opened or
   split, when the workspace or the place changes, and on Escape.
4. **Escape is the keyboard's first.** A terminal gets every Escape: it leaves the zoom only with
   the key that turned it on. An editor, a text and a page keep theirs too. The agent's composer
   takes Escape to close its menu or its slash list, and ends the zoom when it has nothing to close.
   Elsewhere (a pane that is not typing into) Escape ends the zoom. On the Mac that is
   `onExitCommand`, which a text field and a terminal never let through; on Windows and Linux it is
   the window's key handler, which a field that holds the keyboard keeps out.
5. **It works where the other pane keys do**: in the agents' place, which shows every pane, and
   not under a sheet. The Pane menu item is disabled elsewhere.
6. **Shift-Command-Z is Redo in a text.** The Edit menu's Redo takes the key before the Pane menu's
   item sees it, so on the Mac the window replaces the Undo and Redo items: Redo goes to the first
   responder of the chain that has a `redo:` of its own (the code editor, which keeps the engine's
   history and no undo manager), else to the undo manager of what has the keyboard when it has
   something to redo, and zooms when neither can. The code editor's own key handling runs before the
   menu: Shift-Command-Z redoes there while the engine has something to redo and zooms when it has
   not, so the key still leaves a zoom from an editor pane. The cost is that the replaced Undo and
   Redo items no longer carry the stock titles ("Undo Typing") or the greyed-out state. On Windows
   and Linux the zoom key takes Ctrl+Shift+Z from the editors and the text fields; Ctrl+Y still
   redoes.
7. **Anything that opens a pane ends the zoom**, the key or the mouse: the "+" and the header's
   split buttons as well as the pane keys. The desktop ends it on any frame that is not the agents'
   place of the workspace it was turned on in; the Mac ends it on a change of place or workspace.
   The Mac's pane keys, the zoom included, wait while a sheet, an alert or a question is over the
   window. That list is the window's own (pairing, Preferences and the close and revoke questions):
   the sheets a pane presents itself (the editor's history, the conflict and the diff, the project
   trust, the writing sheets) are not in it, so the zoom key still works under them.

## Not done

- Escape in the Mac's agent composer reaches `onExitCommand` only if the text field passes
  `cancelOperation:` up, which has not been tried on a Mac. If it does not, the zoom key (or the
  Pane menu) leaves the zoom from there.
- A mark on the zoomed pane or in the Pane menu that says the zoom is on. The one pane filling the
  stage is the sign, and the same key or Escape leaves it.
- A zoom on the iPad, whose menu keeps its own pane keys.
