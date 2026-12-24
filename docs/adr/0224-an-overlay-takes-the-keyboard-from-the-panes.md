# ADR 0224: An overlay takes the keyboard from the panes

- Status: accepted
- Date: 2026-12-23

## Context

The Mac's window draws some modal views inside itself: Preferences, the editor palette, Needs You and
the slide show, and the form of a new pane among the panes. AppKit knows nothing of them. The first
responder stayed the terminal or the editor behind, so with Preferences open the words a person typed
were saved into the open file, and a command ran in the shell. The palette and Needs You did not leak
only because each focuses a search field of its own; the avatar and machine sheets did not because a
sheet is a window. Preferences and the form for a terminal have no field. Each overlay also kept its
own flag, so a menu command could open one behind another.

## Decision

`PaneMenuAvailability` (`SoyehtClient`) is the one place that says what is over the panes. An overlay is
opened and closed there (`WindowOverlay`), and the window draws the one that is up.

- **Keys.** While an overlay is up, or a sheet, an alert or a dialog, nothing typed, pasted or dictated
  reaches a pane. It does not depend on what the overlay contains: with no field focused, a key does
  nothing.
- **One place in AppKit.** `OverlayKeyboardView` moves the window's first responder out of the panes when
  an overlay opens, brings it back if a pane takes it, and hands Command and Control keys only to the
  overlay and the menu bar, because AppKit offers those to every view of the window. No pane kind has
  code for this. An empty view under and one over the overlay's content tell inside from behind: AppKit
  keeps the views in the order they are drawn. (A hosting view around the content was tried: a field in
  it could lose SwiftUI's `onKeyPress` after a field of a pane had the keyboard.) With no overlay up nothing is watched and typing costs nothing more.
- **Command keys of an overlay** are `overlayShortcut`, not SwiftUI's `keyboardShortcut`: SwiftUI answers
  for the whole window in one place, and of two buttons with one key it presses the one behind.
- **Back.** Closing gives the keyboard and the selection back to what had them, unless another pane was
  chosen. A field of the overlay that was still asking for the keyboard can take it once more as it goes,
  so it is given back again when the overlay's view has left.
- **Escape** closes the top overlay, always, except while an input method is composing. Command-W does the
  same: it would otherwise close the tab or the window behind.
- **Escape in a sheet** is the sheet's Cancel or Done (`closesOnEscape`), because a sheet's window has
  keys of its own. SwiftUI hears Escape in two places, a view that has the keyboard and a cancel button
  while none has it, and most sheets had neither or one. The two that must be answered, "Trust this
  folder?" and the deletion of captured data, do not use it.
- **A Command key in a sheet** presses no button of a pane: AppKit offers it to the other windows too, but
  SwiftUI answers only in the key window. A monitor sees every window's keys, so a pane's monitor asks
  `panesTakeKeys` or compares the window.
- **One at a time.** With an overlay up only its own command acts; under a sheet none does. The menu items
  are disabled, and the same rule (`allows`) answers a command asked for in another way. A sheet the
  engine or an overlay raises comes on top. The order is sheet, overlay, new-pane form, panes.
- **A pane command that can do nothing is off** (`allows`), its key with it: New Pane needs the
  engine in view to answer, and every other one a selected pane in the workspace shown, whatever the engine
  says, because a drawn pane stays through a lost connection. The top bar's "+" and the empty grid's
  button read the same fact and give the same reason.
- **The new-pane form** has the keyboard from the moment it opens. The panes beside it are in view and
  not covered, so a click in one, and nothing else, moves the keyboard there; a click in the form takes
  it back. With no field in use, Return is the form's (`overlayReturn`), and while the pane cannot be
  made the form says why (`NewPaneForm.refusal`).
- **A popover of rows** (`ignoresStrayKeys`) ignores Space, Return and letters until the person moves with
  Tab or an arrow. The system focuses its first row, and a space pressed a row nobody had moved to.

## Consequences

A new overlay is a case of `WindowOverlay` drawn with `windowOverlay(_:in:)`. A flag of its own would
leave the keyboard with the panes.
