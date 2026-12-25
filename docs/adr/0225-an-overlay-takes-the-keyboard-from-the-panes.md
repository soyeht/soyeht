# ADR 0225: An overlay takes the keyboard from the panes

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
  nothing. The palette and Needs You start in a field, which is drawn a moment later, and much later while
  a large file is being drawn: the keys pressed until then are kept and typed into it, in order. Closed and
  opened again before the window draws, such an overlay never left the window and its field does not ask
  again, so the rule gives it the keyboard.
- **One place in AppKit.** `OverlayKeyboardView` moves the window's first responder out of the panes when an
  overlay opens, brings it back if a pane takes it, and hands Command and Control keys only to the overlay and
  the menu bar, because AppKit offers those to every view of the window. No pane kind has code for this. An
  empty view under and one over the overlay's content tell inside from behind: AppKit keeps the views in the
  order they are drawn. (A hosting view around the content was tried: a field in it could lose SwiftUI's
  `onKeyPress` after a field of a pane had the keyboard.) With no overlay up nothing is watched and typing
  costs nothing more.
- **Command keys of an overlay** are `overlayShortcut`, not SwiftUI's `keyboardShortcut`: SwiftUI answers
  for the whole window in one place, and of two buttons with one key it presses the one behind.
- **Back.** A form is closed in the rule first and its draft dropped after. Closing gives the keyboard and the
  selection back to what had them, unless another pane was chosen. A field of the overlay that was still
  asking for the keyboard can take it once more as it goes, so it is given back again when the overlay's view
  has left. When it cannot go back to a text (another pane was chosen, or nothing or a button had it), the
  view of the chosen pane has it, so a file opened from the palette can be typed in at once. With the
  system's keyboard navigation on, a button of the window can get it when the palette's field goes; that
  counts as nobody typing. When what had it is gone, as a find bar that closed under the overlay, the
  selected pane has it. Which pane takes the keyboard, and when, is one rule for every kind
  (`PaneKeyboard`, contract 09, item 6b): this one asks it, and a pane that is drawn only after the palette
  closed takes the keyboard by it, because it is the selected one.
- **Escape** closes the top overlay, except while an input method is composing, and except the slide
  show, which reads its own plain keys and ends itself on Escape. Command-W does the
  same: it would otherwise close the tab or the window behind.
- **Escape in a sheet** is the sheet's Cancel or Done (`closesOnEscape`), because a sheet's window has
  keys of its own. Escape is heard in two places: `onExitCommand` hears it from a view that has the
  keyboard, and `EscapeKey` while none has it. Most sheets had neither or one. `EscapeKey` is a view and
  not a hidden button, which Tab would stop on with the system's keyboard navigation on. A question
  (`QuestionSheet`) takes Escape as the answer that changes nothing, so the captured data is kept, and
  "Trust this folder?" is put off. A word an input method is composing keeps its Escape.
- **A Command key in a sheet.** AppKit goes through the other windows too, but in a window that is not
  the key one it asks no view (measured on macOS 27 with a text view and a SwiftUI button). That is the
  system's behaviour and not a promise, so a pane's text view asks `mayAnswerCommandKeys` first: its
  window is the key one and the panes take keys. Being the first responder does not say that, because it
  stays one under a sheet. A local monitor hears every window's keys, so a pane's monitor asks
  `panesTakeKeys`.
- **Undo and Redo** go where AppKit sends them, except while an overlay has the keyboard (`undoIsTheWindows`):
  the panes' texts without a history of the engine's, as a composer, keep theirs in the undo manager of the
  window the overlay is in. A text
  field's editor has a manager of its own that goes on to the window's, so under an overlay Undo calls that
  one only while its own count is above zero. Redo in an overlay's one-line field does nothing while the
  window has something to redo, because the field's manager would take that first. The counts of the
  window's history are read before and after, and a step taken from it is put back, so a system whose field
  manager behaves otherwise changes no pane either. A text of many lines shares the window's manager and
  could have no undo in an overlay, so it belongs in a sheet, whose window has a history of its own: the
  draft of a skill, the new task and the editor of a custom agent are sheets.
- **A sheet taller than the window** scrolls between its header and its footer (`ScrollingSheet`), so its
  buttons stay in reach. `MacSheetLayoutPolicy` says how tall it may be.
- **The actions menu of a pane** is drawn in the window, so it closes when something comes over the panes,
  and its monitors ask `panesTakeKeys`. Opening it is going to that pane, as a click in it is: beside the
  form of a new pane it has the keys until it closes, and the form, which stays, has them again unless a
  pane took them. The first responder may stay in a field of the form all the while, and the system can
  tell of an earlier change late, so an open menu gives the keys up only for a change made since it opened.
- **One at a time.** With an overlay up only its own command acts; under a sheet none does. The menu items
  are disabled, and the same rule (`allows`) answers a command asked for in another way. A sheet the
  engine or an overlay raises comes on top. The order is sheet, overlay, new-pane form, panes.
- **A pane command that can do nothing is off** (`allows`), its key with it. New Pane, Split, Close Pane and
  "Move to…" are off while the engine in view does not answer; before, only New Pane was. The focus and the
  zoom are the window's own and work over the panes that stay drawn through a lost connection; the next and
  the previous pane need no selected pane, so the keyboard still reaches one after the selected pane closes.
  The top bar's "+" reads the same fact (`EngineInView`) and gives the reason; the empty grid
  draws its button only then.
- **The slide show** is opened and closed by the same rule but drawn by its own host: it takes the window to
  full screen, a click turns the page instead of closing it, and it has no scrim.
- **The new-pane form** has the keyboard from the moment it opens. The panes beside it are in view and
  not covered, so a click in one, and nothing else, moves the keyboard there; a click in the form takes
  it back. With no field in use, Return is the form's (`overlayReturn`), and while the pane cannot be
  made the form says why (`NewPaneForm.refusal`).
- **A popover of rows** (`ignoresStrayKeys`) ignores Space, Return and letters until the person moves with
  Tab or an arrow. The system focuses its first row, and a space pressed a row nobody had moved to.

## Consequences

A new overlay is a case of `WindowOverlay` drawn with `windowOverlay(_:in:)`. A flag of its own would
leave the keyboard with the panes.

Two things that are no overlay also have the keyboard later than the command that asks for them, and a
closing pane has it longer. On screen, before this record, the first letter typed with no pause after
Command-F was in the file in 1 try of 3, and replaced a selected word in 1 of 3. Digits after Control-G
were in a file of 40 lines in 3 of 3 with no pause, in 1 of 3 after 0.1 s and in none after 0.3 s; in one of
200,000 lines they still were once after 0.6 s. A file closed with Shift-Command-W took the next letters in
1 of 3.

- **The editor's find bar** is part of its pane. `openFind` takes the keyboard from the text in the same
  call (`fieldComing`), and `OverlayKeyboardView` keeps the keys for the field, as for the palette's. If the
  keyboard goes anywhere else they are dropped, and Escape gives the text the keyboard back. A field that
  has not come after 2 seconds does the same.
- **A sheet** has it when AppKit attaches it, and its window is not there before. The command that asks for
  one says so at once (`asks(for:)`), and until the sheet is attached the window drops every key. They are
  not kept: a Return typed for a terminal would answer a question nobody has read. The text stays the
  first responder, so AppKit gives it the keyboard back. This covers closing a pane or a workspace and
  pairing. The other sheets open from a button of a pane or from the engine; a key pressed in the moment
  before one of those is attached still goes to the pane. A sheet may also never be attached, as when the
  system drops it because another is up. After 2 seconds without one the window has its keys and commands
  again, until the next request, and the log names what was asked for (`mac.sheet_never_came`). One that
  comes later holds the window as any sheet does. During this wait Command-Q still goes to the
  application.
- **A pane that closes** is there until what was typed is saved and the engine has answered. The close takes
  the keyboard from it in the same call (`closePane(_:on:)`), and keys are for nobody until the pane is
  gone (`paneGone`), or until the pane selected next takes the keyboard. It is without the keyboard only while the close is on its way: with the connection down it keeps it,
  and it has it back, whatever its kind, at the first try that fails or is refused. The client goes on
  trying, and keys typed meanwhile go where the person sees them go. Two refused closes do not give it
  back: an editor tab whose neighbour is already shown, and a workspace, whose panes left the window with
  the selection.
