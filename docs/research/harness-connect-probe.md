# Connecting a harness the person starts: probe of the user-level formats

**The probe has not run yet. No harness program was run for this document, on any machine.** The
step that fetches the pinned releases onto the Linux build host was not permitted in the session
that wrote it. Every row below is **read**: documentation, source code, or an earlier record of this
repository. The rows that need a run are listed under "Owed", and nothing here answers them.

The design under check is the "connect" of a harness: with the person's consent, once, Soyeht adds
its own hook entries and its message server to the harness's user-level files, so that a harness the
person types in a terminal pane tells the engine its session, turns and questions, and has the
Soyeht message tools.

Date: 2026-12-22. Releases that the public package registry gave as newest that day: Claude Code
2.1.354 and Codex 0.179.0. The adapters that agent panes start are the ones the registry snapshot
pins (`@agentclientprotocol/claude-agent-acp` 0.100.0, `@agentclientprotocol/codex-acp` 2.6.0).
Repository code was read at `2ac67682e`.

## Sources

| Key | Page or file |
| --- | --- |
| CH | code.claude.com/docs/en/hooks |
| CS | code.claude.com/docs/en/settings |
| CM | code.claude.com/docs/en/mcp |
| XH | learn.chatgpt.com/docs/hooks |
| XM | learn.chatgpt.com/docs/extend/mcp |
| OP | opencode.ai/docs/plugins, /docs/build/plugins, /docs/build/plugins/server, /docs/build/plugins/cli, /docs/cli/plugins, /docs/config |
| CA | `claude-agent-acp` tag v0.100.0, `src/acp-agent.ts` |
| XA | `codex-acp` tag v2.6.0, `src/CodexAcpClient.ts` |
| SP | [terminal-messaging-spike.md](terminal-messaging-spike.md) (run on 2026-11-14, earlier releases) |
| A194 | [ADR 0194](../adr/0194-a-terminal-harnesss-own-record-is-rendered-for-the-phone.md) (run on 2026-12-20, earlier releases) |

## 1. Hook entries in the user-level file

| Point | Claude Code | Codex | Mark |
| --- | --- | --- | --- |
| File | `~/.claude/settings.json`; `CLAUDE_CONFIG_DIR` moves it | `$CODEX_HOME/hooks.json`, or `[hooks]` in `config.toml`; a layer with both is loaded with a start-up warning | read: CS, XH |
| Events the design needs | `SessionStart`, `UserPromptSubmit`, `PermissionRequest`, `PostToolUse`, `PostToolUseFailure`, `Stop`, `SessionEnd` | `SessionStart`, `UserPromptSubmit`, `PermissionRequest`, `PostToolUse`, `Stop`, `SessionEnd` (all listed) | read: CH, XH |
| Command form | exec form when `args` is set: no shell; on Windows `command` must be a real executable | one command string; `commandWindows` is a Windows-only override | read: CH, XH |
| Shell of a string command | `sh -c` on macOS and Linux; Git Bash on Windows, else PowerShell | not named by the page | read: CH, XH |
| Timeout | seconds; all `SessionEnd` hooks share a 1.5 s budget | seconds, default 600; `SessionEnd` defaults to 1 s and allows at most 3 s | read: CH, XH |
| When `SessionStart` delays the person | the first prompt is sent once the synchronous `SessionStart` hooks end | it fires when the first prompt is sent, not at the launch | read: CH, A194 |
| Edits while a session runs | "Direct edits to hooks in settings files are normally picked up automatically by the file watcher" | not stated | read: CH |
| A switch that turns hooks off | `"disableAllHooks": true` | not read | read: CH |

The payloads of the current releases were not captured. The members `soyeht __session-hook` reads
are those of A194.

## 2. The same handler in the user-level file and given per launch

| Fact | Mark |
| --- | --- |
| Claude Code: "If you define the same handler in more than one settings file, it runs once." The page text read does not say whether `--settings` counts as such a file, nor whether two handlers are the same when `command` matches and `args` differ. | read: CH |
| Codex: "Matching hooks from multiple files all run", and two files with the same command "can run it twice". | read: XH |
| Codex: a `-c hooks.<Event>` override adds to the hooks of `config.toml` and of `hooks.json` (three different handlers all fired on 0.169.0). Identical commands were not tried. | read: A194 |
| Claude Code's per-launch settings carry **two** handlers on the same events with the same `command` and different `args`: the experiment's (`__experiment-hook` and a capability of that one launch) and `__session-hook` (`terminal_harness/launch.rs`, `agents/hooks.rs`). | read: code |

## 3 and 4. Time of a hook event, and a command that is not there

| Fact | Mark |
| --- | --- |
| Claude Code: a hook that fails to start is a non-blocking error and the action goes on. `statusMessage` sets the spinner text shown while a hook runs. | read: CH |
| Codex: a `SessionEnd` command that times out or fails is reported as a hook failure. The page does not say what a missing executable shows at the other events. | read: XH |

No time was measured.

## 5. The message server added with the program's own command

| Point | Claude Code | Codex | Mark |
| --- | --- | --- | --- |
| Where user scope is kept | `~/.claude.json` | `[mcp_servers.<name>]` in `config.toml` | read: CM, XM |
| Add | `claude mcp add --scope user <name> -- <command>`; `--env KEY=value` | `codex mcp add <name> --env K=V -- <command>` | read: CM, XM |
| Remove | `claude mcp remove <name> --scope <scope>` | the page does not document it | read: CM, XM |
| Environment a stdio server gets | the whole environment of the harness | an allowlist; `env_vars = ["SOYEHT_PANE_BINDING"]` passes the pane's binding | read: SP |
| Can the add command write `env_vars` | not needed | the page shows `--env` only and gives no complete option list | read: XM |
| Server started outside any Soyeht pane | `soyeht-mcp` with no pane option and no binding answers the handshake with no tools and says why | same program | read: code (`soyeht-mcp/src/main.rs`, `run_terminal`) |

## 6. A user-level server with the name the engine uses in an agent pane

The engine passes one server in `session/new`, named `soyeht-workspace`, running the `soyeht-mcp`
next to it with the pane in its arguments and `SOYEHT_MCP_BINDING` in its environment
(`agents/mcp.rs`). The comment on the name says it is one that no user-level configuration shares.

| Fact | Mark |
| --- | --- |
| Codex adapter: a server of the request whose name the Codex configuration already defines is **left out** (`existingNames`, line 1184), so the user-level entry is the one that runs. Only `DISABLE_MCP_CONFIG_FILTERING=true` turns this off (line 1669), and the engine does not set it. | read: XA |
| Claude adapter: the request's servers are handed to the agent SDK over those of `_meta`, with `settingSources` `user`, `project`, `local` (lines 12214 and 12246). Which of the SDK's server and a user-scope server of the same name the program then uses is not stated: CM ranks local, project, user and plugin, not servers passed by a caller. | read: CA, CM |
| Both adapters load the person's user-level configuration, so user-level hooks and servers also reach agent panes. | read: CA, XA |
| An agent pane's process gets no `SOYEHT_PANE_BINDING`: the supervisor clears the environment and accepts the variable for a terminal only (`soyeht-ptyd/src/process.rs`). | read: code |

## 7. Codex's review of a hook

| Fact | Mark |
| --- | --- |
| A hook that is not managed does not run until the person trusts it, and "Codex records trust against the hook's current hash": a changed hook is skipped until it is trusted again. `/hooks` manages this. | read: XH |
| The first prompt after new hooks shows "Hooks need review"; Codex keeps the answer and later launches do not ask. | read: A194 |
| Where the trust is recorded, what the hash covers (the line only, its place in the file, or the program the path names) | not stated by XH |

## 8. The served harness's plugin

| Fact | Mark |
| --- | --- |
| Global plugins are discovered under `~/.config/opencode/plugins/`; single `.ts` and `.js` files and plugin package folders are loaded. | read: OP |
| A plugin has a server part, which runs in the OpenCode server, and a TUI part (`./tui`), which runs in the terminal UI. The discovery example for a TUI part is a folder, `plugins/status/tui.ts`, not a single file. | read: OP |
| Server part: `ctx.event.subscribe` and `ctx.session.prompt(input)`. The page read names no idle event. | read: OP |
| TUI part: `data.on` and `data.listen` for server events (examples `permission.asked`, `session.execution.succeeded`) and a client of the connected server. The page describes no way to submit a prompt and says nothing of environment variables. | read: OP |
| The server does not see the pane's variable: in the default mode it is one background service for all terminals. | read: SP |

## 9 and 10. Rewrites while running, and what each program accepts

| Fact | Mark |
| --- | --- |
| Claude Code writes `~/.claude/settings.json` itself (the theme, `/model`, most of `/config`) and reloads it when it changes. "Yes, and don't ask again" writes the project's `settings.local.json`, not the user file. | read: CS |
| Claude Code settings are strict JSON: a `//` comment or a trailing comma makes the file a "Settings Error" at the next start, with a dialog; a `-p` run skips the file, hooks included. A byte order mark is not mentioned. | read: CS |
| OpenCode's configuration accepts JSON and JSONC (comments, trailing commas). Soyeht edits none of it. | read: OP |
| `jsonc-parser` 0.34.2: its CST "keeps every comment and every piece of whitespace"; byte ranges (`Ranged::range`) are documented on its AST types. | read: docs.rs |

The key order and formatting of a rewrite, and what Codex accepts or rewrites, were not observed.

## What this changes in the design

Each point states the design and then what reading says of it. "Confirmed" here means confirmed by a
document or by code, not by a run.

1. **Design: a connected harness gets no hooks per launch, only the session id, so there is one
   source of hooks.** Contradicted as worded: Claude Code's per-launch settings also carry the
   experiment's handler, which holds a capability of that launch and cannot be a line of a user
   file. Only the `__session-hook` handlers can leave the launch. Whether the user-level handler and
   the experiment's (same `command`, other `args`) both run is owed, and matters.
2. **Design: the user-level server has the same name as the one in an agent pane
   (`soyeht-workspace`).** Contradicted: the Codex adapter would drop the engine's server in favour
   of the person's entry, so every Codex agent pane would lose its tools. The user-level entry needs
   another name.
3. **Design: the hooks and the server only matter in terminal panes.** Incomplete: both also load
   in agent panes through the adapters. The hook must end quietly there (it would: no binding), and
   the user-level server would show each agent a second, empty Soyeht server whose instructions say
   it is outside a pane.
4. **Design: outside a pane the hook command exits at once.** Consistent with the code, which today
   resolves the profile and opens its log before it looks for the binding. Gap: every process of a
   pane inherits the binding, so a second harness run by the first one's shell tool would run the
   user-level hooks and report its own session as the pane's. Today's per-launch hooks never reach
   it. The engine needs a rule, for example to take a report only from the pane's foreground harness.
5. **Design: honour `CLAUDE_CONFIG_DIR` and `CODEX_HOME`.** Gap: a pane runs the person's login
   shell from a cleared environment, so a variable their shell profile sets is not in the engine's
   environment. The engine would write the default file while the harness reads another.
6. **Design: the server is added as `<absolute soyeht-mcp>` with no argument.** Gap (code): with no
   `--data-dir` the program resolves the profile by itself, unlike the hook line, which names the
   data directory. With two profiles installed the entry can reach the wrong engine.
7. **Design: the hook timeout is 5 s and the session-end hook tells the engine at once.**
   Contradicted for that event: it has 1.5 s in Claude Code and 1 s by default, 3 s at most, in
   Codex.
8. **Design: when the app is gone, the hook line ends quietly, with a shell existence guard or
   whatever the program does with a missing executable.** Claude Code's exec form has no shell, so
   no guard can go in it; a guard means the shell form, with its quoting per system. What the person
   sees for a missing executable is owed. Decide it before the first release, because Codex asks
   again whenever the line changes.
9. **Design: a Codex hook line never changes between versions, so the person is asked once.**
   Consistent: trust is kept against a hash of the hook. What the hash covers is owed.
10. **Design: the text splice refuses a file that does not parse.** Consistent for Claude Code,
    which refuses comments and trailing commas itself. A tolerant JSONC parser accepts them, so the
    refusal must be judged strictly. The candidate parser's byte ranges are documented for its AST,
    not for its CST.
11. **Design: the harness may rewrite its file while running.** Confirmed for Claude Code, which
    also picks up our edit while it runs, so connecting and disconnecting reach running sessions.
12. **Design: one plugin file of Soyeht's own for the served harness, idle event and prompt from
    the plugin.** A single file can hold the server part only; a TUI part is a plugin folder. No
    idle event is named by the pages read. Whether the TUI part sees the pane's variable stays open,
    and it decides this harness.
13. **Design: `claude mcp remove` undoes the server.** Confirmed, and it takes `--scope`.
14. **Design: a Codex layer with both `hooks.json` and `[hooks]` warns.** Confirmed.

## Owed

All of these need the programs run; none has an answer here.

- Claude Code and Codex: each hook event firing from a hand-written user-level file, with one payload
  each; the count of runs with the same handler also given per launch (identical, and same `command`
  with other `args`); the median time of one event over 20 and what the screen shows; the screen and
  behaviour with a missing executable; the files before and after `mcp add` and `mcp remove`;
  `codex mcp add --help` for `env_vars`; which server an adapter session uses with a same-named
  user-level server (both adapters); the review flow, where trust is kept, one changed character, the
  binary replaced under the same path, a hook added above ours; rewrites watched with inotify,
  including whether an edit made from outside survives the program's next write; comments, trailing
  commas and a byte order mark in each settings file.
- OpenCode: the plugin folder run for real, the TUI part's environment, the idle event, the prompt
  submission, and what it rewrites and accepts.
- Windows: which shell runs a string hook in each program, `commandWindows`, and the hook times.
- **Not run, sign-in needed:** Cursor Agent and Antigravity. Their rows were not read again either.

## How to run the owed rows

Not tried. The Linux build host is NixOS, so prebuilt release binaries may need a
filesystem-hierarchy shell (`buildFHSEnv`, as `scripts/linux-gate.nix` builds one). Run each program
in a user, mount and network namespace that has an empty filesystem over the real home and only the
loopback interface, with `HOME`, `CODEX_HOME`, `CLAUDE_CONFIG_DIR` and the `XDG_*` folders in a
scratch directory, a dummy key and a stand-in model server on the loopback address that asks for one
tool call. A listing of the real user's harness folders before and after shows that none changed.
