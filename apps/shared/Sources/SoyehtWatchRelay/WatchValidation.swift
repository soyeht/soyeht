import Foundation
import SoyehtProtocol
import SoyehtVoice

/// The limits of contract 21 section 5: every number is `x-clientPolicy.watch`. A message past
/// one is not sent, and one that arrives past one is not read.
extension WatchMessage {
  func validate() throws {
    switch self {
    case .hello(let value): try Self.check(value)
    case .select(let value), .stop(let value): try Self.id(value.workspaceId, "workspaceId")
    case .prompt(let value):
      try Self.id(value.workspaceId, "workspaceId")
      try Self.id(value.key, "key")
      try Self.require(
        !value.text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
          && WatchText.length(value.text) <= ClientPolicy.watchPromptChars, "prompt text")
    case .permissionAnswer(let value):
      try Self.id(value.workspaceId, "workspaceId")
      try Self.id(value.requestId, "requestId")
      try Self.id(value.optionId, "optionId")
    case .faceRequest(let value): try Self.faceId(value.faceId)
    case .speechPlayed(let value): try Self.require(value.n >= 1, "n")
    case .ping, .bye, .ack: break
    case .welcome(let value):
      try Self.check(value.workspaces)
      try value.state.map(Self.check)
      try value.reply.map(Self.check)
      try Self.require(WatchCodec.supported.contains(value.codec), "codec")
    case .workspaces(let value): try Self.check(value.workspaces)
    case .state(let value): try Self.check(value)
    case .reply(let value): try Self.check(value)
    case .sentence(let value): try Self.check(value)
    case .speechChunk(let value):
      try Self.require(value.n >= 1 && value.index >= 0, "chunk place")
      try Self.require(
        (1...ClientPolicy.watchSpeechChunkBytes).contains(value.bytes.count), "chunk size")
    case .speechStop(let value): try Self.require(value.upTo >= 0, "upTo")
    case .face(let value):
      try Self.faceId(value.faceId)
      try Self.id(value.avatarId, "avatarId")
      try Self.require((1...ClientPolicy.watchFaceBytes).contains(value.bytes), "face bytes")
    }
  }

  private static func require(_ holds: Bool, _ what: String) throws {
    guard holds else { throw WatchRelayError.malformed(what) }
  }

  private static func id(_ value: String, _ what: String) throws {
    try require((1...ClientPolicy.watchIdChars).contains(WatchText.length(value)), what)
  }

  private static func faceId(_ value: String) throws {
    try require(
      value.utf8.count == 64
        && value.utf8.allSatisfy { ($0 >= 48 && $0 <= 57) || ($0 >= 97 && $0 <= 102) },
      "faceId")
  }

  private static func check(_ hello: WatchHello) throws {
    try id(hello.watchId, "watchId")
    try require(
      WatchVersion.range(minimum: hello.minVersion, maximum: hello.version) != nil, "versions")
    try require(
      (1...ClientPolicy.watchCodecsMax).contains(hello.codecs.count)
        && hello.codecs.allSatisfy { (1...ClientPolicy.watchCodecChars).contains($0.utf8.count) },
      "codecs")
  }

  private static func check(_ workspaces: [WatchWorkspace]) throws {
    try require(workspaces.count <= ClientPolicy.watchWorkspacesMax, "workspaces")
    for workspace in workspaces {
      try id(workspace.workspaceId, "workspaceId")
      try id(workspace.avatarId, "avatarId")
      try require(WatchText.length(workspace.name) <= ClientPolicy.watchNameChars, "name")
      try workspace.faceId.map(faceId)
      try require(
        workspace.faceBytes.map { (1...ClientPolicy.watchFaceBytes).contains($0) } ?? true,
        "faceBytes")
    }
  }

  private static func check(_ reply: WatchReply) throws {
    try id(reply.workspaceId, "workspaceId")
    try id(reply.replyId, "replyId")
    try require(WatchText.length(reply.text) <= ClientPolicy.watchReplyChars, "reply text")
  }

  private static func check(_ state: WatchState) throws {
    try id(state.workspaceId, "workspaceId")
    try require(
      state.notice.map { WatchText.length($0) <= ClientPolicy.watchNoticeChars } ?? true, "notice")
    guard let ask = state.ask else { return }
    try id(ask.requestId, "requestId")
    try require(
      WatchText.length(ask.title) <= ClientPolicy.watchAskTitleChars
        && WatchText.length(ask.detail) <= ClientPolicy.watchAskDetailChars, "ask text")
    try require((1...ClientPolicy.watchAskOptionsMax).contains(ask.options.count), "ask options")
    for option in ask.options {
      try id(option.optionId, "optionId")
      try require(WatchText.length(option.name) <= ClientPolicy.watchAskOptionChars, "option name")
    }
  }

  private static func check(_ sentence: WatchSentence) throws {
    try id(sentence.workspaceId, "workspaceId")
    try id(sentence.replyId, "replyId")
    try require(
      sentence.n >= 1 && !sentence.text.isEmpty
        && WatchText.length(sentence.text) <= ClientPolicy.voiceSentenceMaxChars, "sentence")
    guard let speech = sentence.speech else { return }
    try require(WatchCodec.supported.contains(speech.codec), "codec")
    try require(WaveAudio.speechSampleRates.contains(speech.sampleRate), "sampleRate")
    try require((1...ClientPolicy.watchSpeechBytes).contains(speech.bytes), "speech bytes")
    try require(speech.chunks == WatchSpeechChunks.count(for: speech.bytes), "speech chunks")
    try require(
      speech.timings.map {
        $0.count <= ClientPolicy.watchTimingsMax
          && $0.allSatisfy {
            (1...ClientPolicy.watchTimingKindChars).contains($0.kind.utf8.count) && $0.ms >= 0
          }
      } ?? true, "timings")
  }
}

/// The words of the relay are counted in Unicode scalars, as the voice loop's are.
public enum WatchText {
  public static func length(_ text: String) -> Int { text.unicodeScalars.count }

  /// The first `limit` scalars of `text`.
  public static func head(_ text: String, _ limit: Int) -> String {
    guard length(text) > limit else { return text }
    var view = String.UnicodeScalarView()
    view.append(contentsOf: text.unicodeScalars.prefix(max(0, limit)))
    return String(view)
  }

  /// The end of `text` when it is longer than `limit` scalars, starting at a whole word: when the
  /// cut falls inside a word the cut moves on to the blank after it (a text with no blank is cut
  /// where it falls), and the blanks it then starts with are dropped.
  public static func tail(_ text: String, _ limit: Int) -> (text: String, clipped: Bool) {
    let scalars = Array(text.unicodeScalars)
    guard scalars.count > limit else { return (text, false) }
    var start = scalars.count - max(0, limit)
    if start > 0, start < scalars.count, !scalars[start - 1].properties.isWhitespace,
      !scalars[start].properties.isWhitespace,
      let blank = scalars[start...].firstIndex(where: { $0.properties.isWhitespace })
    {
      start = blank
    }
    var view = String.UnicodeScalarView()
    view.append(contentsOf: scalars[start...].drop { $0.properties.isWhitespace })
    return (String(view), true)
  }
}
