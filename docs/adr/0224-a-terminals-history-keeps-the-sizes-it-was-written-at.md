# ADR 0224: A terminal's history keeps the sizes it was written at

- Status: accepted.
- Date: 2026-12-23
- Builds on ADR 0095 (the terminal tick writes without waiting for the disk), ADR 0117 (requests to
  the supervisor go off the Core lock), ADR 0122 (an update keeps the running supervisor), ADR 0168
  (a replay is sent in slices) and contract 28 (a terminal is never sized for a reader).

## Context

The engine keeps the raw bytes a terminal pane's program wrote and replays them to a client that opens
the pane. A program writes for the size its terminal has at that moment. A shell shows it most: to mark
a last line with no line feed it writes an inverted `%`, then as many blanks as the terminal is wide
less one, then a carriage return and a space over the mark. At the width it was written for, the mark
is gone. In a narrower view the blanks wrap, and a line with only the mark stays in the history, one
for each prompt. In a wider view they do not reach the next line, and the prompt that follows erases
the last line of a command's output. Everything a program places by column has the same fault.

Nothing says what width a stretch of the history had, so the clients draw all of it at the width their
view has now. A filter for the mark would repair one shell and none of the rest. Laying the history out
in the engine and sending rows would cost the length of the session on each open, and would replace the
byte stream every client reads.

## Decision

1. **The engine keeps, for each terminal pane, the sizes its output was written at**: `(offset, cols,
   rows)`, where the offset is a position of the pane's output. A size with no output before the next
   one is replaced by it, and a change to the size already in force adds nothing.
2. **The offset is the supervisor's.** Only the process that holds the terminal knows what was written
   before the size changed. `resize` carries `read_through`, the position the engine has read to, and
   the supervisor answers it with `resized {end_seq}`, its output position when the size took effect:
   it changes the size with the pane's output held, so no output is taken in between. What the program
   had already written and the supervisor had not yet read (at most what the system's own terminal
   buffer holds) counts as after the change.
   - A supervisor that does not know `read_through` ignores it and answers `ok`. The supervisor stays
     running across an engine update (ADR 0122), so this is the ordinary case after one: the engine
     then notes the position it sent, which is exact unless the program was writing at that moment. An
     older engine sends no `read_through` and gets the `ok` it knows. The supervisor reads only that
     the field is there; the position in it is what the engine falls back on.
   - The protocol version does not change, and the welcome lists no feature for it, as it does for
     `close-many` and `guarded-input`. Those two are requests an older supervisor ends the connection
     for, so the engine must know before it asks. This one it can send to either, it does nothing else
     when the supervisor is an older one, and the answer says which of the two it was.
   - On Windows the console host takes the size a moment after the supervisor asks it to, so some
     output after `end_seq` can still be of the old size. The host then draws its screen again.
   - A terminal starts at the size of its spawn, noted when the engine adopts a process it has read
     nothing of.
3. **The record is part of the pane's output log.** It is keyed by an offset of that log, so
   `soyeht_store::segments` writes and reads it, in the file `sizes` beside the segments, and no other
   code knows the file. The write that has the bytes writes it, so the order of "the size changed" and
   "these bytes arrived" is exact, and the retention that drops a segment drops its sizes in the same
   write. A second store would need a second trim, and the two could disagree.
   - It has the three steps of that write (ADR 0095): what changes in the file is made up under the
     Core lock with the place of the records, written off the lock after them, and taken in with them.
     A write that fails takes no size along, and the one made again does. A size told while a write is
     on its way is of the next one.
   - The supervisor's answer can come when the output of the new size is written already, and the
     program may write no more. The pane then has a write to make with no output in it, so the size is
     there for the next engine.
   - One line for each size, owner-only, added in the write that has the first byte of that size. A
     size at which nothing was written leaves no line: a window edge dragged across five hundred sizes
     with no output between them leaves one, when the next byte comes.
   - It is not flushed where it is written, and nothing waits for it. A size past the end of the log
     (a power loss or a damaged file took the output) is dropped when the pane opens, and so is a last
     line that is cut short or says a size no pane has. The next write takes such lines out of the
     file, so they are never of the output that comes in that place. A log that takes no write
     (contract 07, section 5) leaves the file as it is. A file that is missing, empty, not readable or longer than the
     log ever writes is history of no known size, drawn as today. It never stops a pane from opening
     or from taking output: a refused write is logged once, and the sizes are then kept in memory only.
   - **So a line can be lost while its output is kept**: after a power loss, and after a refused write
     followed by a new start of the engine. That output is then taken to have the size before it, and
     is drawn as it is today, or as it would be at that size.
   - The file is written anew, with the sizes that are kept, when it has four lines for each of them.
     Without that it would grow until a segment is dropped, which a quiet pane may never do.
   - It has the life of the segments. Closing a pane leaves both where they are, and
     `soyeht uninstall --delete-data` removes the data directory they are in.
   - It follows that a rollback works. An engine from before this decision reads the `.pty` files of
     the directory and no other (`segments.rs`, `Log::open`), so it opens the pane and replays it as
     it always did. The two other places would have cost the rollback: an engine refuses a database
     whose schema is newer than its own (`database.rs`, `Store::open`, `Error::FutureVersion`), and a
     segment with a record of a kind it does not know (`segments.rs`, `read_record`,
     `Error::InvalidRecordLayout`).
4. **A replay carries at most `limits.terminalSizes` sizes, 3.** Each one costs the reader a new
   layout of everything it has drawn so far, so the limit comes from what the person waits for. The
   budget is the time a person feels: the replay of a whole tail (2 MiB) with the most sizes stays
   under 250 ms in both apps, and one limit serves both.
   Measured in release builds, the least of five runs or more, words of 22 to 117 columns in a view
   of 51 by 40, on the Mac and on the Linux build host (there the mean of two such series):

   | Sizes in the tail | Mac | Windows and Linux app |
   |---|---|---|
   | none (today) | 168 ms | 45 ms |
   | 1 | 162 ms | 84 ms |
   | 2 | 206 ms | 109 ms |
   | **3** | **238 ms** | **136 ms** |
   | 4 | 262 ms | 161 ms |
   | 6 | 311 ms | 214 ms |
   | 12 | 482 ms | 395 ms |

   Three is the most that meets it. On the Mac that is 1.4 times today's replay. In the Windows and
   Linux app it is 3.0 times, and this was accepted: 136 ms is well inside the budget, and the ratio
   is high only because the replay with no size is so short there. A limit held to twice that one
   would leave a single size, which is a pane that was never split or reopened.

   Past the limit the oldest output is taken to have the size of the output after it. So a person who
   changed a pane's size many times sees the newest changes exactly, and in what is older may see what
   they see today: a line with only a mark, or a last line erased.
5. **`stream.replay_start` carries `sizes`, and `stream.resized` tells a change to the clients that
   follow the stream.** Both are additions: a client that does not know them draws as today.
   - Output before the first size of the list is of a size nobody noted: the history from before this
     decision. A client draws it at the size of its view, as today. A list that is absent says that of
     all of the replay.
   - From the first stretch of another size than the view's on, a client keeps the replay, and draws it
     in one step once all of it has come and the pane is shown. So no frame shows a size the view
     does not have, and a tab that is not shown costs no layout until it is. Shown is what the
     client's own layout says and never that the view exists: the Mac keeps the terminals of a group's
     tabs in its window, transparent, and its grid tells each one whether its tab is open. The
     Windows and Linux app draws what a frame paints. On the iPhone and iPad a terminal has a window
     only while it is on screen (the board makes a card for the open tab alone), and that is the rule
     there. The Mac, the iPhone and the iPad share one piece for it, `TerminalHistoryDrawing`.
   - A client holds what it is sent to the same limits: a size is brought within what a pane can have
     (`limits.paneMaxCells`), a size nothing was written at is dropped, and past
     `limits.terminalSizes` the oldest output takes the size of the output after it, as in point 4.
     A size that changes while a replay is on its way, or while output waits, counts with the rest.
     The sizes whose bytes have not come yet are held to the same rule, with one more.
   - On Android the draw runs with the replica locked, as each part of a replay did before, and the
     connection's next event and the calls of the screen wait for it once, when the pane is opened.
   - A program in a tab that is not shown can write after the replay. On the Mac, the iPhone and the
     iPad its history is drawn then, for a bell to ring when it rings: one tab in each display frame
     (`TerminalHistoryTurns`), so with many of them after a reconnect the main thread is held for one
     replay at most. In the Windows and Linux app, and on Android, which have no terminal bell, what
     it writes waits with the history, at the size its terminal has then, up to a whole tail and a
     quarter. Past that it is drawn, one pane in each turn of the loop that applies events, and what
     comes next waits again, at its size, until the pane is shown. From then on the pane is fed as
     before this decision. Tests prove it with 30 tabs, and with two full screen programs. A tab that is
     shown draws each of its own panes that waited, one after the other, before its first frame.
   - **A client drops none of what it was sent.** A program says once that it draws the whole screen,
     that a paste is bracketed or what the arrow keys send, and dropping the oldest output would drop
     that. The engine's own tail has that fault today, with or without this decision: when a program
     has written more than a tail since it said so, a replay begins inside its output, and every client
     draws it on the normal screen until the program says it again or ends. This decision does not
     change that. It is a fault of the engine's replay and is for the engine to repair.

     Changed since: the engine now tracks those terminal modes across the output log, beside the
     sizes in the pane's segment directory. A `tail` replay that starts past the beginning while
     modes are in force opens with a binary frame that switches them back on in place of as many
     bytes before `fromOffset`, so every client receives them without changing the protocol.
   - Drawn at another size than its view's, a program that draws the whole screen keeps what it drew,
     cut where it does not fit: it was not told of the size, so it would not draw again.
   - A last line with no line feed (a prompt, or what is typed after it) is cut in the same way in a
     narrower view, as each client cuts it when a view is made narrower. A client that gives the pane
     the size of its view gets the line back when the shell draws it again; one that does not shows it
     cut. This is open. `contracts/vectors/terminal-history.json` has the case, for both libraries.
   - What waits is at most a replay (2 MiB) for each terminal and what its program writes before its
     turn on the Mac, and a quarter more, and what comes before its turn, in the Windows and Linux app.
     With 50 tabs that all have a whole tail with output of another size, that is about 100 MiB on the
     Mac and 125 MiB in the other app at worst, until each tab is shown. It is of the order of what a
     drawn terminal holds in the Windows and Linux app, where a full history takes 1.4 to 1.6 MB
     (ADR 0144); the same figure of the Mac was not measured. A replay that needs no other size is
     drawn at once and keeps nothing.
   - A client could drop it, end the subscription and ask the engine again when the tab is shown. It
     would keep no memory, and would pay with a request and up to 2 MiB more to receive before the
     tab shows anything, and on the Mac with the bells of the tabs it left. It is not done: this
     memory is for a reconnect only, and the first look at a tab gives it back.
6. **The shell is never resized for a reader.** A list is what was, not a request.

7. **Where a shell was lost, the engine writes the end of its output.** When the supervisor no longer
   has the process of a terminal pane, a new shell starts behind the old output, and it takes the
   terminal to be new. The old one had no chance to end what it asked for (a full screen, the mouse, a
   hidden cursor), and its last prompt has no line feed, so each restart left an inverted `%` there.
   The engine adds a fixed run of bytes to the log (`terminal_restart.rs`) that ends those modes and
   starts a line. The new process's position is behind them, so what the supervisor counts for it is
   unchanged. They are not written for a process that is still there, nor for one that wrote nothing.
   The line always starts, since the engine does not know the cursor's column: output that ended with
   a line feed gets one empty line. An engine that ends before the write is made loses the bytes: a
   gap is noted there, as for any output not yet written, and the history looks as before this point.

## What this does not do

- **A session moved to another computer** (contract 26) carries no sizes, because it carries no
  terminal: what moves is an agent pane, whose output has none, and the arrival is a new agent pane.
- **The engine's own look at a screen** (`Screen::look`: what a message is typed after) replays the
  newest output at one size too, and it must use the list: right after a split the mark is in what it
  reads. It is the next change of this decision and not part of the first, because the parser it uses
  cuts the rows on a change of width and does not lay them out again, and because its file is being
  changed by the work on typed messages.
- The history written before this decision stays as it is.
- An engine that ends between a change of size and the note of it (the time of one answer of the
  supervisor) loses that change. It asks for the size again when it adopts the process, so what is
  written from then on has it.

## Consequences

- A size costs one short write, off the Core lock, with the first output written at it. Typing costs
  nothing.
- A rollback leaves a file that the older engine ignores. If it then runs for a while and this engine
  comes back, the output written meanwhile counts as of the last size noted: at the next adoption the
  size is noted again. An older engine that dropped segments left their lines, and the next write of
  this one takes them away.
