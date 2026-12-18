# ADR 0192: The Antigravity command line is a built-in harness that starts as `agy acp`

- Status: accepted. Extends ADR 0143 (built-in harnesses, and which are listed) and ADR 0066 (the
  catalogue and its sign-in boundary).
- Date: 2026-12-15

## Context

Google's command-line agent, `agy` (Antigravity CLI), replaces the Gemini command line for the people
who use Google's models. Since version 1.5.0 it has a built-in ACP v1 server on standard input and
output: `agy acp`. The pinned registry snapshot knew it only as `registry.antigravity-acp`, a binary
distribution named `agy_acp_server.par` that no machine has on its `PATH`, hidden as `experimental`.
The Gemini entry (`registry.gemini`) runs the Gemini command line through `npx`, is hidden as
`experimental` too, and downloads an unchecked package at its first start.

What `agy acp` does, read from agy 1.5.31 (`agy acp --help`, `initialize` and `session/new` with the
`initialize` request every harness receives, no account signed in):

- `initialize` answers protocol version 1, `loadSession`, the `resume`, `close`, `load`, `list`,
  `additionalDirectories` and `fork` session capabilities, and four `authMethods`: `oauth-personal`
  ("Continue with Google", an `agent` method that opens a browser on the machine that runs agy),
  `gemini-api-key`, `agent-platform`, and `terminal-login` (`type: terminal`, `args: ["--login"]`),
  which agy offers only to a client that declares `clientCapabilities.auth.terminal`, as the engine does.
- `session/new` without credentials answers `-32000 Authentication required`, which is what puts a pane
  in the sign-in state (contract 04, section 7).
- `agy acp --login` prints a sign-in link, reads the authorization code from the terminal and exits.
  `agy --login` is not a flag of the top-level command (`flags provided but not defined: -login`), so
  the method's `["--login"]` is meant to follow `agy acp`.

## Decision

- **The entry is the person's own program.** `registry.antigravity-acp` is `agy` with the arguments
  `acp`, named "Antigravity", with no package to download (ADR 0143's runners do not apply). An
  installed `agy` is found like `cursor-agent` and `opencode`: on the launch `PATH`, plus the folders
  `userDirectories` lists for the official installers (`~/.local/bin`, `AppData/Local/agy/bin`). It
  is `supported`, so `harness.list` offers it, and it joins the four checked harnesses in
  `x-readiness`, whose install commands are the official installer lines, so the checklist and the
  empty picker suggest it. The terminal harness table (ADR 0165) names it "Antigravity".
- **The snapshot entry is edited, not added.** The snapshot is a reviewed copy of the public registry
  that nothing refreshes at run time; its other native entries (`cursor`, `opencode`) are already the
  program and its arguments, not the registry's distribution record. This entry is changed the same
  way and keeps its upstream id. A move to a newer upstream registry must keep this entry's command,
  arguments, name, version and `terminalAuthPrefix`; a test pins them.
- **A terminal sign-in method may need the command's own subcommand.** Until now a terminal method's
  `args` followed the command and the pinned package of a runner (`npx --yes <package> <args>`). `agy`
  offers `["--login"]` and needs `agy acp --login`. A snapshot entry may carry `terminalAuthPrefix`,
  the arguments that go between the command (and package) and the method's `args`; the entry of
  `agy` has `["acp"]`. No other entry has one, so no other sign-in terminal changes. The engine still
  builds the line from the catalogue's entry and never from the process the agent sent.
- **No version probe.** An `agy` older than 1.5.0 has no `acp` subcommand: its process exits at once and
  the pane says the agent could not start (`launch_failed`, the same as any program that does not
  start). Listing runs no command (contract 12, section 2), so the minimum version is documented, not
  checked.
- **Gemini CLI is not featured.** `registry.gemini` stays an ordinary registry entry for a person who
  already has it: `experimental`, so no picker offers it for a new pane, with its acknowledged package
  download unchanged; a pane bound to it keeps working. Nothing in the contracts, the vectors or the
  checklist names it as a suggestion. The place the harness picker vector used it as the example of a
  harness that needs sign-in shows Antigravity, which is that state in practice. Hidden is not removed
  (ADR 0143), and making it listed again is changing its marker after it is checked.
- **What was and was not checked.** Detection, launch, `initialize`, the sign-in methods and the
  stop at sign-in were run on a real `agy` (Ubuntu, aarch64, no account). The signed-in acceptance
  (`scripts/e2e_real_harnesses.py --harness antigravity`: reply, selectors, stop, restart, messaging,
  switch) needs an account and was not run; the script skips a harness that is not signed in and says
  so. Until it has run, Antigravity is listed on that basis and the report of the run is the
  evidence to add.

## The mark and the usage ring

- **The mark.** Every harness shows a glyph in the picker, the tab and the rail, and the rule that picks it
  is `usageHarnesses` (ADR 0141): the provider whose text the harness id holds. So Antigravity is a
  `UsageProvider` (`antigravity`, named "Antigravity" in `usageProviderNames`, harness text
  `antigravity`, a case in `harnessProviders` of `contracts/vectors/usage.json`), and its glyph is
  `antigravity.svg` of Lobe Icons 1.95.0 (MIT), the package the other four come from, rendered as the
  same 192-pixel black-on-transparent template image in `ProviderIcons.xcassets` (the Mac, the iPhone,
  the iPad, the Windows and Linux app, which embeds that file, and Android, which copies it). The
  notice of the icons names it.
- **A mark is not a meter.** The provider has no source: the planner does not list it, its chain is
  empty, and the store refuses a reading for it, so no ring is drawn and nothing is read or sent. Gemini
  has neither a mark nor a meter.
- **What a meter would need.** A source in `soyeht-usage/src/sources/`, shaped like `codex/` (read the
  credential the program keeps, send it read-only to that provider's own endpoint, never store or log
  it), the provider in the planner's list and the source names in the store's check, a fake host for the
  tests and a privacy-doc line. Nothing in the ACP session carries a limit: `initialize` announces
  `_meta.antigravity.turnUsage` and `tier` (usage of one turn and the account's tier), and the command
  line's own `/usage` ("model credit consumption and quota limits") is a command of its terminal
  interface, not a protocol method.
- **Still unknown**, because it needs a signed-in account: where the credential is
  (agy 1.5.31 logs that it tries the system keyring and falls back to a file; the file's
  place was not read), the quota endpoint and its answer (the program takes
  `--cloud_code_endpoint`, default the Cloud Code service, and signs in with the `cloud-platform`
  scope), and whether the credential may be read by another program. That is a measurement on a real
  account, as ADR 0077 did for the other providers, before any code.

## Consequences

- Five harnesses are supported; the tests that said four say five, and the readiness table, the
  supported entries and the terminal harness table are held equal by tests.
- A change to `agy`'s own sign-in arguments surfaces as a failed sign-in terminal, which stays open
  with its output for review (contract 04, section 7).
