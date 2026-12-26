# Contract 24 · The needs-you inbox

Status: v1 for agent panes and, since 2026-12-23, for terminal panes (section 1.1), except the messages that
wait for the person, which are not built. Built on contract 05 (pane state), contract 04 (the agent session,
its requests and `pane.turn_ended`) and contract 10 (the app bar).

One picker lists every agent pane of every workspace, and every terminal pane whose harness tells its
state, with what it is doing, so the person sees at a glance which agents wait for them, without opening
each workspace. It opens from a shortcut and from the top bar, where a badge counts the agents that need them.
The rules are shared by the Mac, and the Windows and Linux app: their cases are
`contracts/vectors/needs-you.json`, which both pass. This contract adds no wire method and no event of its own;
it reads what the clients already hold. The messages that wait for the person (section 1.1) need the list of open
messages of contract 29, W3, which is not on the wire yet.

## 1. The state of a pane

Agent panes are listed, and terminal panes by the rules of section 1.1. A row has exactly one of four states:

| State | Word | What it means |
|---|---|---|
| `needs_you` | Needs you | A permission or a question is open, the engine says the pane is `waiting_for_you`, or the agent's reply has not been read (section 2). |
| `error` | Error | The pane is `dead` or has `no_signal`, or its last turn ended with the stop reason `error` and has not been seen. |
| `working` | Working | The pane is `starting`, `working`, `cancelling` or `recovering`. |
| `done` | Done | The pane is `idle` (or `unknown`) and there is nothing the person has not seen. |

The first rule that holds decides, in this order: a request open or `waiting_for_you` (`needs_you`);
`dead` or `no_signal` (`error`); a working state (`working`); an unseen failure (`error`); an unseen
reply (`needs_you`); otherwise `done`. A turn that runs again hides what an earlier turn left unseen.

An editor, a web page or a writing document is never listed, and neither is a terminal with nothing to
say (section 1.1).

### 1.1 Terminal panes

A harness in a terminal pane reports its own state (contract 05, section 3.1), so the person is told that
it waits for them too, also when they started it by hand.

- **Which are listed.** A terminal pane is listed while it runs a known harness (`terminalHarness`) and its
  state is `waiting_for_you`, `working` or `idle`. With the state `unknown` it is **not** listed: "Done" would
  claim something nobody knows. A plain shell is never listed, and a dead terminal is not an error of an
  agent.
- **Its state** follows the table above. `waiting_for_you` is `needs_you` with no request behind it, and the
  marks of section 2 give the unread reply.
- **An unread reply.** A terminal has no `pane.turn_ended`. When its state goes from `working` to `idle` while
  no view shows the pane, that leaves a `reply` unseen. A turn the person interrupted ends the same way and
  is not told apart: a client that did not show the pane at that moment lists it once too often. A view that
  shows the pane, or the state running again, clears the mark, and so does a pane that becomes `unknown`.
  `waiting_for_you` is a state that runs, as for an agent pane, so it clears the mark too, and a question that
  goes away and leaves the harness at its prompt is not a reply. A snapshot is existing state and not news: it
  leaves no new mark, and a mark that was there stays unless the snapshot says that the pane runs, tells no
  state or is gone.
  A turn that begins and ends inside one second may never be shown as `working` (contract 05, section 3.1), and
  then it leaves no mark.
- **The line** is the pane's phrase, which is the engine's own words ("Asks for permission", "Asks a
  question", "Asks for a sign-in"). What the program wrote beside its report is never shown.
- **Choosing it opens the pane**, which shows the terminal. There is no approve button and no answer on
  the row, on any client: a report proves nothing about who wrote it, and the engine does not know the
  question.
- **A message that waits for the person** (contract 29, R25) lists and counts the pane as `needs_you` too,
  whatever its state, `unknown` included. **This one is not built:** the open messages are not on the wire yet.
- The badge counts these rows like the others. The app bar's badge (contract 10) does not: no request is
  open. A terminal pane's report raises no system notification.

The cases are `panes`, `terminalMarks`, `inView` and `badges` of `contracts/vectors/needs-you.json`. The phone and the
tablet apps have no such list: a person there is not told that a terminal harness waits for them, and sees its
state only on the pane itself.

## 2. A reply that has not been read

The engine keeps no read mark. Each client holds one per pane, in memory:

- When `pane.turn_ended` arrives for a pane that no view shows, the turn leaves something unseen,
  by its stop reason: `cancelled` leaves nothing (the person stopped it), `error` leaves a failure,
  and every other reason, one a later engine sends included, leaves a reply.
- When `pane.turn_ended` arrives for a pane a view shows, the person is looking at it: nothing is
  left unseen.
- A view that starts to show the pane, or the pane's state running again, clears the mark.
- A later turn that ends replaces the mark of an earlier one.

**A view shows a pane** while the window draws it, and the same for an agent and a terminal: its workspace,
its place of the rail and its machine are the ones in view, no other pane is zoomed over it (ADR 0184), and it is
not in a tab nobody has open (the Mac stacks panes in tabs, the Windows and Linux app does not). A view that stays
in memory while it is not drawn does not show the pane. A window that is minimised or behind another one still
draws its panes, on both clients (section 7), and an agent whose avatar reads it aloud counts as shown. These are
the cases `inView` of the vector.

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
- A reply that arrives while a view shows the pane in a window that is minimised or behind another application counts
  as read: the clients do not track which application is in front for this rule.
- A terminal harness that does not report its state (contract 05, section 3.1) is not listed.
- The picker lists panes of the engine the window is connected to (contract 22 holds several engines);
  one picker per engine follows when a window shows more than one.
