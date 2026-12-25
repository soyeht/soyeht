# ADR 0132: The engine proves itself to a paired device

- Status: accepted
- Date: 2026-11-01

## Context

A paired device proved itself to the engine with a signature over the connection's nonce, the
engine's id and its token (ADR 0002). The engine proved nothing in return: the id it sent in the
challenge is public (it is in the pairing link), so a server at the address the device dials could
answer as the engine. The transport is a plain WebSocket over the tailnet, with no certificate to
check.

## Decision

**The pairing link carries the engine's key.** The engine has an Ed25519 signing key, made on first
start and kept with its database (the `engine_key` metadata entry). The pairing link adds
`engineKey`, its public key, and the device pins it in its credential.

**Pairing is signed.** `pair.begin`'s answer carries `engineProof`, the engine's signature of the
request, the challenge and the device's key. The device checks it against the key of the link before
it proves that it knows the code, so a server that is not the engine the QR named is not paired with.

**The code is not sent to the server dialed** (amended 2026-12-21). `pair.begin` comes before the
engine's proof, so whatever answers at the address reads it. It used to carry the window's code, which
made the proof of `pair.prove` prove nothing that the server did not already hold: with the code, a
program at that address could open its own request on the real engine and prove it, leaving only the
person's approval (ADR 0128) between it and a device. `pair.begin` now names the window by
`codeId = SHA-256("soyeht-pair-window-v1" || code)`.

What the server dialed learns before it proves anything: the device's name, kind and public key, and
`codeId`. None of it is secret from that server. The code is 32 random bytes, so `codeId` does not give
it back; `codeId` does let that server open a request on the real engine while the window is open, which
nothing can prove without the code and which therefore never reaches the person. It can also relay the
whole exchange between the device and the engine (below). The person's approval remains the gate.

The link says which to send, not the greeting: the greeting is unauthenticated, so a server could
leave a capability out of it and be sent the code. A new window's code has its last character moved off
the canonical base64url set, which no engine from before `codeId` writes; a device that holds such a
code sends `codeId` and never `code`, with no fallback when the server refuses it. The mark is in the
two low bits of that character, which a canonical code leaves at 00. An engine writes 01; 10 and 11
are reserved and a device sends `codeId` for them too, so a signal put there later cannot make it
send the code. A field in the link would not do: devices from before take exactly four. A device from
before `codeId` sends the code, as it did, and the engine takes it; a new device with the link of an
older engine does the same.

**Every connection carries a proof of the engine.** The device adds a nonce of its own to `hello` and
signs both nonces (`soyeht-hello-v2`); the engine's `welcome` carries `engineProof`, its signature of
both nonces, its id and the device's id. The device closes the connection, with an explanation, when
the proof is absent or wrong. Both nonces are fresh per connection, so an answer cannot be replayed
from another connection. The bytes are in `contracts/vectors/engine-proof.json`, which the engine and
the shared Swift client both pass.

The order matters: the device sends `deviceToken` and its own proof in `hello` before it has checked
the engine, because the engine's proof answers that `hello`. The token alone is not enough to connect
(the engine also needs the device's signature, made with a key that never leaves the phone), but a
server that is not the engine does see the token.

A proof that does not verify ends the connection as `not_your_mac`, not as a refusal of the saved
access: the device says "this is not your computer" and keeps trying with backoff. Only `unauthorized` and
`engine_identity_changed` stop the reconnecting and ask the person to pair again, and neither is
authenticated: both arrive before the engine's proof (an `unauthorized` error answering `hello`, or a
different `engineId` in the greeting), so a server at a stale or borrowed address can still send one.
What it gains is a phone that asks to be paired again, never a connection or the saved access.

**Old and new meet with a reason.** A device that sends no client nonce is answered
`protocol_version_unsupported` with "update Soyeht on this device"; its reconnect loop shows that
text. A device that finds no proof in `welcome` shows "update Soyeht on the Mac" and stops pairing
or connecting. A credential saved before this ADR has no engine key: the device asks the person to
pair again (`engine_identity_changed`). Nothing falls back to the old handshake.

## The engine key and the database

The key lives and dies with the database (the `engine_key` metadata entry). Restoring a backup of the
database restores the key, and the phones paired in it keep working. Recreating the database makes a
new key, and every phone has to pair again. The upgrade that introduces this ADR is such a break for
the phones already paired: they have no engine key, so each is asked to pair again (see the
changelog).

## What this does not do

**The proof is not tied to the channel.** It shows that the server holds the engine's key; it does not
say that the connection is the one the phone dialed. A program that relays the whole connection between
the phone and the real engine forwards the engine's own proof, passes the check, and sees everything.
Only a server that does not hold the key is stopped. Nothing here encrypts the connection:
confidentiality on the path is the tailnet's, and a channel keyed from the same keys is a separate
decision.
