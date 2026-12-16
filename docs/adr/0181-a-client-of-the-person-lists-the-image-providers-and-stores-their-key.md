# ADR 0181: A client of the person lists the image providers and stores their key

- Status: accepted
- Date: 2026-12-10
- Builds on ADR 0166 (the avatar and its image catalogue), ADR 0078 and contract 06 (the engine listens
  on loopback and the tailnet only), ADR 0128 (what a paired device may do), contract 19.

## Context

Making an avatar's face needs an image provider, and a cloud provider needs the person's own key. The
catalogue and the key vault belong to the engine's computer and were reached only by `soyeht avatar
providers` and `soyeht avatar key set`. A person on the phone, the iPad or another computer had no way
to see the choices, read what each provider receives, or give a key. The product rule is that the
person's devices have full control of the computer they are paired with, so an unaligned restriction
here would make "make a face" a terminal task.

## Decision

1. `avatar.providers` lists the catalogue with what the screen must say before the first use: where it
   runs, what it receives, its license, whether it needs a key, whether the engine holds one (a
   boolean and the addresses it holds one for, never the key) and the defaults of the address and the
   model.
2. `avatar.provider.key.set` and `avatar.provider.key.clear` store and forget a key from any client of
   the person (`human_local`, `human_device`; `forbidden_role` for an agent or a chief). The engine
   writes it to the vault `soyeht avatar key set` uses, bound to provider and address as there. The
   key is not echoed, logged, evented, snapshotted or put in a receipt.

## Why this is safe enough

- The channel is the paired one: loopback, or the tailnet's encrypted link (ADR 0078). The engine
  never accepts the call from a program that has no person's role.
- The key is one value in one file, owner-only. The engine holds it as a `Secret` only for the call.
  The programs that use it read the vault themselves, so it is on no command line.
- No idempotency receipt exists for the call: a setting repeated is the same setting, and a receipt
  would hold a fingerprint of the key.
- A device that is paired can already run anything the person can at the computer, `soyeht avatar key
  set` included (contract 08, section 2.4): the call gives it no power it did not have through a
  terminal.

## Not decided here

Reading a key back (no client may), a key for a provider that has left the catalogue (the command line
clears it) and sharing a key between two engines (each engine has its own).
