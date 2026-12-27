# Contract 20 · The voice loop

Status: v1, slice 7 of ADR 0166 (the Apple clients), slice 8a (the Windows and Linux app) and slice 8b (its
providers). The Apple
slice landed in three changes: the specification (sections 1 to 3: the policy, the vectors and the pure rules,
`VoiceTurnMachine`, `SpeechText`, `SentenceChunker`, `ReplyFeed` and `HeardSpeech` in `apps/shared`); the two
optional models (`VoiceModelCatalogue` in `apps/dictation`); and the audio session and `VoiceLoopController`.
Section 4 says what the models and the audio must do on the Apple clients, section 5 what the front end of the
models shares with every client, section 6 the avatar pane on the Apple clients (slice 11), section 7 what the
Windows and Linux app does, section 8 privacy, section 9 what listens and what speaks on the Windows
and Linux app (slice 8b). Vectors:
`contracts/vectors/voice-turns.json`, `contracts/vectors/speech-text.json` and
`contracts/vectors/voice-front-end.json` and `contracts/vectors/voice-providers.json`, written by
`contracts/voice_vectors.py`. Numbers: the `voice` group of
`x-clientPolicy` in `contracts/protocol.json` (`ClientPolicy.voice...` in Swift, `client_policy::VOICE_...` in
Rust).

The Rust implementation of sections 1 to 3 and 5 is the `soyeht-voice` crate of the desktop workspace
(`apps/desktop/crates/soyeht-voice`, slice 8a of ADR 0166): it passes the first three vector files, and it sits on the
client's Markdown parser because the speech text is read from it. The same crate holds the loop that drives the
rules (section 7); the audio, the models and the providers are three crates of their own, `soyeht-voice-audio`,
`soyeht-voice-models` and `soyeht-voice-providers`.

The loop runs in the client that has the microphone and speaker. Speech is recognised and spoken on that
device; only text crosses the wire, as the person's next prompt and the agent's reply. This contract adds
no method, event or capability: it is the rules two clients must share.

## 1. What is shared and what is not

Shared, as vector files that every client passes: the turn machine, the speech text, the sentence
chunker, the reply feed, and the part of a reply the person heard. They are pure and deterministic: time is
data, never a clock. Their numbers (frame size, timings, listener noises, sentence limits, stops, closers and
abbreviations) are not repeated in the vectors: they are `x-clientPolicy.voice`, and the cases are written
for those values. A case that needs another value says so in its `config`. Changing a value of the policy
changes cases of the vectors in the same change.

Not shared, and not rules: the audio path (the operating system's echo cancellation and device handling),
the speech and turn models behind their seams, the voices, and what the agent says. The persona is text the
agent follows. Nothing here encodes how long the avatar speaks, in what style, or whether it acknowledges
the person while it thinks.

## 2. The turn machine (`voice-turns.json`)

Four states, in nine phases:

| State | Phases | Meaning |
| --- | --- | --- |
| `idle` | `off` | the loop is not running |
| `listening` | `waiting`, `hearing`, `deciding` | nobody talks; the person talks or paused briefly; the pause is long enough that the end-of-turn model was asked |
| `thinking` | `finalizing`, `waitingReply`, `probingWait` | the turn ended and the recognizer is producing its final text; the words went to the agent and nothing is audible yet; someone talks meanwhile and the machine listens to what they say |
| `speaking` | `playing`, `probing` | the reply is audible; someone talks over it and the machine listens to what they say |

**Inputs**, each with the time it happens in milliseconds on the microphone's clock: `start`, `stop`,
`frame` (the speech probability of one frame, stamped with the time its audio ended), `endOfTurn` (the
model's answer to a check by its `id`), `transcript` (partial or final), `sentenceStarted`, `replyFinished`,
`interrupt` (a key or click). Frames arrive every `frameMs` while the microphone is on, and they are the only
clock: the machine has no timers. A frame that does not arrive stops the machine; the client watches for
that (section 4).

**Actions** it asks for: `startTurn` and `probeInterruption` (start a recognizer with the audio from
`fromMs` on), `checkEndOfTurn`, `finalizeTurn` and `finishProbe` (stop feeding the recognizer and wait for
its final text), `discardTurn` and `dropProbe` (drop the recognizer and what it heard), `submit` (the words,
and whether the person interrupted a reply), `cancelReply`, `stopPlayback`.

**Rules**:

- A frame is voiced at `startThreshold` or more, or at `endThreshold` or more when the frame before it was
  voiced. A voiced run of `speechStartMs` or more is **speech**; a shorter run is a blip, which neither starts
  a turn nor breaks a silence. Silence is counted from the last frame of speech.
- The person has started to talk when speech begins in `waiting`. The recognizer starts with the audio from
  `preRollMs` before the first voiced frame, and never from before `historyMs` ago (what the client still
  keeps), nor before 0.
- After `silenceMs` of silence the end-of-turn model is asked, once per pause. Speech that resumes first makes
  its answer stale (a check number is never reused, not even after a stop). A "finished" answer ends the
  turn. A "not finished" answer, or no answer at all, waits, and the turn still ends after
  `incompleteSilenceMs` of silence. With no model the answer is always "finished".
- Ending the turn asks the recognizer for its final text and waits for it (`finalizing`), at most
  `finalizeTimeoutMs`; then the last partial text is the final one (the recognizer is dropped, and a blank text
  discards the turn). The last partial text is the last one the turn's recognizer gave, whether it came while
  the person talked, during the pause or while the machine waited, and a probe that took the turn gave its
  partial text to the turn. A turn keeps nothing of the one before: a turn whose recognizer heard nothing is
  blank, whatever the turn before heard. **A recognizer that ends before the turn does** (it failed, or it gave its final text
  early) has given its text. If the person is still talking when it ends, a recognizer starts at once for the
  rest; if they talk again after a pause, one starts then; and the words of the recognizers are one turn. A
  recognizer that starts after another ended in the same turn never starts from audio before the point where
  the first one stopped hearing (when it ended by itself, that moment; when it was asked to finish, as a probe
  is at the pause or at `probeTimeoutMs`, the moment of the request, not the moment its words came); a recognizer of a new turn, or of a probe, starts from `preRollMs` before the voice,
  whatever the turn before did. If the person does not talk again, the turn ends with that text at once, with no wait. A recognizer that
  heard nothing of the new speech leaves the words of the first as they were: they are not said twice.
- Blank text discards the turn. Otherwise the text goes out with `submit`, and the machine waits for the reply.
- **Talking over the wait or over the reply** is listened to before it is believed. After `bargeInMs` of
  unbroken voiced frames while the agent thinks (`waitingReply`) or its reply plays (`playing`), a recognizer
  listens (`probingWait`, `probing`). A cough is not worth a probe. At the end of the talk (`silenceMs` of
  silence, and a silence of exactly that long is enough, as it is for a turn) the recognizer is finished, and
  its final text decides. At `probeTimeoutMs` from its start a probe that has said nothing at all is
  finished too, at that moment, if it was not already (a recognizer that reads the whole talk at its end, as
  the Windows and Linux app's do, gives no partial text, so a talk that goes on past the limit would otherwise
  be lost unread), and its final text is waited for as long as a turn's (`finalizeTimeoutMs` from the request);
  a probe that said something and decided nothing is dropped at the limit, and one whose recognizer does not
  answer in time is dropped. The talk **takes the turn** unless the text is nothing, a **listener's
  noise** or an **echo**. Taking the turn cancels the reply, and stops what plays; the words then go out as the
  next turn (with `interrupted` when a reply was playing). If the person goes on talking while that recognizer
  works, or after its final text, a recognizer starts for the speech from the moment the first was asked to
  finish, and the words of both are one turn.
  - A listener's noise is a text made only of entries of `continuers`, or the first whole words of one ("mm"
    waits, being the first word of "mm hmm"; "aha" is not the start of "aham" and takes the turn). They are
    non-lexical noises ("mhm", "uh huh", "hmm", "aham", "uhum") and nothing else: "yes", "sim", "ok" are answers, and an
    answer to a spoken question takes the turn.
  - An echo is a text of two words or more that appears, as consecutive words, in the last two sentences
    played taken together (so it may cross their boundary); its last word may be unfinished, and every
    other word is a whole word of the sentences ("it i half" is not an echo of "It is half past three"). **One word** that
    equals a word of them or begins one ("no" against "not", "th" against "three") decides nothing while it is a
    partial text, and takes the turn only as the final text, after
    the pause: the first word of the avatar's own echo does not take the turn, and "stop", "no" or "para" works,
    a little later when the avatar had said it too. A single word the sentences do not hold takes the turn at once.
  - Words are compared in Unicode NFC, lowercase, as runs of letters, combining marks and digits (categories L, M
    and N), anything else (a blank, a stop, an apostrophe) being a break. Each character of a script with no
    blanks (`scriptsWithoutBlanks` of the policy: Han, kana, Thai, Lao, Khmer, Myanmar) is a word of its own, so
    those scripts match mid-sentence.
  - **Known limits**: a number said in words is not the number written ("it is three thirty" is not an echo
    of "It is 3:30 now", so it takes the turn), and two characters of a script with no blanks that the avatar
    just said are taken for an echo.
- A probe that decided nothing returns to `playing` or `waitingReply`; the next one needs a pause in the voice
  first (not a talk that never stopped), over the reply as over the wait. That holds when the probe was dropped
  by its limit and when it was dropped by its final text (a listener's noise or an echo) while the person still
  talks. The hold lasts until a frame is not voiced, in any phase, and it goes on when the reply starts to play: a voice that
  never stopped does not start a probe at the moment the reply plays.
- A reply that starts (`sentenceStarted`) from `waiting` or `waitingReply` is playing: a reply is spoken whether or
  not a voice turn preceded it. The client holds a reply that is ready while the person talks. `replyFinished`
  returns to `waiting`.
- `halfDuplex` (the Windows and Linux launch mode): the microphone is not heard while the avatar speaks; only
  `interrupt` stops it, and the machine stays deaf for `halfDuplexTailMs` after the avatar's voice ends or an
  `interrupt` stops it while it speaks (`playing` or `probing`), for the tail of the speaker; an `interrupt` in
  another phase leaves no tail. A frame stamped before the end of the tail (`at` less than the time of the end
  of the voice plus `halfDuplexTailMs`) is deaf; a frame stamped exactly at that time is heard. Speech heard
  meanwhile does not count, and a recognizer never starts with audio from inside the deaf tail.
- `interrupt` drops what is under way in the phase it finds the machine in, and cancels the agent's reply or work.
  It also forgets what the turn it drops had kept (the words of its earlier recognizers, and that the turn
  took a reply), so the next turn is a new one.
  `stop` (turning the voice off) stops playback and listening and **does not cancel the agent's work**: the agent
  goes on, and its messages are spoken if the loop is started again. Only words that take the turn, or an explicit
  `interrupt`, cancel.
- A `start` of a loop that runs does nothing. The loop stops itself (the audio failed) with `stop`, not `interrupt`. Inputs that mean nothing in a phase do nothing: that is a rule,
  and the `pairs` of the vector file say it for every phase against every input.

**The vector file** holds `reach` (a name for each phase, and the steps that bring a machine to it), `cases`
and `pairs`. A case is a list of steps, optionally after a `reach`, with `config` overrides: any time of the
policy by its name (`frameMs`, `speechStartMs`, `preRollMs`, `historyMs`, `silenceMs`, `incompleteSilenceMs`,
`finalizeTimeoutMs`, `bargeInMs`, `probeTimeoutMs`, `halfDuplexTailMs`), the two thresholds (`startThreshold`,
`endThreshold`), `halfDuplex` and `continuers`; a name that is not one of them fails. A `frames` step is
`count` frames of probability `p`, the first ending at `at`, one every `frameMs` of the case; every other step
is one input. Each step lists the `actions` the machine returned, each with the time it happened, and the
`phase` it ended in. Steps are in time order. The `pairs` put one input of each kind to a machine in each
phase, so no transition is unpinned. A missing or misspelled key fails a client's test.

## 3. Speech text, sentences, replies and the heard part (`speech-text.json`)

**Speech text** is what of a reply is read aloud, from the Markdown subset every client draws (ADR 0087):
one line per paragraph, heading or list item, joined by newlines.

- The text is read with every line break as one newline: `\r\n` and a lone `\r` become `\n` before anything
  else, so a text of any system reads the same.
- Code blocks and tables are not read, nor struck-out text or a rule. A link is read as its label, never its
  address. A bare web address (a word that starts with an `addressPrefixes` entry in any case, after any
  `addressOpeners` character) is dropped, and the run of stops that ended its sentence stays, joined to the
  word before it: the whole run at the end of the word, of `sentenceStops` and of `sentenceWideStops` ("?!",
  "…", "。"), after any closers (`sentenceClosers`: brackets and quotes) at the very end of the word, which go
  with the address ("(see https://example.com/x.) Then" reads "(see. Then"). HTML tags (`<` then a letter, `/` or `!`, up to the
  next `>`: a comment is one, and so is "<b and c>") are dropped in ordinary text and kept inside inline code; a `<` with a blank after it, or a tag never
  closed, is text.
- Emoji and symbols a voice would read out as their names, the code points of `pictographs` (pictographs, arrows,
  hourglass, the keycap mark, the joiner and the variation selector), are dropped. A line with no letter
  or digit left (a character of Unicode category L or N) is dropped. A task-list marker (`[ ]`, `[x]` or
  `[X]`) is dropped and blanks are collapsed.
- For a reply **still arriving** (`streaming`), what an unfinished construct would still change is held back, so
  the text spoken so far is always the start of the text to come:
  - only the last line of the Markdown is looked at; none of this applies when the number of lines that start a
    code fence (three backticks or three tildes, at the start of the line) is odd, that is, inside an open
    fence, where code is not read anyway;
  - a backtick turns code on or off, and nothing is looked for inside code;
  - a `[` opens a bracket, which a `]` not followed by `(` closes, and one followed by `(` closes at the next
    `)`; the text from a bracket that is still open is held back (a link whose words or address are not
    complete), and from the first of them when two are open;
  - a `**` or a `__` is skipped as a pair, and the text from a lone `*` or `_` that is still open is held back; a
    mark alone between blanks, a bullet, and an underscore inside a word (with a letter or a digit on both sides:
    "snake_case", "item_2") are not emphasis;
  - bold and code spans are closed as in the Markdown rules.
  The text **ends with a newline when its last line is finished**: a block follows it (a code block, a table or
  a rule included), or the Markdown ends with a blank line (which may hold blanks and tabs).

**Sentence chunker.** It takes the speech text so far and says which sentences became whole. Lengths count
Unicode scalar values and a blank is a character with the Unicode `White_Space` property. Stops, closers,
abbreviations and the two limits are `x-clientPolicy.voice` (`sentence...`); a maximum under 1 is 1.

- A sentence ends at a stop of `sentenceStops` (and any closer of `sentenceClosers` after it) when a blank
  follows, or at the end of a finished line; at a stop of `sentenceWideStops` at once. A full stop does not end
  a sentence in a number, after an abbreviation of `sentenceAbbreviations` (compared in lowercase, and only
  when the abbreviation ends in a single stop: "Dr. Smith", "Av. Paulista", but "Dr.. Smith" ends), or when the
  next word starts in lowercase, any Unicode lowercase letter ("5 p.m. today", "etc. and", "etc. épicos"); a
  full stop with a blank and nothing after it yet waits for the next character.
- A line ends at a newline, and sentences of two lines are never joined.
- A sentence under `sentenceMinChars` (a short pause such as "Yes.") is not spoken alone while another sentence
  of its line may follow: it waits and is joined to the next one. The last sentence of a finished line is
  spoken as it is, however short.
- A sentence is trimmed of blanks: the characters of Unicode category Zs (the no-break space among them) and the
  tab; a newline is not one, as no sentence holds one.
- A sentence over `sentenceMaxChars` is cut after its last `,`, `;` or `:` **that has a blank after it** before the
  limit, else at the last blank, else at the limit. An unfinished tail that outgrows the limit is spoken in parts (the blanks it starts with are not a part, and
  a sentence of nothing is never spoken).
- When the reply is final, what is left is spoken as it is.
- When the text is not an extension of the one before, cutting goes back to the end of the last sentence that
  both texts begin with.

**Reply feed.** A reply is one message of the avatar and has an identity (`id`). Updates with the same `id` are
one reply; another `id` is another reply, spoken after those before it, whether or not a voice turn preceded
it. A reply that was cancelled (the person talked over it or interrupted it) is never spoken again: the late words
that still arrive for its `id` are dropped, and they say nothing of the agent's current turn (the loop must not
take them for the reply it is waiting for, nor end its wait because of them: an update reports whether it was
accepted). **A new message id from the agent turn that was cancelled is the pane's to drop**: the loop knows no
more than the ids it has seen, so after `onCancelReply` the pane gives it nothing of the cancelled turn, new ids
included. A reply has more to come until its final update. The feed remembers the last `repliesRemembered` (64) identities
and forgets the oldest: a late update of a forgotten identity is a new reply. A reply that has had its final
update stays final. Each update is read as a text that may still grow (`streaming`) until its final one.

**Heard.** What the person heard of the reply they interrupted: the sentences played to their end, and the
part of the one playing that its position in the audio covers. With the voice's own word timings (the caller passes the words' timings, not the phonemes'), a word is
heard once the next one has begun, that is, when that word's `start` is at most the position (the last one when
all of the sentence was heard, a share of 1; a share of 0.95 does not). The words heard are counted, and that
many are taken from the start, so timings out of order count each heard word and cut at that number. Without
timings, or with none that are words, the share played selects the whole words: it is clamped to 0 to 1 (a share
that is not a number is 0), a word being a run of non-blank characters and each character of a script with no
blanks a word of its own; the text is cut after the last whole word (half of three words is one), and the cut
is trimmed of blanks as a sentence is.

**The vector file** (`speech-text.json`) holds `policy` and five groups of cases, each a list of objects with
these keys and no others; a missing or unread key fails a client's test.

| Group | A case | How it is run |
| --- | --- | --- |
| `speechText` | `name`, `markdown`, `spoken`, and `streaming` (true, or absent for false) | `speakable(markdown, streaming)` is `spoken` |
| `chunker` | `name`, `updates`, and `config` (`minimumLength`, `maximumLength`, either or both) | one chunker, made with the policy's limits over `config`, takes each update in order |
| `stream` | `name`, `updates` | one chunker with the policy's limits takes each update's `speakable(markdown, streaming = !final)` and its `final` |
| `replies` | `name`, `steps` | one reply feed takes the steps in order |
| `heard` | `name`, `played`, `current` (a string or null), `fraction`, `heard`, and `timings` with `position` (both or neither) | the heard part of the arguments is `heard`; `position` is 0 without timings |

An update of `chunker` is `spoken` (all the speech text so far), `final` and `emit` (the sentences that update
returns, in order); an update of `stream` is `markdown`, `final` and `emit`. A step of `replies` is either
`cancel` (true: every reply seen so far is cancelled) or `update` (`id`, `markdown`, `final`) with the `emit` and
`accepted` the update returns; both kinds of step carry `pending`, what the feed says after it. A `timings` list
holds objects of `text` and `start` in seconds, the words of the sentence playing; an empty one is no timings.
The feed of a case is made new for it, and so is each chunker. A no-break space in a case is written as its
escape.

## 4. The Apple clients

This section says what the models and the audio of the Apple clients do: the catalogue of the models
(`VoiceModelCatalogue`), `VoiceAudio` and `VoiceLoopController`, and the list of privacy strings in
`docs/app-store.md` that section 8 names.

`VoiceActivityDetecting` (the speech probability of a 512-sample frame at 16 kHz) and `EndOfTurnDetecting`
(whether the last 8 seconds of the turn are a finished turn) are the two model seams, listed in the
catalogues of `apps/dictation` (`VoiceModelCatalogue`) like a dictation engine or a voice: a descriptor with
its license and `commercialUse`, an install that is the person's to start, and a fallback that needs no
model (loudness; the pause alone). A model that cannot answer **throws**: that is not a silence. The loop
reports it, and goes on with the loudness detector, or ends the turn at the pause.

| Model | Runs as | License |
| --- | --- | --- |
| Silero VAD 6.2.1 | CoreML, run directly (its own state per stream) | MIT |
| Smart Turn v3.2 | CoreML, run directly | BSD-2-Clause |

Both are downloaded from a pinned commit of the model host, never from its moving branch, each file checked
against its size and SHA-256 (`PinnedModelDownload.swift`; the commits are the `version` of
`scripts/third_party/models.json`). An installed model is loaded from disk with no network.

**One engine owns the microphone.** The audio is `VoiceAudio`: one engine that records through the system's voice
processing (echo cancellation) and plays the avatar's speech, so a person can talk over the avatar through the
loudspeaker. A dictation does not compete with the loop for the device:

- a dictation that starts while the loop runs joins the loop's session;
- while a capture that the loop did not start is joined, the loop feeds its machine silence (a probability of 0
  for every frame), so the dictated speech is not taken for a turn, and the avatar may speak meanwhile;
- a dictation that runs on its own engine when the loop starts is moved onto the session, and is handed back to
  its own engine, or ended with an event, when the loop stops;
- a capture that is dropped without having been stopped does not keep the device from the loop, nor keep the
  loop deaf;
- a recognizer of the loop never starts from audio before the moment a dictation left (the end of a dictated
  word is not the start of a turn), and a capture that is moved keeps the format of its first buffer, so a
  recognizer never sees the audio change format in the middle of a request.

Only one loop runs in a process. The loop cancels its own recognizers before the audio stops. The audio
stopping by itself (a device removed, an interruption, a reset of the system's audio services) ends the loop with
the reason and with `stop`: playback and listening end and the agent's work is **not** cancelled. So does a
microphone that delivers no frame for `watchdogMs`, or none at all within `firstBufferMs` of the start (the
machine's own sleeping, or a stop in a debugger, does not count). A pane that only reads aloud begins
again by itself after the system stopped it, and reads the next reply (section 6).

**Work off the main actor**: the microphone's samples are framed and read by the voice model on a queue of
their own, which also keeps the last eight seconds in a ring; the main actor gets the results. The loop stops
the microphone if its controller is dropped.

**The system can hold a start.** Making, preparing, starting and stopping a player or an audio engine, opening
the microphone and taking or giving back the audio session of an iPhone are calls the system answers when it can,
and it has been seen to hold one for minutes. All of them, a dictation's and the watch's too, run on one thread
of their own (`SystemAudio`), one at a time and in order (`SystemAudioLine`), and never on the main actor:

- A start has `startDeadlineMs`. It is longer than a wireless device takes to wake and shorter than a dictation
  waits for a first word. It is not `firstBufferMs`, which counts from a start that the system has answered.
- A start that fails or meets its deadline is given up: a sentence with "There is no speaker to play the voice
  on.", said once and not for each sentence, and the turn goes on (a pane that only reads aloud stops there and
  puts its button out: section 6); the loop or a dictation with "There is no microphone to listen with.". A start
  that comes back later is stopped where it comes back and nothing of it is heard.
- `stop` and `interrupt` return at once, whatever the system is doing. A press of the dictation's button while
  its microphone opens gives the dictation up.
- A sentence whose end the system does not tell is over when its own length and `startDeadlineMs` have passed, so
  the sentences after it are heard.
- While the system holds a call past a deadline, every new start is refused at once: no thread, task or call is
  added. Before that deadline only the starts that somebody still waits for are in the line. When the system lets
  go, the next start is an ordinary one. A conversation that is refused this way does not take the microphone from
  a dictation that has it.
- The avatar speaks (`state`, `currentSpeech`, `currentSentence`, the mouth) from the moment the system has
  started the sentence, and never for one that did not start. A dictation shows that it listens once its
  microphone is open, also when that is the microphone of a conversation that is still opening.
- On the iPhone and the iPad the speaker alone takes the audio session with each sentence and gives it back when
  the voice stops, so a session the system held is asked for again by the next sentence.

The stage reads, from `VoiceLoopController`: `state`, `phase`, `inputLevel`, `outputLevel` (the loudness of what
plays, about every `outputTickMs`), and `currentSpeech` with `playbackPosition` (the audio of the sentence being
heard, with the voice's own word or phoneme timings when it has them). The pane gives it each message of the
avatar with its identity (`replyUpdated`), and says when a turn's reply ended with nothing to say
(`replyEnded`); it is told when the person's turn goes out and when a reply is no longer wanted.

## 5. The front end of the models (`voice-front-end.json`)

Between the microphone and the two models every client does the same few things, and they are a vector file
that each passes. Time is the audio's: nothing here reads a clock.

- **Frames.** The microphone's samples are mono floats at 16 kHz (`sampleRate`), cut into frames of `frameMs`
  (512 samples), however the buffers that bring them are cut: a frame is complete only with all its samples, and
  the samples left over wait for the next buffer. A frame is stamped with the time its audio ended, in whole
  milliseconds from the start of the stream (`samples counted * 1000 / sampleRate`, rounded down), and carries its
  loudness, the root of the mean of the squares of its samples.
- **The last eight seconds.** The front end keeps the last `turnWindowSeconds` of the samples of whole frames,
  oldest first (a stream shorter than that gives what it has). The end-of-turn model reads them, and a
  recognizer that starts late is given the audio from before it started.
- **What the end-of-turn model reads.** Eight seconds exactly: the last eight seconds of the turn, the newest
  audio last, with zeros in front when the turn is shorter.
- **The loudness detector** is the floor of the voice-activity catalogue: it needs no model. For each frame, the
  level is `20 log10(max(rms, 1e-6))` decibels. The estimate of the room is the lower of that level and the
  estimate before it plus `energyRiseDb`, and it starts at the first level; a level at or below
  `energySilenceDb` is not speech, whatever the room; otherwise the probability is
  `(level - room - energyMarginDb) / energySpanDb`, from 0 to 1. It forgets the room when a stream starts.
- **A model that cannot answer is not a silence.** A voice-activity model that answers with an error (a frame
  of another size, a failure, a number that is not a probability: a NaN, or one below 0 or above 1) is
  reported once for the stream, and the loudness detector, starting at the frame the model failed on, reads
  that frame and the rest of the stream; the next stream starts with the model again. An end-of-turn model
  that fails ends the turn at the pause, and says so.
- **The envelope of what plays** is the loudness of the `levelWindowMs` of the sentence's samples that start at the
  playback position, 0 outside the audio, for a position that is not a number or is negative, and for a sample
  rate of 0.

The file holds `tolerance` (the difference between two floats that is no difference) and seven groups, each a
list of cases whose keys are all read: `frames` (a case names `segments`, `chunks` that cut them into buffers
in turn, and the `expect`ed `at` and `level` of each frame), `energy` (the probability of each frame),
`window`, `paddedTurn`, `fallback` (a script of `model` answers, a number or `"fail"`, and `streams`, each with
the frame the failure was reported on), `probabilities` and `envelope`. Samples are not written out: a segment
is a `constant`, an `alternating` sign, a `sine` (amplitude and step) or a `ramp` (start and step) of `count`
samples, which every client expands the same way.

## 6. The avatar pane on the Apple clients (slice 11)

The avatar pane is the workspace's `chief` agent pane (contract 19 section 6) with an avatar stage and one row of
controls above the conversation the agent pane already draws (its transcript, composer, permissions and queue,
unchanged). Nothing is duplicated between the voice and the keyboard: the loop's turn goes out as the pane's next
`pane.prompt` with origin `human`, the same call as the composer's, and the agent's replies come back through the
same `pane.update` stream the transcript draws. The pane is `AvatarPaneSession` in `apps/shared`; the Mac and the
phone draw a stage (`MacAvatarStage`, `PhoneAvatarStage`) and `AvatarPaneControls` and nothing else.

- **Voice on** (the microphone button): the loop listens (`VoiceLoopController.start`). The microphone is open until
  the person presses the button again, and the permission is asked then. A refusal, a missing device or a failed
  audio leaves the button off and says why under the stage. Replies are spoken whether the words came by voice or by
  keyboard.
- **A conversation that could not start, or that ended by itself, costs the conversation only.** While the speaker
  button is lit, replies are spoken: reading aloud begins again by itself, with no press of it. When the
  microphone never opened (a refusal, no device), a reply that began while the person was being asked is read
  too, whole; when a conversation ran and its audio stopped, reading aloud begins as any voice does, with what
  the pane holds as history. When the conversation does start, a reply that began while the person was being
  asked is read whole as well.
- **Speak replies** (the speaker button), voice off: the replies are read aloud and nothing is heard
  (`VoiceLoopController.startSpeaking`: the speaker alone, no microphone, no permission, no voice processing; on the Apple clients the speech plays through an `AVAudioPlayer` and never starts the audio engine, which is the microphone's too; section 4 says what happens when the system holds it). It
  is a preference of the workspace on this device, not a wire value. A stage that is not shown (the pane's tab is
  behind another, or the screen is not showing it) is muted: nothing is read aloud for it.
  When reading aloud cannot start, or there is no speaker for a sentence, the button goes out, the preference with
  it, and the reason is said once: the button is never lit over replies that nobody hears. In a conversation a sentence
  with no speaker is only told, as in section 4: the person is still heard.
  When the system stops the reading aloud (on the iPhone and the iPad a call, Siri, an alarm, headphones unplugged),
  the reply being read ends there and is not taken up again, the button and the preference stay as they are, and
  nothing is said: the next reply is read with no press. If that one cannot be, the button goes out as above.
- **The notice** under the stage says which permission was refused and what for: the microphone "to talk by voice"
  in a conversation, "to dictate" in a dictation (`SpeechPermission`), in the words of the system's own settings. It is
  whole at every width a pane can have: it wraps, and the avatar gives it the height. The reason a conversation did
  not start stays while the replies are read aloud, because the microphone is still refused and nothing else on the
  screen says so; it goes when the person presses the microphone again or closes the notice. What the voice that
  runs says goes when it is no longer so. These sentences are the Apple clients' own: the Windows and Linux app
  names other places (`guidance.rs`), so they are not shared texts.
- **Neither**: the avatar only shows what the agent does (thinking while a turn runs).
- **What the face shows** is `AvatarPaneRule.state`: speaking over everything; listening while the person talks (and
  while the microphone waits with no turn running); thinking while the machine waits for the reply and while the
  agent runs a turn that came by keyboard; idle otherwise. A loop that only speaks never makes the face listen.
  The mouth follows the loudness of the sentence that plays (`AvatarStageVoice`, the energy tier of the package's
  mouth); words and phoneme timings are a later input of the same shape.
- **History is not spoken.** The pane is followed and its conversation read when the voice starts, and what it holds
  then is skipped (`AvatarSpeechGate.begin`). The loop starts after that read.
- **Talking over the avatar.** The loop's `onCancelReply` stops what the person means, in this order. Words of
  theirs that this conversation sent last and that still wait in the queue are taken out alone
  (`pane.queue.remove` with their prompt id), so that nobody else's message in front of them is, nor the turn that
  runs meanwhile. Their turn may begin before the engine gets that request, which then takes nothing out: the
  conversation keeps the wish to stop with that prompt id, and sends `pane.cancel` when it sees that prompt become
  the active one, and no other. A removal that fails (offline, a pane that is busy) is shown to the person and ends
  that wish: the words go on waiting, and the next stop asks again. Otherwise `pane.cancel` is sent while the pane has an active prompt, or while the engine has not
  answered for the words yet and their id is not known (the plain cancel then takes the message whose turn is about
  to begin, which is theirs unless another waits in front). Otherwise only the voice plays, and stopping it is all
  the person asked for: a `pane.cancel` with no turn takes the next waiting message (contract 04), so none is sent.
  The pane drops everything else of the turn it cancelled, new message ids included, until the agent
  has left it (`AvatarSpeechGate.cancel`, the section 3 rule). The words that follow go as the next prompt, preceded by one line that says how much of the
  reply was heard (`AvatarPaneRule.prompt`); the persona is the agent's, not this line's.
- **A prompt the engine does not take** (a refusal, a timeout) ends the wait (`replyEnded`) and shows the reason.
- **The reply feed.** `AvatarReplyDiff` turns a pane's transcript into `AvatarReplyUpdate {id, markdown, final}`: the
  messages the agent wrote to the person, as they grow, with no thought, tool call, subagent or other agent's
  message. `AvatarPaneSession.onReply` gives each one to a relay that carries the avatar's words elsewhere (the
  watch, slice W2) whether or not anything is spoken; setting it also keeps the pane followed.
- **The face** comes from `<data>/avatar-faces/<avatarId>/avatar.json`, else from `<data>/avatar-faces/fixture`, read
  only. A device with neither shows a line saying so, and the pane works the same. The builder (slice 9b) and the
  library (slice 12) are what put real packages there.

**The Windows and Linux app** (`apps/desktop`) draws the same pane, from the same rules. The vector file
`contracts/vectors/avatar-pane.json` holds the cases that both clients pass: the face by phase
(`face`), the line that tells the agent how much was heard (`prompt`), the replies of a transcript as they
grow (`replies`) and the speech gate (`gate`). `soyeht-voice` has them as `face`, `prompt_for`, `ReplyDiff` and
`SpeechGate`, and the conversation (`Conversation`) that Swift's `AvatarPaneSession` is the counterpart of:
which of voice and reading aloud is on, when the loop starts after the pane was read as history, and what
the window must do (`Step`: follow the pane, send words, cancel the turn).

- The voice session is a **seam**: `soyeht_voice::VoiceSession` (`listen` with the microphone open,
  `speak_only` with the speaker alone as Swift's `startSpeaking`, `stop`, the replies in, `reply_ended`, the
  turns and cancels out through `poll`, the phase, the failure, the voice that plays), made by a
  `SessionFactory` in `Workbench::voice`. The factory receives what the session is made from
  (`SessionConfig`: the binding's hearing provider and language, and its voice, else the avatar's own, read
  when the session starts, as Swift's `makeLoop(binding:voice:)`) and a `Wake`. **Nothing the trait does may
  block**: the conversation calls it from the window's drawing, so `listen`, `speak_only` and `stop` return
  at once, and a permission prompt, a device or a thread to join happens behind them, its outcome being the
  phase and the failure. The session's own threads call the `Wake` (any thread, never blocking) when
  something happened that the window has not seen, since the window only looks when it draws. The session is
  made at the first look after the pane has been read, from that look's `SessionConfig`, not before. A turn
  the person spoke that the engine does not take (it comes back as typed, which is the words alone, without
  the line about what was heard) is told to the conversation (`turn_refused`): the loop's wait ends and the
  reason shows until the next turn begins, whatever the session does meanwhile. A message the person typed is
  not a spoken turn and is not told. The window's session is `LoopSession` (`soyeht-voice`), the voice loop of section 7 behind
  this seam: it is made by the factory of `soyeht-desktop` (`voice_session`), which builds the loop's ports
  on the loop's own thread (the devices; Silero VAD and Smart Turn, or the floor of each; the voice the
  avatar's binding names, through the catalogue of the providers) and makes the binding's recognizer at the first
  listen, so a session that only reads aloud never loads it and fails with the
  reason when they cannot be built (no voice chosen, a model not installed): the avatar then shows the
  reason and the pane works as it does with no voice. The loop's turns and cancels reach the pane through
  `poll`, its changes through the `Wake`, and the pane's own refusal of a turn is `reply_ended`. A pane
  starts nothing until the person turns the voice or the reading aloud on.
- A pane that begins to be followed is **not current** until its newest page lands
  (`State::follow_agent` returns the one command that reads it, and a draw of a shown pane does not ask for
  it again or forget that it is awaited). The window does what the stage being shown asks (follow the pane)
  **before** it looks at the pane in the same frame: what it said before is history, and a view that
  has read nothing is not one that has read it. The avatar of a pane that is no longer its workspace's chief,
  or that has another avatar, is dropped with its voice (`AvatarUi`, and `AvatarPanes.settle` on the Apple
  clients).
- **History is also what is older than what the pane has seen.** A reply first seen with a `seq` at or below
  the newest `seq` the pane had already seen (an earlier page merged in front: "Load earlier") is not news
  and is not spoken or reported (`ReplyDiff`, `AvatarReplyDiff`, the cases of `replies` that name an earlier
  page); the engine's first `seq` is 0, so "nothing seen yet" is an absence, not a number.
- **A pane read again is not read as new.** A connection that begins and a session the engine loads again
  (its replay has ids of its own) read the pane again, and a followed pane is not current until that read
  lands (Rust: `AgentView::expect_read`; Swift: the pane's `AvatarReadEpoch`). A read that began and landed
  between two looks is read again all the same: the look compares the pane's read counter (Rust
  `AgentView::read_epoch`, `Look.epoch`), not only whether the view was current. A read that fails is asked
  for again, at most `caps.followedReadTries` asks in all, the first included (Rust `Event::TranscriptFailed`);
  streaming news does not spend the asks of a read that may still land, and a refused send of the read is
  told the same way. A page covers a read only if it was asked for at the read epoch the pane has now
  (`Command::LoadTranscript.epoch`, `Event::Transcript.epoch`; Swift drops a catch-up whose epoch changed
  while it waited): a read asked for before a session replay that lands after it is not the read of the
  replay. When the read of a **connection**
  lands, the replies first seen in it are history: they are not spoken (`SpeechGate::skip_unknown`) but the
  relay (`onReply`) still receives them; a reply the voice was already speaking is known, stays out of the
  gate and goes on to its end, and a cancelled turn stays cancelled (`reread` cases of the vector). When
  the read of a **replayed session** lands, all of it is history, spoken by no one and told to the relay
  by none (Swift rebuilds the diff; the Windows and Linux app has no relay yet and will take the same
  split). A reply first seen through a live `pane.update` before the connection's counter changes may be
  spoken on the Apple clients, where the Windows and Linux app, which compares the read counter, takes it
  as history: the reply was said while the connection was being made.
- **A voice that begins takes what the pane holds as history**, a known reply that still grows included: the
  reply is neither spoken from its start nor from where it is, and what comes after it (a new reply) is said
  (`begin` op of the `reread` vector). A pane that is current says so when the voice begins; one that is not
  says so when the read that makes it current lands, before the replies it holds are looked at again, and the
  start is dropped when the voice ends first, or ends and begins again (on, off, on): only the loop a start was
  made for starts. A cancelled turn is kept across a new voice: what the agent says of it
  is dropped until the agent has left it, as in a read of the pane (`reread` vector).
- A turn the person said is known to the conversation until the agent begins a turn (the active prompt
  changes): the one the engine took as that prompt, else, of those it has not answered for, the one whose message in the pane says what was sent, else the oldest. A turn the person typed
  that begins first is not one of them. When the person's message is not in the pane yet at the look that
  sees the turn begin, the oldest turn the person said is the one taken.
- `contracts/vectors/avatar-pane.json` also holds `reread` (a pane read again), `mode` (voice, reading aloud and the stage shown against the
  mode of the loop) and `caption` (the line under the stage).
- The strip is the stage (`layout.avatarStageHeight`, which the Apple clients shrink down to `layout.avatarStageCollapsedHeight` in a short pane so the conversation keeps the room the agent floor measures) over a line with the avatar's state and, when there is
  a loop, the two buttons. The conversation is the agent pane's own below it.
  The Windows and Linux client draws the stage as a rounded square of `layout.avatarDockSide` points at
  most, to the left of the conversation whenever the pane can give the conversation the width its
  composer needs and above it only when it cannot (`avatarPlace` of `contracts/vectors/pane-header.json`),
  with the voice buttons and the settings button under it. Whether the avatar reads
  its replies aloud is a preference of the workspace on this device (`read_aloud` of the device's own
  preferences file). The stage is shown while the workspace is selected, and a pane that wants its
  replies keeps the agent followed (`State::follow_agent`) when it is not.
- The face is `<data>/avatar-faces/<avatarId>` or `fixture`, as on the Apple clients, read and decoded
  off the main thread.
- Not in this version: reading aloud that begins again by itself after a conversation that could not start, or whose
  audio stopped (`Conversation::end_voice` turns the mode off, and the speaker button has to be pressed twice), and
  the notice in several lines with a button that closes it; the turn a person spoke that the engine does not take (the problem line shows it,
  as for any request; telling the loop that its wait is over is the loop's own business); the mouth follows
  the loudness of the sentence, as on the Apple clients.

## 7. The Windows and Linux app

The loop is `VoiceLoop` of `soyeht-voice`; it runs on a thread of its own, and a person's pane drives it as
`VoiceLoopController` is driven on Apple: `start` and `start_speaking` (which listens to nobody: no permission, no
microphone and no recognizer, so the avatar only speaks what the agent says, and a key stops it), `reply_updated`
with the message's identity, `reply_ended` (the reply ended with nothing to say, or the agent did not take the
person's turn: the wait ends), `interrupt` and `stop`. None of them waits: `start` returns at once, the
recognizer's permission and the microphone's opening are waited for on the loop's thread, and a refusal leaves the
loop off with its reason in `LoopStatus::failure`; dropping the loop does not wait either (its thread closes the
devices and ends). The person's turn and the cancelled reply come back through hooks that run on the loop's
thread, as does `on_change`, which asks the pane for a redraw (at most once for each event the loop handles) when
what the stage reads (`LoopStatus`: state, phase, levels, the sentence playing and its position, the failure)
changed. Its brain is an event-driven core that holds the turn machine, the front end, the recognizer, the reply
feed and the queue of sentences, and calls out through four traits, so a test (or slice 8b of ADR 0166, the
providers) replaces any of them: `Microphone` and `Speaker` (`soyeht-voice-audio` implements them), a
`SpeechRecognizing` that starts one `SpeechRecognizer` for each turn or probe, and a `SpeechSynthesizing` that
makes the audio of a sentence. The rules of section 2 and 3 are the same; what differs is below.

- **Half duplex.** The Windows and Linux app starts the machine with `halfDuplex` (`VoiceLoopOptions::half_duplex`):
  nothing there cancels the echo of the loudspeaker, so the microphone is not heard while the avatar speaks,
  headphones are recommended, and a key or a click (`interrupt`) is what stops the avatar. Full-duplex barge-in
  is Apple's.
- **One owner of the audio.** The loop owns the microphone, and feeds the recognizer: when the machine asks for a
  recognizer, the loop starts it and gives it the samples from `fromMs` (the pre-roll) up to the frame it is on,
  then every frame, until the turn ends (`finish`) or is dropped (`cancel`). There is no dictation on the
  microphone, so the Apple rules for a foreign capture have no counterpart here.
- **The same waits.** A voice that finishes after the person began to talk is held with its audio and is not made
  again; the voice works on the sentence after the one playing; a sentence that cannot be made is reported and the
  next one is tried, and when two in a row cannot be made the rest of that reply is dropped (without cancelling
  the agent's turn), the failure stays shown, the microphone keeps listening and the next reply is tried again
  from zero; a worker that fails does not hang the loop, and says so, each in its own words: a voice that panics ends the
  sentence ("The voice stopped while making a sentence.") and the next one is spoken; a voice's thread that cannot
  start ends it ("The voice could not start."); an end-of-turn model that panics, or whose thread cannot start,
  is a check that failed to answer, so the turn ends at the pause ("The end-of-turn check stopped unexpectedly."
  and "The end-of-turn check could not start."); a recognizer of this app that panics is a recognizer that failed
  ("The recognizer stopped unexpectedly.", and the loop takes what it had heard); and the loop's own thread
  dying leaves the loop off ("The voice stopped unexpectedly."). A panic is caught by Rust's own means
  (`crash::caught`) and logged by its kind (`voice.work_panicked`, the work), never its message; a native
  abort in a library ends the process, which no guard can prevent;
  `stop` does not cancel the agent's work; a microphone that delivers nothing for `watchdogMs` (or nothing at all
  for `firstBufferMs` of the start) ends the loop with the reason, and a wake of the loop that is two beats late or
  more (a beat is a third of `watchdogMs`) starts the count again, in full (the machine's own sleep is not the
  microphone's silence).
- **The models.** Silero VAD 6.2.1 (MIT) and Smart Turn 3.2 (BSD-2-Clause) are the **ONNX files** of the same
  versions the Apple clients run as CoreML models, which are not the same files, run by the ONNX Runtime 1.32.0
  (MIT) through `ort`:

  | Model | Reads | Answers |
  | --- | --- | --- |
  | Silero VAD, `silero_vad.onnx` | the 64 samples of the frame before and the 512 of this one, and its state of 2 x 128 | the probability, and the next state |
  | Smart Turn, `smart-turn-v3.2-cpu.onnx` (int8) | the 80 x 800 log-mel features of the eight seconds (Whisper's feature extractor, in Rust) | the probability that the turn is finished; above `endOfTurnThreshold` it is |

  Each file is fetched at a pinned address (the commit of the project's repository, the commit of the model
  repository) and kept only if it has the size and the SHA-256 of `soyeht_voice_models::catalogue`; the runtime
  is the project's own wheel for the system (Windows and Linux, x86-64 and Arm64) on the Python Package Index,
  checked as a whole, of which only the library, its license and its notices are kept. All of it is opt-in
  (`VoiceModelStore::install`: nothing is fetched before the person asks), is kept in a folder the caller names,
  and loads from disk with no network. The runtime is loaded at run time from its full path (`ort`'s
  `load-dynamic`), so a build of the app needs none and a runtime that the system ships is never taken for it. A
  runtime that is not installed or will not load, or a model that is not installed, leaves the floor in its
  place (the loudness detector; the pause alone) with a sentence for the person
  (`load_installed_models`), as on Apple. The log-mel features are checked against the models' own Python code
  (`tests/data/onnx_reference.json`, written by `tests/data/reference.py`), and an ignored test runs both real
  models against it.
- **The audio** is `soyeht-voice-audio`, through cpal (WASAPI on Windows, ALSA on Linux, where PipeWire and
  PulseAudio answer through their ALSA plug-in): the default input and output devices, the microphone mixed down to mono and brought to 16 kHz, a voice brought to the loudspeaker's rate by
  a windowed-sinc resampler, a loudspeaker that opens at the first sentence and stays open until `stop`. The
  system's refusal of the microphone, a missing device and a stream that stops are `AudioError`s with fixed
  texts. No echo cancellation is attempted in this slice.
- **A device the system holds** (section 4's rules for a start, on this app; ADR 0229): a stream is opened on
  an audio thread (`line`), one for the microphone and one for the loudspeaker, each one call at a time, and is
  held and closed by a thread of its own, never by the thread that draws. A close waits for nothing, not for a
  held loudspeaker and not for a microphone that another pane is opening, and a device's next stream is made after
  its closing ones are closed. A start has `startDeadlineMs`; past it,
  the start is "There is no loudspeaker." or "There is no microphone to listen with.", the turn goes on, and a
  stream that comes back later is dropped: one made too late is never started, and nothing is taken from or played
  on one that the system held while it started. While the system still holds that call,
  every new start of either device is refused at once with the same text; a held call is never given up on its
  thread, so the next start works once the system returns it. A stop closes the
  microphone from the thread that asks (`Cutoff` of its `MicSink`), not when the loop hears of it: the loop may
  be waiting on the loudspeaker. A microphone that was cut delivers nothing, and one that is still opening is not
  started. The avatar speaks (`currentSentence`, the phase) from the moment the loudspeaker has started the
  sentence. The loop's own thread waits for a start, up to the deadline, so what else is asked of the loop
  meanwhile is read after it.
- **When the voice cannot start for a reason the person can fix**, the line under the stage names the exact
  place, in the words of the system's own settings, so that nobody needs a terminal; the Mac's first words
  ("Allow the microphone for Soyeht in ...", "There is no microphone to listen with.") are kept. A failure
  of that kind is a `Help` (`soyeht_voice::guidance`): an `AudioError` or a `SpeechModelError` names its
  `Help`, the sentence is `Help::text` and nowhere else, the loop carries the `Help` beside the sentence it
  shows (`LoopStatus::help`, `VoiceSession::help`), and where the system has a page for it a button beside the
  line opens it (`Conversation::remedy`, from the `Help` and not from the words, so the two cannot drift apart):

  | Failure | Windows | Linux |
  | --- | --- | --- |
  | The system keeps the microphone from the app (`AudioError::Denied`) | "Allow the microphone for Soyeht in Settings > Privacy & security > Microphone: turn on Microphone access and Let desktop apps access your microphone." Button: opens `ms-settings:privacy-microphone` | "Soyeht cannot open the microphone. Check that PipeWire or PulseAudio is running and that your session may use audio (on a system with no login session, your account may need to be in the audio group), then try again." No button |
  | No microphone (`AudioError::NoInput`) | "There is no microphone to listen with. Plug one in or turn it on in Settings > System > Sound > Input, then try again." Button: opens `ms-settings:sound` | "There is no microphone to listen with. Plug one in or choose one under Input in your system's sound settings, then try again." No button |
  | The ONNX Runtime needs the Visual C++ runtime and the computer may be missing it or have too old a version (`SpeechModelError::RuntimeLibrary`) | "The voice models need the Microsoft Visual C++ Redistributable, which this computer may be missing or have too old a version of. Install the latest from aka.ms/vs/17/release/vc_redist.x64.exe (`arm64` on Arm), then try again." Button: opens that address | not applicable |

  Only the microphone is a privacy setting: a loudspeaker that is refused is `AudioError::Open`. A model whose
  install fails says what failed (no connection, the server's refusal, a file that is not the pinned one, a disk
  that cannot take it) and what to check, and the Voice panel offers Retry (`install_failure_text`). The Linux package
  asks for the sound library (ALSA, `libasound.so.2`) in its `Depends`, and the AppImage's launcher checks for it
  before it starts the window and says which package to install, as the window cannot start without it
  (ADR 0121).

## 8. Privacy

The strings and the privacy answers of the apps must change **before the avatar pane ships**; nothing is wired
to the interface in this slice, so they are not changed here. The microphone is open from the start of a
conversation to its end, not while a button is held, and where on-device recognition is not supported a probe
sends audio to the system's recognition service. `docs/app-store.md` ("The voice loop: strings and answers to
change before the avatar pane ships", added with the third change) lists what to change.

On the Windows and Linux app the microphone is open in the same way, while the loop runs, and nothing leaves
the machine unless the person chose a cloud provider: the local recognizer and voice run on the device, and
the only other requests are the downloads of the files of the models, which the person asks for (the
addresses of `soyeht_voice_models::catalogue` and `speech_catalogue`, and nothing about the person in
them). A recognizer or a voice that sends audio or text to a provider (section 9) says so where the
person chooses it. Windows asks the person in its microphone privacy setting, and a Linux account needs access to
its sound devices: the app reports a refusal as `AudioError::Denied` and does not work around it. The text the installers show before the
install, and the section of `PRIVACY.md` for these two systems, say what the microphone is for, that the models
on the device send nothing and what a cloud provider receives (`apps/desktop/packaging/PRIVACY-VOICE.txt`).

## 9. What listens and what speaks on the Windows and Linux app (slice 8b)

`soyeht-voice-providers` (`apps/desktop/crates/soyeht-voice-providers`) is the catalogue the voice screen is
made from, and it makes the loop's `SpeechRecognizing` and `SpeechSynthesizing` (section 7) from it. Its
rules are the Apple clients' (`DictationEngine`, `SpeechSynthesisProvider`, `CloudSpeech...` of
`apps/shared`), held by the cases of `contracts/vectors/voice-providers.json`, which both pass; the numbers
are `x-clientPolicy.voice` (`cloud...`, `speechSpeed...`, `kokoroGapSeconds`).

| Provider | Id | Kind | What it needs | License |
| --- | --- | --- | --- | --- |
| Whisper (small) | `whisper-small` | listens, on this device | its model (about 250 MB) and the runtime; no key, nothing is sent | MIT |
| Kokoro (English) | `kokoro` | speaks, on this device | its model, its voices and its word lists (about 120 MB); no key, nothing is sent | Apache-2.0 |
| a cloud provider | the configuration's `id` (`cloud.<name>`) | listens, speaks, or both | its base URL, its models and, unless it takes none, a key | the provider's own terms |

**The ids and what the person sets are the Apple clients'.** `kokoro` is the same id with the same 28 English
voices (`af_heart` and the rest, `en-US` and `en-GB`), in the same order, with the same names; a cloud provider
is a `CloudSpeechConfiguration` that reads and writes as the Apple clients' `Codable` shape does (the `saved`
cases). The Apple clients' own speech, Nemotron and the system voices are Apple's; Whisper is the recognizer
this system has. A provider that has no model for what it is asked is not offered for it (a configuration
with only a transcription model is a recognizer and no voice), and an id already in the list is ignored, so a
cloud provider never takes the name of a local one.

**No fallback.** The Apple catalogues start with the entry that needs no download, no key and no network, which
the loop uses until the person installs another. This system has none: the app ships no voice and no
recognizer, and the platform's own (SAPI, speech dispatcher) are not wired. A recognizer or a voice that is not
ready is an error with its reason (`ProviderError`: not installed, runtime missing, unavailable with the words
the person is told, no voice for the language), the loop does not start with it, and the avatar only shows
what the agent does; a reply is never spoken by a voice the person did not choose.

**Install.** Nothing is fetched before the person asks (`VoiceCatalogue::install`). Each file is fetched at a
pinned address (a commit, never a branch) through the bounded `curl` runner, HTTPS only, and kept only with the
size and SHA-256 of `soyeht_voice_models::speech_catalogue`; the ONNX Runtime of section 7 is installed with
the first model. A model that is installed loads from disk with no network. Removing a model removes the runtime only
when no model of the app is left (the loop's two models load from it too), and a runtime that cannot be removed
(Windows keeps its library open) is logged, not an error of removing the model. The licenses are rows of
`scripts/third_party/models.json`.

### The wait for a turn's words

The turn machine gives a recognizer `finalizeTimeoutMs` (3000 ms) after the end of a turn to give its final
text, and then takes the last partial text, which for a recognizer that gives none is nothing: the turn is
dropped. That is too short for a recognizer that reads the whole turn at its end: Whisper takes about a
second at the least, and a provider takes its upload (the policy assumes an uplink of 64 KiB/s, half a
second for each second of speech). So a recognizer may say how long it needs (`SpeechRecognizer::final_wait_ms`,
`VoiceTurnMachine::finalize_wait`): the loop's wait for the turn that is finalizing is the longer of the two, and a
probe that is finishing (speech while the agent thinks or speaks) is waited for that long, from the moment it was
told to finish, past its own `probeTimeoutMs`. A talk over the avatar, or over the wait for its reply, that lasts past `probeTimeoutMs` (1.5 s) is not
dropped: no recognizer of this app gives a partial text, so the probe cannot know what the talk is, and the
machine asks the recognizer for its words at the limit (section 2) and takes the turn from what it says. The
probe is waited for the longer of `finalizeTimeoutMs` and what the recognizer asked for (`final_wait_ms`), from
the moment it was told to finish; the speech spoken meanwhile belongs to the next recognizer, which starts from
that moment (`ended_at`). The audio kept for it reaches back `historyMs` (2000 ms) from the moment its words came,
so a recognizer that takes longer than that to answer still loses the start of what was said meanwhile.
The providers of this app ask for `finalizeTimeoutMs` plus `bufferedFinalizeMsPerAudioSecond` (500 ms) for each
second of the turn, at most the 120 s of a cloud request. And a turn whose words do not come in the time it
had is **lost with a failure shown** (`status.failure`: "The recognizer did not answer in time, so what you
said was lost."): the person is told, not left to wonder. The vectors of the machine do not change (the wait
is the recognizer's to ask for, and a case that asks for none is the old rule). The Apple clients' cloud
recognizer gives its words at the end of the turn in the same way and has the same short wait; moving it to
this rule is a change to `apps/shared` of its own.

### Whisper small, on the processor

The int8 ONNX export of OpenAI's Whisper small (encoder, decoder with its cache, tokenizer and two small
configuration files) on the ONNX Runtime: the log-mel features of thirty seconds (the 8a front end, with no
normalising), the encoder once, and the decoder greedy, one token at a time, until its end or until the
text is as long as the audio allows (8 tokens a second and 12). The ids of the special tokens, the
languages, the tokens never to say and the shape of the cache are read from the pinned files. The
recognizer answers once, when the turn ends (`finish`): it gives no partial text, so what is said while the agent thinks (a probe, which half duplex has too) is decided
by its final text as well. The loop's wait for it is the next paragraph's.

- **Language.** `SpeechSession.language` is a BCP-47 tag; its first part (`pt` for `pt-BR`) is the language
  token when Whisper knows it, else, and with no tag, the decoder chooses by itself (one extra decoder step).
- **The vocabulary** is not given to the model (`usesVocabulary` is false): that needs the tokenizer in the
  other direction. The Apple recognizers and the cloud ones use it.
- **A turn longer than thirty seconds** is cut into parts of at most thirty, each read on its own, the texts
  joined. Each cut is at the quietest 20 ms of the last two seconds of its window, where a word is least
  likely to be split. A turn longer than ten minutes is cut (the cloud limit, below).
- **Silence and circles.** After the start token alone the decoder says how likely it is that the window holds
  no speech (the `<|nocaptions|>` token): above 0.6 (OpenAI's own limit) and the text the decoder
  then makes is not a confident one (its average log-probability per token, the end included, at most -1: the
  rule of OpenAI's own code) the window is empty, so a quiet room does not become "Thank you." A quiet window of
  which the decoder is sure ("yes", said softly) is kept. The window is decoded either way. A text that runs out of room (8 tokens a second and 12
  at most) and ends in the same run of tokens four times or more is the decoder going round in a circle: one
  round is kept, and `voice.whisper_repeated` is logged.
- **Why small.** The smallest Whisper that is good enough for English and Portuguese. Word error rate of the
  int8 files, with the same decoding, on six English and twelve Portuguese sentences spoken by the voices of
  macOS (synthetic speech, a weak test; the tiny model was tried on the first eight only):

  | Model | English | Portuguese |
  | --- | --- | --- |
  | tiny (about 41 MB) | 6% (3 of 52 words) | 32% (18 of 57) |
  | base (about 77 MB) | 3% (2 of 76) | 26% (31 of 120) |
  | small (about 250 MB) | 3% (2 of 76) | 12% (15 of 120) |

  Tiny and base mishear Portuguese too often to listen to a person; small reads it as it reads English. Real
  speech is harder than the voices of the test, and no real recording was used.

### Kokoro, in English, on the processor

Kokoro 82M v1.0 as the 8-bit ONNX file of the `onnx-community` export, the 28 voices of its repository, and the
pronunciation lists of misaki (the American and the British, each a gold and a silver list). The text
becomes phonemes the model reads (`soyeht-voice-models`, `kokoro::phonemes`), in this order for each word: the
article ("the" before a vowel is not said as before a consonant, "a" is not stressed); the lists (the default
reading, there is no tagger); the word without its ending (`-s`, `-es`, `-ies`, `'s`, `-ed`, `-ing`, `-ly`,
`-er`); an acronym, or a word with no vowel, spelled by the names of its letters; two listed words joined
("lockfile"); and last a guess from the spelling. Numbers are said as words (a cardinal, an ordinal, a year in
pairs: "twenty twenty six", a decimal digit by digit), `$`, `%`, `&`, `@`, `+` and `=` are read, identifiers
are split at `_`, `-`, digits and capitals ("2026-12-07" is three numbers, "2x4" a number, a letter and a
number, "10-20" a range: "ten to twenty"), "-5" is "minus five", an acronym in the plural ("APIs", "GPU's") is
the names of its letters and a `z` or an `s`, a capital "A" is the article at the start of a sentence or before a word in lowercase and the letter elsewhere
("Plan A", "(A)"), a telephone number ("555-1234") is read digit by digit, a range with an en dash is a range,
and what is no word and no mark of Kokoro's is a break. The
pronunciation of a word the lists do not hold is a guess, and it is a weaker one than the neural model the
Apple bundle has for those words.

A text is said in passes of at most 220 phonemes, cut at a word, with `kokoroGapSeconds` (0.12) of silence between
them, as the Apple voice does between its pieces (whose own limit, 60 characters, is the CoreML model's). The
voice is `af_...`, `am_...` (American lists) or `bf_...`, `bm_...` (British lists). The pace is the model's
`speed`, kept within `speechSpeedMin` to `speechSpeedMax` (0.25 to 4). The model answers with 24 kHz audio and no
timings; the mouth follows the loudness of what plays.

**English only, the way the Apple voice says it.** The phonemizer other languages need (espeak-ng) is GPL and
is not used (ADR 0149), so there is no Portuguese voice on this system. A request for another language (a
language tag that does not start with `en`) is refused with `ProviderError::NoVoice`, "No voice is available for
this language.", as `KokoroEngine` refuses it, and so is a voice the model does not have. A person who wants
Portuguese speech chooses a cloud voice.

A check of the whole path: eight sentences with identifiers, numbers and acronyms were spoken by four voices
and read back by Whisper small. The word error rate was 3% (4 of 127 words): "lockfile" was heard as "lock
file", and "3 p.m." as "3p. M.".

### The cloud providers

The person's own base URL, key and models, over the OpenAI-compatible endpoints several providers share:

- `POST <base>/audio/transcriptions`: a multipart form with `model`, `response_format` = `json`, the
  `language` (the first part of the tag, when there is one), the `prompt` (the vocabulary, the phrases joined
  by commas, as many as fit in `cloudPromptMaxChars`, 600 characters) and the recording as `audio.wav` (16-bit
  mono 16 kHz). The answer is `{"text": ...}`, trimmed.
- `POST <base>/audio/speech`: JSON with `model`, `input` (the sentence, trimmed), `voice` (the provider's first
  when none is chosen), `response_format` = `wav` and `speed`. The answer is a WAV file (16-bit or float
  PCM, 8 000 to 192 000 Hz, the first channel); any other is `unsupportedAudio`.
- **The address.** A key only travels over HTTPS or to this computer (`localhost`, `127.0.0.1`, `::1`). Plain HTTP
  is for a server that takes no key (the person's own machine or network) and for loopback, and the descriptor
  says what is sent in clear (`sentUnencrypted`). A provider needs a model for one of the two things and,
  when it speaks, a voice. An address that holds a user name or a password is refused (it would go on `curl`'s
  command line). The scheme of an endpoint is written in lowercase, which `curl` reads only. The texts of
  these problems are the Apple clients'.
- **The key** is held by a `ProviderKeyVault`: on this system `FileKeyVault`, one file per provider in a folder
  only the person can read (owner-only; `soyeht_platform::fs`), written whole and replaced in one step. It is
  never sent to the engine, never a setting, never in an error, and it is a `Secret`, which never prints. A key
  with a blank, a quote or a non-ASCII character is refused when it is saved. The vault is read once per
  request, and not at all for a provider that takes no key.
- **The transport** is `soyeht_process::curl` (the system's `curl` through the bounded runner): the key, the form
  and the body go in the configuration `curl` reads on standard input, never on the command line; no redirect
  is followed (a 3xx is `redirected`: a recording, a text or a key is never sent to another address);
  the answer is cut at `cloudMaxResponseBytes` (16 MiB, `responseTooLarge`); and the whole request has a deadline of
  `cloudDeadlineBaseSeconds` (120) plus one second for each `cloudUploadBytesPerSecond` (64 KiB) of the body,
  at most `cloudDeadlineCeilingSeconds` (an hour): `timedOut`. The recording goes to `curl` as a file, named for the process, in the `uploads` folder of the model store (the
  app's own, made so only the person can read it, not a temporary folder another user could prepare), removed
  when the request ends, and any left by a crash is removed at the next start. A request to `localhost`, `127.0.0.1` or `::1`
  never goes through a proxy the environment names (`--noproxy`, given to those hosts alone: it would replace the
  person's own `NO_PROXY` for every other). A control character in a text is a blank.
  A request that has begun cannot be interrupted, so the one that carries a turn already called lost goes on to
  its own deadline, and one that has not begun is not sent for a turn that was dropped. The Apple transport also has an idle limit
  (`cloudIdleSeconds`); `curl` as the runner uses it has only the connection's 10 seconds and the deadline.
- **A recording** is cut at `cloudMaxRecordingSeconds` (600): the endpoints refuse files over 25 MB.
- **Errors** are kinds with the Apple clients' words and never the provider's own text, which can echo part of
  the key or of the audio: not offered, no key, a refusal (401 and 403: "did not accept the key", 429: "is
  limiting requests", any other status), redirected, too large, timed out, unreachable, unreadable. A log line
  carries the kind only.

### What was measured

Real-time factor is the time taken over the length of the audio, release build, the ONNX Runtime 1.32.0. The
models use the machine's cores but one, at most eight (`speech_threads`): the end of a turn waits for the words,
and the core left is the window's and the loop's. On the virtual machine below it takes a fifth longer than
all four cores do (1.2 s against 1.0 s for Whisper) and keeps the machine usable. **The CPU of a target laptop
was not measured**: a laptop with fewer or slower cores will take longer, in particular for the encoder of Whisper,
which always reads thirty seconds of features.

| | Apple M1 Ultra, 4 threads (the Mac of this development, other work running, load 9 to 13) | Arm64 Ubuntu 26.04 virtual machine, 4 vCPU, 4 threads, idle |
| --- | --- | --- |
| Whisper small, 14 sentences of 3 to 7 s, three times | median 0.89 s each, real-time factor 0.14 to 0.28 (median 0.20) | 4 threads: 0.85 to 1.5 s each (median 1.0 s), factor median 0.22; 3 threads (cores but one): 1.04 to 1.56 s (median 1.19 s), factor median 0.27; 2.0 s the first time, which loads the model |
| Kokoro, 5 sentences of 1 to 8 s, three times | factor 0.11 to 0.13 (median 0.114) | 4 threads: median 0.116; 3 threads: 0.12 to 0.17 (median 0.139) |
| both models loaded | 0.9 s | about 0.9 s (the first recognition) |

With two threads the virtual machine took 1.9 s for a sentence. The time of Whisper is nearly the same for any sentence under thirty seconds (the encoder reads the whole window), so the
turn's end waits for about that long after the person stops. That is under `finalizeTimeoutMs` (3000 ms) on these two
machines and the loop waits longer for a longer turn (above), and the number to measure on the target before the
launch.

## 10. The avatar screen on the Windows and Linux app

The screen that gives a workspace its avatar is the Mac's sheet and the phone's screen (`AvatarSettingsModel`), made
for this app: a sheet over the window, opened from the settings button of an avatar pane or from "Avatar of This
Workspace…" of the View menu, while the engine offers `avatars`. Its sections are the Mac's, in order: **Picture**
(the avatars of the library with their faces, "Upload", and the name), **Agent** ("Thinks with", "Model", "Effort"),
**Hearing** (the providers, and "Language"), **Voice** (the providers, and "Voice") and **Persona**, then a bar that
says what stops Save, with Cancel and Save. It is made of two parts that carry no rule of the window's:

- `soyeht_client::avatar_settings` holds the draft, what stops Save (`Blocker`, in the order the Mac checks
  them: no avatar, a blank or too long name, no agent, an agent that is not ready, a persona that is too long, a
  hearing that is not ready, a voice that is not ready; a provider this device does not know is another device's and
  blocks nothing), the starting choices of a workspace with no avatar (the preferred agent, the first hearing and the
  first voice that work here, the suggested persona), the calls (`avatar.create` with the picture as an
  attachment, `avatar.rename`, `avatar.assign` naming the revision of the binding held, so that a binding changed
  elsewhere is `stale_version`: the screen then shows the new settings and asks for the change again) and the
  picture (a PNG the engine takes is kept as it is, any other picture is made one within the limits, and a small copy is
  kept in `<data>/avatar-pictures/<avatarId>.png` to draw the tile). Its words are `contracts/vectors/avatar-settings.json`,
  which the Apple clients pass too: what stops Save, the suggested persona, the sample line, what a cloud provider
  receives (`Sends ... to <host>.`), the names of the hearing languages, the refusal of the voice test and the label of a licence that does not allow commercial use.
- `Choices` are the two lists, made from the voice catalogue (`voice_choices`) as the last look at the models left
  them: each provider with its name and summary, what it needs (a model that is not installed, a reason it cannot
  run on this system) and what the person must know before choosing it. The lists offer the providers that work now
  and the one chosen; installing a model, and the cloud providers, are the Voice page of Preferences. The language of
  a hearing is a tag of its provider's list, or none (the provider detects it), and a voice is one of its
  provider's.

"Save" renames the avatar when its name changed, then gives the workspace the avatar with everything chosen; a picture
is added to the library at once, as a step of its own. The picture is kept by the engine, and this device keeps its
small copy. The face the stage draws is `avatar-faces/<avatarId>` as in section 6: the screen does not build one.

"Test voice", under the voice, speaks the sample line of the vector (in the avatar's name once it has one) with the
chosen voice and language, on the loudspeaker alone: the voice is made and the sentence spoken on a thread of the
window's own, the button reads "Stop" while it speaks, and a voice that is not ready, a language the voice does not
speak or a missing loudspeaker is said under the button in words (the refusal of a voice that is not ready is in the
vector). The languages of a hearing are named in their own words (`Português (Brasil)`): this app has no system locale
to ask, as the Mac's `Locale` does, so the vector holds the table of the languages the providers offer, a tag it does not
hold stays as it is, and the Apple clients' test proves each name against what `Locale(identifier:)` says for its own
tag.
