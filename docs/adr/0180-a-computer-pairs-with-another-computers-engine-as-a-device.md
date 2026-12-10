# ADR 0180: A computer pairs with another computer's engine as a device

- Status: proposed, and being built by slices (contract 22, section 9). Slice F1 (this change) adds
  `deviceKind` to the contract; no computer pairs yet.
- Date: 2026-12-09
- Amends ADR 0129, rule 4 (a pairing replaces the computer a device controls: that stays the phone
  app's rule, and is not the rule of a computer). Builds on ADR 0013 and contract 06 (a paired device
  is a full remote control), ADR 0128, 0132, 0152 and 0153 (the pairing, the engine's proof, the
  comparison code, the link), ADR 0134 (the Rust client can be a device), ADR 0162 to 0164 (who may
  approve a pairing on each system), ADR 0178 and ADR 0179.

## Context

The second way a person works on two machines is two computers of their own: a laptop and a desktop
Mac. ADR 0179 reaches a Linux server through SSH, where the client arrives as a program of the
server's account. That is the wrong arrival on a Mac. There the engine tells the signed Soyeht app
from every other program of the account (`ui_attestation`), and gives only the app the decisions that
protect the person: trusting a project folder (contract 18) and approving a device (ADR 0128). A
client that came through a bridge is not the signed app, so on a remote Mac it could open no new
project folder as trusted.

The engine already has a remote client with exactly the powers wanted: the paired device. Its role
(`human_device`) may do everything the person does at the computer, a folder's trust included
(contract 08, section 2.4). It is reached over the tailnet, which two Macs of one person normally
share, it proves itself with a key at every `hello`, the engine proves itself back (ADR 0132), and it
can be revoked. The pairing is approved in the signed app, by a person who compares a code on both
screens. Both client stacks can already be that device: `soyeht-client` has `device::pair` and
`Engine::start_device` (for Android), and the shared Swift client has `PairingSession` and
`DeviceIdentity` (for the iPhone).

What stands in the way is small: the pairing speaks of an "iPhone or iPad" everywhere, the approving
side cannot tell what kind of thing asks, and a device is written as having one computer.

## Decision

- **A computer may be a paired device of another computer's engine.** It pairs with the link as text
  (the remote computer shows it; the QR is for cameras), shows the comparison code, and is allowed in
  the remote computer's signed app. Nothing in the handshake, the proofs or the role changes.
- **The device says what it is.** `pair.begin` carries `deviceKind` (`phone`, `tablet`, `computer`).
  The engine keeps it with the device and gives it back in the pending request, in
  `device.pair_requested` and in the device (`kind`). The approval then reads "Allow access for the
  computer …", and the list of devices shows the kind beside the name. A device that sends no kind is
  shown as before. The words are the clients' own (`x-clientPolicy` texts, added with the first client
  slice); the engine stores the value and decides nothing by it.
- **A computer keeps one credential per engine.** Pairing with a second machine keeps the first. The
  credentials live where the system keeps secrets, each under the id of its engine.
- **The rules of approval stay.** On macOS only the signed app opens the pairing window and decides
  (ADR 0162, 0163). On Linux the person types the code the device shows (ADR 0164), which needs the
  Linux window today. On Windows nothing pairs. So in this version the remote machine of this route is
  a Mac, or a Linux computer with a screen; a Linux server without one takes the route of ADR 0179.
- **The approval says how much it gives.** A paired computer can type in every terminal and answer
  every agent of the machine, as a phone can. When two computers pair in both directions, each
  controls the other, and losing one is losing both; the sheet says in one line that the device will
  be able to do everything the person can do at this computer.

## Consequences

- The pairing sheets, the device list and the getting-started guide stop saying "iPhone or iPad" where
  any device is meant.
- The `paired` route needs the tailnet on both computers, as the phone does (contract 06). Two
  computers with no tailnet between them are not connected by this route.
- A device's kind is a claim of the device, shown to the person beside the comparison code, and
  nothing is granted or refused by it. A program that pairs as a "phone" from a computer gains nothing:
  the role is the same.
- The kind is kept in the record of the device and of the pending request, which are stored whole,
  so the store's schema does not change; a device paired before it has none.
- Whether a paired computer may register as the web host of a remote engine (contract 11) is not
  decided here: a remote engine's web panes are not offered in this version (contract 22, section 7).
