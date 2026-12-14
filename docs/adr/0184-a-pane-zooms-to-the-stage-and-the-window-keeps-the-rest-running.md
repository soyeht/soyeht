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
   item sees it, so on the Mac the window replaces the Undo and Redo items: Redo redoes when what
   has the keyboard can, and zooms when it cannot. On Windows and Linux the zoom key takes
   Ctrl+Shift+Z from the editors and the text fields; Ctrl+Y still redoes.

## Not done

- A mark on the zoomed pane or in the Pane menu that says the zoom is on. The one pane filling the
  stage is the sign, and the same key or Escape leaves it.
- A zoom on the iPad, whose menu keeps its own pane keys.
