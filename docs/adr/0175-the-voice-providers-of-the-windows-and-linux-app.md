# ADR 0175: The voice providers of the Windows and Linux app

- Status: accepted. Slice 8b of ADR 0166. Adds one crate to the desktop workspace and its layer; the wire and the
  engine do not change, and no view is wired in this change (the window adapter is another change).
- Date: 2026-12-06

## Context

Slice 8a gave the Windows and Linux app the voice loop, the audio and the two small models of the loop, and left
two traits for the rest: what listens (`SpeechRecognizing`) and what speaks (`SpeechSynthesizing`). ADR 0166
names the launch set for this system: a local Whisper-class recognizer on the processor, Kokoro in English, the
OpenAI-compatible cloud adapters, and half duplex; no Portuguese voice on the device (the phonemizer other
languages need is GPL, ADR 0149). The Apple clients already have the catalogue (slice 6): the same words,
ids and cloud rules must reach a person on the other system, and they must not be written twice.

## Decision

- **Whisper small as int8 ONNX files, on the runtime of slice 8a.** Chosen by measurement, not by size: on the same
  spoken sentences the base model's Portuguese word error was 26% and small's 12% (English 3% for both), and tiny's
  32%. About 250 MB, installed only when the person asks, each file pinned by commit, size and SHA-256. The model
  has no streaming: it reads the whole turn when it ends, within `finalizeTimeoutMs`. It is not told the person's
  vocabulary.
- **Kokoro 82M as the 8-bit ONNX file, with misaki's lists and a small phonemizer of our own.** The 8-bit file
  speaks as clearly as the 32-bit one in a round trip through Whisper (the same errors), in half the time and a
  quarter of the size. The phonemizer is lists first, the word without its ending, the letters of an acronym, two
  listed words, and a guess from the spelling; numbers are said as words. It is a weaker reading of an unlisted
  word than the neural model of the Apple bundle, and it needs no other model, no GPL code and no part-of-speech
  tagger. English only, and the catalogue says so as `KokoroEngine` does.
- **One new crate, `soyeht-voice-providers`,** for what has no model of its own: the catalogue, the cloud
  adapters, the key vault and the ports. The models stay in `soyeht-voice-models`, the one crate that touches
  `ort`.
- **HTTP is the bounded runner's `curl`.** The desktop already runs the update check and the model downloads
  that way (ADR 0122, 0174), and it keeps a key off the command line, follows no redirect unless asked and cuts
  an answer at a limit. No HTTP client library is added, so no TLS stack and no certificate store enters the
  build. The cost is no idle timeout (only the connection's 10 seconds and the request's deadline) and one
  process per request.
- **Keys are files only the person can read,** one per provider, in a folder made private
  (`soyeht_platform::fs`), as the device's other secrets are; a `Secret` carries the value, which never prints.
  The Apple clients' keychain has no counterpart that every Windows and Linux machine has (Windows Credential
  Manager and the Secret Service are each their own dependency), and the file is what the device key of the
  pairing already is.
- **The rules are shared as a vector and as policy, not copied.** `x-clientPolicy.voice` gains the numbers the
  Swift code held as literals (the prompt limit, the response limit, the deadline, the recording limit, the
  default languages, the pace range, the gap between pieces of Kokoro), and the Swift code reads them.
  `contracts/vectors/voice-providers.json` holds the cases (what makes a configuration usable and where its
  endpoints are, the key, the requests, the language, the prompt, the deadline, the pace, the WAV files, the
  failure texts, the Kokoro voices); the Rust and the Swift implementations pass it.
- **The person adds a cloud provider in the Voice panel, with the Apple clients' fields and rules.** The list
  (name, address, models, voices; never a key) is `voice/cloud-providers.json` of the data folder, beside the
  keys (`voice/keys`), owner-only, in the Apple clients' `Codable` shape; the models are in the data folder's
  `models`, and only `voice` is made private. An entry this version cannot read, and the fields of an entry that
  it does not know, are kept and written back, and a file that is not a list is never written over. The list is
  read again inside every change, under a system lock on a file beside it (made owner-only, never through a link). A change waits
  up to three seconds for it and then says the list was not saved; opening the list, which runs when the window
  starts, tries once and sweeps nothing while it is held; a file system with no locks (`soyeht_platform::fs::try_lock_file` says
  so, ENOLCK and ENOTSUP included) goes on without one and sweeps nothing. A key
  that no entry owns is forgotten when the list is opened. A person who never added a provider has no folder, no
  list and no lock file. The key is
  typed into a field that draws stars and never copies out, goes to the key file before the list is written (and
  is forgotten again when the list cannot be written), and is never shown again: a row says only whether one is
  saved, and Test says the kind of an error with a fixed sentence, never the provider's words. An id is `cloud.`,
  a slug of the name in ASCII letters and digits (the key store names a file by it, and the Apple clients use the
  same rule) and six random hexadecimal digits. The catalogue is made again when the list changes, and keeps the
  local models it has loaded. The rules, the sentences and the slug are cases of
  `contracts/vectors/voice-providers.json` that both clients pass.
- **No fallback voice or recognizer.** The Apple catalogues fall back to an entry that needs nothing installed.
  This system has none, so a provider that is not ready is an error with its reason and the loop does not start
  with it.

## Consequences

- A person who never turns the voice on downloads and loads nothing; one who does downloads about 370 MB for
  the two local providers (the models and the ONNX Runtime), or nothing for a cloud provider.
- The first sentence of Whisper's answer takes about a second on a fast laptop-class core and more on a slow one:
  the encoder always reads thirty seconds. Where that is too slow for `finalizeTimeoutMs`, a smaller model (base,
  Portuguese worse) or a partial text from a recognizer that runs while the person talks are the options; the
  numbers of the target machine decide, and they are not measured yet.
- A recognizer that reads the whole turn at its end needs more than the 3 s the turn machine gives; the
  recognizer says how long it needs (a policy number per second of speech), and a turn that is lost shows a failure.
  The Apple clients' cloud recognizer has the same short wait and is moved to the rule in a change of its own.
- A local model with a better phonemizer, or Piper-class voices for Portuguese, are later ADRs.
