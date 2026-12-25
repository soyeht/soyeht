# Contract 21 · The watch relay

Status: v1, slice W2 of the Apple Watch work (ADR 0176, which builds on ADR 0166). The rules are the
`SoyehtWatchRelay` target of `apps/shared` (it builds for watchOS, as `SoyehtAvatar` and `SoyehtVoice` do); the
phone's side is `WatchRelay` of `SoyehtClient` and the link in `apps/ios`; the watch app is slice W3 and builds
against this document. Vectors: `contracts/vectors/watch-relay.json`. Numbers: the `watch` group of
`x-clientPolicy` in `contracts/protocol.json` (`ClientPolicy.watch...` in Swift, `client_policy::WATCH_...` in
Rust), which this document names and does not repeat.

The watch is a **dependent companion of the phone's app**, not a client of the engine. The phone keeps the
pairing, the tailnet connection, the engine protocol, the voice and the avatar package; the watch draws the face,
plays the speech the phone rendered and sends back what the person typed or tapped. The watch holds no credential,
is not in the engine's list of devices and is cut off when the phone is revoked. This contract adds no method, event
or capability to the engine: it is what the two apps of one person say to each other, and the engine sees a prompt
of the phone.

## 1. The link

The two apps talk over WatchConnectivity (`WCSession`). What each part of the system's link carries:

| Link | Used for | Why |
| --- | --- | --- |
| a message with a reply (`sendMessage`) | every kind of section 5 except the list's second copy and the face | the only call that wakes the phone's app from the watch, and the one that answers at once |
| the application context | the list of workspaces (`workspaces`), always the latest | it survives the phone's app not running and is there when the watch starts |
| a file transfer | the face package | queued, large, and the system retries it |
| the queued user info, and a message of plain bytes | nothing | they are late or unordered, and the relay does its own ordering |

The phone sends a message only while the watch's app is reachable; the system reports that, and the relay treats it
as the fact (section 11). The phone never wakes the watch.

## 2. The envelope

A message is one dictionary of property-list values:

| Key | Type | Meaning |
| --- | --- | --- |
| `v` | integer | the version of the message (section 3) |
| `k` | string | the kind (section 5) |
| `e` | string | the session (section 4) |
| `s` | integer, optional | the place of the message in its sender's stream (section 4) |
| `j` | bytes | the kind's fields as a UTF-8 JSON object, `{}` when it has none |
| `b` | bytes, optional | raw bytes, for the audio chunk |

A receiver ignores a key it does not know. The whole message weighs `watchMessageBytes` at most (the bytes of every
key and value, an integer counting eight): the sender checks it and the receiver refuses what is over. The system's
own ceiling is not documented and is a W0 measurement (section 16); this number is under every figure reported.

Fields are JSON because a later client of the relay (a Wear OS app) reads them without a property-list library, and
audio travels as raw bytes in `b` because Base64 would cost a third more of a slow link. A receiver ignores a field it
does not know and treats an optional field that is absent as absent. Text counts in Unicode scalars, as the voice loop's
does. Every limit of section 5 is checked when a message is sent and when it is read, and a message past one is not
read. An addition needs no version, so a receiver tolerates a value it does not know where a value is a name: an
engine status the phone sends that the watch does not know is shown as the computer not being reachable, and a word
timing of a kind it does not know is left out. `e` has at most `watchSessionChars` characters, and an integer of the
envelope is an integer, never a boolean.

## 3. Versions

`watchVersion` is the highest version this client speaks and `watchMinVersion` the lowest. A change that only adds
(a field, a kind, a code) does not change the version: receivers ignore what they do not know, and an unknown kind is
answered `ok: false, code: "unknown_kind"` and ignored. A change that takes something away or changes a meaning raises
the version, and the new client speaks the old one too for as long as `watchMinVersion` says.

- `hello` is read whatever its envelope's `v`, because it states the range the watch speaks (`minVersion` to
  `version`). The phone answers with `welcome`, whose `version` is the highest in both ranges, and from then on both
  sides write that number in `v`.
- When the ranges do not meet, the phone answers `ack` with `ok: false, code: "unsupported_version"` and `versions`
  (the range it speaks); the watch shows that one of the two apps needs an update, naming which when it can tell
  (its own range is above the phone's: the phone's app is old).
- A message of any other kind whose `v` the receiver does not speak is answered the same way and not read. An `ack`
  that carries `unsupported_version` is read whatever its `v`, since it is the answer to a message the sender could not
  read.

## 4. Sessions, order and repeats

**A session** begins when the watch sends `hello`: it makes a new random `e`, which every message of both sides
carries until the watch sends `bye` or a new `hello`. A receiver drops a message of another `e` (it is late news of a
session that is over). The one exception is the copy of `workspaces` in the application context (section 1): it carries the
`e` `context`, has no sequence, and a watch reads it before any session is on, to show the list and the faces it
holds; once a session is on, only that session's messages apply. A face package (`face`) is taken whatever `e` it
carries, because it is named by its hash and is the same file in every session. The phone answers a message of an `e` it does not know with `hello_needed`.

**Sequence.** Each side numbers the messages of its session from 1 in `s`. The kinds whose latest word wins
(`select`, `workspaces`, `state`, `reply`) are applied only when their `s` is higher than the highest applied of the
same kind (a `state` and a `reply` of the same kind and workspace: one workspace's reply does not make another's state
stale), so one that arrives late, after a newer one, is dropped. Every other kind is applied whatever its `s`: a command is not lost
because a later one overtook it.

**Numbers of their own.** A sentence has `n` (1, 2, ... in the order to play, in the session), and its audio chunks
name it and their index; the watch plays by `n` and puts chunks by index (section 7), so these kinds do not depend on
the system's order of delivery.

**Repeats.** A message that has an answer is sent again by the watch when the answer did not come. `prompt` carries a
`key`, and the phone takes a key once (it remembers the last `watchPromptsRemembered` of each watch, not of each
session, so a repeat after a new `hello` is still known) and answers a repeat as it did the first time, waiting for the
first one's result when it is still in flight. The keys live in the phone app's memory: after the app is
terminated and started again a repeat may be sent to the agent a second time, a limit this version accepts.
`permissionAnswer` is the same by `requestId` (a question is answered once, and a repeat gets the first answer), and
`select`, `stop`, `faceRequest`, `speechPlayed` and `ping` are safe to repeat.

## 5. The kinds

The watch sends these. Each has a reply in the same call: `ack` unless it says otherwise.

| Kind | Fields | Meaning | Limits |
| --- | --- | --- | --- |
| `hello` | `watchId`, `version`, `minVersion`, `codecs` | begins a session. Reply: `welcome` | ids up to `watchIdChars`; codecs: 1 to 8 names; `wav` is among them |
| `select` | `workspaceId` | the workspace the watch shows. Reply: `state` of that workspace | |
| `prompt` | `workspaceId`, `key`, `text` | the person's words, which become the workspace pane's next prompt (origin the person's) | `watchPromptChars`, not blank |
| `stop` | `workspaceId` | the person stopped the avatar: the phone stops the agent's turn, or the person's words that still wait, and its own speech for the watch, as the phone's own stop does | |
| `permissionAnswer` | `workspaceId`, `requestId`, `optionId` | the answer to a question of the agent | |
| `faceRequest` | `faceId` | asks for the face package of a face id of `workspaces` | |
| `speechPlayed` | `n` | sentence `n` was played to its end or dropped, which frees `n` and every sentence below it: the phone may send more | |
| `ping` | none | the watch is still showing the conversation | |
| `bye` | none | the watch is done: the phone stops serving it | |

The phone sends these. Only `welcome` and `ack` are replies; the rest are sent when the watch is reachable, and the
watch answers each with an `ack` the phone does not wait on beyond the call.

| Kind | Fields | Meaning | Limits |
| --- | --- | --- | --- |
| `welcome` | `version`, `codec`, `engine`, `workspaces`, `more`, `selected`, `state`, `reply` | the answer to `hello`: the version and the audio codec agreed (the first of the watch's list that the phone makes), whether the engine is reachable, the workspaces that have an avatar, the one shown, its state and the text of its latest reply | |
| `workspaces` | `engine`, `workspaces` | the list changed (a workspace opened, closed or got another avatar, the engine was lost or came back). Also the application context | `watchWorkspacesMax` entries, and `more` is true when the phone has others it did not list; each: `workspaceId`, `name` (`watchNameChars`), `avatarId`, `faceId` and `faceBytes` when the phone holds a package |
| `state` | `workspaceId`, `working`, `notice`, `ask` | what the workspace's agent is doing, a failure in words, and the question it waits on | `watchNoticeChars`; the question: `requestId`, `title` (`watchAskTitleChars`), `detail` (`watchAskDetailChars`), 1 to `watchAskOptionsMax` options, each `optionId`, `kind`, `name` (`watchAskOptionChars`) |
| `reply` | `workspaceId`, `replyId`, `text`, `clipped`, `final` | the text of the agent's latest reply as it grows: the whole of it so far, as the voice would say it (its speech text), not what is new | the end of the text when it is longer than `watchReplyChars` (the cut starts at a whole word), and `clipped` says so |
| `sentence` | `workspaceId`, `replyId`, `n`, `text`, `speech` | a sentence to say | the speech text's sentence limit; `speech` is absent when the phone could not render it |
| `speechChunk` | `n`, `index`, body | a part of the audio of sentence `n` | section 7 |
| `speechStop` | `upTo` | sentences up to `upTo` are not to be played | |
| `face` | `faceId`, `avatarId`, `bytes` | the metadata of a file transfer: the face package (section 8) | |

`ack` carries `ok` and, when `ok` is false, a `code`. The codes: `hello_needed` (the session is unknown),
`unsupported_version`, `unknown_kind`, `malformed` (the message is past a limit or has no field it needs),
`unknown_workspace` (the phone has no avatar for it), `unknown_request` (the question was answered or has
expired), `engine_offline` (the phone cannot reach the engine, so the prompt was not taken: the watch keeps what
the person typed and offers to send it again), `no_face` (the phone holds no package for that face id) and
`refused` (the phone will not do it, for a reason the person sees on the phone).

## 6. What a person sees, and where each part comes from

The watch holds no rule of its own about the avatar's state. Its face follows:

| Face | When |
| --- | --- |
| listening | the text input is open |
| speaking | a sentence is being played, or one is announced and its audio is on the way |
| thinking | `working` of the latest `state` is true and nothing above |
| idle | none of the above |
| still, with the line "iPhone not reachable" | the system says the phone is not reachable (the watch's own rule), or `engine` is `offline` ("the computer is not reachable") or `unpaired` |

The watch keeps the last face it drew when it cannot reach the phone and draws it still. It does not guess a reply.

## 7. The reply and the speech

The phone follows the workspace's avatar pane (the replies of the agent that are for the person, as `AvatarPaneSession`
reports them) and does for the watch what the voice loop does for the phone: it cuts the reply into sentences
(`ReplyFeed`), drops what was in the pane before the watch's session began or was said before a stop (`AvatarSpeechGate`)
and renders each sentence in the avatar's voice, with the provider the workspace's binding names. It does not render
for a watch that did not send `hello`, and it stops when the session ends (section 11).

- **Text.** `reply` messages follow the reply as it grows, at most one each `watchReplyIntervalMs`, the first text of a
  reply and its end at once, and what is held back goes when the interval is over (`WatchReplyCoalescer`).
- **Sentences.** The phone sends `sentence` with a number `n` (1 up, in the session) and, when it rendered the audio,
  `speech`: the codec, the sample rate, the number of bytes and chunks, and the voice's own word timings when it has
  them (at most `watchTimingsMax`, in milliseconds from the start; absent otherwise, and the watch finds the timings in
  the audio as the phone does).
- **Audio.** `wav`: the 16-bit mono PCM file of the voice loop (`WaveAudio`), at `watchSpeechSampleRate`, at most
  `watchSpeechBytes` for a sentence. It is cut into `chunks` of `watchSpeechChunkBytes`, the last one shorter, sent in
  order each in one message and waiting for the answer to each before the next. A compressed codec is not part of v1;
  it joins when a measurement on a watch says it plays, as a codec name in `hello` that the phone sends only when
  it is named there.
- **Flow.** The phone keeps at most `watchSentencesAhead` sentences sent and not yet `speechPlayed`: a long reply
  does not fill the watch. The watch sends `speechPlayed` for a sentence when it ends, when it drops it, and at once for a
  sentence that came with no audio. It frees that sentence and every one below it. A sentence the phone could not
  send is not owed: the phone frees it itself and drops what waits behind it for that watch.
- **Putting it together.** The watch opens a sentence when it reads `sentence` with a `speech`, and closes it when all
  its chunks have come (`complete`), or when a chunk does not fit its place (`dropped`), or when
  `watchSpeechChunkWaitMs` goes by with no chunk (`dropped`). A chunk that arrives twice changes nothing and one for a
  sentence that is not open is ignored. It plays the sentences it holds in ascending order of `n`, one at a time, and a sentence that
  was dropped is still shown as text. The numbers can skip (a sentence the phone could not send, a workspace that was not
  shown): the watch never waits for a number it does not hold, only for the audio of a sentence it was announced, and a
  sentence announced below one that already played is not played. It does not play a sentence whose `n` is at or under a `speechStop`'s.
- **Stop.** The person taps stop: the watch stops playing and sends `stop`. The phone decides what that
  stops, in the same place as its own stop (contract 20 section 6: words that still wait are taken out, a turn that
  runs is cancelled, and nothing is when only the voice plays), stops sending, and sends `speechStop` with the last `n` it sent, and the watch drops what it holds up
  to it. What the agent says after that, from the same turn, is not spoken, and its text is still shown.
- **History.** Nothing that was said before the session began or while the watch was away is replayed. The watch
  shows the state it is told and the text of the reply that is current.

## 8. The face

The phone holds the avatar's package (ADR 0166 section 6). The relay does not read its format: it moves the files.

- **A package source.** The phone's side asks a `WatchFaceSource` (a protocol in `SoyehtClient`) for the folder of the
  package of an avatar. What the phone draws today is `AvatarFaces`; the library of slice 12 implements the protocol
  when it lands. The source holds the package or does not.
- **The bundle.** The files of the folder are packed in one file, in the order of their paths, by the rule of
  `WatchFaceBundle` (a four-byte magic, a count, then each file's path, size and bytes; vector `bundle`). Its id is
  the SHA-256 of the bundle in lowercase hexadecimal: the same files make the same id on every phone. At most
  `watchFaceFilesMax` files and `watchFaceBytes` bytes in all; a path is relative, with no `.` or `..` and no
  backslash, at most `watchFacePathBytes` bytes. A folder over those is not offered (the workspace has no `faceId`).
- **The reference.** A workspace entry names its `faceId` and `faceBytes`. The watch compares the id with the ones it
  holds and, for one it lacks, sends `faceRequest`. The phone answers `ack` and queues one file transfer for that id
  (a second request for an id already queued adds nothing), with `face` as the file's metadata.
- **On the watch.** It checks that the SHA-256 of the file is the `faceId`, unpacks the bundle, and loads the folder
  with the avatar loader, which applies the package's own limits. A file that fails any of these is thrown away and
  the watch asks again once. It keeps the faces of the workspaces in the list and drops the others.
- **Size.** v1 sends the package as the phone holds it and the watch reduces it when it loads, as the renderer
  already does for a smaller picture. A reduced package made by the phone is a later change, if W0 says the watch
  loads too slowly.

## 9. Questions of the agent

The state of a workspace carries the question the agent waits on, when there is one, with the answers the engine
offers. The watch shows the title, a short detail and one button for each option. `permissionAnswer` answers it as
the phone's own answer does. A `state` without a question closes the one the watch shows (answered on the phone or the
Mac, or expired). A person is never asked to approve what the watch could not show: the phone sends the question only when all of
it fits (the title; the detail, which holds the command the agent wants to run, the target path, the execution details
and the tool's arguments as well as the engine's own detail; at most `watchAskOptionsMax` options, each name within its
limit; and no file changes or omitted preview). The phone answers an answer only for a question it sent in that form. Otherwise `ask` is absent and the `notice` says that a
question waits on the phone, which shows the whole of it.

## 10. The workspaces

The workspaces on the list are the open ones that have an avatar binding. Their order is the phone's. `selected` in
`welcome` is the one the watch showed last, when it is still on the list, else the first. The phone follows a
workspace's replies for a watch from `select` (or `welcome`) until `bye` or the idle time.

## 11. The phone in the background, or locked

The phone's app does not run while it is in the background, except for what the system lets it do, and how long the
system lets it run after the watch wakes it is not documented. The relay is written to need little of it, and the
numbers are measured in W0 (section 16):

- A message of the watch wakes the phone's app, which answers it. `hello` and every command are such messages. The
  phone does not wake the watch, and does not queue a sentence for a watch that cannot be reached.
- While a session is on the phone holds a background task for it, asked for again with every message (a task the system
  ended is begun again), and released at `bye` and after `watchIdleMs` with no message from the watch. The watch sends `ping` each `watchKeepAliveMs` while it shows the conversation, and every
  `ping` answers, which wakes the phone again if it was suspended.
- The engine connection of the phone is its own, and the phone's app does not keep it in the background for the phone's
  own screen. A message of a watch resumes it (and a launch by the watch, with no screen, loads the credential and
  connects), and the connection is stopped again when the last watch session ends while the app is in the background.
  So that a locked phone can read its credential, the Keychain class is `AfterFirstUnlockThisDeviceOnly`
  (ADR 0177). The message that wakes the phone is answered with the state it finds, which may be "the computer is not
  reachable" until the connection is up; the phone then tells the watch the state and the current reply as they
  come, and again when the watch's app becomes reachable after being away.
- When the phone cannot answer (suspended, off, out of range) the watch's call fails: the watch shows the still face
  with "iPhone not reachable", keeps what the person typed, and tries again on the next `ping` and the person's next
  action. It does not retry in a loop. The first command the phone answers in a live session ends the still face, with
  no change of reach for the system to report.
- A reply the agent writes while the phone is suspended is not read aloud on the watch; the watch shows the last text
  it was given. When the phone runs again it sends the current reply's text, and the sentences of what was said while it
  was away are not replayed.

## 12. More than one watch

A person may have several watches paired with the phone; the system talks to the active one. The relay does not rely
on that: every watch has a `watchId` and every session its own `e`.

- The phone serves up to `watchPeersMax` sessions at once, the one with the least recent message forgotten when a
  new `hello` would make more. Each has its own selected workspace, its sequence, its remembered prompt keys and its
  flow of sentences.
- State and reply text go to every session. **Speech goes to the session that sent the latest message**: two watches
  are not made to say the same sentence at once, and the other shows the text.
- A `hello` of a `watchId` the phone already serves replaces that session.

## 13. Failures

| What happened | What the person sees |
| --- | --- |
| the phone's app is not reachable | the still face and "iPhone not reachable" |
| the engine is not reachable (`engine` is `offline`) | the still face and "the computer is not reachable"; a prompt is refused with `engine_offline` and kept on the watch |
| the phone is not paired (`engine` is `unpaired`) | the still face and "open Soyeht on the iPhone to pair" |
| a prompt the engine did not take | the notice of the next `state`, in words, and the text offered again |
| a sentence the phone could not render | the text of the sentence, no sound |
| a sentence whose chunks did not all come | the text, no sound |
| a version the two do not both speak | "update Soyeht on the iPhone" or "on the watch" |

A failure is logged by its kind and never by its text, as everywhere in the product (the text can carry what the person
said).

## 14. Privacy and trust

- The watch has no key, no token and no engine address. Everything the engine sees comes from the phone, and the
  engine's audit shows the person's prompt as the phone's.
- What reaches the watch is the avatar's words (text and its voice), the names of the workspaces that have an avatar,
  the question the agent asks and its answers, and the avatar's package. Nothing of the person's files, terminals or
  other agents crosses.
- The audio is rendered by the provider the workspace's avatar uses on the phone. A cloud voice receives the text of the
  sentences it says for the watch as for the phone (ADR 0166 section 8); the relay adds no other party.
- The link between the two apps is the system's, which this document does not describe beyond what the API's
  documentation states; nothing sensitive is placed in the application context but the list of workspaces.
- **The watch's own lock is the guard.** Whoever can use the watch can type a prompt, stop the agent and answer a
  question that the watch showed in full, as whoever holds an unlocked phone can. The relay assumes the watch's own
  passcode and wrist detection, and adds no second lock. A watch that is lost is cut off by the phone's own revocation
  of the pairing, and a person who does not want a watch to act removes the watch app.
- There is no microphone in v1: the person's words are the system's text input, which hands the app text.

## 15. The watch app

The app is a target of the iPhone project (`SoyehtWatch`, a dependent app: its bundle identifier is the phone app's
with `.watchkitapp`, and `WKCompanionAppBundleIdentifier` names the phone app), at watchOS 11 or later, built for
`arm64` and `arm64_32`. Its version and build number are the phone app's (`release.py`). Everything it decides is
`WatchCompanion` of `SoyehtWatchRelay`; the app's files are the views, the link over `WCSession`, the player and the
stage.

- **The scene.** It asks for a session when it becomes active and sends `bye` when it goes to the background (the wrist
  dropped, the app left; not when it is only inactive, as it is under the system's text sheet), and a `ping` each
  `watchKeepAliveMs` while active. Nothing plays when it is in the background. Becoming active again closes
  the text input the face listened for.
- **The face.** The stage of `SoyehtAvatar` at a side of at most `watchFaceMaxSide`, moving by the rule of
  `docs/avatar-runtime.md` ("When a face moves") with two intervals of its own: `watchFaceIdleMs` between the steps of
  a face that listens or thinks, and of one that has just begun to wait, and `watchFaceSpeakingMs` while it speaks. A
  face that waits goes at the idle rate of `x-clientPolicy.avatar`, or at `watchFaceIdleMs` when that is slower. The
  package is the phone's, reduced as it loads. The stage does not draw
  while the watch is dimmed (the always-on display), and a face that cannot reach its phone is drawn still. The
  face is drawn at `watchFaceHeightShare` of the height of the scrolling area (it is not the whole screen), so that the
  name of the workspace and the button to reply are in view on every size of watch, and the first lines of a question
  too; on the smallest screens (40 mm) the question's buttons, and what is said, may need a turn of the crown. The name
  is a line under the face, and the button at the top is an icon (a name as long as the person made it would cover the
  clock). The watch uses a dark palette (`neoMidnightTeal`), because the system draws its clock in white. While the
  watch is dimmed, what the person said, what the avatar said, the name of the workspace and what the agent asks (and
  its answers) are not shown.
- **The sound.** A sentence's WAV file plays on the watch's speaker, in the foreground, through the player's meter: the
  mouth follows its level. A sentence that could not play is said played, as one with no sound is, so the phone goes on; one the
  person stopped is not.
- **The person.** The system's text input hands the app the person's words; what does not get through (the computer is
  not reachable, the phone does not answer, or no workspace is shown yet) stays on the screen with a button to send it
  again, and a repeat of the same text keeps its key; it does not follow the person to another workspace, and it stays through a list that is empty (a phone in a pocket) and the one that follows. When a list
  arrives and none is shown, the watch shows the workspace it showed last (kept on the watch) or else the first, and
  sends `select` (told again on the next beat when the phone did not answer, as for the workspace the person picks). Stop is shown while the avatar speaks or the agent works. A question's buttons are shown only
  when `ask` is present. The workspaces are a list to pick from.
- **The face package.** The watch asks for the face of the shown workspace when it does not hold it, checks that the
  SHA-256 of what arrives is the id it asked for, reads the bundle with the limits of section 8 and writes each file only
  inside its own folder (a path that would leave it fails the whole bundle), keeps a package whole or not at all, asks
  again once when one fails, and deletes the faces of workspaces that are no longer listed.
- **Listening.** The text input is a system sheet the app cannot observe: the face listens from the tap on the reply
  field until the text is handed over or the app is active again. That is an approximation to be looked at on a watch
  (section 17).

## 16. Not in v1

The microphone on the watch and a conversation by voice (hold to talk, hands-free); the part of a reply the person
heard before they spoke over it; a compressed audio codec; a package reduced by the phone; any path from the watch to the
engine that does not go through the phone; and a Wear OS implementation, which would speak this contract from the
Android app, the contract then moving to `contracts/` as a generated form.

## 17. What W0 measures that changes a number here

How long the phone's app runs after the watch wakes it, locked, in a pocket (section 11); the largest message the link
takes (`watchMessageBytes`, `watchSpeechChunkBytes`); the time of a message and of a chunk, and of a sentence's audio as a
whole (`watchSentencesAhead`, `watchSpeechChunkWaitMs`); whether the face's "listening" while the system's text sheet is
open follows what the person sees; the watch's frame cost and memory with the face loaded, and
whether a compressed codec plays. A result changes a number of `x-clientPolicy.watch` and, with it, the vectors that
name the number.
