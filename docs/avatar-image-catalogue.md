# The image catalogue and the frame tooling (`soyeht-image`)

ADR 0166, slice 9a.

**Status: nothing here has met a real service.** The ComfyUI recipe and the cloud (OpenAI-style)
adapter are tested only against a stand-in server on the loopback, with the real `curl`. The GPU
host could not run when this was written, so the first real `soyeht avatar frame` and `check`, on
a real ComfyUI server and on a real cloud service, are owed when it is back; until then the node
names of the recipe, the request fields a service accepts, and the thresholds of the check are
unconfirmed.

An avatar is one picture of a face and 18 edited copies of it (eight mouth
shapes, a blink, seven eye frames, two resting mouths). This is what makes the edits: a catalogue
of image providers the person chooses from, the adapters that send one edit to a provider, the
frame spec, and the commands that make and check one frame. The package build that turns the
frames into an avatar (landmarks, regions, mouth mesh, atlas) is slice 9b.

## Where it lives

`engine/soyeht-image` is a layer 3 building block (AGENTS.md): it depends on `soyeht-platform`
and `soyeht-process` and on no other building block. The command line is its only user today
(`soyeht avatar`, in `soyeht-cli`, which needs no running engine), and the engine can use it
later for the build job and for listing the catalogue to the clients (slices 1 and 10). It is not
in `soyeht-avatar`, which stays pure (no IO, no async runtime) because the renderers use it.

## The catalogue

One descriptor per provider, as data (`soyeht-image/data/catalogue.json`); the code reads the
list and never matches on an id or a model name. A descriptor holds:

- the id, the names, `locality` (`local`: a computer of the person's own; `cloud`: someone else's)
  and `adapter` (which protocol it speaks);
- the `model` and `endpoint` it starts with, both optional: the person gives their own for one
  call with `--model` and `--endpoint`, and a model is refused where the protocol takes none. A
  cloud entry takes only an https address; a local one may take http. An address never holds a
  user name, a password, a query or a fragment. A cloud entry's address and model are the
  person's to give, never guessed;
- `needsKey`: whether the provider needs the person's own key;
- `sends`: what the provider receives (the picture, the instruction), which a screen names before
  the first use;
- `license`: a name and `commercialUse` (false for research-only terms, absent when not known). It is data for the screens, and nothing enforces it;
- `timeoutSeconds` and `sizeMultiple` (both sides of the picture must be a multiple of it);
- for a ComfyUI entry, the `recipe`: the graph in its API form and the places the edit's values go.

The first list (the "Questions for the owner" item 4 of ADR 0166, decided here):

| id | where | adapter | notes |
| --- | --- | --- | --- |
| `qwen-image-2.1-comfyui` | local | `comfyui` | The recipe the project's own presets and tests use. The server is the person's own, at `http://127.0.0.1:8188` unless `--endpoint` says another. |
| `openai-compatible-image-edit` | cloud | `openai-images` | Any service that answers the OpenAI image-edit request. The person gives the address and the model and has their own key. |

Adding a provider is adding an entry; adding a protocol is adding an adapter (one file of
`soyeht-image/src/adapter/` and a value of `Adapter`).

### The adapters

Both send their requests with `soyeht_process::curl`, the one builder of a `curl` command line
(also used by the usage readings of the engine; a `proxy` in the person's own `.curlrc` no longer applies to either, the proxy environment variables still do): the system's `curl` (on Unix the first of
`/usr/bin/curl`, `/bin/curl` and, for a NixOS machine, `/run/current-system/sw/bin/curl`; never
one found on a search path) started with `--disable`, so no `.curlrc` changes it, `--globoff`, so a
`{` or `[` in an address is never expanded, and no redirect followed. Headers, form fields and the
body go in the configuration `curl` reads on standard input, so a key is never on a command line;
every address part a server sends back is percent-encoded. A key is sent only over https or to
this computer.

- `openai-images`: `POST {endpoint}/images/edits`, a multipart form with `image`, `model`,
  `prompt` and `size`; the answer must hold the picture as base64.
- `comfyui`: `POST /upload/image`, `POST /prompt` with the entry's graph and this edit's values
  (picture, instruction, seed, width, height), `GET /history/ID` until it is complete, and
  `GET /view` for the saved picture. The seed matters only here: the OpenAI-style request has none.

A provider whose tool is the harness's own image tool needs no adapter: the agent makes the frame
with that tool and runs `check` on the file.

### The person's key

A key belongs to one provider **and one address**. `soyeht avatar key set PROVIDER [--endpoint URL]`
reads one line from standard input and stores it in `<data>/image-keys/<provider>/<digest of the
host and port>`, an owner-only file in owner-only folders (`soyeht_platform::fs`), with the host
it was given for. A call to another address does not find it and is refused
(`KeyForAnotherAddress`), so a key given for one service is never sent to another. `key clear
PROVIDER [--endpoint URL]` forgets one address's key or all of the provider's, and works for an
id that has left the catalogue. `providers` shows the addresses a key is stored for (`keyHosts`),
never a key. The key is never printed, never logged, never part of an error (a service's own
error text has it taken out) and a stored file is checked again when it is read. This is the
build host's vault of ADR 0166 section 2: the engine does not receive keys from the clients, and
a phone that uses an avatar needs none.

## The frame spec

`soyeht-image/data/frames.json`. Each frame has an id (the ids of the avatar package: `closed_MBP`,
`A`, `E`, `I`, `O`, `U`, `FV`, `LDT`, `blink`, `half`, `left`, `right`, `up`, `down`, `upleft`,
`soft`, and the resting mouths `smile` and `hm`), a group and the change it asks for. A group holds
the prompt template, what must stay the same, and the least and most of the picture the change may
cover. The ids are tied to `soyeht-avatar` by a test of `soyeht-cli`.

`soyeht avatar check` cuts the picture into 16-pixel squares and counts a square as changed when
a tenth of its pixels moved by more than 24 (of 255), so the faint noise of a model that redraws
the whole picture is not a change. It reports the changed share, the box around the changed
squares and, when the agent gives `--region`, the squares outside it, and names the problems:
`size_differs`, `unchanged`, `changed_too_much`, `outside_region`. These measures and the
thresholds of each group are data and **have not been tuned on real outputs yet** (no image model
was available when this was written); the first runs on the GPU host set them. The check cannot see
identity, a head that tilted by a little, or whether a mouth looks like its sound: the agent looks
at the frame, as the skill says. `check` also says whether a face is found in the frame (`face`, from the models of `soyeht avatar models install`, `docs/avatar-build.md`): the build cannot use a frame with none.

## The commands

```
soyeht avatar providers                       the catalogue, with whether a key is stored
soyeht avatar frames                          the 18 frames
soyeht avatar frame --provider ID --frame FRAME --source PICTURE.png --out OUT.png \
    [--endpoint URL] [--model NAME] [--seed N] [--extra TEXT] [--timeout SECONDS]
soyeht avatar check --frame FRAME --source PICTURE.png --image OUT.png [--region X,Y,W,H]
soyeht avatar key set PROVIDER [--endpoint URL] | soyeht avatar key clear PROVIDER [--endpoint URL]
```

All of them print JSON. They work with no engine running.

## The skill

`engine/soyeht-skills/skills/avatar-builder/SKILL.md` tells an agent how to produce the set: what
to ask the person first, how to use the two commands, what to look for in a frame, when to redo
one and when to stop. It holds no list of frames (the command prints it). The build job of
slices 1 and 2 puts it where the avatar's helper pane loads it; nothing places it yet, and a test
keeps it a valid skill that names the commands it relies on.

## The style of the avatars

The owner decided on 2026-12-15 that Soyeht's avatars are **hand-drawn illustrations in the style of the
lab's avatar "Sábio"**, not photo-like faces. The Sábio is a warm storybook illustration of a woman with
round glasses and a cardigan, drawn in soft painted colours with clean brown outlines, on a soft painted
background. It is the one face the animation was validated on (ADR 0166, "Which animation is the validated
one"), and `docs/avatar-build.md` shows that the build reads a drawn face. A person can still upload any
picture of their own, a photograph included; the style is what the project makes and shows: the presets, the
examples, the screenshots and the documents.

**The style description.** The presets and every example follow it, word for word, as the style part of the
portrait prompt:

> A hand-drawn storybook illustration of one adult character, head and shoulders, centred, facing the
> camera, with a warm, gentle expression, the lips closed in a small smile and the eyes open. Soft painted
> colours in a warm, slightly muted palette, clean thin brown outlines, a light watercolour and pencil
> texture, gentle painted shading. A soft, blurred, painted background of a room, low in contrast, so the
> face is what the eye finds first. It is not a photograph, not a 3D render and not a flat icon.

What a picture needs so that the build and the animation work (from the Sábio, and from the build's limits):

- one face, a person or a character, looking at the camera and upright; hair, glasses and a hand-drawn
  background are fine, a hand or an object over the face or the mouth is not;
- the face about a third of the picture's width, so that the lips are about 100 to 150 pixels wide in 1024
  (the build takes lips of 40 to 270 pixels); the head and the shoulders fit inside the picture with room
  around them;
- the lips closed and relaxed, the eyes open, the teeth not shown: every frame is this picture with one
  feature changed;
- 1024 by 1024 pixels, square, the sides a multiple of 16;
- no text, no watermark, no logo, and no real person: the presets are imagined characters, and never a
  portrait of a real or a famous person.

The presets differ in the person (age, hair, glasses, clothes, the room), never in the style.

**The frames keep the style.** An image model asked to change a mouth in a drawing may repaint the whole face
as a photograph. The instruction `soyeht avatar frame` sends therefore ends with the sentence of `style` in
`soyeht-image/data/frames.json`: "Keep the exact art style of the picture. If it is a hand-drawn
illustration, the changed part is drawn by the same hand, with the same outlines, the same soft painted
colours and the same brush texture, and it never looks like a photograph, a 3D render or a realistic face: no
skin pores, no glossy highlights, no lifelike teeth. If it is a photograph, it stays a photograph." The test
`every_prompt_keeps_the_art_style_of_the_picture_and_asks_for_no_photograph` pins it, and that no other part
of an instruction names a photograph or a realistic look. The agent's look at each frame
(`avatar-builder` skill) checks that the frame is still the same drawing.

## The preset pack

Not generated yet: the GPU host's driver was not loaded when slice 9a was written. When it is, for
each of the 6 to 8 presets:

1. Make the portrait with Qwen-Image 2.1 on the project's ComfyUI: an imagined character (no real
   person), in the style description above, with the person of this preset (age, hair, glasses,
   clothes, room) written after it, 1024 by 1024 pixels. Look at it next to the Sábio: the same hand,
   the same kind of line and colour. Keep it as `source.png` in a folder of its own.
2. In a Soyeht pane, ask an agent: "Use the avatar-builder skill with the picture `PRESET/source.png`,
   the provider `qwen-image-2.1-comfyui` and the server at `http://HOST:8188`, and write the frames
   to `PRESET/frames`." The agent runs `soyeht avatar frame` and `check` for each frame, and
   rejects a frame that stopped being a drawing. The
   lab measured about seven tries per frame and 14 seconds per try on an RTX 4090, so about 35 GPU
   minutes per preset.
3. Build the package from `PRESET/frames` with `soyeht avatar build` (`docs/avatar-build.md`).
4. Collect the packages as the downloadable pack, with its notice.

The first run also measures what this document says is not measured: the thresholds of
`frames.json`, and the cost per image of a cloud entry. It is also the first time the recipe and
the cloud adapter meet a real service; if a node, a field or a status differs, fix the data or the
adapter then.
