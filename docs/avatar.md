# The avatar and voice

A workspace is a project, and it can have one avatar: a face you talk to, by voice or by text. The
avatar is the workspace's lead agent, so it thinks with the agent you chose (Claude Code, Codex,
Cursor, OpenCode or Antigravity) and does what that agent does. What the avatar adds is a face, a voice you can
talk to, and a voice that reads the replies aloud ([ADR 0166](adr/0166-a-workspace-is-a-project-with-one-avatar-agent.md),
[contract 19](contracts/19-avatar.md), [contract 20](contracts/20-voice-loop.md)).
[PRIVACY.md](../PRIVACY.md) says what leaves your devices.

## What works today

This page describes what is in the code now. The feature is built in pieces, and some pieces have
no screen yet.

| | Mac, iPhone and iPad | Windows and Linux |
| --- | --- | --- |
| The avatar screen: add a picture, give a workspace an avatar, choose its agent, hearing, voice and persona, test the voice | Yes | Yes (the sliders button of the avatar pane, or "Avatar of This Workspace…" in the "+" menu of the top bar) |
| The avatar pane of a workspace that has an avatar: stage, microphone and read-aloud buttons, then the agent's conversation | Yes | Yes |
| Talking to the avatar (the voice conversation) | Yes | Yes (half duplex) |
| Reading replies aloud | Yes | Yes |
| An Install button for the hearing and voice models of that screen (Nemotron, Kokoro) | Yes ("On-device models" on the avatar screen) | Not on that screen: Preferences, Voice installs Whisper, Kokoro, Silero VAD and Smart Turn, and the screen says so beside a model that is not ready |
| An install screen for the turn-taking models (Silero VAD, Smart Turn) | Yes ("On-device models" on the avatar screen) | Yes (Preferences, Voice) |
| A screen to add a cloud speech provider or to enter its key | Yes ("Cloud providers" on the avatar screen) | Yes (Preferences, Voice, Cloud providers) |
| A line under the stage that says what to do when the voice cannot start (microphone refused or missing, a missing system library, the voice runtime missing from the computer), with a button to open the page of settings where Windows has one | Yes, for the microphone | Yes, with no terminal |
| A model download that fails | Not applicable | Said on the model's card in Preferences, Voice (what failed and what to check), with a Retry |
| Making the face on the engine's computer from the picture (the "Face" section of the avatar screen: install the face models, choose an image service and give its key, press "Make the face" or "Try again") | Yes | Yes |
| Drawing the avatar's face in the pane, with the progress and the reason when it was not made | Yes: it fetches the package the computer built and keeps it | The Windows and Linux app fetches the package and says how the build is going; see "The face and the picture" |
| The Apple Watch app: the avatar's face, its voice, a reply by text, a stop and a tap | Yes, through the iPhone app ([Apple Watch](#apple-watch) below) | Not applicable |

Giving an avatar to a workspace works, and the pane then opens with the voice and the conversation.
The speaking face (the drawing the stage shows) is made on the computer that runs the engine, from
the picture, and the "Face" section of the avatar screen starts that build. Until a face has been made, the stage shows
"This avatar has no face yet." (or "This avatar has no picture on this device yet" when the engine does not
build faces), and the voice and the conversation work the same.

## Give a workspace an avatar

The avatar screen is offered only when the engine you are connected to supports avatars.

- **On the Mac:** open the workspace and choose "Avatar of This Workspace…" in the View menu. It opens
  a sheet. An avatar pane also has a settings button (the sliders, "Avatar settings") that opens the
  same sheet.
- **On the iPhone and iPad:** open the workspace's menu in the sidebar and choose "Avatar…". An avatar
  pane has the same settings button next to its microphone and speaker buttons.
- **On Windows and Linux:** open the workspace and choose "Avatar of This Workspace…" in the "+" menu of
  the top bar, or press the settings button (the sliders) of an avatar pane. The hearing and the voice it lists are the
  ones installed under Preferences, Voice; the sheet has the same sections, without the models and the
  cloud providers (they are in Preferences). Its hearing languages are named in their own words.

The sheet has these sections, in this order. Nothing is sent until you choose "Save", and "Cancel"
closes it with nothing changed.

1. **Picture.** The avatars you already have, each with its face when this device has one (else its
   initial), and "Upload". To add a picture, choose a file (on the iPhone and iPad also "Choose from
   Photos"), give it a name and choose "Add to library". The picture is made smaller on the device when
   it is larger than the engine takes, and the engine keeps it. This device keeps a small copy of each
   picture it uploaded, in its own data folder (`avatar-pictures/`) to draw the tile; a picture
   uploaded from another device shows its initial. Choose an avatar to select it, and edit its name
   under "Name".
2. **Agent.** "Thinks with" lists the agents you can use, then "Model" and "Effort" when that agent
   offers them. Choosing another agent clears the model and the effort.
3. **Hearing.** The engines of dictation, with each one's size, licence and what it needs, and "Language".
4. **Voice.** The voices (see below), the voice to use, and "Test voice", which speaks one sample line
   through the speaker and never opens the microphone.
5. **Persona.** Plain text, at most the number of characters shown under it, for how the avatar speaks
   and what you ask of it. It starts from a suggested text that you can keep, change or clear ("Use the
   suggested text" brings it back).

"Save" renames the avatar if you changed its name and gives the workspace the avatar with everything
you chose. If the avatar of this workspace was changed from another device in the meantime, the sheet
shows the new settings and asks you to make your change again. A line at the bottom says what stops
Save: no avatar chosen, no agent, an agent that is not ready, a blank or too long name, a persona
that is too long, or a hearing or voice that is not ready (install it or choose another). A provider
that cannot run on the device is greyed with the reason, and a provider whose terms do not allow
commercial use says "Research use only" before you choose it.

## The avatar pane

The pane is the agent's pane with an avatar stage above the conversation and one row of controls.
Nothing is duplicated between voice and keyboard: what you say is sent as your next message, the
same as typing it, and the agent's replies appear in the same conversation.

- **Talk by voice** (the microphone button): the avatar listens until you press the button again
  ("End the voice conversation"). The microphone is open the whole time, not while you hold a key.
  The system asks for microphone and speech recognition permission the first time (on Windows and Linux, the
  microphone's own switch in the system's settings). If it is refused,
  or there is no microphone, the button stays off and a line under the stage says why and where to fix it.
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
model names, the voices and a key. None is built in. You can add one and enter its key under "Cloud
providers" on the avatar screen (Mac, iPhone and iPad) or in Preferences, Voice, Cloud providers
(Windows and Linux). The key stays in the Keychain of the device that talks to the service (or in an
owner-only file on Windows and Linux), and the screen shows what such a service receives before you
choose it. A service that hears you receives your recordings and your dictation vocabulary, and a
service that speaks receives the text it reads ([PRIVACY.md](../PRIVACY.md)).

**Installing a model.** A model is never bundled and never downloaded by itself. It is fetched only after
you press Install, from the Hugging Face model hub, with its size and licence shown. On Mac, iPhone and
iPad, Nemotron, Kokoro, Silero VAD and Smart Turn are listed under "On-device models" on the avatar
screen, where each can be installed or removed (Nemotron can also be installed and removed in
Preferences); each row says its status until you install it, then "Installed. Works offline.", and a
model cannot be chosen before it is ready.
Each model's licence is in `scripts/third_party/models.json`.

## The face and the picture

An avatar is one picture of a face. Soyeht's own avatars, the presets and every example, are hand-drawn
illustrations in the style of the Sábio: soft painted colours, clean outlines, a warm expression, head and
shoulders on a soft painted background ([the style](avatar-image-catalogue.md)). You can still upload any
picture of your own, a photograph included; the edits then keep the style of your picture. The engine keeps the avatar library on the computer that runs it, and
the picture is a PNG. The engine does not send that picture back to a device. To draw it speaking, the stage needs a package built from the picture and 16
edited copies of it (the mouth shapes, a blink and the eyes). The edits are made by an image
provider you choose, with the `soyeht avatar` command, which an agent drives with the
`avatar-builder` skill ([docs/avatar-image-catalogue.md](avatar-image-catalogue.md)). That page
also says what is not proven: the commands have not yet met a real image service.

- A provider on a computer of yours (a ComfyUI server) receives the picture and the instruction, and
  nothing leaves your computers.
- A cloud provider (any service that answers the OpenAI-style image-edit request) needs its address,
  a model name and your own key. It receives the picture and the instruction for every frame, and may
  charge for each image. Store a key with `soyeht avatar key set PROVIDER --endpoint ADDRESS` in a
  terminal pane; it is kept on the engine's computer, for that address only.

When a package is ready, each device that has the avatar in a workspace fetches it from the engine over the
private connection, checks every file by size and SHA-256 and keeps it in its own data folder, in
`avatar-faces/` ([contract 19](contracts/19-avatar.md), section 8); the pane then draws it, and the iPhone
sends it on to the Apple Watch. The face models the build needs are installed on the computer, and only when
you ask ([docs/avatar-build.md](avatar-build.md)). Until a package is there, the stage shows the line above.

## What works on each system

- **Mac, iPhone and iPad:** the voice conversation is full-duplex: you can talk over the avatar through
  the speaker, because the audio session uses the system's voice processing (echo cancellation).
  Hearing is Apple speech or Nemotron, and voices are the system's or Kokoro (English).
- **Windows and Linux:** the avatar pane has the same two buttons, and the voice conversation is half-duplex
  ([ADR 0166](adr/0166-a-workspace-is-a-project-with-one-avatar-agent.md)): the microphone is not heard while the
  avatar speaks, and a key or a click interrupts it, so headphones are best. The models are installed in
  Preferences, Voice (Whisper for hearing, Kokoro for the voice, Silero VAD and Smart Turn), one Install button
  each, and run on your computer. When the voice cannot start, the line under the stage says what to do, with no
  terminal:
  - **Windows keeps the microphone from Soyeht:** it names Settings > Privacy & security > Microphone, with its two
    switches (Microphone access, Let desktop apps access your microphone), and a button opens that page.
  - **No microphone:** it says to plug one in or turn it on (Windows: Settings > System > Sound > Input, with a
    button; Linux: Input in your sound settings).
  - **Linux cannot open the microphone:** it says to check that PipeWire or PulseAudio is running and that your
    session may use audio (on a system with no login session, that your account may need to be in the audio group).
  - **Windows may lack a recent Visual C++ runtime:** the models cannot load, and it names the Microsoft Visual C++
    Redistributable, with Microsoft's own address and a button to open it.
  - **A download that fails** says whether the computer is offline, the server refused or the disk is full, and the
    model's card offers Retry.
  - **Linux without the sound library:** the `.deb` installs it; the AppImage says which package to install for your
    distribution and does not start (`libasound2t64`, `alsa-lib`).
- **Portuguese voice on your own computer:** the Kokoro voice speaks English only, because its
  other languages need a phonemizer that is under a copyleft licence the project does not ship (ADR 0149,
  ADR 0166). Until a replacement exists, a Portuguese avatar speaks with the system's voices (on
  Apple) or with a cloud voice you add. ADR 0166 assumes that Windows and Linux do not need local
  Portuguese speech at launch.

## Apple Watch

The Apple Watch app shows the face of a workspace's avatar, speaks its replies in the avatar's own voice
(rendered on the iPhone, in the voice the workspace chose) and takes your answer through the watch's own text
input (dictation, scribble or keyboard), a stop and a tap on the answer to a question the agent asks. It
works through the iPhone app and nothing else: the iPhone keeps the pairing with your computer, the
connection and the face package, and the watch holds no key to your computer, has no network code and
has no microphone of its own. It needs the iPhone near and paired, and watchOS 11 or later.
[docs/getting-started.md](getting-started.md) ("Use the Apple Watch") says how to use it,
[contract 21](contracts/21-watch-relay.md) how the two apps talk and [PRIVACY.md](../PRIVACY.md) what the
watch keeps. How it looks and runs on a real watch is not yet checked.
