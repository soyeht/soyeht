import Foundation
import SoyehtProtocol
import SoyehtVoice

/// How the audio of a sentence travels: in parts of `watchSpeechChunkBytes` (the last one shorter),
/// each in a message of its own, which the watch puts back together.
public enum WatchSpeechChunks {
  public static func count(for bytes: Int) -> Int {
    (bytes + ClientPolicy.watchSpeechChunkBytes - 1) / ClientPolicy.watchSpeechChunkBytes
  }

  public static func split(_ audio: Data) -> [Data] {
    var parts: [Data] = []
    var start = audio.startIndex
    while start < audio.endIndex {
      let end =
        audio.index(
          start, offsetBy: ClientPolicy.watchSpeechChunkBytes, limitedBy: audio.endIndex)
        ?? audio.endIndex
      parts.append(Data(audio[start..<end]))
      start = end
    }
    return parts
  }
}

/// Puts the audio of the sentences back together on the watch, whatever the order the chunks come
/// in, and gives up on a sentence whose chunks stop coming. Time is a parameter, so a test needs
/// no clock.
public struct WatchSpeechAssembler: Sendable {
  public enum Event: Equatable, Sendable {
    case complete(n: Int, audio: Data)
    /// The sentence will not be played: a chunk is wrong, or the next one did not come in time, or
    /// the phone sent more sentences than it may have in flight.
    case dropped(n: Int)
  }

  private struct Open {
    var speech: WatchSpeech
    var parts: [Int: Data] = [:]
    var lastAtMs: Int64
  }

  private var open: [Int: Open] = [:]
  /// The highest sentence a stop or an end has closed: anything at or under it is not taken.
  private var closedUpTo = 0

  public init() {}

  /// A sentence is announced, with the audio it will have. A sentence with no audio, one already
  /// closed, and one announced twice are not opened.
  public mutating func announce(n: Int, speech: WatchSpeech?, atMs: Int64) -> [Event] {
    guard let speech, n > closedUpTo, open[n] == nil else { return [] }
    open[n] = Open(speech: speech, lastAtMs: atMs)
    guard open.count > ClientPolicy.watchSentencesAhead + 1, let oldest = open.keys.min() else {
      return []
    }
    open[oldest] = nil
    closedUpTo = max(closedUpTo, oldest)
    return [.dropped(n: oldest)]
  }

  /// A chunk arrives. A repeated one changes nothing; one for a sentence that is not open is
  /// ignored; one that does not fit its place drops the sentence.
  public mutating func add(_ chunk: WatchSpeechChunk, atMs: Int64) -> [Event] {
    guard var held = open[chunk.n] else { return [] }
    let speech = held.speech
    let last = chunk.index == speech.chunks - 1
    guard chunk.index >= 0, chunk.index < speech.chunks,
      chunk.bytes.count == (last ? remainder(of: speech) : ClientPolicy.watchSpeechChunkBytes)
    else {
      open[chunk.n] = nil
      return [.dropped(n: chunk.n)]
    }
    held.parts[chunk.index] = held.parts[chunk.index] ?? chunk.bytes
    held.lastAtMs = atMs
    guard held.parts.count == speech.chunks else {
      open[chunk.n] = held
      return []
    }
    open[chunk.n] = nil
    let audio = (0..<speech.chunks).reduce(into: Data()) { $0.append(held.parts[$1] ?? Data()) }
    return [.complete(n: chunk.n, audio: audio)]
  }

  /// The sentences whose chunks have not come for `watchSpeechChunkWaitMs` are dropped.
  public mutating func expire(atMs: Int64) -> [Event] {
    let late = open.filter {
      atMs - $0.value.lastAtMs >= Int64(ClientPolicy.watchSpeechChunkWaitMs)
    }.keys
    for n in late { open[n] = nil }
    return late.sorted().map { .dropped(n: $0) }
  }

  /// The person stopped the avatar: the sentences up to `n` are closed, and what arrives for them
  /// is ignored. Returns the ones that were open.
  public mutating func stop(upTo n: Int) -> [Event] {
    closedUpTo = max(closedUpTo, n)
    let closed = open.keys.filter { $0 <= n }.sorted()
    for key in closed { open[key] = nil }
    return closed.map { .dropped(n: $0) }
  }

  private func remainder(of speech: WatchSpeech) -> Int {
    speech.bytes - (speech.chunks - 1) * ClientPolicy.watchSpeechChunkBytes
  }
}

/// The audio the phone sends: the speech of a voice at its own rate, brought to
/// `watchSpeechSampleRate` and written as a WAV file of 16-bit mono PCM.
public enum WatchSpeechAudio {
  /// `samples` at `rate` resampled to `target` by averaging the input samples that fall into each
  /// output sample (a box filter, enough for a speaker the size of a watch's).
  public static func resampled(_ samples: [Float], from rate: Int, to target: Int) -> [Float] {
    guard rate > 0, target > 0, rate != target, !samples.isEmpty else { return samples }
    let count = max(1, Int((Double(samples.count) * Double(target) / Double(rate)).rounded()))
    let step = Double(rate) / Double(target)
    return (0..<count).map { index in
      let from = Double(index) * step
      let first = min(Int(from), samples.count - 1)
      let end = min(max(first + 1, Int((from + step).rounded(.up))), samples.count)
      var sum: Float = 0
      for sample in samples[first..<end] { sum += sample }
      return sum / Float(end - first)
    }
  }

  /// The file to send for `speech`, or nil when it is empty.
  public static func file(for speech: SynthesizedSpeech) -> Data? {
    let target = ClientPolicy.watchSpeechSampleRate
    let samples = resampled(speech.samples, from: speech.sampleRate, to: target)
    return samples.isEmpty ? nil : WaveAudio.encode(samples, sampleRate: target)
  }

  /// The timings the watch may use: the voice's own, at most `watchTimingsMax`, in milliseconds.
  public static func timings(of speech: SynthesizedSpeech) -> [WatchTiming]? {
    guard let timings = speech.timings, !timings.isEmpty else { return nil }
    return timings.prefix(ClientPolicy.watchTimingsMax).map {
      WatchTiming(
        kind: $0.kind == .word ? WatchTiming.word : WatchTiming.phoneme, text: $0.text,
        ms: max(0, Int(($0.start * 1000).rounded())))
    }
  }
}
