# ADR 0229: An audio device the system holds does not hold the voice

- Status: accepted. Changes how `soyeht-voice-audio` (ADR 0174) runs its streams and what it may depend on; the
  wire and the engine do not change.
- Date: 2026-12-24

## Context

WASAPI and ALSA can hold the call that opens or closes a stream for as long as they like. ADR 0174 gave each
stream a thread of its own, and the one who asked waited for its answer with no limit and joined it to close it.
The window was never the one asking (the voice loop has a thread of its own, and "Test voice" runs in the
background), but the loop stopped with the call: no line under the stage, nothing heard, one more stuck thread for
each retry, and a sentence or a microphone that started late when the system let go. The Apple clients answer this
with one audio thread and a deadline (contract 20, section 4).

## Decision

- **Threads.** One opening thread for each direction, microphone and loudspeaker, one call at a time; and **one
  owner thread for each open stream** (cpal's streams may move between threads, which the build asserts).
  Threads alive are the two openers and one for each stream that is open or closing, never one for each attempt.
  Not the single thread of the Apple clients: there a held open would keep every close behind it, and here a
  microphone must close at once whatever the system holds, the loudspeaker or another pane's microphone.
- **Who owns a stream, and who may close it.** Its owner thread holds it and drops it. Two paths drop a stream
  on the opening thread instead, before it has an owner: a `play` that fails, and an owner thread that cannot be
  started. A close the system holds there holds that opening thread, which the deadline of that start covers.
  Whoever has its handle may let it go, by dropping the handle or by cutting the microphone; neither waits.
  A device's next stream is made after its closing ones are closed. No thread of the audio is joined: at quit,
  the process ends with whatever the system still holds, and the system takes the device back.
- **"Held"** is a start that met its deadline while its opening thread was still in a call of the system, or
  still waiting for a close that the system holds. It lasts until that call returns.
- **The deadline is `x-clientPolicy.voice.startDeadlineMs`.** Past it the start is given up. A stream that is
  made too late is closed and never started; one that the system held while it started is closed as soon as that
  call returns, with nothing taken from it and nothing played. A start that is given up or refused shows "There is no loudspeaker." or
  "There is no microphone to listen with.", and while a call is held every new start, of either device, is refused
  at once. A held thread is never abandoned or replaced, so a retry adds no thread.
- **A stop closes the microphone from the thread that asks**, through the `Cutoff` of its `MicSink`, and the
  microphone delivers nothing from then on. It does not wait for the loop, which may be waiting on the
  loudspeaker.
- **`soyeht-voice-audio` may depend on `soyeht-protocol` and `soyeht-platform`**, both below `soyeht-voice`: the
  deadline from the shared policy, and the log line through `soyeht_platform::log` with its streak and its panic
  guard. It takes no other Soyeht crate and no IO of the engine. `scripts/check_layers.py` holds this.

## Consequences

- A device that the system never returns leaves the voice refused until the app restarts, with the text for a
  missing device; the window goes on.
- The loop's thread still waits for a start, up to the deadline, so what else is asked of the loop meanwhile (an
  interrupt, a reply) is read after it.
