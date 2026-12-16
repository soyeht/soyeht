# The avatar build (`soyeht-avatar-build`)

ADR 0166, slice 9b. The frames of an avatar (one picture of a face and 16 edits of it, made by
`soyeht avatar frame`, see `docs/avatar-image-catalogue.md`) become the package the renderers
draw: `avatar.json` and the pictures it lists, in the format of `soyeht-avatar` (`docs/avatar-runtime.md`).
The build is CPU work of a few seconds (about 4 seconds for 1024-pixel pictures on the Mac that measured it) and needs no
engine and no network once the face models are installed.

```
soyeht avatar models status                the ONNX Runtime and the two face models, and whether each is installed
soyeht avatar models install [--progress-file FILE]   download the ones that are not, each checked by SHA-256 (the runtime's
                                           wheel is 22.5 MB on a Mac, 27.8 MB on Linux x86_64, 23.2 MB on Linux
                                           arm64, 16.7 MB on Windows x64 and 16.0 MB on Windows arm64; the two
                                           models add 5.3 MB)
soyeht avatar build --source PNG --frames DIR --out DIR [--progress true]
soyeht avatar check ...                    now also says whether a face is found in the frame
```

`--frames DIR` holds one PNG for each of the 16 ids of `soyeht avatar frames` that the package uses
(`closed_MBP`, `A`, `E`, `I`, `O`, `U`, `FV`, `LDT`, `blink`, `half`, `left`, `right`, `up`, `down`,
`upleft`, `soft`), named `<id>.png`, each the size of the source picture. The picture itself is the
`rest` drawing. The two resting mouths (`smile`, `hm`) are not read: format 0.1 keeps them as
parameters of the continuous mouth (`acting.expression`), not as pictures. The command prints the
package's hash, size and files, and what each frame needed (`frames`: how far it was moved and how
many pixels differ from the source). With `--progress true` it writes one JSON line a step on
standard error (`stage`, `done`, `total`: 1 + 16 + 9 + 1 + 1 = 28 steps).

A frame that is missing, is not the size of the source, or has no face the build can find stops it
with a stable kind (`missing_frame`, `frame_size`, `no_face`, `face_too_small`, `face_too_large`,
`lips_outside`, `out_not_empty`, `face_near_edge`,
`model_missing`, `package`, ...), never a path. The source may be up to the library's picture limit
(`avatarPictureDimension`); the package's canvas is that picture made smaller to at most 1024 pixels
on its longest side. A picture with transparency (alpha under 224) is refused; the almost-opaque
alpha channel an image model writes (253, 254) is not transparency.

## The models

Two networks of Google's MediaPipe Face Landmarker (Apache-2.0), converted to ONNX by a third party:
the BlazeFace short-range detector (418 KB) and the 478-point face mesh (4.9 MB). They are the same
networks the lab's first avatar was built with. Nothing is bundled and nothing downloads by itself:
`models install` fetches each file from the model host at a pinned commit and keeps it only if its
size and SHA-256 are the pinned ones (`soyeht-avatar-build/src/models.rs`); a file in the models
folder (`<data>/models/avatar/`) that is not the pinned one is never given to the runtime. The
**ONNX Runtime** they run on is the person's own file too, and is **not linked** into any program of
ours: the `ort` crate loads it at run time (`load-dynamic`) by its full path. `models install` fetches
the wheel of Microsoft's `onnxruntime` package (1.32.0, MIT) for this system from the Python Package
Index, checks the wheel against its pinned size and SHA-256, takes only the library, `LICENSE` and
`ThirdPartyNotices.txt` out of it and checks each again; the library is checked against its pin once
for the process, immediately before it is first loaded (a runtime that is loaded stays, so later
calls do not look again). The pins of the five systems (macOS arm64, Linux x86_64 and aarch64,
Windows x64 and arm64) are data, `scripts/third_party/onnxruntime.json`, read by one crate,
`soyeht-onnx-runtime`, which pins, installs and loads the runtime for this build and for the voice models of the
Windows and Linux app alike: one install folder (`<data>/models/onnxruntime-1.32.0`) that both read (the window's voice store is `<data>/models`, beside the avatar build's `avatar` folder)
(a missing Visual C++ runtime has its own message). **What stops a planted file.** The runtime's folder
must hold only the pinned files, each a regular file and no link, or it is refused. Linux's library
has `$ORIGIN` as its run path and names `libstdc++.so.6` and three more: the program opens those by
soname first, so they are found already open and the folder is never searched for them, and the
library loads through the inode that was hashed (`/proc/self/fd`), so a name swapped after the check
is not what loads (the same person can still overwrite that owner-writable file in place, which is
not stopped). On Windows the library imports `MSVCP140.dll`, `dbghelp.dll` and
others, and only the system folder is searched for them (`LOAD_LIBRARY_SEARCH_SYSTEM32`: not the
library's own folder, not the current folder, not `PATH`); the file that was hashed is held open with
a share mode that lets nobody write to it or delete it until it is loaded. On a Mac neither
is available (the system holds no such handle for a library), the program's own library validation
is off for this one program (ADR 0120) and the folder is the person's own: a program of the same
person could swap the file in the instant between the check and the load, which is the residual risk. A system with no pinned runtime says
`unsupported` (in `models status` and when a build is tried).

**A program of its own.** Loading that library is done by `soyeht-avatar-build`, a second program of
the `soyeht-cli` crate that sits beside `soyeht`. `soyeht avatar build`, `models` and the face of
`check` run it through the bounded runner and pass its answer on, and the engine runs it for a build
(contract 19 section 7). It is separate because on a Mac the hardened runtime refuses a library that
another team signed (this one is ad hoc signed by its maker) unless the program that loads it carries
`com.apple.security.cs.disable-library-validation` (ADR 0120): the exception is on this one program,
which reads a picture and writes files, and not on `soyeht`, the engine or the app. So `soyeht` stays
about the size it was (4.66 MB, against 4.65 MB before the build) and links and loads nothing new on
any system, and no program builds with a network beyond the crates.
`ort` is MIT or Apache-2.0; the models' and the runtime's license rows are in
`scripts/third_party/models.json` and ADR 0166.

The host of the converted files is one person's repository (`t9749/mediapipe-face-landmarker-onnx`).
The commit is pinned, so its content cannot change, but if the repository goes away the install fails
with `model_download`; a mirror under the project's control is a follow-up for the owner.

## The pipeline

1. **Source.** (When several faces are in the picture, the most confident one is used.) The source picture is decoded and made smaller if it is larger than 1024. The BlazeFace
   detector finds the face (the picture is kept square by a border and shrunk to 128 by 128; 896
   anchors; the best box above 0.5), the region of interest is 1.5 times the box, turned so the line
   between the eyes is level, and the landmark model reads it as 256 by 256 pixels and gives 478
   points. The region found in the source is used for every frame, so the landmarks of the frames are
   measured the same way.
2. **Places** (`geometry.rs`). The mouth width, the oval of the face, the eyes and the brows come from
   the landmarks of the source. Every number the lab wrote down for its first avatar (the mouth box of
   300 by 144 pixels, the ellipses where a mouth or an eye frame may change, the neck pivot, the warp
   regions) is written as a share of one measure of the face (the lips' width, the eye-to-mouth
   distance, the height of the oval), so the lab's avatar comes back from its landmarks to within a few
   pixels (`tests/lab_avatar.rs`) and any other face gets its own.
3. **Frames** (`composite.rs`). An image model redraws the whole picture a little. Each frame is lined
   up with the source on a band the edit does not touch (translation by enhanced correlation, which
   ignores a drift of brightness), its tone is matched on a ring around the region it may change, and
   it is taken only where it really differs from the source inside that region, grown and feathered
   (a mouth), or inside the two eye ellipses (an eye frame); the source is everywhere else. A frame
   that was already composited comes out unchanged.
4. **Mouth model** (`mouth_mesh.rs`). The landmarks of the eight composited mouth frames and of the
   source give nine sets of lip contours (20 points each, outer and inner). Every drawing gets the same
   221 vertices and the same triangulation (skin 160 triangles, lips 120, inner mouth 60), each vertex
   placed on the lips of that drawing: rings from the outer contour to the boundary of the morph (skin),
   from the outer to the inner contour (lips), and from the inner contour to its centre (inside the
   mouth). A closed mouth's inner contour is collapsed onto the line of the mouth. The skin fades out
   at one more ring. The O and U drawings are shown a little wider than they are drawn, as the lab does.
   The atlas is the 3 by 3 grid of the nine drawings' crops.
5. **Package** (`assemble.rs`). Each eye frame becomes a patch: the box where it differs from the
   source, two pixels larger. The base picture, the atlas, the eight patches, the mouth model and the
   warp go in one document; the pictures are written first and `avatar.json` last, and the package is
   loaded with the loader every client uses before the build says it is done.

## How good is it

Judged on the lab's avatar A, the Sábio (a hand-drawn illustration, rebuilt from the lab's own frames), and the
spike's three photo-like faces (rebuilt from their accepted frames), 1024 by 1024 pixels, release build. The
Sábio is the style of the avatars the product ships (ADR 0166, decision of 2026-12-15); the photo-like faces
are an earlier experiment that is kept as a test of the build, not as a goal:

| Check | Result |
| --- | --- |
| Packages that load in `soyeht-avatar` | 4 of 4 (and a fifth from deliberately shifted, tone-drifted and noisy frames) |
| Landmarks against the original MediaPipe runtime on the same 40 pictures | mean 1.2 to 2.1 px (0.34 % to 0.69 % of the face's width); the lips alone 1.1 to 2.0 px |
| Each of the nine mouth drawings rendered by the desktop rasteriser at its own weight against the frame it came from, mean gray levels of the mouth box | 0.0 to 0.4 for every drawing but O and U of the three photo faces, except one drawing of face 3 (1.3); 0.8 to 1.0 on A; 3 to 7 for O and U, which are widened on purpose |
| Mix of two drawings (closed to A, rest to O, A to U, rest to FV, E to O at five steps) | one open mouth with a smoothly growing aperture, no ghost, no step (contact sheets of the four faces looked at) |
| Frames shifted by (3.4, -2.3) px with a tone drift and noise, put back by the compositing | shift found 3.40, -2.30 (within 0.02 px); the package differs from the clean one by 0.4 to 0.7 gray levels in the mouth box |
| Warp regions of avatar A from its landmarks against the lab's hand-set constants | pivot within 8 px, jaw 3 px, cheek 5 px, head radii 5 % larger |
| Mouth model of avatar A against the lab's own mouth mesh | same triangulation and vertex order; lips and inner mouth within 1 px on average at rest, the skin's far ring within 4.5 px (the lab set its boundary by hand) |
| Time | 3.2 to 4.7 s for a face in a release build, with the runtime and the models loaded (under a second of it) |

What this does not prove: faces the three spike faces do not look like (a beard, a head turned, a hand), a
frame set from a real image model that was not already composited (the compositing was proved on shifted and
noisy copies of good frames, not on a model's actual redrawing), and the look on a phone or on Windows and
Linux. The Sábio has glasses and builds, so glasses are proved on a drawing.

### A drawn face (the Sábio)

The build reads a drawn face as it reads any other: the two networks find the face, its 478 points and its
lips on a hand-drawn illustration without a setting. Measured on 2026-12-15 on the lab's Sábio (a woman with
round glasses and a cardigan, soft painted background; `rest.png` and the lab's eight mouth frames, its blink
and its seven eye frames, each 1024 by 1024), with `soyeht avatar build --source rest.png --frames DIR --out
DIR` in a scratch data folder, a dev build of the program (its crate is optimised in the dev profile):

- the build was accepted at the first try, in 5.6 s, with no `no_face`, `face_too_small`, `face_too_large`,
  `face_near_edge` or `lips_outside`; the 16 frames moved by 0.0 pixels (the lab composited them) and
  differed from the picture in 7,900 to 18,200 pixels each;
- `soyeht avatar check` on a Sábio frame says `face.found: true`;
- the outer lip contour the build derived from `rest.png` matches the lab's own landmarks of the Sábio
  (`tests/data/lab_avatar_landmarks.json`, the numbers the lab's landmark model gave) within 1.2 pixels on
  average and 2.4 at most, over its 20 points;
- the face is about 300 pixels wide in the 1024 and the lips about 120: well inside the 40 to 270 pixel
  range of the lips that builds.

What this does not prove: a frame set that an image model redrew from a drawing (`lips_outside` is the failure
that a model's wide mouths cause, `docs/avatar-image-catalogue.md`), which needs a run on the GPU host, and
the other presets, which are not drawn yet.

## The engine's side (part 2)

`avatar.build`, `avatar.package.read`, `Avatar.build` and the event `avatar.build.progress`
(`docs/contracts/19-avatar.md` section 7). The engine does not link the ONNX runtime: it starts the
`soyeht-avatar-build` program that is next to it, with `--data-dir`, `--progress-file` and the avatar's own folder, through
the bounded runner (`soyeht_process::run`, a deadline of ten minutes), as a background job on a thread of
its own, so the Core lock is held for two changes of state and never while the program runs. A crash of
the runtime ends the program and fails the build with a kind. While the program runs a thread of the job
reads its progress file (a file of its own for each build, read as a regular file of a small size, never through a link) every 100 ms and has each new step published under the lock as a
`avatar.build.progress` event (`Posts` of `offload.rs`). The program's report (the package hash and every
file with its size and SHA-256) is checked by reading every file back before the package replaces the
one before. A test replaces the program with `Hooks::avatar_builder` (a stand-in that makes a package of
two files); `CliBuilder` is tested against a shell script that plays `soyeht-avatar-build build`, and the real program is run once with the engine's own argument list (`soyeht_avatar::build_arguments`) so that a renamed flag fails a test. `avatar.package.read` opens the file without following a link and reads only the range asked (at most one attachment payload), not the whole file; that read of one range still happens under the Core lock.
