# ADR 0174: The voice loop on Windows and Linux runs on cpal and an ONNX Runtime loaded at run time

- Status: accepted. Slice 8a of ADR 0166. Adds two crates to the desktop workspace and their layer; the wire and the
  engine do not change, and no view is wired in this change.
- Date: 2026-12-05

## Context

ADR 0166 gives the Windows and Linux app the same voice loop as the Apple clients (contract 20), at half
duplex: the pure rules landed first (`soyeht-voice`, passing the same vectors), and slice 8a is the rest of the
loop. It needs three things the desktop did not have: audio in and out, two small ONNX models (Silero VAD
and Smart Turn, the same versions the Apple clients run as CoreML files), and a runtime to run them. Each has a
cost that is not in the code: a build that links audio or the runtime needs them on every machine that builds
or runs the app, and a person who never turns the voice on would carry them anyway.

## Decision

- **Audio is `cpal`, in a crate of its own, `soyeht-voice-audio`.** WASAPI on Windows and ALSA on Linux (the
  sound servers answer through the ALSA plug-in); no optional host is turned on. The loop names what it needs
  as the traits `Microphone` and `Speaker`; the crate implements them for the default devices, each stream on a
  thread of its own (ADR 0227 replaced this with one thread for each direction and a deadline) (cpal's streams stay on the thread that made them, so the two types are `Send`), with a
  resampler of our own (a windowed sinc, deterministic and tested against tones, no dependency).
  `libasound` is a link-time dependency of the app on Linux the day the window uses the crate; the Linux gate
  and the package build lists already carry it.
- **The runtime is loaded at run time (`ort`'s `load-dynamic`).** The app is built with no ONNX Runtime and
  starts without one; a person who turns the voice models on installs the runtime with them. The library is
  the project's own wheel on the Python Package Index (Windows and Linux, x86-64 and Arm64), fetched at a
  pinned address, checked whole against its SHA-256, and read with a zip reader: only the library, its license
  and its notices are kept, each checked again (all three before any is written, the library last, so a
  crash leaves a runtime that installs again and never one with no license). It is opened by its full path, so
  the runtime that Windows keeps in its system folder is never taken for it. The two pinned Windows libraries
  import the Visual C++ runtime (`MSVCP140`, `VCRUNTIME140` and, on x86-64, `VCRUNTIME140_1`), which the wheel
  does not carry, and the standard search order would look for those in the current folder and in `PATH`, where
  a program of the same person could plant a file. The library is therefore opened first through
  `soyeht_platform::library::preload` (`LoadLibraryExW` with `LOAD_LIBRARY_SEARCH_SYSTEM32`
  alone, so not the library's own folder either, where a planted `dbghelp.dll` would run: a later
  change, ADR 0166 section 8; a no-op that only checks the file elsewhere) and kept open, so the loader
  crate's own open by the same path finds it loaded. A computer without the Visual C++ runtime gets its own
  sentence (`RuntimeError::MissingDependency`) and the floor. A runtime that is missing or will not load leaves
  the floor in its place (the loudness detector; the pause alone), with a sentence for the person.
- **The models are the ONNX files of the same versions, pinned like the Apple ones.** Silero VAD 6.2.1 from the
  project's repository at the commit of its tag, Smart Turn 3.2 (the int8 CPU file) from the model repository
  at a pinned commit; each is downloaded only when the person asks (`VoiceModelStore::install`, through the
  bounded `curl` runner, HTTPS only), and kept only with the pinned size and SHA-256. They are not the files
  of the Apple clients, which have the front end of Smart Turn inside the model; the Rust crate computes
  Whisper's log-mel features itself and is checked against the models' own Python code. What the clients share
  is the vectors (`voice-front-end.json`: frames, loudness detector, the last eight seconds, the padding, the
  fall back from a model that cannot answer) and the versions.
- **One loop, driven by events.** `VoiceLoop` runs the brain of the Swift `VoiceLoopController` on a thread
  of its own: the turn machine, the front end, the recognizer, the reply feed and the queue of sentences, with
  the work that takes time (a voice, the end-of-turn model) on threads that answer by events, so every wait of
  the Swift loop (a sentence held while the person talks, a voice that finishes late, a microphone that goes
  silent) is a state of one thread and is tested without a clock or a device. The recognizer and the voice are
  traits (`SpeechRecognizing`, `SpeechSynthesizing`): slice 8b implements them. The loop's thread builds the
  ports itself (`VoiceLoop::spawn` takes a function that makes them), because opening the runtime and two ONNX
  sessions takes as long as it takes and the window that asks for the loop must not wait for it. A post never
  waits (it is safe on an audio thread) and only the microphone's buffers are ever dropped, past a bound of
  about ten seconds of them, so a stop, the end of a sentence or a recognizer's text is never lost to a loop
  that is behind. A stop is counted when it is asked and so also cancels a start that was waiting for a
  permission, and the pane is told only when what the stage reads has
  changed, not for each frame of silence. A loudspeaker whose stream ended (the default device changed or went
  away) is closed, and the next sentence opens a new one.
- **Dependencies.** `cpal` (Apache-2.0), `ort` (MIT OR Apache-2.0, pinned at its release candidate, whose API
  changes between candidates), `realfft` (MIT; Whisper's transform is 400 points, which no power-of-two FFT
  gives) and `zip` (MIT; reads one entry of a wheel). The models and the runtime are rows of
  `scripts/third_party/models.json`, with the license each was read under.

## Consequences

- The app's binary does not change until a view uses the crates, and then it links `cpal` (and `libasound` on
  Linux) and nothing else; the runtime and the models are files in the person's folder.
- A new version of a model or of the runtime is a change to `catalogue.rs`, reviewed with its license and
  checked by the same SHA-256.
- The Windows build is checked for x86-64 and Arm64 without a Windows machine; the Linux build and a real
  capture, playback, install and inference were run on an Arm64 Linux machine (the report of the change says
  what the virtual machines have).
- The `install_check` example (soyeht-voice-models) installs, loads and asks the models into a store's root; on
  Windows it is run under another name (a copy called, say, `models_probe.exe`), because the system's installer
  detection demands elevation for an executable whose name holds "install" (error 740). The `speech_check`
  example takes the folder above the store's root instead; each says so in its own comment.
- Echo cancellation is not attempted: the loop is half duplex (`VoiceLoopOptions::half_duplex`), which is
  the launch mode of ADR 0166. A device chooser and the pane, Preferences and notice views that use the loop
  are the window's, and the providers are slice 8b.

## Alternatives not taken

- **`ort`'s `download-binaries`** links the runtime into the binary at build time from the host of the crate's
  author, and its binaries for Windows exist only with DirectML turned on: every build and every person would
  carry the runtime for a feature most never turn on, and a build would need the network at a host that
  no gate step of ours covers.
- **sherpa-onnx** brings its own build and an unread espeak-ng path (ADR 0166 asks not to adopt it before its
  source is read).
- **A pure-Rust ONNX runtime** (`tract`) would drop the runtime file, but the two models are checked here only
  on Microsoft's runtime, the one their own code is written against, and a runtime that supports fewer
  operators is a risk for each new version of a model.
