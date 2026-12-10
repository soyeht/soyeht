# ADR 0176: The watch is a companion the phone serves

- Status: accepted. Slice W2 of the Apple Watch work (ADR 0166, "The workspace avatar on the Apple Watch"). It adds
  a contract between two apps of one person, a target of `apps/shared` that builds for watchOS, a group of
  `x-clientPolicy`, and the phone's side. It adds no method, event or capability to the engine, and no watch app
  (slice W3).
- Date: 2026-12-09

## Context

The owner wants the avatar of each workspace on the Apple Watch, on every watch the current watchOS supports: the
face alive, the avatar's reply spoken in its own voice, and the person answering from the wrist. The study of the
watch (private, 2026-11-17) found:

- The watch cannot be a client of the engine. The engine listens only on the tailnet and loopback; a watch cannot be
  a tailnet node (no packet tunnel provider on watchOS); and the engine's transport is a WebSocket, which watchOS
  blocks for a normal app (TN3135). The BSD sockets API does not work there at all.
- What a watch app can do is talk to the app of the same bundle family on the paired phone over WatchConnectivity,
  which is Apple's own model for a dependent watch app.
- The avatar package, the speech providers (and their keys) and the pairing are on the phone already, and the watch
  has no microphone API a third-party app can use for speech recognition. It has the system's text input.

## Decision

- **The watch is a dependent companion of the phone's app and not a client of the engine.** The phone relays a narrow
  surface: the workspaces that have an avatar, the avatar package, the state of the agent, the text of its reply and
  its sentences with their rendered audio, a question the agent asks. The watch sends back the person's text, a stop,
  an answer to a question, and what it needs to ask (the face, the next sentence). The watch has no credential and no
  entry in the engine's list of devices.
- **The relay has a contract of its own, `docs/contracts/21-watch-relay.md`, a vector file and a group of
  `x-clientPolicy`.** It is not the engine's protocol and adds nothing to `contracts/protocol.json` but the group of
  numbers the two clients share. The messages are small and versioned; a version that both do not speak is a message
  to the person, not a crash; an addition is not a version. The envelope is a property-list dictionary with JSON
  fields, so that a Wear OS app, which would be the same relay over its own link, reads it with no extra library.
- **The rules are a target, `SoyehtWatchRelay`, that builds for watchOS.** It holds the envelope, the kinds and their
  limits, the version rule, the ordering rules, the audio chunks and their assembly, the bundle of a face package,
  the text clips and the reply coalescer. The watch app and the phone's side both link it; the cases that any
  implementation must agree on are in `watch-relay.json`.
- **The phone's side is `WatchRelay` in `SoyehtClient`,** over three seams: the link (`WatchTransport`, which the app
  implements over `WCSession`), the package source (`WatchFaceSource`, which the library of ADR 0166 slice 12
  implements) and the voice (`WatchSpeechSource`, which the phone's voice providers implement). The app's file stays
  a thin owner of the session. The relay reads the avatar pane's replies through the session that the pane already
  uses (`AvatarPaneSession.onReply`), so it inherits what that session knows about history, cancellation and a
  connection that began again.
- **The voice is rendered on the phone,** in the voice the workspace's binding names, and sent as sentences. A watch
  that spoke with another voice would be another character, and a cloud key would have to live on the watch. The audio
  is a WAV file of 16-bit mono samples at a rate chosen for a watch's speaker, cut into chunks, because that is the
  codec the shared code already reads and writes; a compressed one is a later codec name in `hello`.
- **The person answers with the system's text input, a stop and a tap.** No microphone, no recognizer and no permission
  prompt on the watch in v1.
- **Speech is paced by the watch.** The phone keeps a small number of sentences ahead of what the watch has played, so
  that a long reply does not fill a watch's memory or its radio.
- **Order is by what each message needs.** A state or a text is the latest word and carries a sequence; a sentence has
  its own number and its chunks their indexes; a command has a key when a repeat would do harm. Nothing relies on the
  system's order of delivery.
- **When the phone is not reachable the watch shows the last face, still, and says so.** Nothing is queued for a watch
  that cannot be reached and nothing is replayed when it returns: the current state and the current reply are enough.
- **More than one watch is served by session,** with speech to the one that spoke last.
- **The watch's own lock is the guard.** The watch has no credential and the relay adds no second lock: whoever can
  use an unlocked, worn watch can type a prompt, stop the agent and answer a question the watch showed in full, as
  whoever holds an unlocked phone can. The assumption is the watch's passcode and wrist detection.

## Consequences

- The watch works only with the phone in reach and the phone's app installed and paired. A watch that works alone
  needs a way into the engine from outside the tailnet, which is a network decision of its own (contract 06) and not
  made here.
- The first message after the phone's app has been suspended is slow: the app starts, connects and reads the state
  before it answers. How long the app lives after the watch wakes it is not documented and is measured in W0; the
  contract holds a background task while a session is on and a keep-alive, and says what the person sees when it is
  not enough.
- Sizes and times (the largest message, a chunk, the wait for a chunk, the sentences ahead) are numbers of the policy
  and may change when W0 measures them. Changing one changes the vectors that name it, in the same change.
- The phone holds the face package twice for a moment (the folder and the bundle) and writes the bundle to a temporary
  file for the transfer.
- The relay carries the text the agent writes to the person. It carries it on the person's own devices and nothing
  more than the phone's own screen shows; the watch is another screen of the same person and the same trust.
- A second client of the relay (the Android app and a Wear OS watch) implements the same envelope over its link and
  passes the same vectors; the contract then moves to `contracts/` as a generated form.

## Alternatives considered

- **A direct path from the watch to the engine.** Not possible with what exists (above). With an HTTP surface on the
  engine reachable from outside the tailnet, an own credential for the watch and TLS it would be possible, and the
  relay's messages could ride it. It changes the network boundary of ADR 0078, which the owner has not asked for.
- **Tunnelling the engine protocol through the phone.** The shared client does not compile for watchOS, expects the
  whole snapshot, and the watch shows one face. A narrow relay is less code and less radio, and one place where the phone
  decides what the watch may do.
- **The watch's own voice.** No transfer of audio, but another voice than the one the avatar has on the phone and the
  Mac. It remains the fallback if the transfer measures badly.
- **Dictation on the phone with audio from the watch.** Needs a microphone on the watch, a recognizer in a backgrounded
  phone app and an audio session shared between capture and playback: three unknowns. It is the next version.
