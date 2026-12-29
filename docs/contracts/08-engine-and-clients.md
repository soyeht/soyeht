# Contract 08 · Engine communication with clients

Status: v2 CLEARED FOR SLICE 1 by aria's review on 2026-09-10 (“slice 1 cleared”);
the rest of v1 remains open to adjustments. Rewritten after aria's review
(internal contract review, findings R01, R02, R05, R06, R10, R11, R14, R18, R19,
R20 applied here). Clients: new Swift app (Mac and iPhone), Rust desktop app (GPUI, Linux
and Windows), CLI and agents' MCP server.

## 1. Unchanging rules
1. **One contract** for every client. The iPhone is the same client with a
   different screen. CLI and MCP server are clients too.
2. **Clients never calculate state.** Request the snapshot, receive events, render.
3. **Complete JSON-RPC 2.0 envelope** (R19): request `{jsonrpc, id, method,
   params}`, response `{jsonrpc, id, result}` or `{jsonrpc, id, error}`,
   event = notification `{jsonrpc, method, params}` without `id`. The event
   sequence number goes INSIDE `params.eventId`. Errors have numeric `code`
   (range -32000..-32099 for ours) and `data.kind` with a stable name.
4. **Every frame on the local socket has a common header** (R06):
   `[type u8][size u32][body]`. Type 1 = JSON (UTF-8), type 2 = terminal
   bytes (§6), type 3 = attachment (§8). Size covers only the body.
   **All binary integers in this contract are big-endian**, in header and body.
   On WebSocket: text frame = JSON; binary frame = types 2 and 3, with the same
   5-byte header inside the frame. Limits: type 1 body ≤ 1 MiB (except
   `state.snapshot`, ≤ 16 MiB); type 2 body = 16-byte subheader + up to 64 KiB
   terminal bytes; type 3 body ≤ 256 KiB + subheader.
5. **Types**: IDs are strings; 64-bit integers (offsets, sizes) travel as decimal
   strings; enums are closed strings, except the ones listed in `x-openEnums` (ADR 0161), whose
   values the engine may add: a client keeps a value it does not know and shows it as a generic
   state. Readers ignore unknown fields (allowing version N+1 to speak with N).
6. **Protocol version is an integer, and the engine serves a range** (ADR 0161). The contract
   names `min` and `current` (`x-protocolVersion`). The client sends in `hello` the highest
   version it speaks; the engine welcomes it at the lower of that and its own `current`
   (`welcome.protocolVersion`), or closes with
   `protocol_version_unsupported` when the client is below `min`. A client accepts a welcome
   inside its own range. From the first release the contract only grows: new methods, events,
   optional fields and error codes; nothing is removed, renamed, retyped or made required, and
   a break raises `min` with a written `minReason`.
7. **One schema per method and event** (`contracts/protocol.json` in the
   repository, single source; generated Rust, Swift and TypeScript types;
   CI fails if code diverges). This contract describes; the schema defines.
   Minimum slice 1 schema: IDs for all targets (`workspaceId`, `paneId`,
   `streamId`, `deviceId`, `requestId`, `promptId`) and the `result` type
   of every method; round-trip test vectors for each message and binary header.
8. **English error text with stable codes**; translation belongs to the app.

## 2. Transport, authentication and roles (R10, R11)
| Client | Path | Identity proof |
|---|---|---|
| Mac (Swift), Linux/Windows (Rust desktop), CLI | Unix socket at `<data>/engine.sock`; directory 0700, socket 0600; on Windows, the loopback endpoint described in §2.5 | same OS user + `hello` |
| MCP server (one per agent pane) | same local socket | `hello` with `binding` issued by the engine when creating the pane (short secret + paneId); without a valid `binding`, becomes a “local human” client without a role |
| A program in a terminal pane (`soyeht-mcp` for the harness the person runs there, `soyeht message`) | same local socket | `hello` with the `binding` in the `SOYEHT_PANE_BINDING` variable of the pane's environment (ADR 0165). It is `PANE.TAG`: the pane's id and a keyed hash, made with a key of this engine, of the pane's id, the instance key of its process and its generation. The engine derives it and puts none in its database; the supervisor records the environment of every process it holds, so the bindings of the running terminals are also in its registry file (owner only), and the engine adds the variable only to a start sent to a supervisor that lists the `pane-binding` feature in its welcome. It is granted `Role.agent` for `agent.list` and `agent.message` only, as that pane, and every other method is `forbidden_role`; it ends with the process, because a restart, a recovery or a harness switch gives the pane another instance key and generation, so a `hello` that presents it is `unauthorized`, and so is the next request of a connection that holds it |
| iPhone | plaintext WebSocket on the Soyeht port at Tailscale addresses (contract 06); a handshake with an `Origin` header (a web page) is refused with 403 (ADR 0129) | `deviceToken` issued during pairing (§2.2) |

A client on another computer reaches the engine by one of two routes of contract 22: through
`soyeht connect`, which the person's `ssh` runs on the engine's machine and which connects to the
local socket as its own account (the first row above), or as a paired device (the last row), which a
computer may be as well as a phone (ADR 0180).

Declared limit: arbitrary processes belonging to the same user can open the
local socket; isolation is per OS user, not per process.

Any process that has a terminal pane's environment can act for the pane, which is every process the
pane runs, the commands a harness's shell tool starts included, and a process of the same user that
reads the environment of another (`ps eww`, `/proc/PID/environ`). The limit is the sender's: the
message names the pane it claims to come from, and the 6 a minute per sender and recipient applies.

Known limitation (ADR 0165): a program of the same user, including one started in a terminal
pane, connects as the person. `soyeht pane prompt`, or a raw `pane.prompt` or `pane.input`,
reaches any pane, an agent pane in full access included, with no attribution, and the refusal
of `agent.message` into a pane in full access (contract 04 R17) does not see it. It is listed
in `SECURITY.md` and is revisited after launch.

**2.1 Handshake (one request, one response).**
1. On accepting a connection, the engine sends `auth.challenge
   {nonce (32 random bytes, base64, unique per connection), engineId}`
   before any other message.
2. The client sends `hello {client, clientVersion, protocolVersion,
   deviceToken?, proof?, clientNonce?, binding?}`. For iPhone,
   `clientNonce` is 32 random bytes of the device's own and
   `proof = Ed25519(device private key, bytes = "soyeht-hello-v2"
   || nonce || clientNonce || engineId || deviceToken)`. Local clients send no
   `proof` (identity is the OS user); MCP sends `binding`. A device that sends
   no `clientNonce` is answered `protocol_version_unsupported`, with the reason
   in the message, because it could not check the engine's answer.
3. The engine responds ONCE: `welcome {engineVersion, protocolVersion,
   connectionId, role, capabilities, dbId, engineProof?, machine?}` or an error
   (`unauthorized`, `protocol_version_unsupported`, and `connection_limit_reached`
   for a device that already holds as many connections as section 8 allows) and closes. The
   limit is checked only after the device's proof, so a device the engine does not know, or that
   cannot prove itself, reads `unauthorized` whatever the number of connections. On
   `unauthorized` a device stops dialling and the person pairs again (text `deviceRevoked`). On
   `connection_limit_reached` the access is good: the device keeps it, says why (text
   `deviceConnectionLimit`) and dials again with the reconnection backoff, which the refusal does
   not start over. An engine from before this code answers the limit as `unauthorized` too: the
   two cannot be told apart then, and the device shows the refused access. To a device,
   `engineProof = Ed25519(engine private key, bytes = "soyeht-engine-v1" ||
   nonce || clientNonce || engineId || 0x00 || deviceId)`. The device holds the
   engine's public key from pairing (§2.2) and closes the connection when the
   proof is absent or does not verify (`not_your_mac` on the device, which keeps
   trying with backoff: only an engine's own `unauthorized` stops it). The vectors of
   `contracts/vectors/engine-proof.json` hold the bytes for both languages.
   `machine` names the computer the engine runs on, for a client that shows
   several engines (contract 22, section 6).
No other request is accepted before `welcome` (`unauthorized` response and
connection closed). Without valid `hello` within 5 s of the connection's start, the engine closes.
A device that sleeps or changes networks leaves a WebSocket nobody ends, so the engine asks: after
30 s with nothing from the device it sends a WebSocket ping, and it closes when nothing, no pong and no
frame, has come 60 s later. Every client's WebSocket library answers the ping by itself.
`role` ∈ `human_local | human_device | agent | chief`. The pairing dialogue
(§2.2) uses `pair.*` instead of `hello` and follows the code's deadline.
The local endpoint and the TCP listeners have separate connection slots, and one remote
address holds at most 16 of the listeners' (ADR 0129).

**2.2 iPhone pairing (the path to a `deviceToken`).**
Only on the WebSocket connection, before authenticated `hello`, and only
while the Mac's “Pair iPhone or iPad” window is open:
1. Mac: `device.pair.start {}` → `{code, expiresAt (10 min), uri, qr?,
   reachability?}`; the app displays a QR with `qr` (`uri` when an older engine sends no `qr`): the same
   fields, engine id, address, `code` and `engineKey`, the engine's Ed25519 public key in URL-safe
   base64, behind the prefix `SOYEHT-PAIR 1 ` instead of `soyeht-next://pair?`, so the
   system camera cannot hand them to another app (ADR 0153). The in-app scanners read both forms. The app also shows,
   when `reachability.remote` is false, why devices cannot reach the Mac.
2. iPhone: `pair.begin {codeId | code, deviceName, devicePublicKey (Ed25519,
   32 bytes, base64), deviceKind?}` (`deviceKind`: `phone`, `tablet` or
   `computer`, contract 22 section 6) → `{requestId, challenge (32 random bytes,
   base64), engineProof}`, where `engineProof = Ed25519(engine private key,
   bytes = "soyeht-engine-pair-v1" || challenge || devicePublicKey ||
   requestId)`. The iPhone checks it against the `engineKey` of the QR before it
   proves that it knows the code, and does not pair when it is absent or wrong.
   **How the window is named.** The call carries exactly one of the two
   (`invalid_params` otherwise). `codeId = SHA-256("soyeht-pair-window-v1" ||
   code)`, in base64, names the window without disclosing the code to the server
   dialed, which has not proved anything yet. The link says which to send: a new
   window's code is 32 random bytes in URL-safe base64 with the last character
   moved off the canonical set (`AEIMQUYcgkosw048`, the only ones an engine from
   before `codeId` writes), so no field is added to the link and older devices
   read and send it as before. A device that holds a code that is not canonical
   sends `codeId` and never `code`, whatever the server says; one that holds a
   canonical code sends `code`. The mark is in the two low bits of the last
   character, 00 in a canonical code: an engine writes 01, and 10 and 11 are
   reserved and also mean `codeId`, so no signal added there later can make a
   device send the code. The engine takes both fields for any open window. Vectors:
   `contracts/vectors/engine-proof.json` (the id) and `pairing-link.json`
   (`sendsCodeId`).
3. iPhone: `pair.prove {requestId, proof}` with `proof = HMAC-SHA-256(key,
   challenge || deviceName)`, `key = SHA-256(code || devicePublicKey)` →
   `{status: "pending"}`; Mac receives `device.pair_requested {requestId,
   deviceName, fingerprint = SHA-256(devicePublicKey) in short hex}`. Both screens show the same short comparison code, the first sixteen hexadecimal digits of that fingerprint in four groups of four, and the Mac asks the person to allow only if the device shows the same one. Every place the Mac can approve a request shows the code beside Allow, and a fingerprint with no code can only be denied (ADR 0152; `contracts/vectors/pairing-comparison.json`).
   Where the engine offers the `pairing-code` capability (Linux, ADR 0164; see below), the answer
   also carries `approvalCode`: six decimal digits that the device shows in large type under
   `pairingCodeTitle`, then `pairingCodeInstruction`, the comparison code and `pairingCodeMismatch`.
   Every device that pairs shows them: the iPhone and the iPad, an Android phone, and a Mac that adds
   the computer. An answer with no `approvalCode`, which is every pairing with a Mac,
   shows nothing more than before.
4. Mac: `device.pair.decide {requestId, approve: true|false, approvalCode?}`. The engine waits
   for consent until the code deadline (10 min); this pre-pairing dialogue
   is NOT subject to `hello`'s 5 s limit.
5. iPhone receives `pair.result {requestId, approved, deviceToken?, deviceId?,
   reason?}`; code consumed (single use). `deviceToken` is bound to
   `devicePublicKey`: every subsequent connection's `hello` carries `proof`
   over `auth.challenge`'s `nonce` (§2.1), and the engine verifies it against
   the recorded key. After approved `pair.result`, the iPhone closes and
   reconnects with the normal handshake. Refusal reasons: `expired`,
   `consumed`, `bad_proof`, `denied`, `revoked`.
`device.revoke {deviceId}` invalidates the token, closes open connections and
removes that device's push tokens. From then on nothing its open connections send is applied (a
request the engine had not begun, an attachment frame, a response) and nothing more is sent to them:
no event, no terminal output, no replay, no answer, and what was queued for them is dropped unsent. A
device that revokes itself is still sent one frame, the answer to that call, and then its connection
closes. Only the frame being written at that moment, and what the system's own buffers already held,
can arrive before the answer. The answer has 5 seconds from the revocation to be written, and the
close at most 2 more: a device that does not read loses the connection without it.
Called again for a device that is already revoked it answers the same and changes nothing: no second
`device.revoked` event, and the 24 hours its node is refused (below) still run from the first
revocation. Another device of the same node has its own time.
**The person's code (ADR 0164).** On a system that cannot attest the app, the engine asks for
an action no program of the same user can fake. The rule is chosen by platform alone, never by a
failed attestation: `SignedApp` on macOS (everything in this section as written), `PersonsCode`
on Linux, `Refused` on Windows (nothing starts or approves a pairing until its app proves itself).
An engine in `PersonsCode` mode lists `pairing-code` in its `capabilities`, and:

- when `pair.prove` verifies, it makes a code, six digits from the system's random source, and
  returns it as `approvalCode` in the answer to `pair.prove`, to the pairing device only. The code
  lives in engine memory only: never in the store, a receipt, a log line, an event, a snapshot or
  any frame of a local connection. A replay of `pair.prove` gets the same code; after an engine
  restart it gets a new one.
- the person types the code at the computer and the app sends it as `approvalCode` in
  `device.pair.decide` (blanks between the digits are allowed; `contracts/vectors/pairing-approval.json`).
  The engine approves only when the code is right (constant-time comparison), the request is
  pending, and the call comes from the local human connection that opened the request's pairing
  window. A missing or wrong code answers `pairing_code_invalid` and approves nothing; a text that
  is not six digits is refused the same way and costs no try; the third wrong code denies the
  request: the device receives `pair.result` with `approved: false` and the reason `Denied on the
  computer`, and so does the connection that opened the request's window (the call that made the
  third wrong code is answered with a refusal, not with the denial a Deny gets as its result), after
  which the request is in no list. The code is single use and ends with the request. A call
  that fails for its code leaves no receipt, and `approvalCode` is left out of the fingerprint of
  the call that is stored, so the store holds nothing derived from it. Denying needs no code.
- each pairing window is bound in memory to the local connection that opened it (at most four live
  per connection; the fifth closes the oldest): only that connection decides the requests that
  come in on it and sees them in its snapshot. `pair.begin` and `pair.prove` are refused on a
  local connection. The device name is cleaned, never refused: what is dropped, what is kept and the name `Device` for a name with nothing to read are ADR 0164's.
- a client sends `approvalCode` only when the capability is offered; in `SignedApp` mode the field
  is ignored.

**Where a new device may connect from (ADR 0164).** In `PersonsCode` mode `pair.begin` and
`pair.prove` are served only when every one of these holds, checked before any stored answer is
looked up (so a replay from a local program gets none); any doubt refuses with `unauthorized`, a
message that says why and no address or name:

1. the connection was accepted by a tailnet listener (the engine follows the addresses of the
   tailnet interface and listens on each); the local endpoint and a listener at an address given with
   `--listen` get no pairing, nor does a computer whose Tailscale runs in userspace mode, or a
   connection that `tailscale serve` or Funnel delivers from loopback;
2. the peer is the address the engine's `accept` saw, in its canonical form (`::ffff:127.0.0.1` is
   loopback), and never a header, a `Forwarded` field or a PROXY line;
3. the peer is a Tailscale address (`100.64.0.0/10` or `fd7a:115c:a1e0::/48`) that is not an
   address of any interface of this machine, up or down, listed no more than two seconds before the call;
4. the local Tailscale daemon (the `whois` of its local API, whose socket root must own) names a
   node for the peer that has a stable id and is not this computer's node. The lookup blocks, so it
   runs off the Core lock, after the cheap checks (the window code of `pair.begin`, the request of
   `pair.prove`); a daemon that cannot be asked, or that answers late, refuses the call;
5. the tailnet and this computer's node key are what the first pairing served pinned. Once either
   differs, `pair.begin` is refused until the person confirms the change: the app calls
   `device.pair.start {confirmTailnet: true}`, which pins the identity the refusal saw. While a
   refusal waits, the answer to `device.pair.start` carries `tailnetChanged: true`. The engine logs
   the refusal and says why to the device; the engine also tells the person's own connections that
   a change waits, once for each change, with the transient event `device.pair_tailnet_changed
   {tailnetChanged: true}` (a paired device is not told), so that a pairing sheet that is open says
   so. The answer to `device.pair.start` and the event also carry what the person is to be shown
   of the change: `tailnetName`, the tailnet the refusal saw (what a person cannot read is dropped from it, and
   it is held to the device name's length), and `tailnetPin`, an opaque name for the identity a confirmation
   would pin. The app sends it back with the confirmation, as `confirmTailnetPin`, and the engine pins
   the identity only while it is still the one that was named, and otherwise answers `transition_refused` and
   pins nothing: a person confirms the change they saw. This raises a cost and no more: the confirmation is a local call;
6. the peer's node is not one a device's authenticated `hello` came from. In this mode the engine
   asks Tailscale for the node of each tailnet `hello` and keeps it, and keeps the node of a
   request's `pair.begin` when the request is approved (a lookup that fails or takes more than a
   second never blocks the `hello`; the node is then not recorded). A paired device's node, over either address
   family, cannot begin a pairing, and the node of a device revoked less than 24 hours ago cannot
   either. Nothing unblocks it earlier;
7. a request is proved from the node that began it: the node is kept with the pending request, and
   a `pair.prove`, or a replayed `pair.begin`, from another node is refused.

Each refusal writes one `engine.pair_refused` line with a `kind` only (`listener`, `address`,
`local_address`, `whois_unavailable`, `same_node`, `node_changed`, `device_node`, `revoked_node`,
`tailnet_changed`); a run of one kind writes one line. The engine also marks itself non-dumpable on
Linux (`prctl(PR_SET_DUMPABLE, 0)`) once it runs, so another program of the same user cannot read the
codes it holds.

**Detection of a device added, and what a revoked device left running (ADR 0164, slice 4).** A
pairing cannot be made impossible for a program that has another node of the tailnet, so it is not
silent. Where the engine asks for the person's code, `Device` carries two optional fields, written
when the request is approved: `addedAt` (RFC 3339, whole seconds) and `node`, the name Tailscale
gives the node the device paired from (what a person cannot read is dropped from it, and it is held to
the device name's length). The Mac writes neither, and a device with none is not part of the notice.

- `device.notice.list {}` answers `{items: Device[]}`: the devices added since the caller last
  dismissed the notice, oldest first, never the caller itself nor a revoked device. A caller that
  never dismissed it has been told about what was added before its own pairing, and the person at the
  computer, who has no pairing of their own, about every dated device. A notice is durable: it
  lists the same devices at every connection until it is dismissed.
- `device.notice.dismiss {through, idempotencyKey}` dismisses it up to and including `through`, the
  `addedAt` of the newest device that was shown; a device added after that is news again. A time
  that has not come is taken as now, one that is not a time is `invalid_params`, and a mark never
  moves back. Each viewer has its own mark: a paired device by its id, the person at the computer
  on their own. A paired device or the local human may call both; an agent and a chief get
  `forbidden_role`. The live signal is the `device.paired` event, which now carries the same fields.
  The call is not the person's alone, so a program of the same user can dismiss the person's notice:
  the notice raises a cost and no more.
- `device.panes.list {deviceId}` answers `{items: Pane[]}`: the open panes the device's connection
  created, in the order they were made, which is what the revoke dialog offers to close with
  `pane.close`, since revoking a device does not stop what its terminals started. The engine
  records the paired device whose connection made a pane in the same change that makes it, for every
  call that makes one (a terminal, an agent, a web, editor or writing pane, a task's pane and its
  reviewer's), so the list cannot miss one; a pane the person or an agent made, or that the engine
  opened on its own for a queued task, is nobody's, and so is one made before this was recorded.

`soyeht device revoke ID [--close-panes]` is the same at a terminal, for a machine with no window
(contract 22, section 3). It asks nothing, so a script can run it. It calls `device.revoke`, then
`device.panes.list`, and answers `device` (the device revoked; only its id if it was revoked before)
and `openPanes`, which keep running; with `--close-panes` it closes them with `pane.close` and answers
`closedPanes` too. An unknown id is an error that changes nothing. A pane that could not be closed, or
a list that could not be read, is said in `incomplete` with a failing exit status: the device is revoked
by then, and a second run finishes the rest: it lists the panes still open and, with `--close-panes`,
closes them. Two edges. A request the engine had already begun before the revocation and finishes later
(a task review that was reading the repository) may open its pane after the list was read, and a second
run has it. A command run inside one of the panes it closes ends with that pane. It has no power of its
own: who may revoke is the engine's rule (§2.2), and where only the signed app may (a Mac) it prints
the engine's refusal and changes nothing.

**The desktop client's pairing view (ADR 0164, slice 5).** The Windows and Linux app draws the place
"iPhone or iPad" of the rail: the paired devices, each with Revoke (after "Revoke this device's
access?"), the requests that wait while the sheet is closed with Deny, and the button "Pair a phone",
which opens the sheet. The sheet calls `device.pair.start` and draws the QR code of `qr` (or `uri`
from an engine that has no `qr`) with the time the window has left, the link to copy and, when
`reachability` says a phone cannot reach the computer, why. Each request that comes in is listed
with the device's name and its comparison code, and where the engine offers `pairing-code` with a
field for the six digits; the app sends `approvalCode` (the digits the vector reads, blanks
dropped) with an approval only to such an engine, sends none with a denial, and refuses a text that
is not six digits itself, with no call. The engine's own words for `pairing_code_invalid` (which
say how many tries are left) are shown beside the request. The engine denies the request at the
third wrong code and sends the app that `pair.result` with `approved: false`; the app counts
nothing itself (the engine's count spans reconnects and windows, and one error kind covers a
missing code, no code and a wrong one), and closes the request, which then offers only Dismiss,
with the refusal's words beside it. The sheet keeps the one connection of
the window: when it is lost the window and its requests are lost with it, and the sheet asks for a
new window on the next connection. When the engine says a tailnet change waits (`tailnetChanged` in the answer to
`device.pair.start`, or the `device.pair_tailnet_changed` event), the sheet says that Tailscale is not what
this computer paired with before, and offers "Confirm this tailnet", which asks for a new window with
`confirmTailnet: true`: the engine pins the identity it refused and the QR code the sheet then shows is
the new window's, to scan again. The app never sends `confirmTailnet` to an engine that does not offer
`pairing-code`, nor without the person's choice. An engine that refuses (Windows) is shown with the app's words, "This computer cannot pair a phone yet.", and its own
refusal under them, in place of a code. `contracts/vectors/pairing-approval.json` and
`pairing-comparison.json` are passed by the client's tests.

**A failure in the Mac's pairing sheet.** The window's alert is not shown while a sheet is attached, so
the sheet says the failures of its own calls, at once and in itself. A `device.pair.start` that does not
succeed is shown as the desktop client shows it, in place of the code and of the instruction to scan:
`pairingUnavailable`, with the engine's own words under it, and no spinner. That stays until the
window is asked for again, whatever else the sheet does, and the answer of a request that a later one
superseded is dropped. A denial or a revocation
asked from the sheet that does not succeed is said in the engine's words, and the request or the device
stays. A call that fails after the sheet was closed is told by the window's alert, so an approval, which
closes the sheet, is never silent. The other sheets of the Mac, iPhone and iPad that wait on the engine
follow the same rule with one piece (`SheetFailure`). Nothing of what the engine accepts or refuses
changes.

Only the signed Soyeht app opens the window, decides a request or revokes a device, on every
system where the engine attests it (ADR 0162, 0163): a shell, the command line, a script or a terminal a paired device opened on
the local endpoint gets `forbidden_role` and no window opens, so it cannot put an approval prompt
with a name of its own in front of the person. The MCP program has no
command for any of the three, and the command line has one only to revoke (`soyeht device revoke`,
above), which gets that refusal there. Where the engine cannot tell the app from another program and has no other rule, which today
is Windows, no connection counts as the app, so a pairing is started or approved and a
device revoked nowhere on that system until its app can prove itself (ADR 0162, which holds the open
question). A paired device may revoke only itself (ADR 0128). Attestation does not stop a program of
the same operating-system user that writes the database or adds a LaunchAgent, such as a phone's
terminal. An engine that does not carry the Soyeht signature refuses even the app on macOS
(`forbidden_role`, see `docs/dev-local.md`).

**2.3 Push.** A paired device calls `push.register {platform: "apns",
token, environment: "sandbox" | "production"}` and `push.unregister {}`; any
other role gets `forbidden_role`. `token` is the lowercase hex of the APNs
device token. The engine stores one registration per device; renewal =
register again, and a token moves to the newest device that registers it.
Revocation deletes the registration in the same transaction.

The engine lists `push` among the `capabilities` of `welcome` (the `EngineCapability` names)
only while it can send alerts, that is, while its APNs credentials loaded. A device that would ask
its person for notification permission, or ask Apple for and register a token, does so only when
`push` is offered. An engine that does not offer it answers `push.register` with
`push_unavailable` and stores no token; `push.unregister` still works. Push is not part of
Soyeht 0.1.0: the release engine has no credentials, so it never offers it.
`Welcome.capabilities` stays `string[]`, not an enum, so an older client keeps working when a newer
engine offers a capability it does not know; `EngineCapability` lists the names this version
defines.

Implemented triggers: `pane.permission_requested` and
`pane.elicitation_requested` on agent panes, sent to every registered device.
The alert payload carries the same title and body for every question (`pushNeedsYouTitle` and
`pushNeedsYouBody`), category `soyeht.attention` (a tap opens the pane) and `soyeht {engineId,
workspaceId, paneId, requestId, kind}`. It carries nothing of what was asked, and no answer to give
from the lock screen: the app shows the question over its authenticated connection and answers
through `pane.permission.answer`, with the same rules as the
Mac. `apns-collapse-id` is the request id, `apns-expiration` its deadline; a
request is pushed once per device, and pending retries stop when
`pane.permission_answered` or `pane.elicitation_answered` is published, or when
the device unregisters or is revoked.
Credentials stay outside the repository (`docs/push-notifications.md`);
without them push is off. Still to come: `task.moved` to “your turn”,
`pane.state_changed` to `no_signal`, `pane.session_lost`, and Live Activity
(`kind: "live_activity"`).

**2.4 Role matrix** (who may do what):

A paired device (`human_device`: an iPhone, an iPad, an Android phone or tablet,
or a computer, ADR 0180) is a full remote control of
the Mac by owner decision on 2026-09-26: it has exactly the powers of
`human_local`. Pairing is what protects the Mac: a device must be approved on
the Mac (§2.2) and sign every `hello` with its key (§2.1); an unpaired, unsigned
or revoked connection gets nothing. Two differences are about where code runs,
not about permission: only the local Mac app may register as the web host,
and pane-state experiment data is recorded only in the signed Mac app.
The engine takes the `web_host` capability from any local human connection, and
a client that reached the engine through `soyeht connect` from another computer
is one: such a client does not send the capability, and answers `web.command`
only from the engine of its own computer (contract 22, section 7).

| Operation | human_local | human_device (a paired device) | agent (pane MCP) | chief |
|---|---|---|---|---|
| view everything in the workspace | yes | yes | own task/pane only | yes |
| `pane.input` (type into raw terminal) | yes | yes | no | no |
| `pane.prompt`, `pane.cancel`, permission, mode, config | yes | yes | no | no |
| `pane.session.reset` (contract 19 section 6.1) | yes | yes | no | no |
| `task.create/comment/subitem/block/release/request_review/complete` | yes | yes | own task only | yes |
| `task.next` | no | no | yes | no |
| `task.dispatch`, `task.unblock`, `task.list` | yes | yes | no | yes |
| `pane.role.set` (appoint lead) | yes | yes | no | no |
| `agent.pane.open` (a chief opens an agent, a terminal or an editor in its own workspace, contract 23) | no (it has `pane.create`) | no (it has `pane.create`) | no | yes |
| `harness.list` (the catalogue, read only) | yes | yes | no | yes (to name a ready harness for `agent.pane.open`, contract 23) |
| `device.list`, `device.notice.list`, `device.notice.dismiss`, `device.panes.list` | yes | yes | no | no |
| `device.pair.start` (ADR 0163, 0164) | yes, only in the signed app (macOS); in `PersonsCode` mode (§2.2) the local human | no | no | no |
| `device.pair.decide`, `device.revoke` (ADR 0162, 0164) | yes, only in the signed app (macOS); in `PersonsCode` mode (§2.2) the local human, and a decision only from the connection that opened the window and with the person's code to approve | own device only (`device.revoke`) | no | no |
| `settings.set`, `harness.custom.*`, `skills.*` | yes | yes | no | no |
| `project.trust.set` (trust a folder, contract 18) | yes, in the signed app where the system can attest it (macOS) | yes | no | no |
| `avatar.*` (the avatar library and a workspace's avatar, contract 19), `project.folder.create` | yes | yes | no | no |
| `folder.list` (the folders of the engine's machine, to choose a workspace's folder from another computer, contract 22, section 6) | yes | yes | no | no |
| `task.worktree.clean`, closing web panes | yes | yes | no (web close: own workspace) | no (web close: own workspace) |

**2.5 The local endpoint on Windows (ADR 0086).** Windows has no Unix socket in the
standard library, so `<data>/engine.sock` (and `ptyd.sock`) is a small file that only
the account can read, not a socket. Its one line is
`soyeht-local-2 <port> <secret>`: a loopback TCP port on `127.0.0.1` and a random
32-byte secret in 64 lowercase hexadecimal digits. The secret never crosses the
connection. Both sides prove they know it, in this order, within 2 s in all:

1. the client sends a random 32-byte nonce `cn`;
2. the listener answers with its own 32-byte nonce `sn` and
   `HMAC-SHA256(secret, "soyeht-local-2 server" || cn || sn)`;
3. the client checks that proof (in constant time) and refuses the endpoint, sending
   nothing more, when it is wrong; otherwise it sends
   `HMAC-SHA256(secret, "soyeht-local-2 client" || cn || sn)`;
4. the listener checks that proof and drops the connection when it is wrong.

After that the stream carries the same frames, handshake and roles as the Unix socket,
and a connection counts as the same OS user (it could read the file). Because the client
verifies the listener, a process that merely listens on the port named by a stale file
learns nothing and cannot pass for the engine. The listening socket is bound with
`SO_EXCLUSIVEADDRUSE`, so no other process can share its port. At most 256 connections
may be mid-exchange; at the limit the oldest is dropped to make room for the newest, so
connections that never answer cannot keep a client out (a flood needs to open 256 new
connections inside the few milliseconds one good exchange takes to do so, and costs the
good client at worst one retry). A listener that stops, or a supervisor that exits, removes
its file; the file of one that was killed is replaced by the next start, and is harmless
meanwhile because no client trusts a listener that cannot prove the secret. The file is
replaced by a new secret and port every time the engine starts.

A live listener holds an exclusive lock on one byte of its endpoint file, far past the end,
so the file stays readable; the system drops the lock when the process ends, however it
ends. A client that reads the file and can take that lock knows that nothing listens and
fails at once with `ConnectionRefused`, as a Unix socket whose listener is gone does. It
does not ask the network: Windows reports a refused loopback connection only after about
2 s, which a client cannot tell from an engine that is slow (`TimedOut`), and a window must
tell them apart to know when to start an engine (ADR 0108).

**2.6 The supervisor's Unix socket (ADR 0160).** `<data>/ptyd.sock` is a Unix socket on
macOS and Linux, and it asks for the same proof as the Windows endpoint, with the same bytes and
the same 2 s, before it reads the first frame. The secret is in `<data>/ptyd.sock.secret`, an
owner-only file of one line, `soyeht-local-2 secret <64 lowercase hexadecimal digits>`, which the
supervisor replaces with a new secret each time it starts (after its singleton lock, before it
binds the socket) and removes when it stops. A client connects first, reads the file second, and
refuses a file that is not owner-only. The engine's own socket (`engine.sock`) does not ask: the
apps and the command line reach it with the kernel's word for who the peer is. A connection that
fails the proof is dropped without a reply, and only then does the supervisor log
`local.proof_refused`: the first at once, then one line at the end of each minute that had any, with
their `count` and the `seconds` since the line before. The 2 s are for the whole exchange, however
its bytes arrive. The limit of 256 is that of section 2.5: a client that would have proved the
secret is dropped when 256 newer connections arrive during its own exchange, and must connect
again. A socket with no secret file beside it is a supervisor from before the proof, not an absent
one.

## 3. State snapshot and events without loss (R05)
- **State change and event originate in the same database transaction.** Every
  event has an increasing `eventId`, unique per `dbId`.
- `state.snapshot {}` (global in v1; no workspace filter) → snapshot and
  `cursor` are read **in the same read transaction**; `cursor` is the last
  included `eventId`. The snapshot contains: workspaces; panes with mode,
  harness, session (`sessionId`, `generation`), state + confidence + phrase,
  configuration options and pending operation, prompt queue (IDs and origin),
  loop and counters, role; tasks with state, badges, blocking, owner, active
  attempt, subitems, last 20 comments and `commentCount`; open permission/
  elicitation requests with deadline; attention inbox; devices; effective
  per-harness capabilities; `streams` (§6). Workspaces and panes are listed
  in creation order, the order in which live `created` events append them.
- `events.subscribe {since}` (exclusive `since`): the engine **registers the
  subscription before** reading the replay boundary, sends events
  `(since, boundary]` in order, then new ones; events arriving in the live queue
  with `eventId ≤ boundary` are discarded from that queue (already replayed),
  without gaps or repetition. If `since` is older than the retained log
  (10,000 events or 7 days), return `cursor_too_old` BEFORE sending any event;
  the client repeats `snapshot`. A different `dbId` from the previous `welcome`
  = replaced database = redo everything.
- **Reconnection**: `hello` → `state.snapshot` → `events.subscribe {since:
  cursor}`. Always all three.
- Every state-changing request stores `actor = {role, client, deviceId?,
  paneId?}`; this is the card's “who moved it”.
- **Safe retries (R09)**: every state-changing method REQUIRES
  `idempotencyKey` (client UUID, valid for 24 h), scoped by stable client
  identity (`deviceId` on iPhone; OS user + client name locally). Key and
  result are stored in the SAME transaction as the state change. Same key
  and content = same response; same key with different content =
  `idempotency_conflict`. This also applies to `pane.create` and `pane.close`
  through to `ptyd` (contract 07): crashing after spawn and before recording
  does not create a second pane; a lost `close` does not resurrect a process.
- **Slow client (R20)**: output queue per connection limited to 8 MiB;
  control events take priority over terminal bytes; on overflow, the engine
  closes with `slow_consumer` and the client resynchronizes. Never silently
  discard an event; never block persistence. A replay (section 6) is never what
  overflows it: the engine sends a replay in slices, only as the queue drains
  (ADR 0168), so the connection is closed for a client that does not read,
  not for one that subscribed many terminals.

## 4. Requests (methods)
Each method has its own `params` and `result` schema (never only `{ok}`
for queries). Paginated lists: `{items, nextCursor?}` with `limit`.

**Workspaces**: `workspace.list`, `workspace.create {name, path}`,
`workspace.rename {workspaceId, name}`, `workspace.close`, `workspace.focus`
(focus is **per client**, not global: tapping on iPhone does not move the Mac keyboard).
Each client also keeps, in memory only, the workspace its window is on and the pane last left in
each workspace: going back to a workspace selects that pane, and when the workspace on screen goes,
whoever closed it, the window moves to the one after it, else the one before it. Nothing else the
engine says moves the window, and it never leaves the selection on a pane of another workspace. An
answer that names a new pane selects it only while the window is still where it was asked for
(`contracts/vectors/workspace-return.json`).

**Panes**: `pane.create {workspaceId, mode: "terminal"|"agent"|"editor", harness?,
model?, effort?, permission?, cwd|worktree?, taskId?, name?, cols?, rows?}` →
`{paneId, binding?}` (a client that knows where the pane will be drawn sends the size its view will
have, for a shell and for a harness that runs in the terminal: a program writes its first lines for
the size it starts at, and the history keeps them; without `cols` and `rows` the size is
`terminal.defaultCols` by `terminal.defaultRows`, and the view resizes the pane when it draws it. These start so: a pane opened from a phone or a tablet, which sizes a pane only while it
holds it (contract 28); one the Windows and Linux app opens before its first frame; and every terminal
the engine opens itself, for a task, for an agent, from the command line or for a session that moved
here. A pane that is opened again starts at the size it had. A terminal that shows a notice over its
screen has fewer rows than were asked for); `pane.close`, `pane.rename`, `pane.arrange
{workspaceId, layout}` (layout is shared and changes only through this request),
`pane.focus` (per client), `pane.resize {cols, rows}` (policy: the engine uses
size from the last human client to resize; a phone that shows the raw terminal holds the size
with `pane.size.claim` and `pane.size.release`, contract 28), `pane.input {bytes}` (raw terminal;
the result `acceptedBytes` may be less than was sent, and 0 when the terminal's input has no room:
a client sends the rest again, a 0 as a new request after a wait, and tells the person when the
terminal takes nothing for `terminalInputStallMs`, `contracts/vectors/input-retry.json`),
`pane.prompt {text, attachments?, idempotencyKey}` → `{promptId, queued}`
(each `PromptAttachment` has `kind`, `name`, `mimeType`, `bytes` and one source:
`attachmentId` for type 3 chunks, inline base64 `data`, or a `path` on the
engine's Mac; the engine stages sent bytes and queues paths, ADR 0076),
`pane.queue.list`, `pane.queue.remove {promptId}`,
`pane.cancel`,
`pane.permission.answer {requestId, optionId}`,
`pane.elicitation.answer {requestId, fields}` (questions with fields; never
answered by any permission mode),
`pane.config.set {configId, value}` → `{applied: bool, effective, sessionPreserved: bool}`,
`pane.harness.switch {paneId, harness, model?, effort?, idempotencyKey}` →
`{paneId, fromHarness, toHarness, newSessionId, markerSeq}`,
`pane.session.reset {paneId, idempotencyKey}` → `{paneId}` (an avatar pane's conversation starts
over, contract 19 section 6.1),
`loop.set {paneId, prompt, interval, maxRounds, stopWhen, enabled}`,
`pane.role.set {role: "chief"|"worker"}`,
`pane.auth.start` → opens login or, on a signed-in pane, an account switch (contract 04 §7);
`pane.auth.cancel` stops a running sign-in; `pane.auth.logout` signs out an agent that supports it;
event `pane.auth_finished`,
`pane.transcript {before?, limit}` → normalized messages with `role,
localId, generation, seq, complete`,
`pane.stream.subscribe {paneId, from: "tail" | {streamId, offset}}` /
`pane.stream.unsubscribe` (§6),
`agent.message {targetPaneId | targetName, inReplyTo?, text, idempotencyKey}` →
`{promptId, queued, messageId, delivery?, reason?}` (an agent pane, or a terminal pane with its binding, queues a
prompt in an agent pane of any workspace, contract 04 R17, or stores a message for a terminal pane that
runs a known harness, below; exactly one of `targetPaneId` and `targetName` names the
recipient, or `inReplyTo` alone does, which is the pane that sent that message, and `not_found` when the message is not
known or that pane is gone; a name is compared without case, accents or surrounding space; `inReplyTo` is the `m:ID`
of the message being answered, and when it names a message the sender has open (for a terminal pane, one the
engine still keeps) from a pane whose name is or was the one given, the reply goes to
the pane that sent that message, whatever workspace that pane is in and whatever panes of that name
the sender's own workspace holds, and is `not_found` when that pane is gone; otherwise a name that exactly one candidate of the sender's own
workspace carries is that pane, and when the own workspace has none or several, the candidates of
every workspace count and several are `invalid_params` that lists them; the candidates are the agent
panes and the terminal panes that run a known harness other than Gemini CLI (contract 29, section 2), so a
terminal and an agent of one name are ambiguous; a stale or unknown `inReplyTo` is ignored when
one candidate carries the name, and `invalid_params` when several do; a web page and a
terminal pane that runs that one, a shell or any other program are never candidates, and a name or an id
that is one is `not_found` with the reason: a page has no recorded creator to receive messages, and
the terminal runs no harness Soyeht knows, or one that takes no message; a sender in a terminal pane whose command
was run by the server a harness shares between panes, or whose parent processes the engine cannot read, is
`sender_unidentified`, on macOS and Linux, contract 29 H6) and `agent.list` (the agent panes of every workspace
that the caller can message and the terminal panes that run a known harness (contract 05, "The harness a terminal
pane runs"), its own workspace first, each as `{paneId, name, harness, kind, workspaceName, canReceive?, reason?}`
with `kind` `agent` or `terminal`; a `terminal` item says with `canReceive` whether it takes a message and in
`reason` why the engine cannot type one there),
`pane.record.set {on}` (do not record this pane's screen; contract 07 §2).
`pane.commands.list {paneId}` → `{paneId, items: [{name, description, inputHint?}]}`,
the slash commands the harness last advertised with ACP
`available_commands_update` (ADR 0075).

**A message to a terminal pane.** What the terminals run is read before the recipient is looked for, when the
name or the id may be a terminal's (as fresh as `agent.list`'s, contract 05). The message is stored in the
transaction that answers, in the order the engine accepts the messages, whoever sends them, and survives a
restart; a repeat by the same sender with the same `idempotencyKey` gives the first answer and stores nothing. In
the answer `promptId` is the stored message, `messageId` differs from that of every stored message (one character
longer when the short ones are crowded), and none of it is a delivery: for a harness Soyeht started with hooks that
tell its turns `delivery` is `typing_now` when it waits and nothing is ahead, else `waiting` with a `reason`
(`behind`, `question`, else `busy`), and the engine types the message (contract 29); it is `held` for any other,
whose message is the person's to paste, with a `reason`: `by_hand` for a harness the person started and
whose state nothing tells now (every one, since what a harness reports is not used for this yet), `unverified` for
one Soyeht started that nothing tells the turns of, which on Windows is every one. `agent.list` gives the reason of a
held one too. The engine offers `terminal-messages`: `Pane.terminalMessages` in `state.snapshot` carries the open and
pasted messages (never `pane.updated`), the transient `pane.message` event announces every change of state,
`pane.message.paste` and `pane.message.dismiss` let the person or a paired device paste (without Enter) or dismiss,
and `agent.message.status` tells the sender or the person what became of a message. A reply (`inReplyTo`) of a harness in a
terminal pane finds the pane that wrote the message by the same rows. The same rate holds
as for an agent pane (`agentMessagesPerWindow` for each sender and recipient). The words, once reduced, are at
most one terminal input (`inputChunkBytes`) less the 1024 bytes kept for what the engine types around
them; longer ones are `invalid_params` with the limit in the message, and a sender writes a file and sends its
path. A pane has at most `terminalMessagesPending` open messages, of which one sender has at most
`terminalMessagesPerSender`; the next is `pane_busy` with the count. A message is open at most
`terminalMessageTtlSec`, after which it is `expired`, whether or not anyone sends again; one that ended is kept as long again, so a reply to it still
resolves. The recipient's permission mode is not asked (the harness's own approval prompts decide).

`agent.report_problem {kind, text, idempotencyKey}` → `{attentionId, message}` (an agent or chief pane,
with or without a task: its task or its environment looks broken). `kind` is `tool_failed`,
`limit_reached`, `instruction_unclear`, `environment_broken` or `other`. The person is told through the
pane's own `AttentionItem` (its id is `problem:<paneId>`, so a new report replaces the last one of the pane
and a loop of reports cannot push the person's other items out of the inbox), announced by
`attention.changed`. The message names the pane, the kind and the words (reduced to printable characters
and cut, with a mark, to `attentionMessageBytes`, which is what the store accepts). A pane may report as
often as it may send messages (`agentMessagesPerWindow` in `agentMessageWindowSec`), counted in the same
table as messages to itself, and is refused with `rate_limited` and the time to wait after that. The
engine log gets the kind only, because the words can hold a path or a secret. No agent reads the report and
nobody answers during the run, and the result says so. A terminal pane's binding cannot call it.

`agent.pane.open {mode, harness?, name?, model?, effort?, permissionMode?, path?, workspaceId?,
idempotencyKey}` → `{paneId}` (a chief only: it opens an `agent`, `terminal` or `editor` pane in the
workspace of its own pane, and the pane is announced by `pane.created` with the chief as its `actor`;
contract 23 holds the rules, ADR 0182). A plain agent, a terminal pane's binding and a person are
refused with `forbidden_role`.

**Tasks** (1:1 map to contract 03 §11 MCP tools):
`task.create`, `task.list {workspaceId, state?, limit, cursor?}`,
`task.show {taskId}` (includes history and attempts), `task.comments
{taskId, before?, limit}`, `task.update {taskId, version, ...}` (editing
protected by `version`; conflict = `stale_version`), `task.move {taskId,
state}`, `task.comment`, `task.subitem.add`, `task.subitem.done`,
`task.block {kind, reason}`, `task.release`, `task.request_review`,
`task.complete {summary, contractChanges, outOfScopeEdits}` (both lists are
required even when empty), `task.dispatch {taskId, preset}`, `task.unblock`,
`task.worktree.clean`, **`task.next {}`** (`agent` role only; rules in 03 §5),
and `loop.set {paneId, prompt, interval, maxRounds, stopWhen, enabled}`.
Task IDs are always `{workspaceId, taskId}` together.

**Files and editor**: `file.open`, `file.read`, `file.write`, `file.watch`,
`file.history`, `file.revert`, `file.undo`, `file.redo`, `file.save`, `file.search`,
`file.find`,
`file.replace`, `file.symbols`,
`file.definition`, `file.references`, `file.diagnostics`, `file.diff`, and
`file.format`; `project.tree.list|watch`, `project.entry.create|rename|delete`;
`editor.tabs.list|move`; `editor.review.accept|reject|comment`; `lsp.status`. Content is
read through bounded line viewports. Positions are zero-based line and UTF-16
column pairs. Mutations name a base revision when they change existing text;
the complete shapes and limits are generated from `contracts/protocol.json`.
`file.save` is not a mutation of the contract: it asks the engine to save now and answers with the
document as it is (accepted, not the outcome); the outcome is `file.saved`, or `saveFailure` on the
next `file.read` and the `file.save_failed` event. During a conflict it writes nothing unless `keep`
says which text stays (contract 09, item 15). With `keep` the conflict has ended when it answers:
with `disk` the document is the outcome and its text has changed, with `draft` the save follows.

**Experiment (contract 05 §4)**: `experiment.record.set {paneId, on}`,
`experiment.export {from, to}` → `{path, bytes}`, `experiment.metrics`,
`experiment.detector.set {name}`.

**Other**: `harness.list` (registry + detected + probed
capabilities), `model.list {harness}` (session catalog when available, with
closed source `not_probed | native_session`),
`device.pair.start|decide`, `device.list`, `device.revoke`,
`push.register|unregister`, `settings.get`/`settings.set {key, value}`
(schema-typed keys), `skills.list {workspaceId?}` → `{items, userDirectory,
workspaceDirectory?}` and `skills.read|create|update|delete` over the user's and
a workspace's skill folders (ADR 0075; while a delete removes the folder, a change of that skill is
refused with `stale_version`), `engine.status` → `{version, generation,
ptyd: {connected, version, generation}, db: {id, schemaVersion},
reachability?: {remote, reason?}, keepsRunningAfterLogout?}` (the last one: contract 22,
section 6). `engine.reachability_changed` (transient)
carries the same `reachability` when it changes (ADR 0078).
`engine.readiness` → `{system, items}` lists the programs the engine and the harnesses need and
which of them this machine has, with the install command for it (contract 12).

## 5. Events (notifications)
Names **match those published in contracts 01–04 and 07** (R01); fields are
English in every contract (mapping table at the end). Durable state events
carry `eventId`, `at`, `actor?`. Notifications declared non-durable in the
executable schema carry no state cursor and never enter replay. Every durable event schema
declares `actor?`, the actor of the mutation that made it, because the store adds it (each of
the nine updates of `pane.update` does: closing a pane completes its open messages under the
closer's name). The engine
builds its events from the generated types of these schemas (the `...Draft` types, which leave
out what the store assigns), and the `contract-checks` feature checks every event and result it
sends against them (ADR 0090).
- `workspace.created|renamed|closed`
- `pane.created|closed|renamed|arranged`. Closing a pane ends with `pane.closed`: the
  `pane.update`s that complete its open messages come before it in the same commit; no
  `pane.updated` or `pane.state_changed` for that pane in the same commit or after it, so a
  client that applies events in order never sees a closed pane again.
- `pane.session_started {harness, version, sessionId, generation, options}`
- `pane.session_reset {generation}`: the pane's conversation was started over and its transcript
  is empty from here (contract 19 section 6.1); a client drops what it holds of it. `generation`
  is informational. A client that was not connected gets no event: the app for Linux and Windows
  reads again a pane whose `generation` in the snapshot changed, and the Swift replica reads again
  every presented pane on a new connection, without comparing generations
- `pane.state_changed {state, confidence, phrase, source}` (single enum from 05)
- `pane.update {kind, ...}` (closed union: `agent_message_chunk`,
  `agent_thought_chunk`, `tool_call`, `tool_call_update`, `plan`,
  `usage`, `terminal_output {terminalId, bytes}`, `config_option_update`,
  `subagent {subagent}`); message, thought, tool, plan and subagent updates
  carry `subagentId` when a harness subagent owns them (contract 04 §2.7).
  `config_option_update` carries `text`, the line the engine put in the transcript for the
  change, when the engine sends it: a client shows that line and words none of its own; without
  it the client adds no row and the transcript read brings it
  The engine commits the agent records it reads together, so a `pane.update` of a kind
  that carries the whole message so far (message, thought, tool, plan, usage, subagent) is
  coalesced per commit: a client must not rely on seeing the intermediate states of a message,
  only on each update holding it up to that point and the last one holding all of it.
- `pane.turn_ended {promptId, stopReason}`, `pane.queued {n, promptIds, draft, agentMessage?, paneName?}` (`agentMessage` and `paneName` name the sender and the recipient when the prompt is a message from another pane, ADR 0188).
  `promptIds` is the whole queue of the pane, in order (`n` of them), without the engine's own
  continuation package, which the snapshot's `agent.queue` does name (contract 04), and `draft` is
  true while a person's unsent text holds that queue, so that no automatic prompt starts
  (`pane.draft`, contract 03 R21).
- `pane.queue.paused {paneId, paused, reason}`,
  `pane.queue.resumed {paneId, paused}`. A steering event is introduced
  only with the proven steering method described by contract 04.
- `pane.permission_requested {requestId, generation, title, detail,
  options: [{optionId, kind, name}], expiresAt}`,
  `pane.permission_answered {requestId, result: selected|cancelled|expired,
  optionId?, by}`
- `pane.elicitation_requested {requestId, schema}`, `pane.elicitation_answered`
- `pane.config_changing {configId, value}`, `pane.config_changed
  {configId, value, options, sessionPreserved}`, `pane.config_failed
  {configId, value, reason}`
- `pane.harness_switch_started {switchId, from, to}`,
  `pane.harness_switch_done {switchId, from, to, sessionId, generation}`,
  `pane.harness_switch_failed {switchId, from, to, reason, restored: bool}`
- `pane.session_lost {reason, recovery: resumed|new_session|needs_login}`.
  Slice 4 adds `new_session_with_package` together with continuation packages.
- `pane.needs_login`, `pane.auth_finished {ok, reason}`
- `loop.tick {paneId, round, of}`, `loop.stopped {paneId, reason}`
- `task.created`, `task.moved {actor, from, to, reason}`, `task.claimed
  {paneId, attempt}`, `task.released {reason, attempt}`, `task.commented`,
  `task.subitem_changed`, `task.blocked {kind, reason}`, `task.unblocked`,
  `task.phrase_changed {phrase}`, `task.updated {version}`,
  `task.attention {workspaceId, n}`
- `attention.changed {workspaceId, count, items}`
- `file.changed_on_disk`, `file.saved {by}`, `file.save_failed {fileId, reason}`
  (non-durable), `file.conflict`
- `lsp.diagnostics`, `editor.agent_cursor`, `editor.review_requested`
- `usage.changed {provider, state, primary?, secondary?, activity?, source, fetchedAt}`
- `pane.commands_changed {paneId}` (read the list with `pane.commands.list`),
  `skills.changed {scope, workspaceId?}` (non-durable; list again)
- `device.pair_requested`, `device.paired`, `device.revoked`
- `engine.updating`, `engine.restarted {generation}`, `ptyd.reconnected
  {generation}`, `ptyd.lost`

## 6. Terminal byte stream (R18)
- `pane.stream.subscribe` → `{streamId, generation, firstRetainedOffset,
  nextOffset, binaryPaneRef (u32 used in the header)}`. `offset` = index of
  the next byte to read in the stream; a new process in the pane changes
  `generation` and resets the offset to zero.
- Type 2 frame: `[binaryPaneRef u32][generation u32][offset u64][bytes]`,
  bytes ≤ 64 KiB.
- `from: "tail"` → under the same lock that registers the live subscription,
  the engine captures `H = nextOffset` at that instant and calculates
  `start = max(firstRetainedOffset, H − 2 MiB)`, adjusted FORWARD to the next
  record boundary (at most 64 KiB ahead; the window is between 2 MiB − 64 KiB
  and 2 MiB). It sends `stream.replay_start {streamId, generation,
  fromOffset: start, toOffset: H, reset: true}`, delivers ALL of `[start, H)`
  in frames, `stream.replay_done {nextOffset: H}`, then live bytes starting
  at H. Barrier: no live byte before `replay_done`; no skip between replay
  end and live output. The client resets the terminal before applying
  replay with `reset: true`.
  `stream.replay_start` also carries `sizes: [{fromOffset, cols, rows}]` when the engine knows them
  (ADR 0224): the sizes the terminal had while the bytes of `[fromOffset, toOffset)` were written,
  oldest first, at most `limits.terminalSizes` of them. Each holds up to the next one, and the first
  is the one in force at the start of the replay. A program writes for the size its terminal has, so a
  client lays each stretch out at its own size and then fits the result to its view. The bytes before
  the first size, and all of them when `sizes` is absent, are of a size nobody noted (history from
  before the list, or a list that could not be read): the client lays them out at the size of its
  view. A size at or past `toOffset` is of output still to come. When a pane changed size more
  often than the limit, the oldest bytes carry the oldest size kept. After that,
  `stream.resized {streamId, generation, size: {fromOffset, cols, rows}}` tells a subscriber that the
  output from `fromOffset` on is written at a new size; it can arrive before or after the bytes at
  that offset. A client that does not know either is not wrong, and draws as before. Neither asks for
  anything: nobody sizes a pane to read it (contract 28).
  When a `tail` replay starts past the first byte ever written (`start > 0`) and the program had
  switched terminal modes on before `start`, the engine begins the replay with one binary frame of
  the bytes that switch those modes on again (the alternate screen, `\x1b[?1049h`, first; then
  application cursor keys `1`, mouse modes `9`, `1000`, `1002`, `1003`, `1005`, `1006` and `1015`,
  focus reporting `1004`, and bracketed paste `2004`, each as `\x1b[?Nh`; and application keypad
  `\x1b=`). Those bytes take the place of as many bytes before `start`, so `fromOffset` (and any
  first entry of `sizes` at `start`) begins at `start` minus their length and the recorded output
  continues at `start`; a delta replay never has them.
  When the program had the alternate screen at `start`, the replay may lack a part of that screen that was
  drawn before `start`. The engine then gives the terminal one row less and, 100 ms later, its row
  back, at which the program draws its whole screen, at most once for each such replay's length of
  output. The pane's size does not change and no client is told.
  A pane that does not record its screen (`pane.record.set {on: false}`, or `record.default`
  off) holds the tail in memory only, and holds the same window: the engine joins the short
  reads a terminal hands over into records of a few KiB, so that its bound on the records
  kept never cuts the tail short, and a tail that memory holds is replayed whole, with no
  `stream.gap` for bytes the engine still has.
- Replays are paced by the engine (ADR 0168). The `pane.stream.subscribe` reply
  and `stream.replay_start` are sent at once, but the bytes of a replay follow in
  slices, each sent only while the connection's queue holds little, so a client
  may subscribe any number of terminals without waiting for `stream.replay_done`
  and is never closed for it. Replays are served in the order of the subscribes,
  each to its end (`replay_done`) before the next one starts, so the terminal
  subscribed first is the first ready; a client subscribes the terminals it
  shows first. The order within one terminal (`replay_start`, bytes in offset
  order, `replay_done`, then live bytes) is as above, and a terminal whose
  replay is done receives its live output while the others still replay.
- Valid retained `from: {streamId, offset}` → `stream.replay_start
  {reset: false}` and deliver EVERYTHING from there, paginated in frames,
  without a gap and WITHOUT resetting the screen (a delta). Outside retention
  or different generation → `resync_required {firstRetainedOffset, generation}`
  and the client requests `tail`.
- Replay starts at a recording boundary (segment record); an escape sequence
  may be split between two records. This is expected: the client's terminal
  parser handles continuation. A `tail` starts at the beginning of the retained
  window and the client has already reset the screen, so reconstruction matches
  a terminal that read everything from that point onward.
- Gap in `ptyd` retention (contract 07): the engine writes a
  `gap {fromOffset, toOffset}` record in the segment, and replay delivers
  `stream.gap {fromOffset, toOffset}`; the client displays a “missing section”
  line instead of pretending continuity.
- Agent-opened terminals (contract 04 §5) arrive through `pane.update
  {kind: terminal_output, terminalId}`, not through this stream.

## 7. Errors
`error: {code, message, data: {kind, ...}}`. Stable `kind`:
`not_found`, `invalid_params`, `unauthorized`, `forbidden_role`,
`pane_busy`, `task_has_owner`, `transition_refused {reason}`,
`stale_version`, `idempotency_conflict`, `harness_unavailable`,
`needs_login`, `cursor_too_old`, `resync_required`, `slow_consumer`,
`protocol_version_unsupported`, `disk_full`, `ptyd_unavailable`,
`platform_unsupported` (the operating system the engine runs on cannot do what was
asked: for example, `servers.local.list` on Windows; the message says what),
`git_unavailable` (the engine did not start `git`, or `wt` which starts it, because on a Mac
without the Command Line Tools `/usr/bin/git` opens the system installer; the message says
what is missing and that nothing was installed. Features that do not need Git keep working,
and a later request succeeds once Git is installed),
`file_not_text` (a file the editor was asked to open is not UTF-8 text) and `file_too_large`
(it exceeds the editor's size limit); a client shows both in the editor pane, not as a dialog
(ADR 0094). `file_too_large` is also the answer to a language request about a file with more text
than its language server is given (contract 09, item 12); the file stays open and editable. Also
`too_many_open_files` (the supervisor had no descriptor left to start a pane's process with: the
person's panes need more open files than the limit of the supervisor allows; the pane that could
not start says so, and a start may pass when another pane closes, ADR 0169),
`folder_unanswered` (`folder.list` did not read the folder within `folderListTimeoutSec`, or a read
of it, or too many reads, are still running; on a Mac the engine may be waiting on a permission
question on that Mac's screen, contract 22, section 6),
`sender_unidentified` (`agent.message` from a terminal pane: the engine cannot tell that the binding is the one of the
pane the command runs in; the message says how to start the harness so that it can send, and nothing is stored,
contract 29 H6, ADR 0223),
`push_unavailable` (`push.register` while the engine cannot send alerts, §2.3; nothing is stored),
`terminal_only` (`pane.view.say` for a pane whose screen the engine cannot know: the person types in the terminal, contract 28 §5), `harness_busy` (`pane.view.say` while the engine is not told the harness waits at its prompt: the client keeps the message and sends it when the page says `idle`, contract 28 §5), `connection_limit_reached` (the `hello` of a known device that already holds the connections of section 8, §2.1),
`pairing_code_invalid` (`device.pair.decide` with a missing or wrong `approvalCode` on an engine that offers `pairing-code`, §2.2; nothing is approved, the third wrong code denies the request, and the message says how many tries are left),
`adapter_not_acknowledged` (a built-in agent that its package runner downloads unchecked,
`HarnessInfo.package` with `packageLocked` false, was asked to start without a person's
acknowledgement of that exact `name@version`: `pane.create` and `pane.harness.switch` carry it as
`acknowledgedPackage`, from the notice the picker shows; ADR 0143).
`workspace_folder_missing` (the folder of a workspace is not on the disk any more: a request that
reads the workspace, such as `project.tree.list`, `file.open` or `file.diff`, answers it, with the
message "The workspace folder is missing" and no path); a client shows it as a standing state of
that workspace with a way to close it, not as a dialog (ADR 0154).

## 8. Limits (R20) — single table, overrides every other mention
| Item | Limit |
|---|---|
| JSON body (type 1), any message including snapshot parts | ≤ 1 MiB |
| binary terminal body (type 2) | 16 B subheader + ≤ 64 KiB bytes |
| attachment body (type 3) | 16 B subheader + ≤ 256 KiB, chunked with `attachmentId` |
| prompt attachments | ≤ 20 files; sent bytes ≤ 10 MiB each and ≤ 20 MiB per prompt; inline `data` ≤ 192 KiB; thumbnail ≤ 6 KiB; over a limit = `attachment_limit_exceeded` |
| `pane.transcript` per page | ≤ 200 messages or 512 KiB |
| comments within snapshot | 20 per task (remainder through `task.comments`) |
| retained event log | 10,000 events or 7 days |
| output queue per connection | 8 MiB (control before terminal); overflow = `slow_consumer` |
| connections per device | 8; one more = `connection_limit_reached` |
| `tail` replay | 2 MiB |

**Attachment chunks.** The type 3 subheader is the 16 raw bytes of the UUID
written in `attachmentId`. Chunks for one attachment are contiguous and arrive
in order on the same connection. Their payloads are concatenated. The first
following JSON message that contains the matching `AttachmentRef` completes
the transfer and declares its MIME type, display name and total byte count.
The receiver accepts the reference only when the accumulated byte count equals
the declared decimal `bytes`; an unknown, duplicated, interleaved or
incomplete attachment fails closed. Chunks over the byte or count limit are
discarded and the request that names them fails with `attachment_limit_exceeded`,
so the connection stays open. Every committing request, successful or not,
empties the connection's pending attachments. Unreferenced bytes are
connection-scoped and are discarded when the connection closes. When a response contains an
attachment, its type 3 chunks precede that JSON response on the wire.

**Attachments of a response.** The chunks of a response's attachment and the response are queued
together (the terminal queue), while the answers to plain requests go on the control queue, which the
writer serves first (the output queue above): a plain answer, or an error, can arrive between the chunks and the
response that names them. So a client holds the chunks of an attachment until the answer that names
its `AttachmentRef` arrives, and a plain answer or an error drops nothing. A held transfer is dropped
when its answer takes it (a count that differs from `bytes` fails that answer and drops the
transfer), when its first chunk is older than `x-clientPolicy.responseAttachments.ageMs`, and,
together with every other one held, when a chunk would make more than `transfers` transfers or more
than `bytes` bytes held. An answer whose attachment is not held fails that request, never the connection.
`contracts/vectors/response-attachments.json` holds the cases, which the Swift clients and the
Rust client pass.

**Multipart snapshot (without a `slow_consumer` cycle).** `state.snapshot`
does not return the snapshot in its response. The engine opens ONE read
transaction, sends the snapshot in `state.snapshot_part {snapshotId, index,
of, section, data}` notifications (each ≤ 1 MiB; sections: workspaces,
panes, tasks, loops, requests, attention, devices, capabilities, streams), and only
then responds with `{snapshotId, cursor, parts: of}`. Parts do NOT enter the
queue's 8 MiB budget: the engine queues the next part only after the previous
one was written to the socket (reader-paced). If the connection drops midway,
the client repeats the request; parts from an old `snapshotId` are discarded.

## 9. Name mapping table (R01)
| In contracts 01–07 | Canonical name (schema) |
|---|---|
| `de`, `para`, `motivo`, `ator` | `from`, `to`, `reason`, `actor` |
| `tipo` (blocking) | `kind` |
| `frase` | `phrase` |
| `pane.attention {n}` / `task.attention {n}` | `task.attention {workspaceId, n}` (per task) and `attention.changed` (inbox) |
| `pane.loop.*` | `loop.tick`, `loop.stopped` (with `paneId`) |
| pane states | single enum from contract 05 §1 |

## 10. Outside v1
More than one Mac in the same engine; cloud relay; HTTPS through `tailscale
serve`; per-workspace event subscriptions.

## Decisions applied to the two earlier questions
1. MCP = separate thin client; rules and persistence in the engine;
   `task.next` exists in the engine (`agent` role).
2. Terminal on the same socket, with a common type-and-size header.
