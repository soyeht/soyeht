import Foundation
import SoyehtProtocol
import Testing

@testable import SoyehtClient
@testable import SoyehtVoice

/// The cases of `contracts/vectors/voice-front-end.json`, which the Windows and Linux app passes
/// too: the frames of the microphone and their loudness, the loudness detector, the last eight
/// seconds, the fall back from a model that cannot answer, what counts as a probability, and the
/// envelope of a sentence being played. A key a case does not need, or lacks, fails the test.
private func vector() throws -> JsonValue { try ContractVector.load("voice-front-end") }

private func tolerance() throws -> Double {
  try need(try vector()["tolerance"].double, "tolerance")
}

/// Fails when a case has a key the test does not read.
private func expectKeys(_ value: JsonValue, _ keys: Set<String>, _ what: String) throws {
  guard case .object(let fields) = value else {
    throw ContractVectorError(description: "\(what) is not an object")
  }
  let unknown = Set(fields.keys).subtracting(keys)
  guard unknown.isEmpty else {
    throw ContractVectorError(description: "\(what) has keys nothing reads: \(unknown.sorted())")
  }
}

/// The samples a case names: the segments, expanded the way every client expands them.
private func samples(_ segments: JsonValue, _ what: String) throws -> [Float] {
  var out: [Float] = []
  for segment in try need(segments.array, what) {
    try expectKeys(segment, ["count", "constant", "alternating", "sine", "ramp"], what)
    let count = try need(segment["count"].int, "\(what) count")
    if let value = segment["constant"].double {
      out += [Float](repeating: Float(value), count: count)
    } else if let value = segment["alternating"].double {
      out += (0..<count).map { $0 % 2 == 0 ? Float(value) : -Float(value) }
    } else if case .object = segment["sine"] {
      let amplitude = Float(try need(segment["sine"]["amplitude"].double, "\(what) amplitude"))
      let step = Float(try need(segment["sine"]["step"].double, "\(what) step"))
      out += (0..<count).map { amplitude * sinf(Float($0) * step) }
    } else {
      let start = Float(try need(segment["ramp"]["start"].double, "\(what) start"))
      let step = Float(try need(segment["ramp"]["step"].double, "\(what) step"))
      out += (0..<count).map { start + Float($0) * step }
    }
  }
  return out
}

/// A detector that answers from a script: a number, or a failure.
private final class Scripted: VoiceActivityDetecting, @unchecked Sendable {
  struct Broken: Error {}

  private let lock = NSLock()
  private let answers: [Double?]
  private var next = 0

  init(_ answers: [Double?]) { self.answers = answers }

  func probability(of frame: [Float]) throws -> Double {
    let answer = lock.withLock { () -> Double?? in
      defer { next += 1 }
      return next < answers.count ? answers[next] : nil
    }
    guard let value = answer, let value else { throw Broken() }
    return value
  }

  func reset() {}
}

private func frames(of audio: [Float]) -> [[Float]] {
  stride(from: 0, through: audio.count - VoiceFrames.size, by: VoiceFrames.size).map {
    Array(audio[$0..<($0 + VoiceFrames.size)])
  }
}

@Test func theFramesAreWhereTheVectorSaysAndAsLoud() async throws {
  let allowed = try tolerance()
  for item in ContractVector.cases(try vector(), "frames") {
    let name = try need(item["name"].string, "name")
    try expectKeys(item, ["name", "segments", "chunks", "expect"], name)
    let audio = try samples(item["segments"], name)
    let chunks = try need(item["chunks"].array, name).map { try need($0.int, name) }
    let front = VoiceFrontEnd(detector: EnergyVoiceActivity())
    var got: [VoiceFrontEnd.Frame] = []
    var offset = 0
    var turn = 0
    while offset < audio.count {
      let end = min(offset + chunks[turn % chunks.count], audio.count)
      got += await front.process(Array(audio[offset..<end])).frames
      offset = end
      turn += 1
    }
    let expected = try need(item["expect"].array, name)
    #expect(got.count == expected.count, "\(name)")
    for (frame, want) in zip(got, expected) {
      try expectKeys(want, ["at", "level"], name)
      #expect(frame.at == (try need(want["at"].int, name)), "\(name)")
      let level = try need(want["level"].double, name)
      #expect(abs(Double(frame.level) - level) <= allowed, "\(name)")
    }
  }
}

@Test func theLoudnessDetectorFollowsTheVector() throws {
  let allowed = try tolerance()
  for item in ContractVector.cases(try vector(), "energy") {
    let name = try need(item["name"].string, "name")
    try expectKeys(item, ["name", "segments", "expect"], name)
    let detector = EnergyVoiceActivity()
    let got = frames(of: try samples(item["segments"], name)).map { detector.probability(of: $0) }
    let expected = try need(item["expect"].array, name).map { try need($0.double, name) }
    #expect(got.count == expected.count, "\(name)")
    for (probability, want) in zip(got, expected) {
      #expect(abs(probability - want) <= allowed, "\(name)")
    }
  }
}

@Test func theWindowIsTheLastEightSecondsOfWholeFramesOldestFirst() async throws {
  for item in ContractVector.cases(try vector(), "window") {
    let name = try need(item["name"].string, "name")
    try expectKeys(item, ["name", "segments", "expect"], name)
    let front = VoiceFrontEnd(detector: EnergyVoiceActivity())
    _ = await front.process(try samples(item["segments"], name))
    let window = await front.window()
    let want = item["expect"]
    try expectKeys(want, ["length", "first", "last"], name)
    #expect(window.count == (try need(want["length"].int, name)), "\(name)")
    #expect(window.first.map(Double.init) == want["first"].double, "\(name)")
    #expect(window.last.map(Double.init) == want["last"].double, "\(name)")
  }
}

@Test func aModelThatCannotAnswerIsReplacedByLoudnessUntilTheNextStream() async throws {
  let allowed = try tolerance()
  for item in ContractVector.cases(try vector(), "fallback") {
    let name = try need(item["name"].string, "name")
    try expectKeys(item, ["name", "model", "streams"], name)
    let answers: [Double?] = try need(item["model"].array, name).map { $0.double }
    let front = VoiceFrontEnd(detector: Scripted(answers))
    for stream in try need(item["streams"].array, name) {
      try expectKeys(stream, ["segments", "expect", "failureAt"], name)
      await front.reset()
      var got: [VoiceFrontEnd.Frame] = []
      var failedAt: Int?
      for frame in frames(of: try samples(stream["segments"], name)) {
        let result = await front.process(frame)
        if result.failure != nil {
          #expect(failedAt == nil, "\(name): the failure is reported once")
          failedAt = got.count
        }
        got += result.frames
      }
      let expected = try need(stream["expect"].array, name).map { try need($0.double, name) }
      #expect(got.count == expected.count, "\(name)")
      for (frame, want) in zip(got, expected) {
        #expect(abs(frame.probability - want) <= allowed, "\(name)")
      }
      #expect(failedAt == stream["failureAt"].int, "\(name)")
    }
  }
}

@Test func onlyANumberFromZeroToOneIsAProbability() throws {
  for item in ContractVector.cases(try vector(), "probabilities") {
    let name = try need(item["name"].string, "name")
    try expectKeys(item, ["name", "value", "valid"], name)
    let value: Double
    switch item["value"].string {
    case "nan": value = .nan
    case "inf": value = .infinity
    default: value = try need(item["value"].double, name)
    }
    let valid = (try? VoiceModelError.probability(value)) != nil
    #expect(valid == (try need(item["valid"].bool, name)), "\(name)")
  }
}

@Test func theEnvelopeOfTheVectorIsTheLoudnessAtAPosition() throws {
  let allowed = try tolerance()
  for item in ContractVector.cases(try vector(), "envelope") {
    let name = try need(item["name"].string, "name")
    try expectKeys(item, ["name", "segments", "sampleRate", "position", "level"], name)
    let level = SpeechEnvelope.level(
      of: try samples(item["segments"], name), sampleRate: try need(item["sampleRate"].int, name),
      at: try need(item["position"].double, name))
    #expect(abs(Double(level) - (try need(item["level"].double, name))) <= allowed, "\(name)")
  }
}

@Test func theTurnModelReadsEightSecondsWithZerosInFront() throws {
  for item in ContractVector.cases(try vector(), "paddedTurn") {
    let name = try need(item["name"].string, "name")
    try expectKeys(item, ["name", "count", "expect"], name)
    let count = try need(item["count"].int, name)
    let padded = VoiceFrames.paddedTurn((0..<count).map { Float($0 + 1) })
    let want = item["expect"]
    try expectKeys(want, ["length", "zeros", "first", "last"], name)
    #expect(padded.count == (try need(want["length"].int, name)), "\(name)")
    let zeros = padded.prefix { $0 == 0 }.count
    #expect(zeros == (try need(want["zeros"].int, name)), "\(name)")
    #expect(padded.dropFirst(zeros).first.map(Double.init) == want["first"].double, "\(name)")
    #expect(padded.dropFirst(zeros).last.map(Double.init) == want["last"].double, "\(name)")
  }
}
