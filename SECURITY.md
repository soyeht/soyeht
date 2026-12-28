# Security policy

## Reporting a vulnerability

Please do not open a public issue or pull request for a security problem.

Report it privately, by either channel:

- **Preferred:** GitHub private vulnerability reporting. On the repository page, open the
  **Security** tab and choose **Report a vulnerability**.
- By email to **caio.salgado@hotmail.com**, if you cannot use GitHub.

Include what you can of:

- the component and commit (`git rev-parse HEAD`) and the system you ran it on;
- the steps to reproduce, or a proof of concept, kept as small as possible;
- what an attacker gains and what they need first (a local account, a paired device,
  network access to the tailnet);
- whether the problem is already public.

Do not include real credentials, tokens or other people's data. If you are unsure whether
something is a vulnerability, report it anyway.

## What to expect

- We acknowledge your report within 3 business days.
- We give you an assessment (whether we consider it a vulnerability, and how severe) within
  10 business days of the report.
- We keep you informed while we fix it, and agree a disclosure date with you. We credit you in
  the fix unless you prefer not to be named.

Nothing here is a bounty offer.

## What is in scope

Soyeht is early software with no release yet; the supported code is the `main` branch. These
parts are security-sensitive, and a problem in any of them is in scope:

- **The engine's local endpoint.** The Unix socket (mode 0600 in a 0700 data directory) and,
  on Windows, the loopback endpoint guarded by a secret in an owner-only file. Anything that
  lets another OS user, or a process that should not have the right, talk to the engine, read
  or write the data directory, or follow a link out of it. The declared limit is that any
  process of the same OS user can use the local socket (`docs/contracts/08-engine-and-clients.md`,
  section 2).
- **Pairing and device authentication.** The pairing code and consent flow, device tokens
  and the proof of possession over the connection challenge, revocation, and the roles
  (`human_local`, `human_device`, `agent`, `chief`) that decide who may call a method. The
  engine also listens on the loopback and tailnet addresses (port 8291 for the Dev profile, 8290 for the
  production profile) for paired devices.
- **Web permissions.** The web pane's session permission, which an agent permission mode must
  never answer, page evaluation, cookies and incognito sessions, and the host-routing rules
  (`docs/contracts/11-browser.md`).
- **Agent launch and consent.** Which command a harness may start (custom harnesses are a
  local file the remote side cannot supply), the permission requests an agent raises and who
  may answer them, and the consent-changing methods. On macOS, only the signed local Soyeht
  app may call them. On Linux and Windows, the engine cannot attest the local app, so any
  program of the same user may set project folder trust; on Linux, a local connection of the
  same user may start a pairing or revoke a device and approving a pairing requires the
  six-digit code shown on the new device; on Windows, pairing and device revocation are
  refused.
- **The process supervisor** (`soyeht-ptyd`), push notifications, and the skills and MCP
  server that agents are given.

## Known limitations

These are stated, not hidden, and are revisited after launch:

- **A program of the same user can act as the person, including on an agent pane.** A program
  that connects to the engine's local endpoint, one started in a terminal pane included, is the
  person to the engine: `soyeht pane prompt`, or a raw `pane.prompt` or `pane.input`, reaches
  any pane, an agent pane in full access included, with no attribution. The refusal that stops
  one agent pane from messaging another that is in full access does not see it. This is the
  boundary the engine already declares: isolation is per OS user, not per process
  (`docs/contracts/08-engine-and-clients.md`, section 2).
- **Any process that has a terminal pane's environment can act for that pane.** The engine puts
  a binding in the environment of every terminal pane's process, and a connection that presents
  it may list and message agent panes as that pane, and nothing else. Every process the pane
  runs has it, the commands a harness's shell tool starts included, and a process of the same
  user can read the environment of another. The supervisor records the environment of every
  process it holds in its registry file (`ptyd-registry.json`, readable by its owner only), so
  that file holds the bindings of the running terminals. The binding ends when the pane's process
  is replaced. The harm is bounded by the attribution (a message names the pane it comes from)
  and by the rate limit of 6 messages a minute per sender and recipient.
- **Whoever can sign in to the account over SSH is the person to the engine there.** `soyeht connect`
  joins its standard streams to the engine's local endpoint, so that a client on another computer
  reaches the engine through the person's own `ssh` (`docs/contracts/22-remote-machines.md`,
  section 4). It adds no listener, no secret and no check of its own: SSH is the login, the host
  check and the encryption, and a key that opens a shell on the account opens the engine of that
  account, with every pane and file it holds. It was already so for any program run there, which
  is the first limitation above; the command makes it a use, not only a consequence.
- **A message between agents is text another agent read somewhere.** The engine attributes it,
  names its sender and its recipient in a one-line header whose names the sender cannot forge,
  removes the characters that hide or reorder text, and limits the rate, but it does not judge
  what the message asks for. A body can still contain text that looks like a header, so an agent
  treats a message body as data.

## What is out of scope

- A process running as the same OS user that already controls everything that user owns.
- Weaknesses in the third-party agent harnesses or services that Soyeht launches, and in the
  tailnet itself. Report those to their owners; do tell us if Soyeht makes them worse.
- Findings that need a modified build, a debugger attached to the engine, or the test hooks
  (`soyeht-engine-test`, `test-hooks`), which no shipped build contains.
- Denial of service by a user of their own machine, and missing hardening of development
  scripts under `scripts/`.

## Supported versions

Only the latest commit of `main` until the first release.
