# ADR 0183: The pane keys are Command and Shift, from one table

- Status: accepted
- Date: 2026-12-14
- Builds on ADR 0084 (the Windows and Linux client), ADR 0087 (rules the clients share are
  contracts) and the shortcut rules of `apps/desktop/crates/soyeht-desktop/src/shortcuts.rs`.

## Context

The older Soyeht app moved between panes with Command and Shift: Shift-Command-| and
Shift-Command-_ (the minus key) split, Shift-Command and an arrow moved the focus. The person who
uses both finds that simpler and more intuitive than the prefix model of terminal multiplexers
(Ctrl+B, then a key), which the rewrite never had. The rewrite's Mac had other keys (Command-D and
Shift-Command-D for the splits, Option-Command and an arrow for the focus, Command-[ and ] for the
next pane), the iPad's menu had Option-Command and an arrow, and the Windows and Linux client had no
key for a split, the focus or closing a pane at all.

## Decision

1. **One table, in the contract.** `x-clientPolicy.paneShortcuts` names the key of each pane action
   (`splitRight`, `splitDown`, `focusLeft`, `focusRight`, `focusUp`, `focusDown`, `nextPane`,
   `previousPane`, `newPane`, `closePane`); the generator writes `PaneShortcut` in Rust and Swift
   (and the TypeScript policy). A client never types a key of these.
2. **The modifiers are the platform's application chord.** Command and Shift on the Mac, Control
   and Shift on Windows and Linux (the rule `shortcuts.rs` already had for Copy, Paste and New
   Terminal), so that no key a terminal program uses alone or with Control is taken: Ctrl+B,
   Ctrl+W, Ctrl+[, Ctrl+arrow and Alt+arrow all reach the terminal.
3. **Directions as the old app had them.** `|` splits side by side (the new pane opens to the right,
   a vertical divider) and the minus key splits one above the other (the new pane opens below). The
   Mac menu item is bound to the character Shift makes of the key (`|`, `_`), which is what AppKit
   matches a Shift chord on; GPUI delivers Shift with a symbol as the character it makes, with the
   Shift dropped, on Windows, Linux and the Mac alike (`Ctrl+Shift+\` arrives as `ctrl` and `|`),
   so the GPUI app binds `ctrl-|`, `ctrl-_`, `ctrl-}` and `ctrl-{` (`cmd-` on the Mac) (the `typed` character of the table) and keep `ctrl-shift` for the
   letters and the arrows.
4. **A text keeps its arrows.** Shift-Command-arrow and Ctrl+Shift+arrow extend a selection by a
   line or a word. A code editor and a text keep them always (the editor's key handling runs before
   the menu, as it does for Command-D). The agent's composer keeps them while it holds text, which
   people select all the time; when the composer is empty the arrows move the pane focus. The next
   and previous keys never belong to a text. The pane menu items are disabled where no pane is
   shown (every place but the agents' one, and while a sheet is open), so the keys reach the text
   or the terminal there, and Close Pane never acts on a pane that is not on screen.

   On the Mac `PaneMenuAvailability` is the one rule, for the menu and for the window's handling of
   each command. Besides another place it holds the commands while something is over the panes or
   being chosen among them: pairing, Preferences, the question about closing a pane or a workspace
   or revoking a device, the slide show, the editor palette, Needs You, the chooser of a new pane,
   any sheet, alert or dialog attached to the window (project trust, avatar settings, the login and
   move questions, a pane's own sheets) and a minimized window. A popover is not in the list: it
   belongs to the pane it opens from. The menu does not read any of this through SwiftUI's focus
   system, so what has the keyboard cannot grey it. A command acts on the selected pane, so a click
   inside a pane selects it, whatever drew what is under the pointer (a text view, a terminal and a
   web view keep their clicks). It does not when something of the window is over the pane (the list
   above, the rail over a narrow window, a floating notice), nor when it is the click that brought
   the window forward: a text view refuses that one, and the keyboard stays where it was. A text
   field that accepts that click (the composer) takes the keyboard, so its pane is selected. Covering
   is opt-in: a new overlay of the window reports its frame (`coversPanes`) or is a fact of
   `PaneWindowFacts`. A popover closed by a click in another pane does not give the keyboard back
   to the composer it opened from: the pane clicked has it.
5. **The focus is a rule of its own, shared.** Where an arrow moves the focus is
   `contracts/vectors/pane-focus.json`: the nearest pane on that side, the one that shares most of
   the extent on a tie, a diagonal one when none is beside. The Mac and the iPad
   (`PaneBoard.neighbor`) and the desktop (`soyeht_client::layout::focus`) both pass it. The desktop
   draws no rectangles, so it takes each pane's place from the weights of the stored arrangement.
   Two edges within 1e-6 touch: a split's weights make the end of one child and the start of the
   next different sums that can be one rounding apart.
6. **The old Mac keys are gone, not aliased.** Command-D collides with the editor's select-next, and
   half a pair (Command-D without Shift-Command-D, or the reverse) is less simple than one scheme.

## Not done

- Zoom: ADR 0184 adds it as one more entry of the table.
- On Windows and Linux the scheme costs two keys a terminal program could use: Ctrl+Shift+minus is
  Ctrl+_ (readline's undo) and Ctrl+Shift with an arrow is a program's own in some of them.
- The iPad's menu keeps Option-Command and an arrow (there are no splits there, and its hardware
  keyboard is a different case); it can move to the table later.
- A pane key does not act on a pane of the Terminal, Editor or Tasks places: only the Agents place
  shows the arrangement the keys edit.

## Changed since

`nextWorkspace` (`pagedown`, label "Page Down") and `previousWorkspace` (`pageup`, label "Page Up")
were added to `paneShortcuts`: Command and Shift on the Mac, Control and Shift on Windows and Linux.
They select the next or previous workspace in the order of the tabs on the top bar, wrapping round
the ends, through the same path as clicking the tab, and focus its active pane. They do nothing with
fewer than two workspaces or while a sheet, a question over the window or a menu holds the keys.
