# Agent session acceptances

Build the Rust workspace, then run `uv run python scripts/e2e_agents.py --report
.cache/e2e-agents.json`. The full tier of the gate (`check_all.sh --tier full`, which runs
on main after the merge, ADR 0089) runs this suite after the six shell acceptances; the
fast tier before a merge runs it too when the change reaches the engine's programs (ADR 0092,
amendment). Hosted CI runs the fast tier only (`.github/workflows/check-all.yml`).

The suite copies the four built executables into one directory per checkout
under `~/Library/Caches/soyeht-e2e/`, replacing a file only when the build
changed it, and loads uniquely named engine and supervisor jobs into launchd (plain
child processes where launchd is missing) with a disposable data directory and an empty
`HOME` of the run. The engine reads the subscription usage of the home's person when it
starts (credential files, the keychain and, on macOS, the browsers' cookies), so with the
person's own home it would read their accounts, and macOS privacy would see it ask for other
apps' data. It never uses an installed profile or an authenticated provider; only the
real-harness checks below keep the person's home. Its only peer is the deterministic native test process.
Cleanup closes the supervised processes and removes the jobs and data
directory, including after a failed assertion.

macOS privacy (TCC) remembers every executable path that asks for a protected
resource, so a fresh copy per run, or a copy inside a checkout under Documents,
would add a record each run. The local gate therefore runs
`scripts/tcc_guard.py` around the acceptances: it fails if the user's TCC
database gains or changes a record for those executables, or if the log shows
a privacy prompt or record for them. It only reads, and skips a source it
cannot read (for example without Full Disk Access) with a message.

The ten results cover streamed updates to two protocol clients and paginated
history; first-response permission handling and expiry; healthy cancellation;
a permission created while the engine is absent; confirmed configuration and
native rejection; a full-access mode versus interactive forms; durable queue and draft
priority; supervisor replacement with and without native load; capability cache
invalidation; and sign-in through a separate terminal.

The streaming clients use separate local connections. Swift connection tests
cover device authentication and WebSocket transport; actual Mac/iPhone rendering
and the real-adapter procedure are separate checks. Passing this suite alone
does not establish device UI or real-provider behavior.

An authenticated, opt-in compatibility check uses the official Claude and Codex
ACP adapters, at the versions the engine's registry snapshot pins, in disposable
profiles:

```sh
SOYEHT_REAL_ACP=1 uv run python scripts/e2e_real_acp.py \
  --report .cache/e2e-real-acp.json
```

This command downloads each pinned adapter into a temporary directory. For each
harness it records the permission modes the adapter announces, switches to the
first (most restrictive) one from a second engine client, requires a real
permission request for a harmless shell command and answers it, runs the same
command in the adapter's full-access mode without a request, changes and
restores the advertised model, and kills only the disposable engine while a
real turn is active. A harness that asks for sign-in is reported as skipped,
not failed; `--harness claude` or `--harness codex` selects one, and
`--model codex=MODEL` starts a harness on another announced model when the
account cannot use the configured one. The shell command writes outside the
workspace and temporary directories, because Codex's "Ask for approval" preset
writes inside them without asking. The adapters start their CLIs without the
person's own extensions: Claude Code with `--strict-mcp-config` and project
settings that disable hooks and user plugins, Codex with every configured MCP
server and the apps, browser, computer-use, hooks and plugins features turned
off. Those extensions often run from other apps' bundles or protected folders,
and under the disposable supervisor they would trigger privacy prompts that
name it. Only the engine's own MCP server remains. It removes its
services, files and adapter installations afterward. The command never runs in the
normal merge gate unless `SOYEHT_REAL_ACP=1` is explicitly present. It does not
replace the physical iPhone procedure.

`--skills` runs only the Soyeht skills check (ADR 0075) with Codex:

```sh
SOYEHT_REAL_ACP=1 uv run python scripts/e2e_real_acp.py --skills \
  --report .cache/e2e-real-skills.json
```

Codex runs with a disposable `CODEX_HOME` that holds only a copy of the
person's `auth.json`, so nothing is written to `~/.codex`.

1. The first pane must list the starter `$create-skill` from the Soyeht skills
   home.
2. The first pane is asked to create a skill with that guide, including its
   zero-context subagent test.
3. The new skill must appear valid in `skills.list`.
4. A second pane must list it as `$name` and follow it when asked for the task
   alone.

The report records the skill's description, how many subagent rows the first
pane showed, and both panes' replies.

A second opt-in check proves agent-to-agent messaging between real panes:

```sh
SOYEHT_REAL_ACP=1 uv run python scripts/e2e_real_agent_messaging.py \
  --report .cache/e2e-real-agent-messaging.json
```

It opens a Claude Code pane and a Codex pane from the pinned registry adapters,
installed and started the same way as above, in the disposable service
environment (not the login shell's `PATH`, which may list protected folders). Claude finds Codex
with `list_agents` and pings it with `message_agent`; Codex replies the same way.
Each side must receive the other's message as a separate turn attributed by name.
It then holds a draft in the Codex pane, has Claude send again, proves the message
waits, sends the draft and requires the typed text first, intact, and the agent
message after it on its own. `--pair SENDER RECIPIENT` chooses other harnesses and
`--model codex=MODEL` selects a model the account accepts through the pinned
adapter. A harness that is not signed in fails the run with its name.

A third check is the rig of messages to a harness in a terminal pane. It spends no
account: real, pinned harness programs run in terminal panes with an empty scratch home and a
stand-in model server on the loopback address, which answers each prompt as the acceptance says.

```sh
SOYEHT_TERMINAL_RIG=1 uv run python scripts/e2e_real_terminal_messaging.py \
  --install --require stand-in --require-loopback --report .cache/e2e-terminal-messaging.json
```

The gate runs it as `e2e:terminal-messaging` in the full tier on the Linux gate host, where
`scripts/remote_gate.sh` sets the variable. Elsewhere the step is skipped with the reason in the
log: on macOS always, because nothing there limits the programs to the loopback address.

`claude`, `codex` and `opencode` run; `cursor` and `antigravity` need a login and are listed as
skipped with that reason. `--install` fetches the missing pinned releases and checks their digests
(`scripts/e2e_terminal_harnesses.py`). The run itself has no network beyond the loopback address
(`loopbackOnly` in the report; `--require-loopback` fails where that is not so) and keeps only the
environment a pane may see. `/proc/<pid>/environ` of the rig's own process and of its parents still
shows the environment they started with, so do not start it with a secret there.
`--require stand-in` fails when a harness that needs no login did not run, `--require all` when any
did not. The acceptances are the functions of
`ACCEPTANCES`, run in order on one set of panes: a new one is a function of the `Rig` added there.
The last one sends messages from another pane while each harness is at work: they are stored in
order and over an engine restart, and, until the engine types them (contract 29), none reaches the
terminal, the conversation or the model.

The same opt-in check for every system is `scripts/e2e_real_harnesses.py`. It covers the
five supported harnesses: the two pinned registry adapters (`claude`, `codex`) and the three
native ACP commands of the built-in registry (`cursor` is `cursor-agent acp`, `opencode` is
`opencode acp`, `antigravity` is `agy acp`), each launched by the engine from its registry id as the app launches it
(the engine finds the command through the login shell's `PATH`, which the script leaves to
the person's own shell configuration). Per harness it proves a streamed reply, a change and
a restore of each model, effort and permission selector the harness exposes without
replacing the session, a turn stopped with `pane.cancel` followed by an answer, and a turn
that survives an engine kill. Across harnesses it proves a ring of messages (every harness
messages the next through the Soyeht MCP tools and is answered), one pane switched through
every harness and back (it answers on each side and the transcript shows each handover), and
the engine kill with every pane mid-turn. The report lists each harness as `passed`,
`failed` (with the step) or `skipped` (with the reason): a CLI that is not on the `PATH`,
a harness that asks for sign-in (the script never signs in), or a provider that ends the
first turn with an error (an expired plan, no balance) are skipped, never passed, and a run
where nothing ran fails. `--harness` selects some of the five, `--model HARNESS=MODEL`
starts one on a model its account accepts, and `--confirm-sign-in cursor` presses the
pane's protocol sign-in for a harness that asks every process to confirm the CLI's existing
login (ADR 0098); the engine remembers that choice for the harness, so the pane the switch
starts on and the switch itself need no second press (ADR 0100). It runs on macOS,
Linux and Windows; see "Agents messaging each other" in `platforms.md`.

Permission expiry is accelerated by changing only the pending test request's
timestamp while the disposable engine is stopped. No shorter production timeout
or clock override is added. For the engine-outage case, only its uniquely named
job is briefly disabled, killed and removed; the override is re-enabled before
the replacement job is loaded. The supervisor ledger proves that a native
permission exists before the engine returns, and the database proves the engine
had not already received it.

Native load replaces its bounded history after confirmation. The regression
compares the ordered user and assistant messages before and after supervisor
loss, including a cancelled turn with no response text. An empty native replay
chunk must preserve the role boundary without adding an empty visible message.

## Moving a session between machines

`scripts/e2e_move.py` (gate step `e2e:move`) runs two disposable services on one host, one for each
computer, with a bare repository as their `origin` and a clone of it for each, and the scripted
adapter as the harness. The script is the carrier: it speaks the wire of contract 26 to both engines,
and the engines never see each other. It starts the test engine (`soyeht-engine-test`), whose hooks
(ADR 0091) shorten the lease and delay the commit and the packing; no marker lives in the product.

Run it after building the workspace and the test engine:

```sh
uv run python scripts/e2e_move.py --report .cache/e2e-move.json
```

Each case holds a rule that must hold in every case: the source's files are byte for byte what they
were, the source's agent process is gone while the move is open, the source ends `committed` or
`released`, and the engine logs no contract mismatch. The cases are listed in the script and in
section 11 of the contract. Like the other suites, it runs under `tcc_guard.py` and uses an empty
`HOME`, so it never reads the person's accounts.
