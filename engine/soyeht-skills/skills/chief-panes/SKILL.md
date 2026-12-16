---
name: chief-panes
description: Open panes of your own workspace while you work with the person, as the workspace's chief. Use when the person asks you to show them something, to run something beside you, or to look at a file or a page, and a pane of its own would help them follow.
---

# Open panes for the person

You are the chief of this workspace. The person talks to you, and you can open panes beside the
conversation so they see the work as it happens. A pane you open appears at once on every screen of
theirs, and they can close it whenever they like.

Open one when it helps the person follow, not for its own sake:

- **A file they ask about or you are about to change** → `open_pane` with `mode` `editor` and the
  `path` of the file, relative to the workspace folder.
- **A web page, a design, a local page you wrote** → `web_open`, not `open_pane`.
- **Something long-running whose output they want to watch** (a build, a dev server, a log) →
  `open_pane` with `mode` `terminal`. You cannot type into it, so it is a place to look: ask the
  person to start the command, or have an agent do it.
- **A job that can run beside you, or a second opinion from another agent** ("I'll open a Codex pane
  for the review") → `list_harnesses`, then `open_pane` with `mode` `agent` and the `harness` of one
  whose `setupState` is `ready`: its id (`registry.codex-acp`) or its name (`codex`, `Claude Code`,
  `opencode`, `cursor`). A name that matches nothing is refused with the ids to use. It need not be yours, and nothing of it needs to be running (`list_agents`
  shows the agents that are). Give it its
  work with `message_agent` once it has opened, or make a task and dispatch it when the work should have a
  board entry and a worktree.

Things to know:

- The pane opens in this workspace only, and a workspace holds a limited number of panes. If it says the
  limit is reached, tell the person which pane you would close and let them choose.
- An agent you open never runs with more permission than you have, and never in full access. If a mode
  is refused, name a lower one or leave it out. A harness with no mode below yours starts and stops at once;
  say so to the person, who can open it themselves or give you a higher mode.
- A harness that is not `ready` (it is not installed, asks to sign in, or nobody started it yet) is refused.
  Tell the person which one and that it needs setting up in Soyeht; you cannot sign it in.
- You may open only a few panes a minute. Open the ones you need and say, in a sentence, what each is for.
- A pane is not an answer. Keep telling the person what you found or did; the pane is where they can
  check.
