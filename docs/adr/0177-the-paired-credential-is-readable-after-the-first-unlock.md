# ADR 0177: The paired credential is readable after the first unlock

- Status: accepted. Part of slice W2 of the Apple Watch work (ADR 0176).
- Date: 2026-12-09

## Context

The iPhone app keeps the access it was given when it paired with the person's computer (ADR 0132) in the
Keychain, with the class `WhenUnlockedThisDeviceOnly`: it can be read only while the phone is unlocked. That
suited an app that is used with the screen on.

The watch relay (ADR 0176) asks the phone's app to work with the phone locked in a pocket. A message of the watch
starts the app in the background, which must read the credential to connect to the computer. While the phone is
locked the system refuses that read, so the app would answer the watch and be unable to reach the engine.

## Decision

- The credential is saved with the class `AfterFirstUnlockThisDeviceOnly`, the standard class for an app that has to
  work while the phone is locked. It is readable from the first unlock after a restart until the next restart, and it
  never leaves this device: no backup, no other device, the same two promises as before.
- An item saved with the old class is changed to the new one the first time the app reads it, which happens with the
  app in front and the phone unlocked (`CredentialVault.load`). A phone that has not been updated and unlocked since
  the app was updated keeps the old class until it is.
- The keys of the cloud voice providers (`ProviderKeyVault`) keep `WhenUnlockedThisDeviceOnly`. A sentence for the
  watch from a cloud voice cannot be rendered while the phone is locked, and goes to the watch as text with no sound;
  the voice that needs nothing from the Keychain (the system's and the local ones) is not affected. Widening that class
  is a decision of its own, because those keys are the person's accounts with other companies, not access to their own
  computer.

## Consequences

- An attacker who has the phone, unlocked it once since it started, and can read the Keychain of a running app (not
  a thing the system allows without the device's passcode and a jailbreak) could read the credential while the phone is
  locked. The credential is useful only on the tailnet of the person's own computer, and the computer revokes a device
  by its list of devices.
- The watch is a client of the phone, not of the computer; it has no credential of its own (contract 21 section 14).
