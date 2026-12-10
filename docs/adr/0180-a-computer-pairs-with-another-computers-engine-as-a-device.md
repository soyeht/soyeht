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
- **The device says what it is.** `pair.begin` carries `deviceKind` (`phone`, `tablet`, `computer`),
  as text: the engine keeps a value it knows and keeps no kind for any other, so a kind a later
  device sends never fails a pairing with an older engine. The engine gives the kind back in the
  pending request, in `device.pair_requested` and in the device (`kind`). The approval then reads "Allow access for the
  computer …", and the list of devices shows the kind beside the name. A device that sends no kind is
  shown as before. The words are the clients' own (`x-clientPolicy` texts, added with the first client
  slice); the engine stores the value and decides nothing by it.
- **A computer keeps one credential per saved machine.** Pairing with a second machine keeps the
  first. A credential lives under the client's own record of the machine, never under an id the
  other side sends: in the Keychain on Apple systems, and on Windows and Linux in a file that only
  the account can read.
- **A link that opens the app asks first.** A computer takes the pairing link as pasted text. If it
  also registers the link's scheme, a link another program opens is held and asked about, as on a
  phone (ADR 0129, rule 4).
- **Removing a machine revokes the computer there.** The client revokes its own device on the engine
  and then forgets the credential; when the machine cannot be reached it forgets it all the same and
  says that the computer stays listed there until it is revoked.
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
- On an engine that asks for the person's code (ADR 0164) a computer meets two rules made for phones.
  One tailnet node is one device, so a second Soyeht on the same computer cannot pair with that
  engine. And the node of a revoked device is refused for 24 hours, so a computer removed from such
  a machine cannot pair with it again that day; the client says so before it removes.
- On Windows and Linux the credential is a file of the account. Any program of the account can copy
  it, and a copy is the device until the device is revoked. It is the same exposure as the account's
  SSH keys, and the reason the list of devices on the remote computer names every one.
- A device's kind is a claim of the device, shown to the person beside the comparison code, and
  nothing is granted or refused by it. A program that pairs as a "phone" from a computer gains nothing:
  the role is the same.
- The kind is kept in the record of the device and of the pending request, which are stored whole,
  so the store's schema does not change; a device paired before it has none.
- Whether a paired computer may register as the web host of a remote engine (contract 11) is not
  decided here: a remote engine's web panes are not offered in this version (contract 22, section 7).
