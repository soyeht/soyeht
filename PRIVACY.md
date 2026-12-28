# Privacy policy

Last updated: 2026-12-14

This policy covers Soyeht Next: the Mac app, the Windows and Linux app, the iPhone and iPad app,
the Android app (not yet released) and the engine and command line that run on your computer. Soyeht is
open source (Apache-2.0) and is published by the maintainers of
[github.com/soyeht/soyeht](https://github.com/soyeht/soyeht). Every statement below can be checked
against the source in that repository.

## In short

- **We collect nothing.** Soyeht has no account, no sign-in and no server of ours that your apps
  talk to. We receive no data about you, your devices, your terminals or your agents.
- **No analytics, no advertising, no tracking.** None of the apps contains an analytics,
  advertising or crash-reporting library, and the iPhone and iPad app declares in its privacy
  manifest that it does not track you and collects no data. The one exception is Google's ML Kit
  in the Android app, only if you turn on handwriting on the device: it sends diagnostics and usage metrics to
  Google (see "Handwriting on Android" below). What you write is not among the data Google lists.
- **Your work stays on your computer.** Terminals, prompts, agent conversations, files and settings
  live on the computer that runs the engine. Your iPhone, iPad or Android phone talks only to that
  computer, over your own private network.
- **A few requests leave your devices, and each one is listed in this document**: the update check,
  dictation and the voice conversation with an avatar, optional model downloads (and, on Android,
  the diagnostics and usage metrics of Google's handwriting library), the usage meters, the speech
  or image provider you add yourself, and the agents and web pages you choose to run.
  None of them goes to a server run by Soyeht. Push notifications are not part of this release
  (see "Push notifications" below).

## What stays on your devices

**On the computer that runs the engine** (the Mac, or the Windows or Linux computer), Soyeht keeps
in its own data folder: your workspaces and panes, conversations and tasks, settings, the list of
paired devices and their public keys, and log files. Unsent message drafts and files you attach to a
message are also kept on your computer. The
folder and its files are readable only by your user. Nothing in it is uploaded. The logs record
event names, failure kinds and, when accepting a connection fails, the network address of a listener
on this computer; they never record the text of a message, the output of a terminal or a file path
(`docs/adr/0088-one-platform-log-and-failure-streaks.md`).

**On your iPhone or iPad**, the pairing credential (a private key made on the device, the access
token the Mac issued, the Mac's public key and its address) is stored in the iOS Keychain, readable
once the device has been unlocked after it started (so that the iPhone app can answer the watch while
the phone is locked, ADR 0177), and it does not move to another device through a backup or
iCloud Keychain (`apps/shared/Sources/SoyehtClient/CredentialVault.swift`). Appearance settings
such as the theme and the terminal text size are kept in the app's own preferences. The camera
reads the pairing QR code on the device; the image is not stored or sent. When you pair, the
device's name (as iOS gives it to the app) is sent to your own computer, which shows it in
its list of paired devices; it goes nowhere else.

**An avatar** (the face of a workspace) lives where it is made. The engine keeps the avatar
library in its data folder, in `avatars/`: for each avatar its name, the picture it was made from
(`source.png`), the voice it speaks with if you chose one, and for each workspace that has one the
settings of that binding (the harness, model and effort it thinks with, the speech provider and
language it hears with, the voice, and the persona text you wrote). The folders and files are
readable only by your user, and the folder of an avatar is removed when you delete the avatar. The
faces a phone, an iPad or a Mac draws are packages in its own data folder (`avatar-faces/`). When
you add a picture on the avatar screen (a file, or on an iPhone or iPad a photo you choose), the app
makes it smaller if the engine's limit needs it and sends it to your own computer's engine, which keeps
it; the device that added it keeps a small copy in its own data folder (`avatar-pictures/`) to draw the
picture list, and nothing is sent before you choose "Add to library". The
engine does not send your original picture back to a phone. What crosses to a paired phone is the avatar's
id and name, the settings above and the persona text, and the face the engine built from the picture (a
package of edited pictures of it, `docs/contracts/19-avatar.md`, section 8), which the phone checks by size
and checksum and keeps in `avatar-faces/`; all of it over the private connection described below. The
computer makes that face with models it downloads when you ask (see "The avatar and voice conversations"). The read-aloud switch of a workspace is kept in the preferences of the device that has
the microphone, the microphone switch is not kept at all, and neither is sent to the engine.

**On Android** (the app is not published yet), the credential is sealed with a key in the Android
Keystore, in the app's private storage, and the app opts out of backup. Its display and handwriting
settings are kept in the app's own preferences. When you pair, the phone's manufacturer and model
name are sent to your own computer, which shows them in its list of paired devices; they go nowhere
else. It asks for two permissions: network access, which it uses to reach your computer, and the
camera, which reads the pairing QR code; the image is not stored or sent.

## Permissions the apps ask for

The camera, microphone, speech recognition and notification permissions are asked for when you first
use the feature that needs them. The wording on iPhone, iPad and Mac is the text in the app's `Info.plist`
(`apps/ios/Info.plist`, `apps/mac/Resources/Info.plist`); on Android it is the manifest
(`apps/android/app/src/main/AndroidManifest.xml`).

| App | Permission | What for |
| --- | --- | --- |
| iPhone and iPad | Camera: "Scan the QR shown by Soyeht on the computer to pair this iPhone or iPad." | Reads the pairing QR code when you tap "Scan QR code". The camera stops once a code is read. The picture is not stored or sent. Without the camera, the pairing link can be pasted or opened in the app. |
| iPhone and iPad | Microphone: "Dictate messages to your agents, or talk with the avatar of a workspace: Soyeht listens while the composer's mic is on, and from the moment you start a voice conversation until you end it." | Dictation (see below), and the voice conversation with a workspace's avatar: the microphone is open from when you start it until you end it, not while a button is held. |
| iPhone and iPad | Speech recognition: "Turn what you say into text in the agent composer and in a voice conversation with the avatar. Soyeht asks Apple's speech recognition to work on this device when your language supports it; otherwise Apple may process the audio, also while the avatar speaks and you talk over it." | Dictation (see below), and the voice conversation with the avatar, where a voice that cuts in over the avatar is recognised the same way. |
| iPhone and iPad | Local network: "Connect to your own computer that runs Soyeht, to show and control its terminals and agents." | Reaches your computer. |
| Mac | Microphone and speech recognition, with the same two texts | Dictation, on the first tap of the microphone, and the voice conversation with the avatar, on the first press of its microphone button. |
| Mac | Notifications | Shows a local alert and badge on your Mac when an agent needs your attention. Stays on your Mac and does not use Apple's push service. |
| Windows | Microphone: Settings > Privacy & security > Microphone, "Microphone access" and "Let desktop apps access your microphone" | The voice conversation with the avatar, on the first press of its microphone button. If Windows keeps the microphone from Soyeht, the line under the stage says where to turn it on and has a button that opens that page of Settings. |
| Linux | Microphone: no prompt of its own; the sound server (PipeWire or PulseAudio) and your account's access to audio decide | The voice conversation with the avatar. If the microphone cannot be opened, the line under the stage says what to check. |
| Android (not yet released) | `CAMERA` | Reads the pairing QR code when you tap "Scan QR code". ZXing reads the picture on the phone, with no network and no Google service; the picture is not stored or sent. The app does not require a camera, and the pairing link can be pasted instead. |
| Android (not yet released) | `INTERNET` | Reaches your computer over your tailnet. |

The Mac, Windows and Linux apps do not use a camera. The Android manifest declares no permission
other than these two.

You can remove all of it. "Forget this computer" in the phone app deletes the credential from the phone
and asks the computer to drop the phone's push token when reachable; revoking the phone on
the computer ends its access and deletes its push token there. `soyeht uninstall --delete-data` removes the data
folder on the computer, and on a Mac also what the Mac app keeps outside it: its settings, the logins
of its web panes, the access to paired computers in the Keychain, and the voice provider keys in the
Keychain (unless another profile still has data on the Mac)
(`docs/adr/0118-uninstall-keeps-data-and-a-redacted-diagnostics-report.md`). When you uninstall from
the app and delete the data, the app first asks each computer you paired with to remove this one from
its list of devices. A computer that does not answer, and every one when you uninstall from the
command line, keeps that entry until you revoke it there; the uninstall names them. The project folders
Soyeht made stay where they are unless you ask for them too (`--delete-projects`, or the box in the
app's uninstall sheet).
The downloaded speech models are in the data folder and go with it (a build from before kept them in
`Library/Caches/qwen3-speech`, which uninstalling leaves alone: a model's row in Preferences offers to
remove that copy). It leaves what the agents and you wrote in your
own folders.

## How your devices talk to each other

The phone app connects to the engine on your computer over a WebSocket. The app accepts only a
loopback or Tailscale address (`100.64.0.0/10` or the tailnet's IPv6 range) and refuses any other
host, and the engine listens only on loopback and tailnet addresses, never on your local network or
the internet (`docs/adr/0078-tailnet-listeners-follow-interfaces.md`). The connection is encrypted
by your tailnet. Pairing is a one-time QR code whose fingerprint you approve on the computer; the
phone checks the engine's signature on every connection and the engine checks the phone's
(`docs/adr/0132-the-engine-proves-itself-to-a-paired-device.md`). There is no Soyeht relay between
them.

The Mac, Windows and Linux apps can also connect to another computer you add that runs Soyeht, over
SSH or paired over your tailnet. The app keeps the list of computers you added in `machines.json` in
its data folder (and, on a Mac, their pairing access in the login keychain). When you move an agent
session to another computer, Soyeht sends the conversation and changed files over that connection;
if you choose to clone the project or push the branch, it runs `git clone` or `git push` against
that project's own git remote.

## What leaves your devices

### Update check (Mac, Windows and Linux)

Once at start and then once a day while the app runs (an hour later after a check that failed), the
app asks GitHub for a small signed file, `update-manifest.json`, at
`github.com/soyeht/soyeht/releases/latest/download/update-manifest.json`. The request is a plain
HTTPS `GET` that follows up to five HTTPS redirects, so the file can come from GitHub's own download
servers. It carries the User-Agent `Soyeht-update-check` and the headers the system's HTTP
stack adds, and it carries no version number, system, installation identifier, cookie or account.
Those servers, like any server, see the IP address of the connection. The app compares the answer on your
device against a signature key built into the app, and only tells you that a newer version exists;
it installs nothing. You can turn the check off in Preferences, and then nothing is fetched
(`docs/contracts/15-updates.md`, sections 5 and 6; `contracts/update.json`). The iPhone and iPad app
has no update check: the App Store updates it. If you download Soyeht from GitHub, GitHub's own
privacy statement applies to that download.

### Push notifications (iPhone and iPad)

**Push notifications are not part of Soyeht 0.1.0.** The iPhone and iPad app does not ask for
notification permission, does not ask Apple for a push token and does not send one to your
computer, and the engine on your computer sends nothing to Apple's push service (APNs). The app
does these things only when the engine it is paired with says it can send push alerts, and an
engine says so only when it has been given Apple push credentials (`docs/push-notifications.md`),
which only works for an app build you sign yourself. The release engine has none. An engine
without them also refuses a token if a program sends one (`push_unavailable`) and keeps nothing.

Push is meant to return through a relay. Until then, if you turn it on for your own build, this is
what happens: when an agent stops to ask you something and a phone is paired, the engine sends an
alert straight to APNs, with no Soyeht server in between. The message contains the same generic
title and text for every question ("An agent needs you. Open Soyeht to see what it asks."), plus
random identifiers of the Mac, workspace, pane and request so that a tap opens the right pane. It
never contains what the agent asked: no command, file path or question text. The phone shows that
detail itself, from its own private connection to your computer
(`engine/soyeht-engine/src/push/payload.rs`, `contracts/vectors/push-permission.json`). To deliver
the alert, your phone's push token is registered on your computer and used from there with Apple.
Apple handles the token and the alert under its own privacy policy.

### Dictation (voice to text in the message box)

Dictation is off until you tap the microphone. The app then asks for microphone and speech
recognition permission. By default it uses Apple's speech recognition and asks for on-device
recognition whenever the device supports it for your language
(`apps/shared/Sources/SoyehtClient/AppleSpeechRecognizer.swift`). For a language the device cannot
recognise on the device, the system's speech service may process the audio on Apple's servers, as
Apple documents; Soyeht does not receive that audio. The optional NVIDIA Nemotron engine always
runs on the device. The audio never goes to us.

### The avatar and voice conversations (Mac, iPhone and iPad)

A workspace can have an avatar: a face you talk to, which thinks with the agent you chose
(`docs/avatar.md` says how it works). It adds three things that can leave your devices: your voice,
the reply text it reads aloud, and the pictures and instructions of an image provider you add
yourself. Nothing is on until you turn it on, and none of it goes to a server run by Soyeht.

**The microphone.** The "Talk by voice" button of the avatar pane opens a voice conversation. The
microphone is open from that press until you press the button again, and not only while you speak.
The audio is read on your device by Apple's speech recognition, which is asked to work on the
device whenever your language supports it (`apps/shared/Sources/SoyehtClient/AppleSpeechRecognizer.swift`).
For a language the device cannot recognise on the device, the system's speech service may process
the audio on Apple's servers, as Apple documents. That includes the short recognition that listens
to you talk over the avatar while it speaks. Soyeht does not receive that audio. The optional
Nemotron engine, if you chose it for hearing, runs only on the device. Only the words go on: the
text of what you said is sent to your computer as your next message to the avatar's agent, exactly as
if you had typed it, and from there to that agent's provider, as in "The agents you run" below. The
persona you wrote for the avatar goes to the agent's provider the same way.

**Reading replies aloud.** The "Read replies aloud" button reads the avatar's replies with a
voice, with no microphone and no permission asked. With the system's own voices the speech is made on the
device. The optional Kokoro voice (English only) also runs on the device and sends nothing. Code
blocks, tables and web addresses are not read. If you add a cloud voice (below), the text of each
sentence is sent to that provider.

**Models that run on the device.** Three optional models help the conversation, and all three run
on the device and send nothing: Silero VAD (tells a voice from other sounds, about 1 MB), Smart Turn
(tells whether you have finished speaking, about 17 MB) and the Kokoro voice (about 333 MB). Without
them the app uses a loudness measure and a short pause, which need no download. Like the dictation
model, each is downloaded only after you press Install for it, from the Hugging Face model hub
(`huggingface.co`), and the download can come from that host's own download servers. Silero VAD and
Smart Turn are fetched at a fixed revision and each
file is checked against its size and checksum before it is used; Kokoro is fetched by the speech
library the app uses, from the same host. Those servers see your IP address and nothing else about
you. Nothing is downloaded
before you ask. Each has Install and Remove buttons on the avatar screen, under "On-device models";
the dictation model also has "Remove download" in Preferences
(`scripts/third_party/models.json` lists the models with their licences).

**A speech provider you add (cloud, optional).** Apple's speech and the on-device models are the only
ones built in. You can add a cloud provider for hearing or for voices under "Cloud providers" on the
avatar screen (Mac, iPhone and iPad) or in Preferences, Voice (Windows and Linux): a web address, the
model names and a key (`CloudSpeechConfiguration.swift`). None is built in,
so nothing is sent to a cloud speech provider unless you add one and either press Test (which sends
one second of silence and the word "Hello.") or choose it for an avatar. When one is added, it is
chosen by name, and its description says
what it receives: a provider that hears you receives each recording of your speech and your dictation
vocabulary; a provider that speaks receives the text it reads. The key is saved in the Keychain of
the device that calls the provider: on iPhone and iPad it stays on that device and does not leave in
a backup (`WhenUnlockedThisDeviceOnly`); on a Mac it goes in the login keychain, protected by your
login password, which can be included in a backup of that keychain.
It is sent only to that provider's own address, and only over HTTPS or to a server on the same
computer (a server that takes no key may use plain HTTP, and then no key is sent). It is never sent
to your computer or to us, never written to a setting and never shown again once saved. The text of
a provider's error is not shown, because it can echo part of what was sent. A redirect is not
followed, so a key or a recording never goes to another address. The provider's own terms and privacy policy govern what it does next.

**The face models on your computer (optional).** To build a face the engine needs the ONNX Runtime and two
face networks on your computer. They are downloaded only after you ask (`soyeht avatar models install`, or a
client that offers it), the runtime from the Python Package Index (`files.pythonhosted.org`) and the
networks from the Hugging Face model hub (`huggingface.co`), each checked against its size and checksum
before it is used. The download shows your computer's IP address to those hosts and nothing else about you;
the models run on your computer and send nothing (`docs/avatar-build.md`).

**An image provider you add (optional).** To make an avatar's frames (the edited copies of one
picture of a face) the `soyeht avatar` command asks an image provider. A provider on a computer of
yours (a ComfyUI server, by default on this computer) receives the picture and the instruction, and
they go no farther than your own computers. A cloud provider (any service that answers the
OpenAI-style image-edit request) is one whose address and model you give, with your own key, and it
receives the picture and the instruction of every frame. The key is stored by `soyeht avatar key set`
in the engine computer's data folder (`image-keys/`), in a file readable only by your user, for
that provider and that address only, and is never printed, logged or sent to another address
(`docs/avatar-image-catalogue.md`). The agent that runs the command may also look at the pictures to
check them, which sends them to that agent's provider as any file it reads. The apps hold no image
key, and a phone that uses an avatar needs none.

**Apple Watch.** The Apple Watch app is a companion of the iPhone app and works only through it
(`docs/contracts/21-watch-relay.md`). The watch holds no credential for your computer and has no way to reach
it: everything the watch shows or says comes from the iPhone app over the system's link between the two, and
everything you do on it goes back the same way. To the watch, the iPhone app sends the names of the
workspaces that have an avatar, the text of the avatar's replies and, rendered by the voice you chose on the
iPhone, the speech of each sentence (a cloud voice receives the text of those sentences as it does for the
iPhone's own speaker, and is told nothing else), a question the agent asks you with its answers, and the
avatar's picture files. From the watch, the iPhone app receives the text you type, dictate or scribble
through the system's own text input (dictation and handwriting recognition on a watch are Apple's, under Apple's
terms; the app asks for no microphone and never hears audio), a stop and your answer to a question, and
passes the text to your agent as it would a message you typed on the iPhone. The watch keeps the avatar
pictures of the workspaces that are listed, in the app's own storage, a random identifier that it makes
for itself once (so that the iPhone app knows the same watch again), the identifier of the workspace you
showed last, and the names of your workspaces, which the iPhone app hands it as the application context
of the system's link and which the system keeps there until the next list replaces them; it keeps no
history of replies or of what you typed, and the app's log records the kind of a failure, never a text.
Nothing is sent to the developer or to anyone else. Whoever can use an unlocked watch on your wrist can type
to your agents and answer the questions it shows, as whoever holds an unlocked iPhone can; the watch's own
passcode and wrist detection are the guard. On the iPhone, the access to your computer is kept in the
Keychain so that it can be read after the first unlock, which lets the iPhone app answer the watch while it
is locked (ADR 0177); it never leaves the iPhone.

### The voice conversation on Windows and Linux

The avatar pane of the Windows and Linux app has the same two buttons as the Mac's, and the same rule:
nothing is on until you press one. The text of what follows is also in the installers and in the
documentation folder of the `.deb` as `PRIVACY-VOICE.txt`.

**The microphone.** "Talk by voice" opens the microphone until you press the button again. The audio
is turned into words on this computer by the Whisper model you installed, or by a cloud provider you
added (below). Only the words go on: they are sent to your computer's engine as your next message to the
avatar's agent, as if you had typed them, and from there to that agent's provider as in "The agents you
run". With the models on this computer Soyeht keeps no recording and writes none to disk. "Read replies
aloud" never opens the microphone, and no permission is asked for it. Whether a workspace reads replies
aloud is kept in the app's own settings on this computer; the microphone switch is not kept at all.

**Models that run on this computer send nothing.** Whisper (hearing), Kokoro (voice, English only),
Silero VAD and Smart Turn run on the ONNX Runtime, on this computer. Using them sends nothing
anywhere. Each is downloaded only after you press Install in Preferences, Voice, and the first one also
downloads the runtime. The files come, by the system's `curl` over HTTPS, from three hosts: the models
from the Hugging Face model hub (`huggingface.co`), Silero VAD and the word lists of the Kokoro voice
from GitHub (`raw.githubusercontent.com`), and the runtime from the Python Package Index
(`files.pythonhosted.org`). A download follows up to five redirects, so a file may come from another
address of the same service. Every file is checked against its size and checksum before it is kept. The
downloads show your IP address to those hosts and nothing else about you. A computer without a recent
Microsoft Visual C++ Redistributable cannot load the runtime: the app says so and links Microsoft's own
download; Soyeht does not install it.

**A cloud provider you add (optional).** A provider that hears you receives each recording of your
speech (as a WAV file), the language you chose and your dictation vocabulary. The recording is
written for a moment to a file that only your account can read, in the app's own folder, and removed
as soon as it is sent; if the app crashes before removing it, a later start removes leftovers older
than an hour. A provider that speaks receives the text of each sentence it reads. Nothing is sent to
any provider until you add one and either press Test (which sends one second of silence and the word
"Hello.") or choose it for an avatar. Its key is kept in a
file that only your account can read, on the computer that talks to the provider; it is sent only to that
provider's own address, and only over HTTPS or to a server on the same computer (a server that takes no
key may use plain HTTP: then no key is sent, but the recording or the text is readable on the way). The
key is never sent to your engine or to us, never logged and never shown again once saved. A cloud request
follows no redirect. The provider's own terms and privacy policy govern what it does next.

### Model downloads (optional)

The Nemotron dictation model (about 642 MB) is downloaded only after you press Install in
Preferences. It is fetched from the Hugging Face model hub (`huggingface.co`) and then runs
entirely on your device; nothing about you is sent beyond what any download request reveals, such as
the IP address. You can delete it again with "Remove download" in Preferences. Nothing is downloaded before you ask. The models of the avatar's voice conversation are listed above, under "The avatar and voice conversations".

### Handwriting on Android (optional, off by default)

On Android 13 and older you can turn on "Handwriting on this device" in Settings: the pen then writes in the message
field, read on the device by Google's ML Kit Digital Ink Recognition. It is off until you turn it on. While it is off,
the app does not start ML Kit (the component that would start it at launch is removed from the app) and no new data is
collected. Metrics that ML Kit queued before you turned it off may still be sent later, because its transport can run
again when the app starts. Turning it on starts ML Kit, and from then on **ML Kit sends diagnostics and usage metrics
to Google**. The
[ML Kit data disclosure](https://developers.google.com/ml-kit/android-data-disclosure) lists them as: the device's
manufacturer, model, system version and build, and the machine-learning hardware accelerators it has; the app's package
name and version; the API configuration; the size of the input and of the output; the feature version; performance
metrics such as latency; events (feature initializations, model downloads, recognitions, resource releases) and their
error codes; the languages configured; and per-installation identifiers, which Google says are not intended to uniquely
identify a user or a physical device. Google says it encrypts this data in transit (HTTPS) and does not transfer it to
third parties. The [ML Kit terms](https://developers.google.com/ml-kit/terms) require us to tell you this.

The content of what you write (your strokes, and the text read from them) is not in the data Google lists, and the
ML Kit terms say that the processing of the input "fully happens on-device" and that ML Kit "does not send that data
and the resultant outputs to Google servers"; Soyeht sends it nowhere either. After you turn it on, the language model
is not downloaded until you press Install, which fetches it from Google's servers; like the download above, that shows
your device's IP address to Google. Outside Install, once it is on, the terms also say ML Kit "may contact Google
servers from time to time in order to receive things like bug fixes, updated models", which shows the address too. You can remove the model there. Soyeht itself sends nothing. While it is off the pen
works as a finger. On Android 14 and later the system's own handwriting is used and ML Kit is not involved. If the app
is listed on Google Play, its data-safety form declares these data
(`docs/adr/0157-the-android-app-writes-with-the-pen-on-the-message-field.md`).

### The agents you run

Soyeht runs the coding agents you choose (Claude Code, Codex, Cursor, OpenCode and others) in
panes on your computer. Each agent talks to its own provider, under your own account and your own
sign-in, with your own terms with that provider. Soyeht does not proxy those
conversations or send them anywhere: the engine keeps the transcript in its data folder on your
computer, and the provider's privacy policy governs what the agent sends to the provider. When a pane starts a
built-in agent, your package runner (`npx` or `uvx`) may download the pinned adapter package for it
from the public package registry the first time
(`engine/soyeht-engine/src/agents/acp_registry_snapshot.json`). A pane can also run any program you
can run in a terminal, with the network access that program has.

### Usage meters

The usage rings show how much of an agent subscription you have used. While the engine runs, it
checks them by itself from time to time (and when you refresh them). It reads the login
that the agent itself keeps on your computer (for example Claude Code's, Codex's or Cursor's) and
asks that provider's own usage endpoint, read-only, from your computer: `api.anthropic.com` or
`claude.ai`, `chatgpt.com` (or `chat.openai.com`, or the address your own Codex configuration names
when it names one) and `auth.openai.com`, `cursor.com`, and for OpenCode `opencode.ai` (or a
subdomain of `opencode.ai` named in its login) or the Z.ai quota API (`api.z.ai`,
`open.bigmodel.cn`) when OpenCode is set to use them. Each credential is sent only to that address,
is never stored by Soyeht, never appears in a log, and is never sent to us
(`docs/contracts/10-app-bar-and-usage.md`, section 3).

On macOS, when the agent's own login is missing or the provider refuses it, the engine may instead
read the session cookie your browsers hold for `claude.ai`, `cursor.com` or `cursor.sh` and send it
to that provider's usage endpoint, from your computer. It is read at the time of the request, used
only for that request, and goes nowhere else (`engine/soyeht-engine/src/usage/host.rs`,
`engine/soyeht-usage/src/sources/claude/web.rs`, `engine/soyeht-usage/src/sources/cursor.rs`).

### Web panes

A web pane shows a page you open, in the system's web view on your computer, with the network access
any browser has. Unless you open it in a private or incognito pane, it keeps cookies, logins, site
storage and cache on your computer (in the app's data folder on Windows and Linux, and in the
system's app storage on a Mac); uninstalling with `--delete-data` removes them. The agents you run
can read that page through the engine on your computer; what they do with it is governed by the
agent's provider as above.

### Crash reports and diagnostics

When a Soyeht program crashes on your computer, it writes a small report to its data folder: the
version, the system, the kind of failure, the source location and the call-stack offsets, and the
last structured log lines. It never records the panic message. On a Mac, the app also reads the
crash diagnostics that macOS collects for it and saves the same stripped-down report in that folder;
nothing is uploaded. The next time the app opens it tells
you the report was saved and that nothing was sent. **Nothing is uploaded.** "Copy report" and "Copy
diagnostics" put a redacted text on your clipboard for you to paste into an issue if you choose; the
redaction removes home folders, paths, links, e-mail and network addresses, host and user names and
secrets (`docs/contracts/16-crash-reports.md`, `docs/contracts/14-diagnostics.md`,
`docs/adr/0127-crash-reports-are-local-and-sent-on-purpose.md`). The iPhone and iPad app has no
crash reporter of its own. If you turned on "Share with App Developers" in iOS settings, Apple may
share crash logs of the app with the maintainers through App Store Connect; that is Apple's
service under Apple's privacy policy.

### What you post yourself

If you open an issue or a pull request on GitHub, what you write is public and governed by GitHub's
privacy statement. Please do not paste secrets or other people's data.

## What we do not do

We do not sell or share personal data, because we do not have any. We do not build profiles, show
advertising, use third-party analytics or tracking SDKs, or combine data across apps. The iPhone and
iPad app does not use App Tracking Transparency because it does not track. Apple may give the
maintainers aggregated, non-identifying App Store statistics, such as download counts. That is
Apple's service.

## App Store privacy answers

For the App Store listing of Soyeht Next for iPhone and iPad, the data-collection answer is **Data
Not Collected**. The app sends nothing to the developer or to any third party that the developer
controls, and the listing's privacy manifest is `apps/ios/Resources/PrivacyInfo.xcprivacy`. The
sections above describe the system services that act on your behalf: Apple's speech services,
and downloads you start yourself. A speech or image provider you add yourself, with your own key,
is your choice of a service for your own data and not a service of the developer; the sections above
say what each receives.

## Children

Soyeht is a developer tool and is not directed to children. Because it collects no data, it holds
no data about children either.

## Changes to this policy

A change to this policy is a change to this file in the public repository, with its date at the top
and its history in the repository. A change that adds anything that leaves your devices is made in
the same pull request as the code that does it.

## Contact and support

Questions, corrections and support requests go to the issue tracker:
[github.com/soyeht/soyeht/issues](https://github.com/soyeht/soyeht/issues). Please report a
security problem privately, as [SECURITY.md](SECURITY.md) explains, and not in a public issue.
