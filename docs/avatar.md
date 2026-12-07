# The avatar and voice

A workspace is a project, and it can have one avatar: a face you talk to, by voice or by text. The
avatar is the workspace's lead agent, so it thinks with the agent you chose (Claude Code, Codex,
Cursor or OpenCode) and does what that agent does. What the avatar adds is a face, a voice you can
talk to, and a voice that reads the replies aloud ([ADR 0166](adr/0166-a-workspace-is-a-project-with-one-avatar-agent.md),
[contract 19](contracts/19-avatar.md), [contract 20](contracts/20-voice-loop.md)).
[PRIVACY.md](../PRIVACY.md) says what leaves your devices.

## What works today

This page describes what is in the code now. The feature is built in pieces, and some pieces have
no screen yet.

| | Mac, iPhone and iPad | Windows and Linux |
| --- | --- | --- |
| The avatar pane of a workspace that has an avatar: stage, microphone and read-aloud buttons, then the agent's conversation | Yes | Not yet |
| Talking to the avatar (the voice conversation) | Yes | Not yet |
| Reading replies aloud | Yes | Not yet |
| A screen to make an avatar, give it to a workspace, or choose its hearing and voice | Not yet | Not yet |
| A screen to install the voice models | Not yet | Not yet |

So an avatar pane appears only for a workspace whose engine already holds an avatar for it. The
engine does the work (it lists, creates, renames and deletes avatars and gives one to a workspace),
but no screen of the apps calls it yet. Building the face (the drawing the stage shows) from the frames
of a picture is not in this version either. A device that has no face for the avatar shows "This avatar
has no picture on this device yet", and the voice and the conversation work the same.

The sections below say how each part behaves where it exists, so the same page stays true as the
screens arrive.

## The avatar pane

The pane is the agent's pane with an avatar stage above the conversation and one row of controls.
Nothing is duplicated between voice and keyboard: what you say is sent as your next message, the
same as typing it, and the agent's replies appear in the same conversation.

- **Talk by voice** (the microphone button): the avatar listens until you press the button again
  ("End the voice conversation"). The microphone is open the whole time, not while you hold a key.
  The system asks for microphone and speech recognition permission the first time. If it is refused,
  or there is no microphone, the button stays off and a line under the stage says why.
- **Read replies aloud** (the speaker button), with the voice conversation off: the avatar reads the
  agent's replies and listens to nothing, so no microphone permission is asked. The choice is kept
  per workspace on this device. A stage that is not on screen (its tab is behind another) reads
  nothing.
- **Neither:** the avatar only shows what the agent is doing.
- **The line under the stage** says "Listening", "Thinking" or "Speaking", or why the voice stopped.
  Tap or click the stage to stop the avatar speaking.
- **Talking over the avatar.** While it speaks or the agent thinks, you can talk over it. A cough or a
  listener's "mm hmm" does not count, and neither does the avatar's own voice coming back through the
  speaker. Words that do count stop the reply and are sent as your next message, with one line saying
  how much of the reply you heard.
- **What is read.** Code blocks, tables, struck-out text and web addresses are not read, and a link
  is read as its label. Messages that were already in the conversation when the voice started are not
  read.
- **Reading by voice or keyboard.** Replies are read whether your words came by voice or by keyboard,
  as long as one of the two buttons is on.

## Hearing, voices and models

The avatar's settings name a provider for hearing (with a language) and a provider for its voice.
Where no hearing provider is named, or the named one cannot run on this device, the device uses the
engine you use for dictation. Where no voice is named, or the named provider is not one the app lists,
it uses the system voice.

**Hearing** uses the same engines as dictation:

| Engine | Where it runs | Notes |
| --- | --- | --- |
| Apple speech | On the device when your language supports it; otherwise Apple may process the audio | The default. Needs no download. |
| NVIDIA Nemotron | On the device, always | Optional, about 642 MB, 19 languages. |

**Voices:**

| Voice | Where it runs | Notes |
| --- | --- | --- |
| The system's voices (Apple) | On the device | The default. Needs no download. Speaks the languages the system has voices for. |
| Kokoro | On the device | Optional, about 333 MB, English only. Needs Apple silicon, and on an iPhone or iPad at least 6 GB of memory. |

**Turn-taking.** Two optional models decide when you have started and finished speaking. Without
them the app uses loudness (any loud sound counts as speech) and a short pause (a turn ends after a
pause, even in the middle of a thought). Silero VAD (about 1 MB) tells a voice from other sounds,
and Smart Turn v3.2 (about 17 MB) tells whether you have finished. If you install them, the app
uses them.

**A provider of your own.** The code can use a cloud service you add, for hearing and for voices, that
answers the common `/audio/transcriptions` and `/audio/speech` requests: you give its address, the
model names, the voices and a key. None is built in and no screen adds one yet. The key stays in the
Keychain of the device that talks to the service. A service that hears you receives your recordings
and your dictation vocabulary, and a service that speaks receives the text it reads
([PRIVACY.md](../PRIVACY.md)).

**Installing a model.** A model is never bundled and never downloaded by itself. It is fetched only after
you press Install, from the Hugging Face model hub, with its size and licence shown, and you can
remove it again. Nemotron has its Install button in Preferences today. Silero VAD, Smart Turn and Kokoro
are in the app's catalogues and have no install screen yet, so they are not usable until it exists.
Each model's licence is in `scripts/third_party/models.json`.

## The face and the picture

An avatar is one picture of a face. The engine keeps the avatar library on the computer that runs it, and
the picture is a PNG. To draw it speaking, the stage needs a package built from the picture and 18
edited copies of it (eight mouth shapes, a blink and the eyes). The edits are made by an image
provider you choose, with the `soyeht avatar` command, which an agent drives with the
`avatar-builder` skill ([docs/avatar-image-catalogue.md](avatar-image-catalogue.md)). That page
also says what is not proven: the commands have not yet met a real image service.

- A provider on a computer of yours (a ComfyUI server) receives the picture and the instruction, and
  nothing leaves your computers.
- A cloud provider (any service that answers the OpenAI-style image-edit request) needs its address,
  a model name and your own key. It receives the picture and the instruction for every frame, and may
  charge for each image. Store a key with `soyeht avatar key set PROVIDER --endpoint ADDRESS` in a
  terminal pane; it is kept on the engine's computer, for that address only.

The package is read from the device's own data folder, in `avatar-faces/`. Until a build puts one
there, the stage shows the "no picture" line above.

## What works on each system

- **Mac, iPhone and iPad:** the voice conversation is full-duplex: you can talk over the avatar through
  the speaker, because the audio session uses the system's voice processing (echo cancellation).
  Hearing is Apple speech or Nemotron, and voices are the system's or Kokoro (English).
- **Windows and Linux:** there is no avatar pane and no audio in the app yet. What is shared is the
  rules: the turn machine and the speech text pass the same vector files as the Apple clients
  (`apps/desktop/crates/soyeht-voice`), and the avatar's stage view exists in the desktop code, but no window shows
  it yet. [ADR 0166](adr/0166-a-workspace-is-a-project-with-one-avatar-agent.md) decides
  that the voice there will be half-duplex at launch: the microphone is not heard while the avatar
  speaks, and a key or a click interrupts it, so headphones are best. It also plans a local or
  cloud service for hearing. These are decisions and not features you can use yet.
- **Portuguese voice on your own computer:** the Kokoro voice speaks English only, because its
  other languages need a phonemizer that is under a copyleft licence the project does not ship (ADR 0149,
  ADR 0166). Until a replacement exists, a Portuguese avatar speaks with the system's voices (on
  Apple) or with a cloud voice you add. ADR 0166 assumes that Windows and Linux do not need local
  Portuguese speech at launch.
- **Apple Watch:** there is no watch app in this version. See [PRIVACY.md](../PRIVACY.md).
