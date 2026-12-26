# ADR 0190: A pane card is the size of its slot, and a floor is measured against its view

- Status: accepted
- Date: 2026-12-15
- Builds on ADR 0087 (rules the clients share are contracts) and the pane layout of
  `contracts/vectors/pane-layout.json`.

## Context

Three panes stacked in one column (the chief with its avatar stage, an agent, a terminal) drew
two of them on top of each other: the gap between the first and the second was gone, and the
second pane's transcript was cut. The layout was right. `PaneLayoutGeometry` gave each pane a
slot of at least its floor, with a whole gap between neighbours. The view was wrong.

A pane's card was a stack (`VStack`) of its header and its body, padded and given a shell. A stack
whose rows together need more than the height it was offered reports that larger height, and the
shell, drawn around the stack, took it. The card then grew past its slot, was centred in it by the
fixed frame the grid puts around every pane, and drew over the pane below. The chief's stage was
168 pt tall whatever the pane, so a chief at its floor asked for more than the floor held.

Behind it there are two sources of truth for how tall a pane is. The floor of a kind of pane
(`PaneLayoutFloorFormula`) is what the layout believes it needs; the view is what it asks for. Both
are written by hand from the same fixture numbers, nothing compared them, and a row that appears in
some state (the avatar's stage, a request for permission next to the task row) made the view ask
for more than the floor without any test noticing. It is a class of bug, not one bug: any kind of
pane whose view can ask for more than its floor draws past its slot.

## Decision

1. **A card is the size of its slot, always.** The grid tells the pane shells the size of the slot
   (`paneSlot`); `PaneShell` takes exactly that size, whatever its content measures, and clips the
   content to it. No pane draws outside its frame, for any kind and any state. On the Windows and
   Linux client the card shell clips its content (`overflow_hidden`) for the same reason; its
   avatar strip and conversation are not changed here.
2. **A floor is measured against its view.** A body that is a shared view is built once, for the
   hosts and for the tests (`AgentPaneColumn`), and `PaneContentFloorTests` lays it out at the
   floor in every combination of the states that change what it asks for (the task row, the
   banner, the avatar, a request for permission, a long draft) and reads where its parts are on
   screen: the send button and a request's Allow and Deny must be whole inside the pane, not
   merely "need no more than the floor". A floor that the view outgrows fails a test instead of a
   person's window.
3. **What gives way is defined, and the numbers have one source.** The column of the agent pane
   is a layout (`AgentPaneLayout`) that asks each row for its height and its minimum, and
   `AgentPaneFit` decides: the conversation keeps the composer, the rows under it and
   `AgentConversationLayout.waitingMinimum` for the rows that wait (a request, a question, a
   sign-in, which scroll to their end, so the buttons show); the stage shrinks from its full
   height to `layout.avatarStageCollapsedHeight` before the transcript is squeezed below its
   comfortable height; then, short of room, rows are given up whole, not cut: the stage, the
   avatar's controls, the task row, the banner, in that order. The record of a session that moved to
   another computer keeps its banner, which is the way to bring the session back: the pane has no
   composer, and its conversation gives up height instead. The numbers are the tokens and the
   rows' own heights; the floor's fixtures stay what they are and the test compares them with the
   view. When the floors of the panes do not fit the window, the layout does what it did before:
   it stacks them differently, then in tabs, then scrolls (`PaneLayoutFit`).
4. **The layout's side is a vector.** `columnSpans` in `pane-layout.json` fixes where panes
   stacked in a column sit (each at its floor, a whole gap below the one above); the Mac and the
   Windows and Linux client pass it, and `PaneLayoutSeparationTests` checks, for ten mixes of pane
   kinds at every window size, that no two panes overlap and that neighbours are a gap apart.

## Consequences

- A new kind of pane is covered against overlap by decision 1 without any work. To be right and
  not only contained, its body should be a shared view that a package test can lay out, or its
  floor must be checked by a test of the host (`docs/add-a-pane-type.md`).
- The bodies of the terminal, the editor, the web page and the writing panes belong to the Mac
  program, which no package test lays out. They are contained by decision 1; whether each asks for
  more than its floor in each state is open (see the audit in the pull request that made this
  decision, and the follow-ups it lists).
- The agent pane's body changed from a stack to two layouts (`AgentPaneLayout` and
  `AgentConversationLayout`); the keyboard, the focus and the drop target of the conversation did
  not change. A pane at its floor with a long draft, a banner and a request shows only the
  composer and the request: the picture and the task row come back when the pane is taller.
