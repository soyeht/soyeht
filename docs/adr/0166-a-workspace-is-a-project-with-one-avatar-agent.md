# ADR 0166: A workspace is a project with one avatar agent

- Status: proposed, and being built by slices (slices 1, 3, 6 and 13 are merged, slice 2 is in review,
  slice 9b part 1, the build in Rust, is in review, slice 12, the clients' fetch of the package, is in
  review, the others are not started). The owner decided on 2026-11-14 that it is required for 0.1.0
- Date: 2026-11-14; revised 2026-11-15 with the owner's decisions on the image model (see "Owner
  decisions") and the lab's measurements; slice 2 (this change) added `project.folder.create`, which the
  folder flow needs and the text below did not name, and chose the persona channel by measurement; slice 1 (PR #265) moved the build call, the package read, the
  build state and the progress event to slice 9b and took voice on and off out of the engine. Slice 0 has
  not run yet.
- Builds on ADR 0083 (dictation engines are a catalogue), ADR 0148 and contract 17 (an agent delegates
  to helper agents in panes), ADR 0137 (a pane runs the Claude Code the person has), ADR 0154 (a
  workspace is a folder), ADR 0161 (the protocol only grows), ADR 0149 (only permissive licenses
  ship), ADR 0087 (agent reply Markdown), contract 08 section 2 (roles, `chief`) and the web pane
  (contract 11, ADR 0109, ADR 0110). The animation comes from the standalone avatar lab (outside the
  repository, see "What exists today").

## Context

The owner's description, 2026-11-14. Every workspace is a project of any kind: reading a book with an
agent that marks it and makes flashcards plus listening, writing and voice exercises shown on screen;
personal finances; an app; a work project; a school subject. Each workspace has **one avatar agent**,
configured like the voice screen of the lab: the harness (the thinking engine: Claude Code, Codex,
OpenCode, other models), the speech-to-text and the text-to-speech (cloud or local, light models, many
providers pluggable). The avatar is a 2D picture, a hand-drawn illustration in the style of the lab's Sábio (decision of
2026-12-15, see "Owner decisions"): a suggested preset, an upload of any picture, or a
candidate generated with an image model that the person picks from a catalogue (see "Owner decisions").
An agent then generates every frame the animation needs from that picture. The person
talks to the avatar by voice or by text. Avatars are saved and reused across workspaces.

Principles from the owner that bind this design: agents are smart, so Soyeht builds plumbing and not
behaviour an agent does from plain instructions; no security ceremony beyond what protects the person;
Apache-2.0 for what we write and no GPL code linked.

This is the largest feature left before 0.1.0 and it touches every client, so this ADR also gives the
honest scope and the estimate the launch date has to be re-planned on.

## Owner decisions (2026-11-15, and 2026-12-15 for the style)

1. **The project's own image model is Qwen-Image 2.1.** The project's presets, its tests and its build
   path use Qwen-Image 2.1, the newest model, which is already installed on the project's GPU host. The
   owner's reasons, as his: the project is open, each person generates and downloads their own avatar,
   nobody earns from the images, and he has read the vendor's public explanation of the licence. The
   model's licence file reads "research or evaluation". That is a known point, and the owner has decided
   on it. This ADR does not argue it and does not recommend another model for the project's own use.
2. **The person chooses the image model.** In the product, the app offers a catalogue of image providers
   and models, local and cloud, in the style of the other catalogues (a descriptor, a registry, nothing
   knows a model by name, ADR 0083). No model is hard-wired. A person who builds with a cloud provider
   uses their own key. Qwen-Image 2.1 is one entry of that catalogue and the one the project's own
   recipes name; the code names no model.
3. **The avatars are hand-drawn illustrations in the style of the Sábio (2026-12-15).** Not photo-like
   faces. The Sábio is the lab's warm storybook illustration of a woman with glasses and a cardigan: soft
   painted colours, clean outlines, a warm expression, head and shoulders, centred, on a soft painted
   background. The presets and the examples (documents, screenshots, fixtures) follow the style description
   of `docs/avatar-image-catalogue.md`; the frame instruction keeps the style of the picture it edits
   (`style` in `soyeht-image/data/frames.json`); and a person can still upload any picture of their own.
   This replaces the 2026-11-15 plan of photo-like presets, and removes the photo-like look test as the gate
   of section 6: the one face the animation was validated on is a drawing, and the build reads it
   (`docs/avatar-build.md`).

## What exists today

### In the repository (origin/main)

| Need | What exists | Where |
| --- | --- | --- |
| Workspace | `Workspace {workspaceId, name, path, layout}`; a workspace is a folder, and a missing folder is a state (ADR 0154); `workspace.create` requires a `path` | `contracts/protocol.json`, ADR 0154 |
| Panes | `PaneMode` is `terminal, agent, editor, web, writing`; `pane.create` takes `harness`, `model`, `effort`, `permissionMode` | `contracts/protocol.json`, `docs/add-a-pane-type.md` |
| Agent panes | ACP session over the person's harness; `pane.prompt` (text, attachments, origin `human` or `automatic`), `pane.update` events (agent message, thought, tool call, plan, usage), `pane.turn_ended`, `pane.cancel`, permissions answered from any client | contract 04, contract 05 |
| The lead agent | role `chief` (`pane.role.set`), `task.dispatch`, helper delegation in panes of their own, `agent.message` between panes | contract 08 section 2, contract 17, ADR 0148, ADR 0165 |
| Harnesses | `harness.list`, custom harnesses, per-pane model, effort and mode; Claude Code, Codex, OpenCode, Cursor | contract 01, 02, ADR 0137 |
| Agent tools | MCP: messaging, tasks, loops, writing, and `web_open` with `web_snapshot`, `web_click`, `web_evaluate` and the rest (a web pane an agent drives) | `engine/soyeht-mcp/src/tools.rs`, contract 11 |
| Skills | one skill store for every harness (`SKILL.md`), with the `/` picker | `engine/soyeht-skills` |
| Dictation | a catalogue of `SpeechRecognizing` engines (Apple, Nemotron 3.5 streaming, CoreML), install state, vocabulary, language, shortcut; Mac, iPad and iPhone | ADR 0083, `apps/shared/.../Dictation*.swift`, `apps/dictation` |
| Mic capture | `MicrophoneCapture`, `AudioResampler`; the Mac and iOS entitlements and usage strings exist | `apps/shared/.../MicrophoneCapture.swift`, `apps/mac/Soyeht.entitlements` |
| Credentials | a vault for secrets on the Apple clients | `apps/shared/.../CredentialVault.swift` |
| Android | a Compose view over a Rust core (deferred for 0.1.0) | ADR 0134 |

What does **not** exist: any text-to-speech, any audio output, any voice-activity or turn detection,
any avatar or animation code, any per-workspace configuration (settings are global keys), any audio
capture on the Windows and Linux app (its Dictation panel is listed with a notice), any audio or ONNX
crate in the engine or `apps/desktop` (their lock files hold none), and any way to open a project file
as a web page without a running server. The Mac has no "voice screen" other than the dictation
Preferences panel; the voice screen the owner means is the lab's.

The design file `design/soyeht-desktop.pen` was not opened (.pen files are encrypted and only the
Pencil tool reads them, which needs the app). The concept screens are known from the owner's notes:
"Tela 20 · Super-agente por workspace" (a tab is a super-agent with a name and an avatar, the left rail
holds its apps, the harness is the engine), "Tela 26" (the avatar speaking) and "Tela 27" (choosing and
creating the avatar). Nothing in this ADR contradicts them; the screens are to be rechecked in phase 2.

### In the lab (a local folder outside the repository)

The lab is one local web page that imitates a Soyeht pane holding a talking avatar (`README.md`
is the map). "The voice screen" is its **Laboratorio panel** (`static/index.html`, `static/app.js`):

| Selector | Options |
| --- | --- |
| Pipeline | "Simple" (mic, STT, brain, TTS per sentence, avatar) and plug-ins for Pipecat, Hugging Face speech-to-speech and LiveKit (`static/pipelines/`, `frameworks/`) |
| Avatar | Sábio 2D (whole-frame swapping plus acting), Sábio rig 2D, a mascot, a 3D VRM, voice only, NVIDIA 3D heads |
| Lip sync | HeadAudio (MFCC visemes on the playing audio), volume, TTS timings, NVIDIA Audio2Face-3D |
| STT | streaming: Nemotron 3.5 and Apple SpeechAnalyzer (Swift helpers in `stt-helper/`); batch: mlx-whisper, parakeet-mlx, and whisper-turbo and parakeet-v3 on the project's GPU host |
| Brain | Claude Code, Codex and OpenCode as headless CLIs (`llm_cli.py`), OpenCode Go API, ChatGPT sign-in (`api_brains.py`, `chatgpt_auth.py`), exposed to frameworks as an OpenAI-compatible endpoint |
| Voice | Kokoro-82M on the Mac (MLX) and on the project's GPU host, a Portuguese Chatterbox on the GPU host, Kokoro in the browser (English only) |

It also holds the hands-free conversation (`static/conversation.js`: Silero VAD v5, Smart Turn v3.2 in
`turn_model.py`, barge-in with continuer and echo rules, push to talk), vision (screen and camera
frames with a per-model "can see" probe, `vision.py`), the Qwen frame jobs (`tools/sabio_*.py`,
`tools/qwen_batch.py`, run on the project's GPU host through ComfyUI) and the rig (`rig/`, Apache-2.0).

Measured by the lab, with the harness CLI as the brain: Pipecat round trip about 3.7 s for a short
reply and 5.8 s typically, 12.9 s for a long one (`logs/pipecat-latency.jsonl`); the CLI's own
3.0 to 5 s dominates. Server compute on the RTX 4090: Kokoro 80 to 150 ms for 4.8 s of audio, parakeet
35 to 115 ms, Audio2Face 85 to 115 ms (the README of the lab's copy on the GPU host).

### Which animation is the validated one

**H0, the continuous mouth** (`docs/mouth-continuous.md`; runtime `rig/runtime/mouth.js`; mouth mesh
`rig/author/mouthmesh.py`). Five parameters (opening, width, rounding, closure, lip-teeth contact)
follow phoneme targets with critically damped motion; the geometry is a morph between the lip contours
of nine whole-frame drawings, so exactly one mouth is ever visible. It is used by two avatars: **A**,
the frame-swap Sábio (a base picture, nine mouth drawings, a blink, seven eye and two resting-mouth
frames, a head warp and the acting layer in `static/sabio-acting.js`, `sabio-warp.js`) and **B**, the
layered rig (23 parts, hair physics).

How I know it is the validated one. The sources are the lab's `docs/mouth-continuous.md` and
`docs/mouth-h1.md`, and the owner's verdicts as recorded in the notes of the sessions in which he gave them
(the lab docs hold the 1/10 and the 2/10; the 8+/10 and the H1b result are in the session notes only):

- 2026-11-05: the owner rated the animation of the 2D Sábio 8+/10 and the first mouth (swapped and
  cross-faded drawings) 1/10. That produced H0.
- 2026-11-05: **H1** (`docs/mouth-h1.md`) was rejected, 2/10, worse than H0 in both avatars: a second lip
  line drawn as a separate stroke layer. 2026-11-06: **H1b** fixed that and still lost to H0 (flat white
  strip instead of drawn teeth, calmer and with almost no rounding). "H0 stays."
- H0 passes every limit of `mouth/check_mouth.py` (no ghost frames, largest one-frame change 0.62 to
  0.65 of the closed-to-A distance, M/B/P closed 100 %, silence closed 100 %). The lab's own notes and the
  owner's feedback agree that a checker pass is not evidence; the owner's choice of H0 over two
  challengers is.

Caveats the estimate depends on: I found **no recorded score by the owner for H0's mouth itself**
(it is validated by being the one he kept); it was validated on **one painted illustration**, the Sábio, which is the style the
product now ships (2026-12-15); the rig's authoring (`rig/author/*.py`) is Python and Sábio-specific in its layer
rules; and nothing in the lab runs outside a browser. Avatar **A** needs far less authoring than **B**
(no layer split, no inpainting, no hair physics) and has the same mouth, so it is the launch tier.

## Decision

### 1. A workspace is a project; the avatar agent is its chief agent pane

- No new pane mode. The avatar agent is the workspace's agent pane with role `chief` (contract 08),
  started by Soyeht when the workspace has an avatar. It thinks with the harness the person chose
  (`pane.create` already takes harness, model, effort and permission mode), keeps one ACP session, and
  delegates to helper agents (contract 17). That one pane is the brain for both voice and text:
  voice and text are two ways to write to the same conversation, and the transcript is the same
  `pane.update` stream the agent pane view already draws.
- The brain of the avatar is **never a separate process** as in the lab (`claude -p` per turn). The
  persistent session removes the cold start, keeps the context, and lets the agent use its tools.
- A workspace of any kind needs a folder, because the engine, the editor, the agents' working
  directory and ADR 0154 assume one. "New project" without a folder is a client flow over
  `workspace.create`: the client asks the engine for a new folder under the data directory's
  projects folder (named from the project name) and passes it as `path`. `workspace.create` is not
  changed. The engine had no call that makes a folder, and a phone cannot make one on the computer, so
  slice 2 adds `project.folder.create {name}` -> `{path}` (contract 19).
- What the agent does in a project (marks a book, builds flashcards, tracks spending, opens a panel of
  exercises) is **the agent's job from plain instructions**. Soyeht adds only: the persona text below, the
  existing tools, and the one gap named in section 9 (showing a project file as a page).
- The persona is the avatar's name, a short statement of how it speaks in a conversation (one to three
  spoken sentences, no Markdown, it may open panes to show things) and the person's own instructions.
  It is plain text stored with the workspace binding and given to the agent when the pane starts, through
  whatever instruction channel the harness has (a file in the project folder the harness reads, or the
  first prompt of the session). Which one per harness is a slice-2 decision made by measurement
  (`docs/research/avatar-persona-delivery.md`): the session's system prompt where the adapter advertises
  one (Claude Code's does; Codex and OpenCode accept the field and ignore it), and for the others a text
  block ahead of the next prompt after a session is created (no extra turn, and not a prompt of the
  queue). No file is written in the project folder, since a workspace can be a folder
  the person already has. The engine adds `You are <name>, the avatar agent of this project.` and, since
  the harness audit of 2026-12, the lead text every chief is told (contract 19 section 6) before the persona; the sentences about how the avatar speaks are text the configuration screen
  offers the person (slice 10).

### 2. What is stored, in the engine and additive (ADR 0161)

Two records in `soyeht-store` (a new migration; only that crate has SQL), three groups of methods in
the protocol, no change to an existing method or type:

- **Avatar** (the reusable library, global to the person): id, name, `kind` (`preset`, `uploaded`,
  `generated`), the hash of the source picture, the catalogue ids of the image provider and model that
  built it, the default voice (TTS provider id, voice id), a created date. The build state (`none`,
  `building`, `ready`, `failed` with a reason kind) and the package hash come with the slice that builds
  avatars (slice 9b), together with what sets them: slice 1 has nothing that could set them honestly, and
  an avatar stays buildable again while the package format is unstable (section 6).
  Files live in `<data>/avatars/<id>/`: `source.png`, `package/` (below), and the build log.
- **Workspace binding** (one per workspace): workspace id, avatar id, the harness, model and effort
  (so the avatar pane can be restarted the same way), the STT provider id and language, the TTS provider
  id and voice (overrides the avatar's default), the persona text, and a revision that a writer must name, so a client with an old copy cannot
  overwrite a newer one. Whether a client has voice on is that client's own preference (it holds the
  microphone) and the engine does not store it.
- Methods (names proposed, `avatar` is a new namespace): `avatar.list`, `avatar.create`,
  `avatar.rename`, `avatar.delete`, `avatar.assign` (binds an avatar and the voice and harness settings to a
  workspace and starts its pane), and the event `avatar.changed`. The call that starts a build, a ranged
  read of a ready package (so a phone can fetch it; the existing `attachment` frame carries bytes up to
  `attachmentPayloadBytes`) and the build's progress event come with slice 9b, which has something to
  produce a build and a package, each with its owner and its expiry. Limits (counts, sizes,
  name length) go in `x-limits`, never typed. The persona and provider settings are never log text.
- **Provider keys do not travel and are not stored by the engine.** Voice providers run in the client
  that has the microphone (section 5), so each client keeps its own provider keys in its own vault
  (`CredentialVault` on Apple; the desktop's own store). Image providers run where the avatar is built, on
  the engine host, with keys in the engine host's vault; the person who builds with a cloud provider
  uses their own key. A phone that uses the avatar needs no image key.
- Settings are global today; per-workspace values live only in the binding. The generated clients
  (`contracts/generate.py`) carry the new types; every wire name comes from the generated forms.

### 3. Configuration flow (the lab's voice screen, productised)

One screen per client, the same order everywhere (Mac and iPad sheet, iPhone full screen, desktop view):

1. **Picture**: choose a preset, upload a picture, or "generate" (section 4). A preset is an avatar
   that ships already built (its package is downloaded on first use), so the common path needs no image
   provider, no GPU and no wait.
2. **Brain**: the harness, model and effort, with the existing harness picker (`harness.list`).
3. **Hearing** (STT) and **Voice** (TTS): a provider catalogue (section 5), a language, a test button.
4. **Name and persona**.

A configuration with no cloud account and no install must work: Apple's speech on the Apple clients, and a
preset avatar. Everything else is opt-in and says what leaves the device (section 8).

### 4. Where the picture and the frames come from

**The picture.**

- Presets: 6 to 8 hand-drawn illustrations of imagined characters, in the style of the Sábio (the owner's
  decision of 2026-12-15, which replaced the photo-like synthetic people of 2026-11-15; the style
  description is in `docs/avatar-image-catalogue.md`), generated by us with Qwen-Image 2.1, with their
  packages built, shipped as a downloadable asset pack (not in the app binary). They depict no real
  person.
- Upload: any picture of a face. The person is responsible for the likeness of whoever it shows; the
  screen says the picture is sent to the image provider when one is used.
- Generate: the avatar agent (the workspace's harness, or any chosen one) makes candidates with the image
  tool it has or with the image model the person picked in the catalogue (below), and the person picks
  one.

**The image catalogue** (the owner's decision of 2026-11-15). Image providers and models are a
catalogue in the style of ADR 0083: a descriptor, a registry, and nothing that knows a model by name. A
descriptor holds the id, the names, whether it is local or cloud, the adapter it uses (below), the model
it names, whether it needs a key, its availability, its license name and its `commercialUse` flag
(section 8). The catalogue holds local entries (a ComfyUI-style endpoint, on the person's own computer or
a capable computer of theirs) and cloud entries (an OpenAI-compatible image-edit endpoint, with the
person's own key). No model is hard-wired: the build path asks the catalogue for the person's choice. The
project's own presets, tests and build path name Qwen-Image 2.1 as data (a recipe), not as code.

**The frames.** "An agent generates every frame" is built as three pieces, the first two plumbing and
the third plain instructions:

- **Frame spec**: the exact list for the launch tier (avatar A, from the lab's `tools/sabio_spec.json` and
  `tools/sabio_acting_spec.json`): the picture itself (rest) and 9 edited base frames (closed M/B/P, A, E, I,
  O, U, F/V, L/D/T, blink), 7 eye frames (half, left, right, up, down, up-left, soft) and 2 resting mouths
  (smile, "hm"): **18 images to generate**. Each has a prompt template and an acceptance rule (same identity,
  same framing, only the named region changes). The 2 resting mouths are sources of lip shape for the
  continuous mouth (section 6); the renderer never shows them as pictures.
- **`soyeht avatar` commands** in `soyeht-cli` (it already depends on protocol, platform, ptyd, service
  and store, and the commands are a thin layer): `frame` (run one image edit through a provider adapter),
  `check` (a deterministic check: size, framing, the difference outside the named region, face landmarks
  found), `build` (landmarks on each frame, the regions derived from them, the mouth mesh, the
  changed-rectangle diffs, the atlas, the package, validation) and `status`. The adapters: an
  OpenAI-compatible image-edit endpoint, a ComfyUI-style endpoint (what the lab used on the project's GPU
  host), and the harness's own image tool as a manual path. Each catalogue entry names one adapter.
- **The build is per face.** The lab's build is specific to one face: the mouth box, the ellipses, the eye
  regions and the warp regions are hard-coded for it. Slice 9b must derive them for each face from its
  landmarks. The package carries the warp regions (the neck pivot, the brows, and the face, jaw, cheek and
  chest regions), so that a pose applies to any face and a client does not guess them.
- **A skill**, `avatar-builder` (a `SKILL.md` in `soyeht-skills`, so every harness has it): it tells the
  agent to take the picture, call `frame` for each pose, look at the results, redo the ones `check` or its
  own eyes reject, and then call `build`. The agent runs as a helper in its own pane (ADR 0148), so the
  person sees it work, and the build's progress event (slice 9b) is derived from its frame count.

Time and cost per avatar (the lab's measurements, and what is not measured):

- Local on an RTX 4090, what the lab ran: Qwen-Image 2.1 edit, int8, 25 steps, at 1024 by 1024. Measured
  in the lab's logs: **14 s per frame** when the server is warm, and about 40 s for the first job after a
  server start. One avatar's 18 frames took **about 129 generations**, redos and prompt exploration
  included (about 7 per frame), which is **about 35 GPU minutes**. A clean pass of 18 frames would be about
  4 minutes; the 35 minutes is the planning value. The model file is 7.3 GB int8.
- Cloud image provider: not measured. Expect seconds per image and a few cents per image, so a few dollars
  per avatar including redos. It is measured when the first cloud adapter is built (slice 9a).
- **A machine without an NVIDIA GPU** (a Windows laptop, the owner's Mac) does not run an image model locally in this
  design: nothing in the lab runs it on a Mac or on a CPU. The answer is a cloud entry of the catalogue (the
  person's key) or a preset. Local generation on a capable computer of the person's own (the lab's
  GPU-host case) is the same ComfyUI adapter pointed at that computer.
- The build step after the frames (landmarks, mesh, atlas) is CPU work of seconds to a minute.

### 5. The voice loop runs in the client that has the microphone

The lab and an earlier note put the speech models on the computer and sent the phone's audio to it. This
design reverses that: **speech runs on the device in the person's hand, and only text crosses the wire**.

```
mic -> AEC -> VAD -> turn detection -> STT (streaming) ---text---> pane.prompt
                                                                     |  (the avatar pane, on the engine host)
speakers <- TTS (per sentence) <- sentence chunker <-----text------- pane.update (agent message)
                 |
                 +-> phonemes + audio clock -> mouth parameters -> avatar renderer
```

Why: the audio devices are there; no audio protocol, frame kind or bandwidth appears in the wire; barge-in
is local and instant; the phone works against a Mac with no model on the Mac; and the engine stays free of
audio, which the platform seam would otherwise have to carry for three systems.

What is plumbing (built once per client language, held together by the same vector files, as ADR 0087 and
the layout rules are):

- **Turn state machine**: idle, listening, thinking, speaking; the lab's rules from
  `static/conversation.js` (speech start after voiced frames with pre-roll, an end-of-turn check after
  350 ms of silence, barge-in at 350 ms of speech, continuers and echo ignored, the interrupted reply kept
  in the conversation with the heard part). Vectors: `contracts/vectors/voice-turns.json` (new, written first).
- **Sentence chunker and speech text**: cuts the streaming agent message into sentences for TTS, and turns
  Markdown into speakable text (the shared Markdown parser of ADR 0087 gives the structure; code blocks and
  links are not read aloud).
- **Aligner and mouth driver**: described in section 6.
- **Providers** (catalogue pattern of ADR 0083: a descriptor, a registry, nothing knows an engine by name):
  `SpeechRecognizing` exists; `SpeechSynthesizing` is new; a `VoiceActivity` and an `EndOfTurn` seam so the
  VAD and the turn model are replaceable. Launch set:

  | | Apple (Mac, iPad, iPhone) | Windows and Linux app |
  | --- | --- | --- |
  | STT | Apple speech, Nemotron 3.5 streaming (exist) | local: a Whisper-class model through whisper.cpp or ONNX, CPU first, GPU when present; cloud |
  | TTS | Apple voices; Kokoro-82M on CoreML (English first, see licenses) | local: Kokoro (English); the system voices where the system has good ones; cloud |
  | Cloud | one generic provider over the **OpenAI-compatible audio endpoints** (a base URL, a key, a model), which covers OpenAI, Groq and the many that copy the shape; ElevenLabs and Deepgram as the first two native adapters | the same |
  | VAD, turn | Silero VAD and Smart Turn v3.2 as the CoreML conversions, run directly with no runtime library (slice 7 built this: Silero is the 6.2.1 weights, the only conversion that exists, same project and license as v5; each file is fetched at a pinned commit and checked against its checksum) | the ONNX files of the same two models through `ort`: **not the same files** as the Apple ones, so slice 8a pins its own commit and checksums; what the two clients share is the vectors and the model versions |

- **Echo and barge-in per system.** Apple: the audio engine's voice processing (echo cancellation) allows
  full-duplex barge-in over speakers, as in the lab. Windows and Linux: **half-duplex at launch** (the mic is
  gated while the avatar speaks and a key or click interrupts it; headphones recommended) unless the AEC
  spike of slice 8 passes. This is a stated limit, not a hidden one.
- **The phone** runs its own STT and TTS and talks to the Mac's avatar pane over the pairing it already has.
  An iPhone that cannot run the optional local models uses Apple's or the cloud's.
- **Latency.** End of speech to first sound is the sum of the end-of-turn wait (0.2 to 0.4 s), STT final
  (about 0.3 s streaming), the harness's first sentence, and TTS first audio (0.1 to 0.5 s). The harness
  dominates: the lab saw 3.0 s with a short answer; a persistent ACP session should remove the process start
  but not the model. **Target: P50 5 s with a subscription harness, 2 s with a fast model** (a custom
  harness or OpenCode with a flash model). The avatar's "thinking" state (the lab's eyes up-left and "hm"
  mouth) carries the wait. Whether a spoken acknowledgement while thinking is worth it is the agent's call
  from the persona, not a feature. The slice-0 measure replaces these numbers.
- **Interruptions and tools.** A barge-in is `pane.cancel` followed by the person's words as the next
  prompt, with the part the person heard. A permission request from the avatar's agent is spoken and
  answered by voice ("yes", "no") or on screen; it uses the existing permission events.

### 6. The animation: one package, one runtime per client, a continuous mouth

**Package** (`avatar package`, a folder of a manifest, PNG atlases and one JSON, about 0.5 to 1.5 MB, the
lab's rig is 437 KB plus its atlas): the base picture, the mouth model (the shared vertex topology of the
nine contours, the skin, inner-mouth and lip parts), the eye and blink frames with their rectangles, the
warp regions of the head (the neck pivot, the brows, and the face, jaw, cheek and chest regions, derived
per face by the build, section 4), and the acting constants. Versioned (`format`), validated by
`soyeht avatar build` and by the client on load. Apache-2.0, our own format (the owner's decision of
2026-11-04); Live2D, Spine and Inochi2D are references only.

**The format stays unstable (0.x)** until the renderers of slices 4 and 5 and the build of slice 9b have
all consumed it. Until then the three may change it together, and no avatar package is promised to load
in a later version. Once they have, the format gets its first stable number and the rule of ADR 0161
(only grow) applies to it.

**Runtime** (pure, no IO): the five mouth parameters, the phoneme-to-target table, the damped motion and
slew limits, the morph weights (a convex combination, so the weights sum to 1), the acting layer (idle,
listening, thinking, speaking; blinks, saccades, breathing, head warp). It is a port of
`rig/runtime/mouth.js`, `driver.js`, `core.js` and `sabio-acting.js`; the lab's math is already pure.

- Rust: a new crate `soyeht-avatar` (layer 3, depends on nothing but `soyeht-protocol`, no IO, no async),
  used by the desktop and by `soyeht avatar build` (the same loader, validator and mouth mesh builder).
- Swift: the same runtime in `apps/shared` (`SoyehtClient`), used by the Mac and iOS.
- **The two implementations are held together by vectors** (`contracts/vectors/avatar-mouth.json`: a phoneme
  track in, the five parameters at each 1/60 s out, within a tolerance; and the package load rules), the
  same method the repository uses for the Markdown subset and the layout floors. Written first.

**Continuous mouth is a hard requirement** (the owner, 2026-11-05): the mouth is parameters and geometry,
never a step between pictures and never a cross-fade of two mouths. The runtime has no code path that swaps
mouth drawings. The same holds for a resting expression. The lab shows `smile` and `hm` by a 40 ms
cross-fade of mouth pictures, and the owner forbids swapping or cross-fading drawings. So a resting
expression is a shape of the continuous mouth, or parameters of it: the lip contours of the two resting
frames are extra morph targets (or the extra parameters are a lip-corner lift and a closed-lip hold),
chosen by the acting layer, blended in with the same damped motion as the five parameters, and never
shown as a picture. Which of the two forms carries it is decided in slice 3 by the contact-sheet look. The
acceptance for any change to it is the lab's checker limits ported to a test (ghost
frames 0, largest one-frame change at most 0.65, M/B/P closed at least 90 %, silences closed) **and** a
contact-sheet look by a person across the whole clip, because H1 passed the checker and was rejected.

**Drawing.** The lab draws with WebGL. Soyeht draws by textured triangles from the same parameters. The
reference implementation is a small software rasteriser (about 512 px, a few thousand triangles, one core),
identical in Swift (a CGImage layer) and Rust (an RGBA buffer painted as an image in GPUI), with a GPU
path (Metal; wgpu through GPUI) left for later if the spike measures a cost. The rasteriser is what keeps
one algorithm on three renderers; its frame cost on a Windows laptop is a slice-0 measurement.

**Mouth input**, in three tiers, so any TTS works:

1. phoneme timings from the TTS (local Kokoro with its predicted durations; a cloud adapter that returns
   character or word alignment);
2. **text plus the audio envelope**: the known text becomes phonemes through our own rules and is aligned to
   the voiced span of the audio actually playing (the lab's words-only fallback closed M/B/P 88 %, nearly
   passing; the aligner is slice 3's work item);
3. energy only (the floor).

HeadAudio-style MFCC visemes are not used: they are trained on English and moved the mouth little on
Portuguese in the lab.

**Not at launch**: the layered rig (avatar B), 3D (VRM, NVIDIA heads, MetaHuman), neural talking heads,
screen and camera sharing from the lab.

**Photo-like pictures are the unvalidated part, and the product no longer asks for them.** The validated
mouth morphs nine **painted** drawings whose teeth and tongue blend acceptably; photographic teeth, skin
texture and lighting may ghost or look uncanny when averaged. On 2026-12-15 the owner decided that the
avatars are hand-drawn illustrations in the style of the Sábio, which is the case the lab proved (the build
reads the Sábio, `docs/avatar-build.md`). A person's upload of a photograph is still accepted and is the
unvalidated case; the frame instruction keeps whatever style the picture has.

### 7. Text chat with the same avatar

The avatar pane is the agent pane (same conversation, composer, attachments, dictation, permissions) with
an **avatar stage** above the transcript on every client: a header strip on a phone, a column in a split.
Voice off, the person types and the avatar animates the reply with TTS only if "speak replies" is on, and
mutes if the stage is hidden. Nothing is duplicated between the voice and the text path: voice writes to
the same `pane.prompt` that the composer writes to, with origin `human`.

### 8. Privacy, licenses and the review of the Apple apps

- Default is local or Apple. A cloud STT, TTS or image provider is chosen by name, shows what it receives
  (audio, text, the picture) before the first use, and is described in the App Store privacy answers
  (`docs/app-store.md` section on data) and in the microphone and speech usage strings. Provider keys stay
  in the vault of the device that calls the provider.
- Models are downloaded at runtime after the person presses Install, as ADR 0083 does for Nemotron: nothing
  is bundled, nothing downloads by itself, the install shows size and license. Every library that links
  must pass `scripts/third_party_notices.py` (ADR 0149).
- Model weights are never bundled (ADR 0149 governs what ships and links). **Every provider and model
  descriptor of every catalogue carries its license name and a `commercialUse` flag**, and the
  configuration screen shows a plain label ("research use only") next to any choice whose flag is false,
  before the first use, so the person always sees the terms of what they pick. The flag is data in the
  catalogue, not a rule the engine enforces. The project's own use of Qwen-Image 2.1 is the owner's
  decision (see "Owner decisions").

### 9. The gap for "shown on screen"

The owner's examples show flashcards and exercises on screen. Agents can already write a page into the
project and open a web pane to a server; I found no way to open a project file as a page without starting
a server. The cheapest plumbing is to let `web_open` take a project-relative file path that the engine
serves read-only on loopback for the life of the pane (the page's own scripts may call the agent through
nothing: it is a view; the agent edits files and the page reloads on change). Slice 13. The agent's own
ability to design the exercises is not built.

## Minimum for launch, and what comes later

**Launch (0.1.0), required**: workspace with an avatar agent as the chief pane; avatar library with presets
and upload; generation through the image catalogue (local or cloud, the person's own key for a cloud entry) with the build agent; avatar A with
the H0 continuous mouth on the Mac, iPad, iPhone and the Windows and Linux app; voice loop with Apple speech
on Apple and a local or cloud STT on Windows and Linux; TTS with Apple voices, Kokoro English, and the
OpenAI-compatible cloud adapter; text chat; saved and reusable avatars; the project-file page; half-duplex
voice on Windows and Linux; full-duplex barge-in on Apple.

**Later**: the layered rig and hair physics (avatar B); local image generation as a packaged feature; neural
and 3D heads; Portuguese local TTS through a non-copyleft phonemizer; full-duplex echo cancellation on
Windows and Linux if the spike fails; more cloud adapters; sharing an avatar between people; an avatar with
its own apps in the rail (the lab's "Studies" and "Finances" idea) beyond what the agent builds from
instructions; Android.

## Licenses of what would ship or link

"Ship" means in the product or downloaded by it. "Read on 2026-11-14" means I read the license file or the
model card of the project's own repository that day; everything else says what it rests on or is stated as
unverified.

| Component | License | Verdict |
| --- | --- | --- |
| Kokoro-82M weights | Apache-2.0 (model card read 2026-11-14) | Ship as a download. |
| espeak-ng, used by misaki and by Kokoro and Piper paths for the phonemes of Portuguese and most languages | GPL-3 (`COPYING` of the espeak-ng repository read 2026-11-14; the lab's own note says "not for shipping without review") | **Blocker for Portuguese local Kokoro**: cannot link or bundle (ADR 0149). English works with a dictionary phonemizer. A non-copyleft pt-BR phonemizer is a later slice; until then Portuguese local TTS is the system voice or a cloud voice. |
| sherpa-onnx (an option for STT, VAD, TTS in Rust) | Apache-2.0 for the project (`LICENSE` read 2026-11-14). Whether its Kokoro/Piper path links or loads GPL espeak-ng code is **not verified**: the cmake folder no longer holds an espeak-ng build file, but the source was not read | Do not adopt before reading its build and source; the plan uses `ort` and whisper.cpp directly. |
| Piper engine (`piper1-gpl`) | GPL-3 | Do not use. |
| Silero VAD v5, and the 6.2.1 CoreML conversion slice 7 ships | MIT (`LICENSE` of `snakers4/silero-vad` read on 2026-11-14 and again on 2026-11-16; the model card of the conversion says `license: mit`; the README badge text says "CC BY-NC" but links the MIT file, and the README says MIT) | Ship as a download, pinned to a commit and checked by checksum (`scripts/third_party/models.json`). The availability of both CoreML models rests on one repository of the model host (`aufklarer`, the two repositories named in `models.json`); if it disappears, the built-in fallbacks (loudness, the pause) keep working and the install fails with its reason. A mirror under the project's control is a follow-up for the owner. |
| Smart Turn v3.2 (Daily, pipecat) | BSD-2 (repository `LICENSE` and the model card, read 2026-11-14) | Ship. |
| Pipecat design | BSD-2 | Design reference only; no dependency. |
| Whisper large-v3-turbo and whisper.cpp | MIT (model card read 2026-11-14; whisper.cpp not re-read) | Ship as a download. |
| Parakeet TDT 0.6B v3 | CC-BY-4.0 (model card read 2026-11-14; attribution) | Ship as a download with the attribution. |
| Nemotron 3.5 ASR Streaming | OpenMDW 1.1 (ADR 0083) | Already shipped as an optional download. |
| Chatterbox and its Portuguese fine-tune | MIT (the lab's note); RTF about 1.0, no streaming | Not realtime; later. |
| Qwen-Image-Edit and Qwen-Image-Edit-2509 | Apache-2.0 (model cards read 2026-11-14) | A catalogue entry. The weights are never bundled; they run on the person's or their provider's machine. |
| **Qwen-Image 2.1 (what the lab used, `qwen_image_2.1_int8_convrot`)** | Qwen Research License Agreement, release 2026-09-20 (model card and `LICENSE` read 2026-11-14): grants use, copying and modification "for non-commercial purposes only", defined as research or evaluation; commercial use needs a separate license from the vendor; recipients get a copy of the agreement and a notice; the agreement is under Chinese law | **A known point, decided by the owner on 2026-11-15**: the project's own presets, tests and build path use it (see "Owner decisions" for his reasons). Its catalogue descriptor carries the license name and flag like every other entry. The weights are never bundled. |
| Image providers (cloud) | Their terms | Each catalogue entry shows its license name and flag; the person who builds with a cloud provider uses their own key and its terms. |
| MediaPipe Face Landmarker (the BlazeFace detector and the 478-point face mesh, as ONNX files of `t9749/mediapipe-face-landmarker-onnx`, commit `5c3cc92b`) and the selfie multiclass model | MediaPipe code Apache-2.0 (`LICENSE` read 2026-11-14); the ONNX files' model card says `license: apache-2.0` and that they are tf2onnx conversions of the models inside Google's `face_landmarker.task` (read 2026-12-05); the selfie model is not used | Ship the two face networks as a download after the person's request, pinned by commit and checked by SHA-256 (`scripts/third_party/models.json`, slice 9b). The selfie model is not in the plan. |
| NVIDIA Audio2Face-3D | SDK MIT; weights NVIDIA Open Model License (commercial allowed, to be read); NVIDIA GPU only | Not in the plan. |
| HeadAudio, HeadTTS, three.js, three-vrm | MIT | Not in the plan. |
| TalkingHead avatars (`brunette`, `avaturn`, `avatarsdk`) | CC BY-NC or other non-commercial | **Never ship.** `mpfb` is CC0. |
| Live2D Cubism, OVRLipSync, Wav2Lip | Live2D's free tier excludes products that load user-made models; the others are non-commercial | Do not use. |
| See-through (layer decomposition) | code Apache-2.0, **weights license not stated** | Not a dependency (avatar B, later). |
| MuseTalk, LatentSync and other neural talking heads | not examined | Not tried; out of scope. |
| `ort` (onnxruntime), `cpal`, whisper-rs | `ort` is MIT or Apache-2.0 (`LICENSE-MIT` read 2026-11-14, dual-licensed), and the ONNX Runtime it loads is MIT (slice 9b loads it at run time from the wheel the person installs, pinned and checked, never linked: Microsoft's `onnxruntime` 1.32.0 on the Python Package Index; its `LICENSE` and `ThirdPartyNotices.txt` were read on 2026-12-07); `cpal` and whisper-rs not read, to be confirmed by the notices check when added | Allowed class. |

## Risks

1. **Photo-like faces** are unvalidated (section 6), and since 2026-12-15 only an upload can be one: the
   presets and the examples are drawn in the Sábio's style.
2. **Frame generation quality and cost.** Identity drift and mouth shapes the model refuses (the lab
   needed several seeds). Mitigation: the deterministic `check`, redo loops in the skill, a preset path with
   no generation, and a cost shown before the first build.
3. **No GPU** on most machines: local image generation is not offered to them; they use a cloud key or a
   preset.
4. **Latency with a harness brain** of 3 to 5 s or more. It is the harness's cost; the design hides it with
   the thinking state and gives the fast-model path.
5. **Windows and Linux audio**: no audio code exists there; echo cancellation is unsolved, so half-duplex at
   launch; device selection, sample-rate and permission handling are per system. This is the biggest
   engineering risk after the animation.
6. **Local speech models on the desktop** (CPU-only laptops): a Whisper-class model streams slowly on weak
   CPUs; the catalogue marks engines that do not fit and the cloud is the fallback.
7. **License traps**: espeak-ng (Portuguese local TTS); sherpa-onnx's build; provider output terms. The
   research wording of Qwen-Image 2.1's license file is a known point the owner has decided on, not a
   trap to resolve.
8. **Two implementations of the runtime** (Swift and Rust) can drift. The vectors are written first and
   both pass them in the gate. The package format is unstable (0.x) until slices 4, 5 and 9b have consumed
   it (section 6), so a change to it is made in all three together.
9. **App Store review**: a microphone, speech recognition and cloud audio need accurate strings and
   privacy answers; an avatar of a real person's upload needs the likeness statement.
10. **Scope pull**: the lab holds much that is not in the launch tier (rig B, 3D, vision, frameworks).
    This ADR cuts it explicitly.
11. **The lab's build is specific to one face** (mouth box, ellipses, eye regions and warp regions are
    hard-coded). Until slice 9b derives them from landmarks, no second face builds without hand work.
    Slice 0 sets them by hand for its three faces; 9b is the real test that the derivation works.

## Implementation slices

Sizes in agent-days: S 1, M 2 to 3, L 4 to 6 (the figure is the planning value). The gate and review time
of each slice is included. A slice names its tests.

| # | Slice | Size | Days | Depends on |
| --- | --- | --- | --- | --- |
| 0 | **Spike. Not run yet** (the GPU host's driver was not loaded on 2026-11-15). It was the gate for the whole feature while the faces were to be photo-like; since decision 3 of "Owner decisions" (2026-12-15) the faces are drawn, the one validated face is a drawing and the build reads it (`docs/avatar-build.md`), so it no longer gates the feature and is a test of the frame tooling on a model's output. Three photo-like faces (since 2026-12-15 the product's faces are drawn, decision 3 of "Owner decisions"; the three faces stay a test of the build) through Qwen-Image 2.1 into the 18 frames each, built by hand into the lab's avatar A with the H0 mouth (the regions set by hand, since the lab's build is face-specific), and the owner's look test. Also the software-rasteriser frame cost on a Windows laptop and the Mac, and an ACP-pane brain latency measure, as before. The owner looks and decides. | M | 3 | none |
| 1 | Contract 19 and the additive protocol (avatar library, binding with a revision), store migration, engine methods, vectors, generated outputs | M | 3 | 0 |
| 2 | Workspace as project: folder under the data directory, avatar pane start as chief, persona delivery per harness, per-harness measurement | M | 3 | 1 |
| 3 | `soyeht-avatar` crate: package format, validator, mouth runtime, driver, aligner (tier 2), vectors `avatar-mouth.json` | L | 5 | 0 |
| 4 | Swift runtime and rasteriser in `apps/shared`, avatar stage view for Mac and iOS, vector tests | L | 5 | 3 |
| 5 | GPUI rasteriser and avatar stage on the desktop, frame budget on Windows | L | 5 | 3 |
| 6 | Voice provider catalogue (Swift): `SpeechSynthesizing`, Apple TTS, OpenAI-compatible cloud STT and TTS, Kokoro CoreML (English), key vault, install flow in ADR 0083's style | L | 4 | none |
| 7 | Voice loop (Swift): audio session with echo cancellation, Silero and Smart Turn as CoreML models (no onnxruntime), turn machine, barge-in, sentence chunker, speech text, reply feed, vectors `voice-turns.json` and `speech-text.json`, the timings and limits in `x-clientPolicy.voice`; Mac and iOS (built: `docs/contracts/20-voice-loop.md`) | L | 6 | 6 |
| 8a | Desktop audio I/O (cpal), Silero and Smart Turn through `ort` (the ONNX files of the same versions, their own pinned commit and checksums), turn machine in Rust that passes the vectors of slice 7 and reads `x-clientPolicy.voice`, half-duplex, no echo cancellation (ADR 0174: the AEC attempt is not made; headphones recommended) | L | 5 | 7 vectors |
| 8b | Desktop providers: local Whisper-class STT, Kokoro (English) TTS, cloud adapters, model install and notices | L | 5 | 8a |
| 9a | The image catalogue (descriptor, registry, local and cloud entries, the person's own key for a cloud one, no model hard-wired), the adapters, frame spec, `soyeht avatar frame` and `check`, the `avatar-builder` skill, preset pack generation with Qwen-Image 2.1 | M | 3 | 0 |
| 9b | `soyeht avatar build` in Rust, and the engine's side of a build (the call that starts it, the build state and failure kind, the package hash, the progress event, the ranged read of a ready package, each with its owner and its expiry, and their migration): landmarks through `ort`, the per-face regions derived from them (mouth box, ellipses, eye regions, warp regions), mouth mesh, diff rectangles, atlas, package carrying the warp regions; reproduces the lab's avatar A from its frames and builds the spike's three faces | L | 6 | 3, 9a |
| 10 | Configuration screens: Mac and iOS (SwiftUI), desktop (GPUI); picker, upload, generate (with the image model choice from the catalogue) and progress, harness, STT, TTS, persona, test voice | L | 5 | 1, 4, 5, 6, 9a, 9b (progress) |
| 11 | The avatar pane: stage plus transcript plus composer on all clients, speak-replies toggle, voice on and off (the Apple clients built: `docs/contracts/20-voice-loop.md` section 6; the Windows and Linux app is the second change) | M | 3 | 4, 5, 7 |
| 12 | Library: rename, delete, export and import a package file, reuse across workspaces, phone fetches the package | M | 2 | 1, 4, 9b |
| 13 | A project file as a web page (section 9) | S | 1 | none |
| 14 | QA and hardening: voice matrix on real devices and the VMs, App Store strings and privacy answers, license notices, docs, the preset pack's notice | M | 4 | all |

Total of the slices: **68 agent-days** (3 + 3 + 3 + 5 + 5 + 5 + 4 + 6 + 5 + 5 + 3 + 6 + 5 + 3 + 2 + 1 + 4).

### Calendar estimate, three implementers in parallel, beside the other launch work

- Critical path: 0 (3) then 3 (5) and 9b (6) in parallel, then 4 and 5 (5), then 11 (3), then 14 (4): about
  **22 working days** with no slack, no rework and no other work.
- Add 25 % for integration, review, red gates and rework of a feature that crosses every layer: about 85
  agent-days of effort, 28 days of three people working only on this.
- The three people also carry the rest of the launch work (signing, installers, the update flow, QA of the
  other features). At 60 to 70 % on this feature: about **43 working days, 8 to 9 weeks**.
- If the work starts on Monday 2026-11-16 with the spike, **P50 is the week of 2027-01-11 (43 working days,
  with no pause for the year-end holidays; a week-long pause moves it to the week of 2027-01-18), and the range is
  2026-12-28 to 2027-02-05**. That is about **5 to 9 weeks later than the previous plan** (the launch checklist
  of 2026-11-06 said P50 3 December), because this feature does not overlap with the work that set that date.
- **Cuts, and why none moves the date much**: (a) Windows and Linux voice with cloud providers only, no
  local model there (slice 8b becomes M, about -2 days, and the CPU-speed risk goes); (b) no Kokoro on Apple,
  Apple voices and the cloud only (about -1); (c) voice on Apple clients only, with the Windows and Linux
  avatar answering text with TTS and push to talk (about -3); (d) presets and upload only, no generation by
  an agent (about -6, but the owner asked for generation). Together (a) to (c) save about 6 agent-days, which
  is about one week of calendar. The date moves by more than a week only by dropping a requirement the owner
  made (generation, or Windows and Linux voice) or by the spike failing.
- The slice-0 spike either confirms these numbers or replaces them within 3 working days. It has not run
  yet, so nothing here has been confirmed by it. Do not announce a launch date before it.

## Slice 9a: what was built

Built: the image catalogue, the adapters, the frame spec, `soyeht avatar` (`providers`, `frames`,
`frame`, `check`, `key`) and the `avatar-builder` skill, in the crate `soyeht-image` (layer 3, in
`scripts/check_layers.py` and `AGENTS.md`) and `soyeht-skills`; see `docs/avatar-image-catalogue.md`.
The catalogue's first list (question 4 below): `qwen-image-2.1-comfyui`, a local ComfyUI entry that
carries the project's recipe as data, and `openai-compatible-image-edit`, a cloud entry for any
service that answers the OpenAI image-edit request, with the person's own address, model and key.
The image providers' keys live on the build host, in an owner-only file per provider and address
(a key given for one address is never sent to another); the engine never receives them. The requests
go through the one `curl` builder of `soyeht-process`, which the usage readings use too. The harness's own image tool needs no adapter: an agent makes the frame with
it and runs `check` on the file.

**Untested against any real service.** The ComfyUI recipe and the cloud adapter have met only a
stand-in server with the real `curl`. The first real `soyeht avatar frame` and `check`, on a real
ComfyUI server and on a real cloud service, are owed when the GPU host is back.

Not built, and not measured: the preset pack (the GPU host was not available), the thresholds of
the check (they are data in `frames.json` and are set from the first real outputs), and the cost
per image of a cloud entry. `check` has no landmark test; it arrives with the build of slice 9b (now built: `check` says whether a face is found).
Delivering the skill to the build pane is the build job's (slices 1 and 2).

## Questions for the owner

Answered on 2026-11-15 (see "Owner decisions"):

- Question 6, which model makes the presets and the build path: Qwen-Image 2.1.
- The model part of question 4: the person chooses the image model from a catalogue of providers and
  models, local and cloud; no model is hard-wired.

Still open. Each one is **assumed until the owner answers**, with the recommendation of this ADR:

1. Is a launch with illustrated avatars acceptable if the photo-like look fails the spike? Answered on
   2026-12-15: the avatars are illustrated, in the style of the Sábio (see "Owner decisions").
2. Is half-duplex voice (headphones, a key to interrupt) acceptable on Windows and Linux for 0.1.0?
   Assumed: yes, unless the AEC spike of slice 8 passes.
3. Is Portuguese local TTS on Windows and Linux required at launch? Assumed: no. It needs a
   non-copyleft phonemizer (a later slice); until then the system voice or a cloud voice.
4. Who pays for a build? Assumed: the person, with their own key for a cloud provider (and their own
   computer for a local one). Which providers fill the catalogue's first list is data and is decided in
   slice 9a.
5. Presets: how many, and in which styles (photo-like, illustrated)? Answered on 2026-12-15: 6 to 8,
   hand-drawn illustrations in the style of the Sábio (section 4).

## Consequences

- One agent pane is the avatar's brain for voice and text, so the avatar inherits every harness feature
  (subagents, tools, permissions) and its limits (latency, login).
- The wire gains a small avatar surface and no audio. Phones need no speech model on the Mac.
- The repository gains a pure crate (`soyeht-avatar`, to be placed in `scripts/check_layers.py` and the
  layer list of `AGENTS.md` when it lands, with `apps/desktop` allowed to depend on it as it does on
  `soyeht-protocol`), a Swift runtime, a CLI command group and a skill.
- Two implementations of the mouth and turn logic exist and are tied by vectors, the repository's rule.
- Windows and Linux get their first audio code; the cost is the largest single unknown after the animation.

## Slice 9b, part 1: what was built

`soyeht avatar build`, `models` and the landmark test of `check`, in the crate `soyeht-avatar-build`
(`docs/avatar-build.md`); the engine's side of a build (the call that starts it, its state and failure kind,
the package hash, the progress event, the ranged read of a ready package) is part 2.

- Landmarks come from two ONNX networks of the MediaPipe Face Landmarker through `ort`, which
  loads the ONNX Runtime at run time from the file the person installs (pinned and checked, never
  linked); the models are installed on request, pinned by commit and SHA-256. The detector, the
  region of interest and the projection are our own code (about 250 lines). The program that loads
  the runtime is `soyeht-avatar-build`, a second program of `soyeht-cli` beside `soyeht`, which
  runs it as a sibling (as does the engine): on a Mac the hardened runtime refuses a library
  another team signed unless the loading program has `disable-library-validation`, and that
  exception (ADR 0120) is on this one program only. The runtime has one owner: the crate
  `soyeht-onnx-runtime` holds its pins (`scripts/third_party/onnxruntime.json`), its opt-in install and
  its verified load, and both this build and the voice models of the Windows and Linux app
  (`soyeht-voice-models`, slice 8a) use it, so there is one install folder, one licence row in
  `scripts/third_party/models.json` and one place that checks the library against its pin before it
  loads.
- The lab's hand-set constants became shares of the lips' width, the eye-to-mouth distance and the
  height of the oval, and the avatar A comes back from its landmarks to within a few pixels
  (`tests/lab_avatar.rs`). The mouth model has the lab's topology (221 vertices, 160, 120 and 60
  triangles).
- The build composites each frame over the source (the lab's method, ported: line up, match the tone,
  take only what differs inside the region, feather), so the frames an image model redraws can be used
  as they come. The first package of a real face showed a defect of the desktop rasteriser (a triangle
  walked clockwise read the texels of the wrong corners, PR #304).
- The two resting mouths are not read by the build: format 0.1 has them as parameters, not pictures.
- Measured on avatar A and the spike's three faces: see "How good is it" in `docs/avatar-build.md`. The
  owner's look test of the photo-like faces has not been done and no longer gates anything (see
  "Owner decisions", 2026-12-15).
- The format stays 0.x: the Swift and the desktop renderers and the build have now all consumed it, but
  the engine's side of a build (part 2) and the phone's fetch have not.

The converted models are one person's repository on the model host, pinned by commit; a mirror under
the project's control is a follow-up for the owner (as for the voice models of slice 7).

## Slice 9b, part 2: what was built

The engine's side of a build, as the slice text lists it, each with its owner and its expiry
(`docs/contracts/19-avatar.md` section 7): `avatar.build` (the call that starts it, for a person; an agent
runs the program on its own folder), `Avatar.build` (the state `none`, `building`, `ready` or `failed`, the
failure kind and the package hash and files), `avatar.build.progress` (one event for each step of the program,
not durable), `avatar.package.read` (a range of one file of a ready package as an attachment, under the hash
the caller read) and migration 040. A build that was running when the engine stopped is failed as
`interrupted` when it starts again. The engine starts the `soyeht` program rather than linking the ONNX
runtime, so a crash of the runtime is a failed build and the engine's size and test time do not grow.
Not built: the screens that use it (slice 10), the phone's fetch of a package (slice 12) and a client that
reads the new fields (the generated Swift and TypeScript types carry them, nothing reads them yet).

## Slice 10, part 1: what was built

Built: the avatar screen of a workspace on the Mac (a sheet) and on the phone and the iPad (a sheet), one
`AvatarSettingsScreen` in `apps/shared` that both draw, over `AvatarSettingsModel`, which holds the rules
and makes the calls. The person picks an avatar from the library (`avatar.list`, with the faces this
device keeps), adds a picture to the library with `avatar.create` and the PNG attachment (the picture is
scaled down to the engine's limits on the device when it exceeds them), names it (`avatar.rename`), chooses the agent, model and effort,
how it hears (the dictation catalogue) and speaks (the voice catalogue, with a "Test voice" button that
only plays on the speaker), and writes the persona, which starts from the suggested text of section 1.
Save renames the avatar when its name changed and gives the workspace everything with `avatar.assign`,
naming the revision the client holds (`stale_version` shows the engine's settings again). The Mac opens it
from the View menu ("Avatar of This Workspace…") and from the avatar pane; the phone from the workspace's menu in the sidebar and
from the avatar pane. Nothing is sent before Save, and the screen is offered only when the engine offers
`avatars`.

Not built: generating a face from an image model and the progress of a build (slice 9b adds the build call; the picture section is where that step sits), the desktop screen (GPUI), and the export and
import of the library (slice 12). Not measured: the screen on a real device and with a real second voice
provider; the iPhone layout is checked on the simulator only.

## Slice 10, part 2: models and cloud providers on the screen

Built, in `apps/shared`, drawn by the same screen on the Mac and the phone:

- **On-device models.** A list generated from the catalogues (the dictation engines, the voices,
  `VoiceModelCatalogue.activity` and `.endOfTurn`) of every model this device can run: Nemotron, Kokoro,
  Silero VAD and Smart Turn. It reuses the install step of the dictation Preferences
  (`DictationModelStatus` over `DictationModelStore`): size and license before anything happens, an
  Install button that is the only thing that starts a download, progress, Cancel, failure with Retry, and
  Remove. Cancel keeps the files already fetched, so Install goes on from there. The stores of the three
  voice catalogues are one `VoiceModelStores` in the kit, and the app loads the installed ones at launch
  (no network), so a model installed in an earlier session is found by the next avatar loop.
- **Cloud providers.** A person adds a provider on this device: name, address, the model that hears, the
  model that speaks, the voices, and a key (`CloudSpeechStore`). The key goes to the keychain
  (`ProviderKeyVault`) and nowhere else: not to the engine, not to the preferences that keep the rest of the
  configuration, not to a log. The provider joins the hearing and voice lists of the avatar screen and the
  loop of an avatar, and not the dictation engines of the composer, so a recording never leaves the device
  by the mic shortcut. Its test asks the provider for one answer of each thing it offers (a second of
  silence to transcribe, one word to speak) through the transport that holds the network rules: a key only
  over HTTPS or to this computer, no redirect followed, no provider text in an error.
- **The pickers offer what works.** The hearing and voice lists show a provider only when it can be used
  now: an installed and loaded model, a cloud provider with its key, Apple's speech and voices. The one
  already chosen stays listed with what it needs, so Save says why it is blocked. A model that is missing
  or not loaded is installed from the models list; a provider this device cannot run is not offered.

Not built: editing a cloud provider (remove it and add it again), a native adapter for a provider that does
not follow the common audio endpoints, and the same screens on Windows and Linux.

## Slice 12: what was built

Built: the package of an avatar on the clients' devices (`docs/contracts/19-avatar.md` section 8), with no
change to the wire. A client that sees an avatar `ready` that an open workspace has reads its package with
`avatar.package.read`, checks the listing before reading and each file after, and keeps the package, in one
step, in `<data>/avatar-faces/<avatarId>/`, where the avatar panes already read a face from. The rules of
the check are one vector file, `contracts/vectors/avatar-package-fetch.json`, which `soyeht-avatar` (the
Windows and Linux app) and `SoyehtAvatar` (the Mac, the phone and, through the phone, the watch) pass: at
most the format's files and sizes, plain paths, no name twice, the listed hash the package's hash, each file the
size and the SHA-256 it was listed with. The Mac and the phone fetch in `AvatarPackageLibrary`
(`apps/shared`), the Windows and Linux app in `soyeht_client::avatar_package`; the Rust client learned to
receive the attachment that comes before an answer (`Rpc::call_download`), which it had ignored. A pane
that had no picture for the avatar draws the face when it arrives, and draws the new one when the engine
builds another. The library: `avatar.delete` has its call in the Swift client, which forgets the package and
the picker's small copy of the picture of an avatar that is deleted, and a client that reads the library
forgets the packages of avatars it no longer has. The seam for the relay to the watch is
`AvatarPackageProviding.currentAvatarPackageFolder`: the folder of the package as the phone holds it,
brought up to date first when the engine can be asked.

Not built: **the export and the import of a package file** that this slice's row lists. It is a stranger's
file read by the engine: a container to parse (the engine has no archive reader, and the one in the
workspace belongs to the builder), the library's limits to hold over it and a review of how it is read. It
is its own change. Not built either: a button that deletes an avatar (the call is there), the fetch of
packages that no workspace has, and the watch's side of the relay (W2). Not measured: the fetch on a
device over the tailnet (a package is at most 12 MiB, a request for each 256 KiB); not run: the Windows and Linux
app's fetch against a real engine on a Linux host.
