# Contract 24 · The needs-you inbox

Status: v1. Built on contract 05 (pane state), contract 04 (the agent session, its requests and
`pane.turn_ended`) and contract 10 (the app bar).

One picker lists every agent pane of every workspace with what it is doing, so the person sees at a
glance which agents wait for them, without opening each workspace. It opens from a shortcut and from
the top bar, where a badge counts the agents that need them. The rules are shared by the Mac, and the
Windows and Linux app: their cases are `contracts/vectors/needs-you.json`, which both pass. This
contract adds no wire method and no event; it reads what the clients already hold.

## 1. The state of a pane

Only agent panes are listed. A row has exactly one of four states:

| State | Word | What it means |
|---|---|---|
| `needs_you` | Needs you | A permission or a question is open, the engine says the pane is `waiting_for_you`, or the agent's reply has not been read (section 2). |
| `error` | Error | The pane is `dead` or has `no_signal`, or its last turn ended with the stop reason `error` and has not been seen. |
| `working` | Working | The pane is `starting`, `working`, `cancelling` or `recovering`. |
| `done` | Done | The pane is `idle` (or `unknown`) and there is nothing the person has not seen. |

The first rule that holds decides, in this order: a request open or `waiting_for_you` (`needs_you`);
`dead` or `no_signal` (`error`); a working state (`working`); an unseen failure (`error`); an unseen
reply (`needs_you`); otherwise `done`. A turn that runs again hides what an earlier turn left unseen.

A pane that is not an agent (a terminal, an editor, a web page, a writing document) is never listed:
only an agent pane asks for the person through a request or a reply.

## 2. A reply that has not been read

The engine keeps no read mark. Each client holds one per pane, in memory:

- When `pane.turn_ended` arrives for a pane that no view shows, the turn leaves something unseen,
  by its stop reason: `cancelled` leaves nothing (the person stopped it), `error` leaves a failure,
  and every other reason, one a later engine sends included, leaves a reply.
- When `pane.turn_ended` arrives for a pane a view shows, the person is looking at it: nothing is
  left unseen.
- A view that starts to show the pane, or the pane's state running again, clears the mark.
- A later turn that ends replaces the mark of an earlier one.

Nothing is unseen at the first connected view: a turn that ended while the client was not connected is
not known, and the first snapshot is existing state, not news (as contract 10 says of notifications).
The mark is kept while the pane lives and is lost when the client closes.

## 3. A row

A row holds the pane, its workspace, the workspace's name, the pane's name (its title), the state and
one line:

1. a pending request's title (a permission's, else a question's);
2. for a working pane or an error: the pane's phrase, the engine's own words for what it is doing;
3. the last line of the newest message of the agent that says something, a reply and not a thought,
   a tool call or the person's message, as a plain line: its Markdown markers are off
   (`plain-line.json`, ADR 0087);
4. the pane's phrase;
5. the state's word.

A line longer than `inboxSummaryChars` of `x-clientPolicy` is cut to that many characters and ends in an
ellipsis.

## 4. The list

The rows are ordered by state (`needs_you`, `error`, `working`, `done`), and inside a state by the
workspace's place and then the pane's place, which is the order the person sees them in.

- **Filters**: all, needs you (the `needs_you` rows), working (the `working` rows).
- **Search**: the person types and the list keeps the rows that hold every word of the query, in any
  case, in the workspace's name, the pane's name or the line.
- **Choosing**: the first row is chosen when the picker opens and when the typed query or the filter
  changes (the client clears its choice then); a choice that is still listed stays when the rows
  change otherwise; the arrow keys move the choice; Enter jumps to the chosen row's pane, which means showing its
  workspace and focusing the pane; Escape closes the picker.
  How the filter is changed is the client's: the Mac cycles it with Tab, and the Windows and Linux picker,
  whose text field gives Tab the meaning of Enter, changes it with a click on its chips.
- **Badge**: the top bar shows the count of `needs_you` rows when it is not zero. It counts panes, not
  requests: the app bar's badge (contract 10) keeps counting the open requests.

## 5. The shortcut

The key is the letter `i` (`shortcut.key` of the vector), held with Shift and the application's command
key: Command+Shift+I on the Mac, Ctrl+Shift+I on Windows and Linux (the desktop's `Application` shortcuts
already hold Shift there, so a terminal program keeps its Ctrl keys). The top bar's button opens the
same picker.

## 6. Design

The picker is a raised sheet of the palette over the window and its rows are flat. A state is a dot of
a palette role, from the roles of the pane state's dot: `needs_you` is the accent, `working` the
success role, `done` the muted role and `error` the warning role. No color is added. The badge is the one of the
app bar.

## 7. Not in this contract

- A sign-in an agent waits for (`needsAuthentication`) is not a row's state yet; the pane's own header
  says it.
- A reply that arrives while a view shows the pane in a window that is behind another application counts
  as read: the clients do not track which application is in front for this rule.
- The picker lists panes of the engine the window is connected to (contract 22 holds several engines);
  one picker per engine follows when a window shows more than one.
