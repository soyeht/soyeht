import Foundation
import SoyehtProtocol
import SoyehtVoice
import Testing

@testable import SoyehtClient
@testable import SoyehtWatchRelay

/// `contracts/vectors/watch-relay.json`: the rules of the watch relay (contract 21), which any
/// later client of the relay passes too. Every key a case needs is required.
private func vector() throws -> JsonValue { try ContractVector.load("watch-relay") }

/// A value that stands for text written many times, or for bytes, is expanded.
private func expanded(_ value: JsonValue) -> JsonValue {
  switch value {
  case .object(let fields):
    if let repeated = fields["$repeat"]?.array, repeated.count == 2,
      let text = repeated[0].string, let times = repeated[1].int
    {
      return .string(String(repeating: text, count: times))
    }
    return .object(fields.mapValues(expanded))
  case .array(let items): return .array(items.map(expanded))
  default: return value
  }
}

private func bytes(_ hex: String) -> Data {
  var data = Data()
  var index = hex.startIndex
  while index < hex.endIndex {
    let next = hex.index(index, offsetBy: 2)
    data.append(UInt8(hex[index..<next], radix: 16) ?? 0)
    index = next
  }
  return data
}

private func json(_ value: JsonValue) throws -> Data { try JSONEncoder().encode(expanded(value)) }

/// The wire dictionary of a case, with a fields object padded to weigh `$pad` bytes when asked.
private func wire(_ entry: JsonValue) throws -> [String: Any] {
  guard case .object(let fields) = entry else { throw ContractVectorError(description: "wire") }
  var wire: [String: Any] = [:]
  for (key, value) in fields {
    switch (key, value) {
    case ("j", .string(let text)): wire[key] = Data(text.utf8)
    case ("j", .object(let pad)):
      let total = try need(pad["$pad"]?.int, "pad")
      let others =
        1 + 8 + 1 + (fields["k"]?.string?.utf8.count ?? 0) + 1
        + (fields["e"]?.string?.utf8.count ?? 0) + 1
      let filler = String(repeating: "a", count: total - others - 8)
      wire[key] = Data("{\"p\":\"\(filler)\"}".utf8)
    case ("b", .string(let hex)): wire[key] = bytes(hex)
    case (_, .integer(let number)): wire[key] = Int(number)
    case (_, .bool(let flag)): wire[key] = NSNumber(value: flag)
    case (_, .string(let text)): wire[key] = text
    case (_, .object): wire[key] = expanded(value).string
    default: throw ContractVectorError(description: "wire \(key)")
    }
  }
  return wire
}

@Test func theWatchVectorSaysWhereItsNumbersCome() throws {
  #expect(try vector()["policy"].string == "x-clientPolicy.watch")
}

@Test func theVersionsTwoSidesSpeakAreAgreedAsTheVectorSays() throws {
  let all = try vector()["versions"]
  func range(_ value: JsonValue) throws -> ClosedRange<Int> {
    let ends = try need(value.array, "range").compactMap(\.int)
    return try need(WatchVersion.range(minimum: ends[0], maximum: ends[1]), "range")
  }
  for entry in ContractVector.cases(all, "agreed") {
    let agreed = WatchVersion.agreed(try range(entry["ours"]), try range(entry["theirs"]))
    #expect(agreed == entry["agreed"].int, "\(entry["name"].string ?? "")")
  }
  for entry in ContractVector.cases(all, "ranges") {
    let made = WatchVersion.range(
      minimum: try need(entry["min"].int, "min"), maximum: try need(entry["max"].int, "max"))
    #expect((made != nil) == entry["valid"].bool)
  }
}

@Test func anEnvelopeIsReadOrRefusedAsTheVectorSays() throws {
  for entry in ContractVector.cases(try vector(), "envelopes") {
    let name = entry["name"].string ?? ""
    do {
      let read = try WatchEnvelope(dictionary: try wire(entry["wire"]))
      #expect(entry["error"] == .null, "\(name)")
      #expect(read.kind == entry["kind"].string)
      #expect(read.session == expanded(entry["session"]).string)
      #expect(read.sequence == entry["sequence"].int)
    } catch let error as WatchRelayError {
      switch error {
      case .malformed: #expect(entry["error"].string == "malformed", "\(name)")
      case .tooLarge: #expect(entry["error"].string == "tooLarge", "\(name)")
      default: Issue.record("\(name): \(error)")
      }
    }
  }
}

@Test func aMessageIsAcceptedOrRefusedAsTheVectorSays() throws {
  for entry in ContractVector.cases(try vector(), "messages") {
    let name = entry["name"].string ?? ""
    let kind = try need(entry["kind"].string, "kind")
    let envelope = WatchEnvelope(
      version: entry["version"].int ?? 1, kind: kind, session: "s1",
      fields: try json(entry["fields"]), body: entry["body"].string.map(bytes))
    do {
      let message = try WatchMessage(envelope: envelope)
      #expect(entry["valid"].bool == true, "\(name)")
      // What is read is what is written, so a message makes the trip the vector's way.
      let back = try message.envelope(version: envelope.version, session: "s1")
      #expect(try WatchMessage(envelope: back) == message, "\(name)")
      #expect(back.body == envelope.body)
    } catch let error as WatchRelayError {
      switch (error, entry["error"].string) {
      case (.unsupportedVersion, "unsupportedVersion"), (.unknownKind, "unknownKind"): break
      case (.malformed, nil): #expect(entry["valid"].bool == false, "\(name)")
      default: Issue.record("\(name): \(error)")
      }
    }
  }
}

@Test func theAudioOfASentenceIsCutIntoChunksAsTheVectorSays() throws {
  for entry in ContractVector.cases(try vector(), "chunks") {
    let count = try need(entry["bytes"].int, "bytes")
    let sizes = WatchSpeechChunks.split(Data(count: count)).map(\.count)
    #expect(sizes == (entry["sizes"].array ?? []).compactMap(\.int))
    #expect(WatchSpeechChunks.count(for: count) == sizes.count)
  }
}

@Test func theChunksAreAssembledAsTheVectorSays() throws {
  for entry in ContractVector.cases(try vector(), "assembly") {
    let name = entry["name"].string ?? ""
    let n = try need(entry["n"].int, "n")
    let total = try need(entry["bytes"].int, "bytes")
    let speech = WatchSpeech(
      codec: "wav", sampleRate: 16000, bytes: total, chunks: WatchSpeechChunks.count(for: total))
    var assembler = WatchSpeechAssembler()
    _ = assembler.announce(n: n, speech: speech, atMs: 0)
    for step in try need(entry["steps"].array, "steps") {
      let at = Int64(try need(step["at"].int, "at"))
      let events: [WatchSpeechAssembler.Event]
      if let index = step["chunk"].int {
        let full = ClientPolicy.watchSpeechChunkBytes
        let last = total - (speech.chunks - 1) * full
        let size = step["size"].int ?? (index == speech.chunks - 1 ? last : full)
        events = assembler.add(
          WatchSpeechChunk(n: n, index: index, bytes: Data(repeating: UInt8(index), count: size)),
          atMs: at)
      } else if let upTo = step["stop"].int {
        events = assembler.stop(upTo: upTo)
      } else if step["announce"].int != nil {
        events = assembler.announce(n: n, speech: speech, atMs: at)
      } else {
        events = assembler.expire(atMs: at)
      }
      let expected = (step["events"].array ?? []).map { event in
        event["complete"].int.map { WatchSpeechAssembler.Event.complete(n: $0, audio: Data()) }
          ?? .dropped(n: event["dropped"].int ?? -1)
      }
      let shown = events.map { event -> WatchSpeechAssembler.Event in
        if case .complete(let n, let audio) = event {
          #expect(audio.count == total, "\(name)")
          return .complete(n: n, audio: Data())
        }
        return event
      }
      #expect(shown == expected, "\(name) at \(at)")
    }
  }
}

@Test func aSessionAdmitsMessagesAsTheVectorSays() throws {
  for entry in ContractVector.cases(try vector(), "order") {
    var inbound = WatchInbound(session: try need(entry["begin"].string, "begin"))
    for step in try need(entry["steps"].array, "steps") {
      if let session = step["begin"].string {
        inbound.begin(session)
        continue
      }
      let kind = try need(step["kind"].string, "kind")
      let workspace = step["workspace"].string ?? "w"
      let message: WatchMessage =
        switch kind {
        case "state": .state(WatchState(workspaceId: workspace, working: false))
        case "reply":
          .reply(
            WatchReply(workspaceId: workspace, replyId: "m", text: "", clipped: false, final: false)
          )
        case "face":
          .face(WatchFace(faceId: String(repeating: "a", count: 64), avatarId: "a", bytes: 1))
        case "sentence":
          .sentence(WatchSentence(workspaceId: "w", replyId: "m", n: 1, text: "x", speech: nil))
        default: .speechChunk(WatchSpeechChunk(n: 1, index: 0, bytes: Data([1])))
        }
      let envelope = WatchEnvelope(
        kind: kind, session: try need(step["session"].string, "session"),
        sequence: step["sequence"].int)
      #expect(
        inbound.admit(envelope, message) == step["admit"].bool, "\(entry["name"].string ?? "")")
    }
  }
}

@Test func aKeyIsNewTheFirstTimeAsTheVectorSays() throws {
  let keys = try vector()["keys"]
  var recent = WatchRecent<Bool>(capacity: try need(keys["capacity"].int, "capacity"))
  let fresh = try ContractVector.strings(keys["inserts"], "inserts").map { key in
    let first = recent.value(for: key) == nil
    recent.store(true, for: key)
    return first
  }
  #expect(fresh == (keys["fresh"].array ?? []).compactMap(\.bool))
}

@Test func textIsClippedAsTheVectorSays() throws {
  let clip = try vector()["clip"]
  for entry in ContractVector.cases(clip, "tail") {
    let (text, clipped) = WatchText.tail(
      try need(entry["text"].string, "text"), try need(entry["limit"].int, "limit"))
    #expect(text == entry["result"].string && clipped == entry["clipped"].bool, "\(entry["text"])")
  }
  for entry in ContractVector.cases(clip, "head") {
    let text = WatchText.head(
      try need(entry["text"].string, "text"), try need(entry["limit"].int, "limit"))
    #expect(text == entry["result"].string)
  }
}

@Test func theTextOfAReplyIsSlowedDownAsTheVectorSays() throws {
  let all = try vector()["coalesce"]
  var coalescer = WatchReplyCoalescer(intervalMs: try need(all["intervalMs"].int, "interval"))
  for step in try need(all["steps"].array, "steps") {
    let at = Int64(try need(step["at"].int, "at"))
    let sent =
      step["due"].bool == true
      ? coalescer.due(atMs: at)
      : coalescer.offer(
        WatchReplyCoalescer.Item(
          id: try need(step["id"].string, "id"), text: try need(step["text"].string, "text"),
          final: try need(step["final"].bool, "final")), atMs: at)
    #expect((sent != nil) == step["send"].bool, "at \(at)")
    if let text = step["text"].string, step["due"].bool == true { #expect(sent?.text == text) }
  }
}

@Test func speechIsBroughtToTheRelaysRateAsTheVectorSays() throws {
  let audio = try vector()["audio"]
  for entry in ContractVector.cases(audio, "resample") {
    let samples = (entry["samples"].array ?? []).compactMap(\.double).map(Float.init)
    let result = WatchSpeechAudio.resampled(
      samples, from: try need(entry["from"].int, "from"), to: try need(entry["to"].int, "to"))
    #expect(result == (entry["result"].array ?? []).compactMap(\.double).map(Float.init))
  }
  let file = audio["file"]
  let speech = SynthesizedSpeech(
    samples: (file["samples"].array ?? []).compactMap(\.double).map(Float.init),
    sampleRate: try need(file["from"].int, "from"))
  let made = try need(WatchSpeechAudio.file(for: speech), "file")
  #expect(made.count == file["bytes"].int)
  #expect(made.prefix(4) == Data("RIFF".utf8))
  #expect(try WaveAudio.decode(made).sampleRate == ClientPolicy.watchSpeechSampleRate)
}

@Test func aFacePackageIsBundledAsTheVectorSays() throws {
  let all = try vector()["bundle"]
  let files = try (all["files"].array ?? []).map {
    WatchFaceFile(
      path: try need($0["path"].string, "path"), bytes: bytes(try need($0["hex"].string, "hex")))
  }
  let packed = try WatchFaceBundle.pack(files)
  #expect(packed == bytes(try need(all["packed"].string, "packed")))
  #expect(WatchFaceBundle.id(of: packed) == all["id"].string)
  #expect(try WatchFaceBundle.unpack(packed).map(\.path) == files.map(\.path).sorted())
  for path in all["invalidPaths"].array ?? [] {
    #expect(!WatchFaceBundle.validPath(expanded(path).string ?? ""), "\(path)")
    #expect(throws: WatchRelayError.self) {
      try WatchFaceBundle.pack([WatchFaceFile(path: expanded(path).string ?? "", bytes: Data())])
    }
  }
  for path in all["validPaths"].array ?? [] {
    #expect(WatchFaceBundle.validPath(expanded(path).string ?? ""), "\(path)")
  }
  for entry in ContractVector.cases(all, "unpackFails") {
    #expect(throws: WatchRelayError.self, "\(entry["name"].string ?? "")") {
      try WatchFaceBundle.unpack(bytes(try need(entry["hex"].string, "hex")))
    }
  }
}

@Test func aSessionNumbersItsMessagesFromOne() {
  var sequencer = WatchSequencer()
  let numbers = (0..<3).map { _ in sequencer.next() }
  #expect(numbers == [1, 2, 3])
}

@Test func aHeldReplyKnowsWhenItIsDue() {
  var coalescer = WatchReplyCoalescer(intervalMs: 250)
  #expect(coalescer.dueAtMs == nil)
  _ = coalescer.offer(WatchReplyCoalescer.Item(id: "m", text: "a", final: false), atMs: 40)
  let held = coalescer.offer(WatchReplyCoalescer.Item(id: "m", text: "ab", final: false), atMs: 50)
  #expect(held == nil)
  #expect(coalescer.dueAtMs == Int64(290))
}

@MainActor @Test func aMessageOfAVersionTheReceiverDoesNotSpeakIsRefused() throws {
  var hello = WatchEnvelope(version: 9, kind: "state", session: "s")
  #expect(throws: WatchRelayError.unsupportedVersion) { try WatchMessage(envelope: hello) }
  hello.kind = "ping"
  #expect(throws: WatchRelayError.unsupportedVersion) { try WatchMessage(envelope: hello) }
}

@Test func theSentencesOfAReplyPlayAsTheVectorSays() throws {
  for entry in ContractVector.cases(try vector(), "playback") {
    var queue = WatchPlaybackQueue()
    for step in try need(entry["steps"].array, "steps") {
      if let n = step["announce"].int {
        queue.announce(n: n, text: "sentence \(n)", hasAudio: try need(step["audio"].bool, "audio"))
      } else if let n = step["complete"].int {
        queue.complete(n: n, audio: Data([UInt8(n)]))
      } else if let n = step["drop"].int {
        queue.drop(n: n)
      } else if let n = step["finished"].int {
        queue.finished(n)
      } else if let n = step["stop"].int {
        #expect(queue.stop(upTo: n) == step["stopsPlaying"].bool, "\(entry["name"].string ?? "")")
      } else {
        let action = queue.next()
        let wanted = step["next"]
        switch action {
        case .play(let n, _, _)?: #expect(wanted["play"].int == n, "\(entry["name"].string ?? "")")
        case .resolve(let n)?: #expect(wanted["resolve"].int == n, "\(entry["name"].string ?? "")")
        case nil: #expect(wanted == .null, "\(entry["name"].string ?? "")")
        }
      }
    }
  }
}

@Test func theFaceAndTheLineFollowTheStateAsTheVectorSays() throws {
  let all = try vector()
  for entry in ContractVector.cases(all, "moods") {
    let mood = WatchWording.mood(
      inputOpen: try need(entry["inputOpen"].bool, "input"),
      speaking: try need(entry["speaking"].bool, "speaking"),
      working: try need(entry["working"].bool, "working"))
    #expect(mood.rawValue == entry["mood"].string)
  }
  for entry in ContractVector.cases(all, "lines") {
    let name = try need(entry["connection"].string, "connection")
    let connection: WatchConnection =
      switch name {
      case "ready": .ready
      case "connecting": .connecting
      case "phoneUnreachable": .phoneUnreachable
      default: .versionMismatch(phoneIsOlder: name.hasSuffix("phoneOlder"))
      }
    let engine: WatchEngineStatus =
      switch try need(entry["engine"].string, "engine") {
      case "online": .online
      case "offline": .offline
      case "unpaired": .unpaired
      case let other: .other(other)
      }
    #expect(WatchWording.line(connection: connection, engine: engine) == entry["line"].string)
  }
}
