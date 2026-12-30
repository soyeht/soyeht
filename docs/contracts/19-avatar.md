# Contract 19 · The workspace's avatar

Status: v1, slices 1, 2, 9b and 12 of ADR 0166 (the library, the binding, the project folder and the avatar pane,
the build of the package and its read, section 7, and the package on the clients' devices, section 8; the animation and the voice loop are other slices). Code: `soyeht_engine::avatars`,
`soyeht_store::avatars`, `soyeht_avatar_build` (the program the build runs). Limits: `avatar*` of `x-limits` in `contracts/protocol.json`.

A workspace is a project, and it has one avatar agent: a person-shaped face the person talks to by voice
or by text, thinking with the harness the person chose. This contract is what the engine stores and
serves for that: a library of avatars that every workspace can reuse, and the binding of one avatar to a
workspace with the settings that avatar needs. It adds methods, an event and a capability and changes
no existing method, type or event (ADR 0161). The pictures, the speech and the animation run in the
clients and the builder; the wire carries identifiers, settings and the bytes of a picture, never audio.

An engine offers the capability `avatars` in the `capabilities` of `welcome` and of the snapshot. A client
shows the avatar screens only when it is offered.

## 1. What is stored

**Avatar** (the library is global to the person):

| Field | Meaning |
| --- | --- |
| `avatarId`, `name` | the identifier the engine made, and the person's name for it (1 to `avatarNameChars` characters, trimmed). **Names are not unique**: two avatars may have the same one, and a client tells them apart by the picture and the date |
| `kind` | `uploaded` or `generated`: where the picture came from. An open string (at most `avatarKindChars`): a client that reads another value shows the avatar as it does an uploaded one. `preset` is reserved for the preset pack (hand-drawn illustrations, `docs/avatar-image-catalogue.md`): nothing produces it yet, and `avatar.create` refuses it until something does |
| `sourceHash` | the lowercase hexadecimal SHA-256 of the source picture |
| `imageProvider`, `imageModel` | the catalogue ids of the image provider and the image model that made the picture or built the avatar, when the person said (ADR 0166 section 2). Open strings (at most `avatarCatalogueIdChars`) that the engine keeps and does not interpret: the client's catalogue names them |
| `voice` | the default `AvatarVoice {providerId, voiceId}` of the avatar, when it has one |
| `createdAt` | RFC 3339, whole seconds |

The files of an avatar are in `<data>/avatars/<avatarId>/` (owner-only): `source.png`, the picture, written
when the avatar is made. The folder is removed, off the Core lock, when the avatar is deleted, and a folder
the library does not know (a creation that did not commit, a removal that did not finish) is removed when
the engine starts.

**The build** of an avatar, its package and its files are section 7. The package format stays unstable
(0.x, ADR 0166 section 6) until the engine's side of a build and the phone's fetch have both consumed it,
so nothing here promises that an avatar built today loads in a later version, and an avatar is not final
once built: it can be built again. The clients' fetch (section 8) has now consumed the package, so the
only consumer the format waits for is the watch.

**Binding** (one per open workspace, `AvatarBinding`):

| Field | Meaning |
| --- | --- |
| `workspaceId`, `avatarId` | the workspace and the avatar it has |
| `harness`, `model`, `effort` | what the avatar thinks with, so its pane can be started again the same way |
| `hearing` | `AvatarHearing {providerId, language}`: the speech-to-text provider and a BCP 47 tag |
| `voice` | `AvatarVoice`: the text-to-speech provider and voice; overrides the avatar's default |
| `persona` | plain text: how the avatar speaks and what the person asked of it (at most `avatarPersonaChars` characters; empty when none) |
| `revision` | a decimal that starts at `1` and grows by one with every `avatar.assign` that changes the binding |

A binding goes with its workspace when the workspace is closed (a closed workspace is never opened again),
persona included. Whether a client has voice on is that client's own preference, since it is the client
that holds the microphone: the engine does not keep it and the wire does not carry it.

**Keys.** The engine stores identifiers and settings only. A key of a speech or an image provider is never
a field of any method, never a column and never part of an event or a log line: voice providers run in
the client that has the microphone and keep their keys in that device's vault, and an image provider runs
where the avatar is built and keeps its key in the engine host's vault (ADR 0166). A request that carries
an extra field with a key in it is not rejected, and the field goes nowhere. The persona is never written
to a log either.

## 2. Methods

All are for `human_local` and `human_device`. An `agent` or a `chief` gets `forbidden_role`: the agent
allow-list of the dispatcher does not name them. Every mutation takes an `idempotencyKey`. The library is
not in the snapshot: a client reads it with `avatar.list` when it connects and again when it reconnects,
and follows `avatar.changed` meanwhile (an event it missed while away is replayed by the event cursor like
any other durable one).

- `avatar.list {}` → `{avatars, bindings}`: every avatar, oldest first, and the binding of every open
  workspace that has one.
- `avatar.create {name, kind, picture, imageProvider?, imageModel?, voice?, idempotencyKey}` → `{avatar}`.
  `picture` is an `AttachmentRef` of a PNG sent as attachment frames before the request: `image/png`, at
  most `avatarPictureBytes`, a well-formed PNG header (the signature, then the `IHDR` chunk) that declares
  neither a width nor a height of zero or over `avatarPictureDimension`. The engine reads the header and
  nothing more: it decodes no image. A blank name, a `kind` that is not `uploaded` or `generated`, a picture
  that is not such a PNG or was never sent (or is not the size the request says) and a library that holds
  `avatarCount` avatars are `invalid_params`; a picture over `avatarPictureBytes`, or a transfer over what
  the connection takes, is `attachment_limit_exceeded`. Nothing is made, and the frames of the refused request are dropped
  (`method_family::ATTACHMENTS`, which the contract derives, names the methods whose frames are dropped when they are refused; a request that takes no attachment and finds frames pending is refused and leaves them for the request they belong to). The request's identity names the picture by its content, so a retry with the same key that sends
  the same bytes again repeats the call, and another picture under that key is `idempotency_conflict`.
- `avatar.rename {avatarId, name, idempotencyKey}` → `{avatar}`; `not_found` for an unknown avatar.
- `avatar.delete {avatarId, idempotencyKey}` → `{avatarId, removed}`. An avatar that an open workspace has
  is `pane_busy`, refused by the store: the person gives that workspace another avatar first. `not_found`
  for an unknown avatar.
- `avatar.assign {workspaceId, avatarId, harness, model?, effort?, hearing?, voice?, persona?, baseRevision,
  idempotencyKey}` → `{binding}`: gives an open workspace the avatar, **replacing** its binding. What the
  call does not carry is cleared (`persona` becomes empty). `baseRevision` is the `revision` of the binding
  the caller read, or `"0"` when the workspace had none: a different one is `stale_version`, nothing changes,
  and the caller reads again (from `avatar.list` or `avatar.changed`) and decides. So a client holding an old
  copy, a phone that was offline, cannot overwrite what the computer wrote since. `not_found` for a
  workspace that is closed or unknown and for an unknown avatar. `harness` must be one of the profile's
  (`harness_unavailable` otherwise), whether or not the workspace has a pane. `acknowledgedPackage` is the
  one of `pane.create` (ADR 0143), for the pane this call starts or switches. The call also **brings the
  avatar's pane to the binding** (section 6) and answers `{binding, paneId}`:
  - a workspace with no avatar pane open that is alive gets one **started**, in the same change as the
    binding. A request that `pane.create` would refuse (`adapter_not_acknowledged`, a harness that
    cannot be resolved) leaves no binding. A pane that is created and then fails to start leaves the
    binding and the failed pane, as `pane.create` leaves a pane that failed to start;
  - a workspace whose avatar pane is open and alive gets no other. The binding is replaced and `paneId`
    names that pane, which is changed in the same call, **before** the binding, so a refusal leaves the
    binding as it was:
    - a `harness` that is not the pane's is `pane.harness.switch` (with the call's `model` and `effort`,
      and the errors of that method, `pane_busy` among them; the switch finishes after the reply, as it
      does for that method). **Until the switch ends the binding keeps the harness, model and effort the
      pane has**, and the reply says so; the end of the switch records the harness, model and effort it
      asked for, one revision on, with `avatar.changed` (nothing is recorded again when the binding
      already says so), and a switch that fails records nothing, so the binding never names a harness the
      pane is not on. A pane that `pane.harness.switch` refuses and that will not become switchable by itself
      (it asks for a sign-in, or failed) is **replaced**: after the checks that can refuse the new pane
      (a harness that cannot be resolved, a package nobody acknowledged) the old one is closed and
      another is started with the harness asked for, in the same call. The prompts the old pane had
      queued go to the new one, in order; its conversation does not. A pane that is coming back after a
      process was lost is not replaced: the switch answers `pane_busy`, and the caller tries again;
    - a `model` or `effort` that the session announces and that differs is put in the pane's requested
      options, both in one change, and the engine applies them one at a time when the pane is idle
      (`pane.config_changed`). One the session does not announce (the model it has now offers no effort)
      is not asked for, because a request for a selector the session does not offer stops the pane's
      queue; the binding keeps it;
    - a changed persona or avatar is owed to the pane's next prompt, whatever its adapter has (section
      6);
  - an avatar pane that **failed for good** (its agent is faulted, or its pane is dead) is not the
    workspace's: the call starts another, after the same checks, and closes the failed one, so a
    workspace has one avatar pane. Its queued prompts go to the new pane, its conversation does not;
  - the pane is named for the avatar, and is named again when the avatar is renamed or another avatar
    is given;
  - a `pane.harness.switch` of the avatar pane that a person asks for directly is the avatar thinking
    with another harness: the same rule records the harness, model and effort it asked for when it ends.
- `project.folder.create {name, idempotencyKey}` -> `{path}`: makes an empty folder for a project that
  is not an app or a repository (a book being read, a school subject) under `<data>/projects/`, owner-only,
  named from `name` (composed to NFC, lower-case letters and digits joined by hyphens, at most
  `projectFolderNameChars` characters; `-2`, `-3` when the name is taken, and a name Windows keeps for a
  device, `COM1` to `COM9` and `LPT1` to `LPT9` with the superscript digits included, and `CON`, `PRN`,
  `AUX`, `NUL`, gets a `project-` prefix). `path` is the
  canonical absolute path, which the client gives to `workspace.create`. `name` is 1 to
  `projectNameChars` characters after trimming; another is `invalid_params`. The engine writes nothing in
  the folder and removes nothing from it, closing the workspace included. Only a person calls it (an
  `agent` or a `chief` gets `forbidden_role`).

Building an avatar and reading its package are `avatar.build` and `avatar.package.read` (section 7). The image providers and
their keys are `avatar.providers`, `avatar.provider.key.set` and `avatar.provider.key.clear` (section 11).
Taking an avatar off a workspace without giving it another is not part of this version: a workspace that
has one keeps one until it is closed.

## 3. Events

`avatar.changed {avatarId, avatar?, workspaceId?, binding?, removed?}` is durable. After `avatar.create` and
`avatar.rename` it carries the new `avatar`. After `avatar.assign` it carries the `binding` and its
`workspaceId`, and `avatarId` is the avatar now bound. After `avatar.delete` it names the `avatarId` and has
neither `avatar` nor `binding` and carries `removed: true`: the avatar is gone. A client that has a binding replaces it by the one of
the event when the `revision` is higher.

## 4. Persistence

Migration `038-avatars.sql` (schema 38) adds `avatars` and `workspace_avatars`. An engine that is upgraded
starts with an empty library and no binding. Migration `040-avatar-builds.sql` (schema 40) adds the build
state, the failure kind, the package hash and the file list to `avatars`; every avatar starts as `none`. Closing a workspace deletes its binding in the same change.

## 5. Outside this version

The package format, the runtime and the animation (slices 3 to 5); speech providers and the voice loop
(slices 6 to 8); the frame tooling, the `soyeht avatar` commands and the `avatar-builder` skill (slice 9a);
the preset pack, which is what produces `kind: preset`; the screens (slice 10); the export and the import of
a package file (section 8). The avatar pane on the Apple clients (slice 11) is `docs/contracts/20-voice-loop.md` section 6.

## 6. The avatar pane (slice 2)

`avatar.assign` starts the pane as an agent pane of the binding's harness, model and effort, named for
the avatar, in the workspace's folder, and **as the workspace's `chief`** (contract 08 section 2) from
its first session. The lead prompt that `pane.role.set` queues for a chief is not queued, because it
would cost the avatar a turn: the same text (how a chief leads: when handing work to an executor pays
off, and what a task has to carry) is part of the persona block below, so the avatar's chief is told
what any chief is, and the persona says what the avatar is for. The pane's agent state carries that it is the avatar's, so a restart, a
recovery and a harness switch keep it.

**The persona** is plain text: `You are <name>, the avatar agent of this project.`, then the lead text of
a chief (the one `pane.role.set` queues, `LEAD_PROMPT`), then the persona of the binding, so the
person's own text comes last and can say otherwise. Soyeht adds no other text and no rule; what the
avatar does in a project is its own job from plain instructions. It reaches the harness by the channel that harness honours, measured per
harness in `docs/research/avatar-persona-delivery.md`:

1. an adapter that advertises the ACP `systemPrompt` session capability (an unstable field of the
   protocol) gets it as the session's system prompt, appended, in `session/new` and in `session/load`
   (it is sent only to such an adapter: the two measured that do not advertise it ignore the field
   without an error). The open session keeps the persona it was opened with: a persona the person
   changed reaches the next prompt as in 2, and the system prompt catches up the next time such a
   session opens (a restart of the process or of the engine, or a harness switch);
2. any other is owed the persona by its **next prompt**. The pane is marked when a session of it is
   created (an adapter with a system prompt is not marked by that) and when the persona or the avatar of
   the open pane changed (on every adapter). The next `session/prompt` the engine builds has the persona
   as a text block ahead of its own, after a line saying these are standing instructions from the
   application, and before a last line, `(End of the standing instructions.)`, that ends the block; a
   persona that holds that line is delivered with the full stop of it removed, so the line that ends
   the block is the engine's alone. The pane keeps owing the persona **until the harness has answered
   the prompt that carried it** (a turn that was cancelled is an answer): a prompt that fails, or a
   process that is lost with it, leaves the pane owing it and the next prompt carries it again. It is no
   prompt of the queue: it cannot be removed, paused or overtaken by the person's prompts, and it costs
   no turn. It is not shown as a message: a replay of the session (`session/load`) holds the text of a
   user message while it could still be the block, whole, in chunks, or joined to the text after it, and
   cuts it out between the first line and the end line (a message that only began like the first line
   is shown whole). A `session/load` does not send the block again: the conversation it loads has it.

The text is read from the binding each time it is delivered (and when a harness switch opens its
candidate session), so the persona the person saved last is the one the next delivery carries. At the
limits (`avatarPersonaChars`, `avatarNameChars`) the block is within `promptBytes`. No file is written
in the project folder: a workspace can be a folder the person already has. The persona is never part of
a log line.

### 6.1 Starting the conversation over

`pane.session.reset {paneId, idempotencyKey}` → `{paneId}` starts the conversation of an avatar pane
over. It is a person's call (at the computer or from an approved device); an agent and a chief are
refused. The pane stays, with its name, role, avatar, harness, model, effort and permission mode, and
the conversation goes:

- a turn that is running ends as `cancelled`, and its open questions are decided by the system;
- the queued messages are dropped (a paused queue is given back, empty);
- the pane's "always allow" permission answers are forgotten;
- the stored transcript is deleted and the harness session is abandoned: nothing of it is carried to
  the next one. The engine only forgets the session's id, so the harness's own session file, the
  attachments staged for its prompts and the answered agent requests stay on disk;
- the harness process is closed and a new one opens a new session (a new pane generation), which is
  given the persona again as in section 6.

A pane that is not an avatar's is refused (`invalid_params`): what such a pane was told to be is in
the conversation that would go. A pane that waits for a sign-in (a sign-in terminal replacing the
account of a working session included), has failed, is recovering, has a configuration change or a
harness switch pending, or is being moved is refused (`pane_busy` or the move's error), and keeps its
conversation.

The reset publishes `pane.session_reset` with the commit that drops the transcript, so every client
drops what it holds then, whether or not the new session ever opens (a sign-in it needs, a harness
that does not start). A client asks the person first, since nothing brings the conversation back.

## 7. The build and the package (slice 9b)

The frames of an avatar (`soyeht avatar frame`, ADR 0166 section 4) become its package with
`soyeht avatar build` (`docs/avatar-build.md`). The engine runs that program for a person and keeps the
result with the avatar.

**`Avatar.build`** (`AvatarBuild`, in every `Avatar` and `avatar.changed` of an engine that builds):
`state` is `none` (never built), `building`, `ready` or `failed`, an open string that a client reads as
`failed` when it is another. A `failed` build has `failure`, a stable kind and never a message: the program's own `missing_frame`,
`frame_size`, `no_face`, `face_too_small`, `face_too_large`, `lips_outside`, `face_near_edge`,
`out_not_empty`, `model_missing`, `model_checksum`,
`model_download`, `package`, `picture`, `runtime`, `unsupported` (no ONNX Runtime is pinned for the system) and `io` (`programFailures` of `x-avatarBuild`), and the
engine's `build_program_missing`, `build_failed` (anything else the program says), `timed_out` and
`interrupted`. A package whose read-back or hash does not check out is `package`. A `ready` build has `packageHash` and `files`.

**The package hash** is the SHA-256 of the lines `path` then the SHA-256 of the file, of every file of the
package (`avatar.json` among them) in the order of their paths. It names one package for ever: a build that
makes another gives another. `files` lists `{path, bytes, sha256}` for each: at most the 64 pictures the format allows (`soyeht_avatar::MAX_FILES`) and the document.
The engine reads every file back and checks its size and SHA-256 against what the program reported before
it publishes the package, and a package replaces the one before only then: a client reads a whole package
or none. The files are in `<data>/avatars/<avatarId>/package/`, next to `source.png`, and go with the
avatar when it is deleted.

- `avatar.build {avatarId, framesFolder, idempotencyKey}` -> `{avatar}` (its `build.state` is `building`):
  starts the build from a folder of the engine's computer that holds one PNG named `<id>.png` for each
  frame of `soyeht avatar frames` that the package uses. For `human_local` and `human_device`; an `agent` or
  a `chief` gets `forbidden_role` (the agent that makes the frames runs `soyeht avatar build` on its own
  folder and a person starts the engine's build). `framesFolder` is an absolute path that is a folder, or
  `invalid_params`; an unknown avatar is `not_found`; a build while any build is running (the engine builds one avatar at a time) is
  `pane_busy`, as is `avatar.delete` of the avatar being built. The build runs as a background job of its own, never under the Core lock, in the
  `soyeht-avatar-build` program that is next to the engine (a program that is not there refuses the call before the build
  starts, or fails a running build with `build_program_missing`), with a deadline of ten minutes (`timed_out`). It takes a few seconds. There is no
  cancel: a build that hangs keeps the slot, and blocks deleting its avatar, until that deadline.
  The result and the end of the build are `avatar.changed` events; a build can be started again whatever
  its state but `building`, and a build that starts removes the package of the one before, so a build that fails leaves
  none.
- **Expiry.** `building` is only ever a build that is running. An engine that stops while one runs fails it
  with the kind `interrupted` when it starts again (`avatar.changed`), and removes what it had made.
- `avatar.build.progress {avatarId, stage, done, total}` (not durable): one for each step the program
  reports while it runs (`source`, `frame`, `landmarks`, `mesh`, `package`; `total` is the number of steps
  of the build, 28 today), so a screen can draw a bar. A client that connects late sees none: it reads
  `build.state` and, when `building`, waits for the next event or `avatar.changed`.
- `avatar.package.read {avatarId, packageHash, path, offset, length}` -> `{avatarId, packageHash, path,
  offset, size, data}` (`human_local` and `human_device`): `length` bytes (1 to `attachmentPayloadBytes`)
  of one of the `files` from `offset`, as attachment frames before the response (`data`), at most to the end
  of the file. A `packageHash` that is not the avatar's now is `stale_version`, so a caller never reads half
  of one package and half of another; an avatar with no `ready` build or a path that is not one of the files
  is `not_found`; an `offset` at or past the end of the file, or a `length` out of range, is
  `invalid_params`. The caller knows it has the file when it has `size` bytes, and checks it against the
  file's `sha256`.

## 8. The library and the package on a device (slice 12)

The engine keeps the library and every package it built (sections 1 and 7). A client that draws an
avatar, or that carries it to a device with no connection of its own (the watch, through the phone),
needs the package on that device. **This slice changes no method, event, type or limit of the wire**:
a client learns about a package from `Avatar.build` (`avatar.list` when it connects, `avatar.changed`
after: `state` is `ready` and `packageHash` is new), and reads it with `avatar.package.read`.

**What a client fetches.** The package of each avatar that an open workspace has, as soon as the
client sees it `ready` and does not hold that hash; again when the engine builds another (another hash);
and, for a relay, the package of any avatar it is asked for (below). The package of an avatar that no
workspace has is not fetched on the client's own: a library of 200 avatars is not 200 packages on a
phone. One package is fetched at a time on a client, and a fetch, an install, a removal and a prune of the folders
take turns, so a request lane that holds a few answers is not flooded and a folder is never removed while it is
written. A fetch that fails for a reason that may pass (the connection, the disk) is tried again
`x-clientPolicy.packageFetch.attempts` times in all, after a wait that starts at `retryBaseMs` and doubles; any
other failure is not repeated until the avatar changes or the connection begins again.

**How.** From `Avatar.build.files`, which lists every file with its size and SHA-256:

1. The listing is checked before anything is read (`check_listing` of `soyeht-avatar`,
   `AvatarPackageFetch.check` in Swift; the cases are `contracts/vectors/avatar-package-fetch.json`,
   which both pass): at most the format's pictures and the document; each path `avatar.json` or a plain
   picture path of the format, none repeated (a name that differs only in case is the same file on some
   systems); no path the folder of another (`a.png` and `a.png/b.png`); no file empty or larger than its limit; the pictures together no larger than the format's
   total; and the hash of the listing (section 7) the `packageHash` the client holds. A listing that does
   not pass is never read, so a hostile or damaged engine cannot make a client allocate or write what the
   format does not allow.
2. Each file is read in ranges of at most `attachmentPayloadBytes`, one request for each range, under
   the `packageHash` of the listing. A range whose `size` is not the listed size, an empty one, or one
   longer than asked is an answer that is not the one asked for. A `stale_version` means the engine
   built another package while this one was being read: the client keeps nothing and takes the
   package of the next `avatar.changed`.
3. Each file is checked, with its size and its SHA-256, against its entry (`check_file`). The attachment that
   carries the bytes of a range may have the answers of other requests between its frames and its answer
   (contract 08, attachments of a response).
4. Only when every file passed is the package kept, and kept in one step.

**Where.** `<data>/avatar-faces/<avatarId>/`, which is where the avatar panes already read a face
from (`<avatarId>/avatar.json`), with the files at the paths the listing gives and a file
`package.sha256` beside them that holds the hash kept (it is no picture, so no package has a file of that
name). The package is written to a folder of its own and put in place of the one before, so a pane that
loads the folder finds the package before or the package after, and a failed fetch leaves what was kept.
`avatarId` is a folder name only when it is letters, digits, `_` and `-` (at most 128 bytes); another is
never fetched. A folder named `fixture` is the person's own way to try a face, and is never touched. What
the client keeps is not checked again: it is the person's own disk.

**The panes follow.** A pane that draws an avatar whose package was newly kept draws the new one (a package the
device had already changes nothing, so a reconnect does not make a pane read its face again). A pane that was
told "no picture on this device yet" draws the face when it arrives.

**The library.** `avatar.rename` and `avatar.delete` are section 2. A client that deletes an avatar, or
sees `avatar.changed` with `removed`, forgets its package and the small copy of its picture it kept for
the picker; a client that reads the whole library when it connects forgets the packages of avatars the
library no longer has (and the leftovers of a fetch that did not finish). **Reuse across workspaces** is
`avatar.assign` of the same avatar to another workspace: the package is kept once for the avatar, and every
pane that has it draws that one.

**The seam of a relay.** The phone carries the avatar to the watch with the package it holds, never with a
connection of the watch's own. What the relay moves is the folder the phone's panes read: `<data>/avatar-faces/<avatarId>/`
is whole, or is not there. `AvatarPackageProviding.currentAvatarPackageFolder(avatarId)` (Swift; `EngineClient.avatarPackages` is
the provider) answers with the folder of the package of the avatar as this device holds it after asking the engine
for a newer one: the one the engine has ready now, or the one it held before when the engine cannot be asked or
cannot send it (`avatar.json` and the pictures it lists), or nil when there is none anywhere this device can reach. A
relay that does not need the newest asks the folder with no wait (`AvatarFaces`). The folder is put in place of the
one before while a relay may be reading it: a relay that reads several files reads `package.sha256` before and after, and
starts again when it changed. The files in the folder were checked
before they were kept (above) and the hash of what is kept is in `package.sha256`; a watch that is sent the files
checks them with the same rules if it wants more than its own (`AvatarPackageFetch` of `SoyehtAvatar`, which a watch
links). Nothing about the relay is on the wire between the phone and the engine.

**Not in this version: the export and the import of a package file** that ADR 0166 lists for this slice.
A file the person moves between engines or sends to another person is a stranger's bytes read by the
engine (a container to parse, and the library's limits to hold over it), which needs its own format and
its own review of how it is read; nothing here is half of it. Until then an avatar moves between
computers by its source picture and the frames, and a package is built again (`avatar.build`).

## 9. The face models (slice 9b)

A build needs the ONNX Runtime and two face networks on the engine's computer (`docs/avatar-build.md`). They
are the person's own files, fetched only when the person asks, and until now only `soyeht avatar models install`
asked. These two calls let every client ask, so that no one needs a terminal to make a face.

**`AvatarModelsStatus`**: `models` (each an `AvatarModel`: `id` (`onnxruntime`, `face-detector` or
`face-landmarker`), `bytes` of the download when known, `installed` (it is there and is the pinned file) and
`reason` when it cannot be installed on this system, `unsupported` for a system no runtime is pinned for), `installing`
(an install runs) and `failure` (the kind the last install failed with: `model_checksum`, `model_download`,
`unsupported`, `io`, `build_program_missing`, `build_failed` or `timed_out`; absent while installing and after a
success). The state is the engine's memory only: an install is only ever one that is running, so an engine that stops
forgets it and starts with nothing running. When the program cannot say what is installed, `models` is empty and
`failure` says why (`build_program_missing` when it is not next to the engine).

- `avatar.models.status {}` -> `AvatarModelsStatus`: reads what is installed, off the Core lock.
- `avatar.models.install {}` -> `AvatarModelsStatus` (with `installing: true`): starts the install as a background job
  of its own and answers at once. For `human_local` and `human_device`; an `agent` or a `chief` gets `forbidden_role`
  (like every avatar call). A second install while one runs is `pane_busy`. The job runs `soyeht-avatar-build models
  install` through the bounded runner (a deadline of thirty minutes: three downloads, `timed_out`), never under the lock,
  which is held for the two changes of state only. A file is kept only if it is the pinned one, so a failed install
  leaves what was installed before. Installing what is installed is not an error: nothing is fetched.
- `avatar.models.progress {stage, done, total}` (not durable): one for each file being fetched, `stage` its `id`,
  `done` how many of the three (the runtime, then the two models) came before it, `total` three. A client that
  connects late sees none: it reads `installing` and waits for the next event.
- `avatar.models.changed` (`AvatarModelsStatus`, not durable): when an install starts and when it ends, with what is
  installed at that moment. A client shows the install with these two events and reads the status again when it
  connects.

A `build_failed` word the program says that is not in the list of section 7 is `build_failed`: a failure is a
kind and never a message.

## 10. The frames, made by the engine (slice 9a and 9b)

The build of section 7 starts from a folder of frames that an agent made with `soyeht avatar frame`. A client has no
agent and no terminal, so the engine makes them: from the avatar's source picture, with an image provider of the
catalogue (`docs/avatar-image-catalogue.md`), and then builds the package from them.

- `avatar.frames.generate {avatarId, providerId, endpoint?, model?, idempotencyKey}` -> `{avatar}` (its `build.state` is
  `building`), like `avatar.build`: for `human_local` and `human_device`, an `agent` or a `chief` gets `forbidden_role`,
  an unknown avatar is `not_found`, and a build running (this one or the other) is `pane_busy`. `providerId` is an id of
  the catalogue (`soyeht avatar providers`); `endpoint` and `model` are the person's own, given when the catalogue's are
  not the ones to use. A provider that needs a key uses the one stored **on the engine's computer** for that
  address (`soyeht avatar key set`): the engine never receives a key from a client.
- The job runs as the build's does, one at a time, as a background job of its own and never under the Core lock. It
  makes one picture for each frame of `soyeht avatar frames` that the package reads (the two resting mouths are not
  read), in the order of that list, by running `soyeht avatar frame` through the bounded runner (a deadline of twenty
  minutes for each edit), into `<avatar>/frames.building-<id>/`. Then it builds exactly as section 7 says from that
  folder, and removes the folder when the build ends, whether it worked or not: the frames are only what the package was
  built from, and a package is the whole or nothing.
- **Checked before the build starts.** Both `avatar.build` and `avatar.frames.generate` read the face models (section 9,
  off the Core lock) before recording `building` or asking the provider for anything, so that a person is not made to
  wait for sixteen pictures and an earlier working face is not overwritten when the build cannot run: a model that is not
  installed refuses the call (`transition_refused`), one that cannot be installed here refuses it
  (`platform_unsupported`), and a status that cannot be read refuses it (`internal_error`). The earlier build and its
  package are left as they were.
- **One deadline for the whole job, made of the deadlines of its parts.** A picture has twenty minutes (the slowest
  provider of the catalogue takes fifteen, and a catalogue entry may not take longer), a build ten, and the job has
  `(F + 6) x 20 + (1 + 6) x 10` minutes, with `F` the most frames a frame spec may list (24; a list with more is not
  the frames): a picture of each frame, the six that may be made again, and a build after the first and after each
  remake. That is the time a job in which every part is within its own deadline can take, so a slow provider that works
  does not fail the job; a part that hangs is ended by its own deadline. None runs past the end of the job: a program
  that would is ended there, and a job whose time is over starts none. It fails with `timed_out`, like an edit that took
  too long.
- **A frame id** is at most `avatarBuildStageChars` less the seven characters of `remake:` long, so that the stage of a
  remake is within the event's limit; the providers are read once for a job, not before every picture.
- **Progress** is `avatar.build.progress` (section 7): first `generate`, with `done` pictures of `total` (the number of
  frames, 16 today), then the build's own steps (`source` to `package`, 28). A screen shows the two as two phases.
- **A frame made again.** A model that redraws a face sometimes draws a mouth the build cannot use. When the build
  refuses a frame of this job with a kind that a new picture of that frame can fix (`lips_outside`: the mouth opens
  wider than the mesh holds; `no_face`: no face is found in the frame; `frame_size`: the frame is not the size of the
  picture), the engine makes that frame again with another seed and builds again, as the person would by hand. The kinds
  that name no frame (`face_too_small`, `face_too_large`, `face_near_edge`, `no_face` of the picture itself) and those a new
  picture does not fix are the failure at once, and so is a frame this job did not make. It is bounded: **at most three
  pictures of each frame** (the first made it) and **at most six made again in one job**; after that the build fails with
  the kind it was refused with. The remake is the progress step `remake:<frame id>`, with `done` the attempt and
  `total` three (a screen says "Making picture A again (2 of 3)"), and the build's steps then begin again. The
  build program says which frame it refused (`frame` beside `kind` on standard error), and **the seed of each picture is
  made from the request's idempotency key, the frame and the attempt**, so a rerun makes the same pictures and another
  attempt another (a provider that takes no seed is given none). A package built from frames of a folder
  (`avatar.build`) is never made again: there is no provider to ask.
- **Failure.** The state is `failed` with a kind of section 7's list, now with the provider's and the picture's:
  `provider_unknown` (the catalogue has no such id), `provider_settings` (an address, a model or a request the provider
  does not take), `provider_key` (the key is not stored, is for another address, or was refused), `provider_unreachable`,
  `provider_failed` (it answered with an error, asked to slow down, or sent something unreadable) and `picture_size` (the
  provider needs a picture whose sides are a multiple of a size the source is not). `timed_out` is an edit that took too
  long or a job that took longer than its deadline, `build_program_missing` the `soyeht` program that is not next to
  the engine, and the build's own kinds are the build's. The words are `soyeht_image::Error::kind`, which `soyeht avatar frame` prints on standard error as `kind`,
  and a kind that is not in the list is `build_failed`: a failure is a kind and never a message.
- **Not done here.** `soyeht avatar frame` decodes each picture the provider returns (refusing damaged,
  oversized, or wrong-size pictures before writing them); deeper face checks (`no_face`, `lips_outside`, ...)
  stay in the build, whose failure a client offers to try again. Choosing among
  several tries of one frame (`soyeht avatar check`) is left until the thresholds of `check` have been tuned on real
  outputs (`docs/avatar-image-catalogue.md`). The picture is sent to the provider: a screen says what the provider
  receives before the first use, as the catalogue's `sends` and `license` say.

## 11. The image providers and their keys (slice 10)

To make a face a client has to say which image provider edits the picture, and a provider that is someone else's
computer needs the person's own key. Until now the catalogue (`docs/avatar-image-catalogue.md`) and the key vault
were reached only by `soyeht avatar providers` and `soyeht avatar key set` on the engine's computer. These three
calls give every client of the person the same two things. All are for `human_local` and `human_device`; an `agent`
or a `chief` gets `forbidden_role` (ADR 0181).

**`AvatarImageProvider`**: `id` (what the call that makes the frames takes as `providerId`), `name`, `summary`, `locality`
(`local` or `cloud`), `sends` (`picture`, `text`, or empty: what the provider receives), `license` (`name` and
`commercialUse`, absent when the terms are not known), `needsKey`, `keySet`, `keyHosts`, `endpoint` and `model` (what
the entry starts with, absent when the person gives them) and `takesModel`. The screen names `sends` and `license`
before the first use of a provider, and puts `endpoint` and `model` under a collapsed "Advanced" disclosure with these
defaults filled in.

- `avatar.providers {}` -> `{providers}`: the catalogue, in the order a screen lists it. `keySet` says only **whether**
  the engine holds a key for the provider at any address, and `keyHosts` the addresses (host and port) it holds one
  for; the key, or anything made from it, is never in the reply. Read off the Core lock.
- `avatar.provider.key.set {providerId, endpoint?, key}` -> `{provider}`: stores the key in the engine's vault, the one
  `soyeht avatar key set` writes (`soyeht-image`'s `Vault`: an owner-only file for the provider and the address, under
  `image-keys/` of the data directory). The key belongs to the provider **and the address** it was given for
  (`endpoint`, else the entry's own): a call for another address does not find it. `key` is printable characters with
  no space, quote or backslash, at most `avatarImageKeyChars`; an empty or longer one, a provider that takes no key
  (`needsKey` false), an unknown provider (`not_found`) and an address the catalogue refuses (a cloud provider is
  reached over https; no user name, password, query or fragment, and a `host:port` of at most `avatarImageTextChars`, the
  length of a `keyHosts` item) are `invalid_params`. A failure of the vault's files is `internal_error`, saying the key
  "could not be saved" (or removed), and the log names its kind. The reply is the provider as
  `avatar.providers` lists it, now with `keySet` true: **the key is never echoed**. Setting a key again replaces it.
- `avatar.provider.key.clear {providerId, endpoint?}` -> `{provider}`: forgets the key at that address, or every key of
  the provider when `endpoint` is absent. Clearing what is not there is not an error. A key of an entry that has left
  the catalogue is cleared with `soyeht avatar key clear`: the call needs an entry.

**The key's way.** The engine listens on the computer's loopback and on its Tailscale addresses and nowhere else
(contract 06, ADR 0078), so the key travels only on this computer or over the tailnet's encrypted link between paired
devices. It is kept in one place, the vault: it is not part of any event, snapshot or reply; it is never logged (a
failure logs its kind, and the engine holds the key as a `Secret`, which prints nothing); and the call has **no
`idempotencyKey`** and is not a `mutation`, because a receipt would keep a fingerprint of the call, and setting the same
key twice is the same call. A client keeps nothing of it after the call: the key is typed into a secure field, sent, and
forgotten, and `keySet` is what the screen shows afterwards. The engine passes it to no program: the build's and the
frames' programs read the vault themselves, so the key is on a command line or in an environment nowhere.

## 12. The face on the avatar screen (slice 10)

The avatar screen of every client has a "Face" section after the picture, which makes a face without a
terminal. What it says and offers is one rule, and both clients pass the same cases
(`contracts/vectors/avatar-face.json`; the words of a step and of a failure are `avatar-build.json`):

- It says one line and offers at most one action. In order: no avatar saved yet says to choose a picture; an
  engine that reports no build cannot make a face; a build that runs says its step with a progress bar (the
  pictures, a picture made again as "Making picture A again (2 of 3)", then the build's own steps); an install of the
  face models says its step; models known not to be installed offer **"Install the face models"** with their size
  (or the sentence of the kind the last install failed with); a ready build says the face is made and offers
  "Make the face again"; no image service chosen says to choose one; a service that needs a key and has none for the
  address in use says so and offers "Make the face" disabled; a failed build offers **"Try again"** with its
  sentence; a build never made offers **"Make the face"**. A call in flight disables the action.
- The image service is a choice among `avatar.providers`. It names what the service receives and its terms before
  the first use. A service that needs a key shows a hidden field with "Save the key" (`avatar.provider.key.set`) and,
  when the engine holds one, "Remove the key": the field is emptied as the key is sent, the client keeps nothing of it,
  and what stays is whether the engine holds it for the address. The address and the model are under a collapsed
  **"Advanced"** with the catalogue's own filled in; one the person leaves as it is is not sent. A key is found by the
  `host:port` of the address (`hostKeys` in the vector).
- Unlike the rest of the screen these are not a draft: each asks the engine at once, because a key is stored where
  it is typed and a face takes minutes. Making the face is `avatar.frames.generate`; its steps are
  `avatar.build.progress` and its end `avatar.changed`. The install is `avatar.models.install`; its steps and its end
  are `avatar.models.progress` and `avatar.models.changed`.

