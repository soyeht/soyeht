# ADR 0184: A message between agents is seen on both panes

- Status: accepted
- Date: 2026-12-14
- Builds on ADR 0165 (a message reaches a harness that runs in a terminal pane), contract 04 R17
  (the transcript keeps the sender of a message), contract 08 (`agent.message`, `pane.queued`) and
  contract 23 (a chief opens panes).

## Context

Agents already message each other (`agent.message`), and a chief opens panes for them. On screen
nothing said that a message went from one pane to another: the recipient's transcript grew a card
and the sender's header said nothing. A person watching several panes, or a video of them, could not
see the flow.

## Decision

1. **The event every client already receives says it.** `pane.queued` of the recipient carries
   `agentMessage` (the sender, the same `AgentMessageSource` the queue and the transcript hold) and
   `paneName` (the recipient's own name) when the prompt is a message from another pane. A prompt of
   the person, a loop or a task carries neither. No new event, no new method and no field on `Pane`.
2. **Each client derives both chips from that one event.** The sender's header reads `→ <recipient>`,
   the recipient's reads `← <sender>` and its pane is lit with the palette's `accent`, without
   taking the focus or the selection. The text and the cases are `contracts/vectors/agent-message-flow.json`,
   which the Mac and the desktop pass.
3. **For `messageFlowMs` of `x-clientPolicy.timeouts`** (4 seconds). A newer message to the same pane
   replaces the chip and its end is the newer one's; the end of an older one never clears it.
4. **Only what is happening now.** The events are durable, so a reconnect replays the ones the client
   missed. An event published as long ago as the chips stay shows nothing.
5. **Cheap at any number of panes.** One cell for each pane, read by that pane's header and rim alone
   (the pattern of `AgentPaneStore`): a message redraws two panes, and an idle pane holds no timer.
   Reduce Motion removes the fade; the chip and the rim still show.
6. **The transcript was already right.** The recipient's transcript shows the message as a card
   labelled with the sender's name (`agentMessage`), never as the person's "You".

## Not done

A thin line drawn between the two panes. It needs the geometry of both cards in one coordinate
space, which the layout does not give a view today, and it would not survive a pane scrolled out of
sight. The two chips and the rim carry the flow without it.
