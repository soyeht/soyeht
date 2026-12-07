import Foundation
import SoyehtProtocol
import Testing

@testable import SoyehtClient
@testable import SoyehtVoice

/// The cases of `contracts/vectors/voice-providers.json`, which the Windows and Linux app passes
/// too: what makes a cloud provider's configuration usable and where its endpoints are, how its key
/// is read, what each request holds, the language code, the vocabulary prompt, the deadline, the
/// pace, the WAV files that go out and come back, and the words of each failure. A key a case does
/// not need, or lacks, fails the test.
private func vector() throws -> JsonValue { try ContractVector.load("voice-providers") }

private func expectKeys(_ value: JsonValue, _ keys: Set<String>, _ what: String) throws {
  guard case .object(let fields) = value else {
    throw ContractVectorError(description: "\(what) is not an object")
  }
  let unknown = Set(fields.keys).subtracting(keys)
  guard unknown.isEmpty else {
    throw ContractVectorError(description: "\(what) has keys nothing reads: \(unknown.sorted())")
  }
}

private func strings(_ value: JsonValue, _ what: String) throws -> [String] {
  try need(value.array, what).map { try need($0.string, what) }
}

/// A configuration as the vector writes it, built through the initializer (the vector omits the
/// languages, which have a default).
private func configuration(_ value: JsonValue) throws -> CloudSpeechConfiguration {
  try expectKeys(
    value,
    [
      "id", "name", "baseURL", "transcriptionModel", "speechModel", "voices", "requiresKey",
    ], "configuration")
  return CloudSpeechConfiguration(
    id: try need(value["id"].string, "id"), name: try need(value["name"].string, "name"),
    baseURL: try need(URL(string: try need(value["baseURL"].string, "baseURL")), "a URL"),
    transcriptionModel: value["transcriptionModel"].string,
    speechModel: value["speechModel"].string,
    voices: try strings(value["voices"], "voices"),
    requiresKey: try need(value["requiresKey"].bool, "requiresKey"))
}

private func hex(_ text: String) -> Data {
  var data = Data()
  var index = text.startIndex
  while index < text.endIndex {
    let next = text.index(index, offsetBy: 2)
    data.append(UInt8(text[index..<next], radix: 16) ?? 0)
    index = next
  }
  return data
}

@Test func theConfigurationsAreUsableOrNotAsTheVectorSaysAndHaveTheEndpointsItNames() throws {
  for value in ContractVector.cases(try vector(), "configurations") {
    try expectKeys(
      value,
      [
        "name", "configuration", "problem", "sentUnencrypted", "host", "speechEndpoint",
        "transcriptionEndpoint",
      ], "configurations")
    let name = try need(value["name"].string, "name")
    let configuration = try configuration(value["configuration"])
    #expect(configuration.problem == value["problem"].string, "\(name)")
    #expect(configuration.sentUnencrypted == value["sentUnencrypted"].bool, "\(name)")
    // The vector names no host or endpoint for an address that is not a URL at all.
    if let host = value["host"].string {
      #expect(configuration.host == host, "\(name)")
      #expect(
        configuration.endpoint("audio/speech").absoluteString == value["speechEndpoint"].string,
        "\(name)")
      #expect(
        configuration.endpoint("audio/transcriptions").absoluteString
          == value["transcriptionEndpoint"].string, "\(name)")
    }
  }
}

@Test func aSavedConfigurationReadsAndWritesAsTheVectorSaysItIs() throws {
  for value in ContractVector.cases(try vector(), "saved") {
    let data = try JSONEncoder().encode(value)
    let decoded = try JSONDecoder().decode(CloudSpeechConfiguration.self, from: data)
    let written = try JSONDecoder().decode(JsonValue.self, from: JSONEncoder().encode(decoded))
    #expect(written == value)
  }
}

@Test func theKeyIsReadAsTheVectorSays() throws {
  for value in ContractVector.cases(try vector(), "credentials") {
    try expectKeys(value, ["name", "configuration", "vault", "expect", "reads"], "credentials")
    let name = try need(value["name"].string, "name")
    guard case .object(let held) = value["vault"] else {
      throw ContractVectorError(description: name)
    }
    let vault = MemoryProviderKeyVault(held.compactMapValues(\.string))
    let expected = try need(value["expect"].string, "expect")
    let got: String
    do {
      let key = try configuration(value["configuration"]).credential(in: vault)
      got = key == nil ? "none" : "key"
      if let key { #expect(key == "sk-test-0123456789", "\(name)") }
    } catch CloudSpeechError.missingKey {
      got = "missingKey"
    } catch CloudSpeechError.invalidConfiguration {
      got = "invalidConfiguration"
    }
    #expect(got == expected, "\(name)")
    #expect(vault.reads == value["reads"].int, "\(name)")
  }
}

private func requests(_ configuration: CloudSpeechConfiguration, _ transport: FakeSpeechTransport)
  -> CloudSpeechRequests
{
  CloudSpeechRequests(
    configuration: configuration,
    vault: MemoryProviderKeyVault([configuration.id: "sk-test-0123456789"]), transport: transport)
}

@Test func aTranscriptionRequestHoldsTheFieldsTheVectorNames() async throws {
  let shapes = try vector()["requests"]
  for value in try need(shapes["transcriptions"].array, "transcriptions") {
    try expectKeys(value, ["name", "configuration", "language", "vocabulary", "fields"], "request")
    let name = try need(value["name"].string, "name")
    let transport = FakeSpeechTransport { _ in (200, Data(#"{"text":" hello \n"}"#.utf8)) }
    let text = try await requests(try configuration(value["configuration"]), transport).transcribe(
      [0, 0.5], language: value["language"].string,
      vocabulary: try strings(value["vocabulary"], "vocabulary"))
    #expect(text == "hello", "\(name)")
    let body = String(
      decoding: try need(transport.requests.first?.httpBody, "a body"), as: UTF8.self)
    var named: Set<String> = []
    for pair in try need(value["fields"].array, "fields") {
      let field = try strings(pair, "a field")
      named.insert(field[0])
      #expect(body.contains("name=\"\(field[0])\"\r\n\r\n\(field[1])\r\n"), "\(name): \(field[0])")
    }
    for absent in ["language", "prompt"] where !named.contains(absent) {
      #expect(!body.contains("name=\"\(absent)\""), "\(name): \(absent)")
    }
    #expect(body.contains("name=\"file\"; filename=\"audio.wav\"\r\nContent-Type: audio/wav"))
  }
}

@Test func aSpeechRequestHoldsTheBodyTheVectorNames() async throws {
  let shapes = try vector()["requests"]
  for value in try need(shapes["speech"].array, "speech") {
    try expectKeys(value, ["name", "configuration", "text", "voice", "speed", "body"], "request")
    let name = try need(value["name"].string, "name")
    let transport = FakeSpeechTransport { _ in (200, WaveAudio.encode([0.25], sampleRate: 24_000)) }
    let configuration = try configuration(value["configuration"])
    _ = try await CloudSpeechSynthesizer(requests: requests(configuration, transport)).synthesize(
      try need(value["text"].string, "text"),
      options: SpeechSynthesisOptions(
        voice: value["voice"].string, speed: try need(value["speed"].double, "speed")))
    let sent = try need(transport.requests.first?.httpBody, "a body")
    #expect(try JSONDecoder().decode(JsonValue.self, from: sent) == value["body"], "\(name)")
  }
}

@Test func theLanguageTheDeadlineThePromptAndThePaceAreWhatTheVectorSays() throws {
  for value in ContractVector.cases(try vector(), "primaryLanguages") {
    try expectKeys(value, ["tag", "code"], "primaryLanguages")
    let tag = try need(value["tag"].string, "tag")
    #expect(CloudSpeechRequests.primaryLanguage(tag) == value["code"].string)
  }
  for value in ContractVector.cases(try vector(), "prompts") {
    try expectKeys(value, ["name", "vocabulary", "prompt"], "prompts")
    let vocabulary = try strings(value["vocabulary"], "vocabulary")
    let name = try need(value["name"].string, "name")
    #expect(CloudSpeechRequests.prompt(from: vocabulary) == value["prompt"].string, "\(name)")
  }
  for value in ContractVector.cases(try vector(), "deadlines") {
    try expectKeys(value, ["bytes", "seconds"], "deadlines")
    let bytes = try need(value["bytes"].int, "bytes")
    let seconds = try need(value["seconds"].double, "seconds")
    #expect(abs(URLSessionSpeechTransport.deadline(forBodyBytes: bytes) - seconds) < 1e-6)
  }
  for value in ContractVector.cases(try vector(), "speeds") {
    try expectKeys(value, ["speed", "kept"], "speeds")
    let speed = value["speed"].double ?? .nan
    #expect(SpeechSynthesisOptions(speed: speed).speed == value["kept"].double)
  }
}

@Test func theWaveFilesAreWrittenAndReadAsTheVectorSays() throws {
  for value in ContractVector.cases(try vector(), "decodes") {
    let name = try need(value["name"].string, "name")
    let data = hex(try need(value["hex"].string, "hex"))
    if let kind = value["error"].string {
      try expectKeys(value, ["name", "hex", "error", "reason"], "decodes")
      do {
        _ = try WaveAudio.decode(data)
        Issue.record("\(name) decoded")
      } catch SpeechSynthesisError.noAudio {
        #expect(kind == "noAudio", "\(name)")
      } catch SpeechSynthesisError.unsupportedAudio(let reason) {
        #expect(kind == "unsupportedAudio" && reason == value["reason"].string, "\(name)")
      }
    } else {
      try expectKeys(value, ["name", "hex", "sampleRate", "samples"], "decodes")
      let speech = try WaveAudio.decode(data)
      #expect(speech.sampleRate == value["sampleRate"].int, "\(name)")
      let want = try need(value["samples"].array, "samples").compactMap(\.double)
      #expect(speech.samples.count == want.count, "\(name)")
      for (got, want) in zip(speech.samples, want) { #expect(abs(Double(got) - want) < 1e-6) }
    }
  }
  for value in ContractVector.cases(try vector(), "encodes") {
    try expectKeys(value, ["name", "sampleRate", "samples", "hex"], "encodes")
    let samples = try need(value["samples"].array, "samples").map { Float($0.double ?? .nan) }
    let rate = try need(value["sampleRate"].int, "sampleRate")
    let expected = hex(try need(value["hex"].string, "hex"))
    let name = try need(value["name"].string, "name")
    #expect(WaveAudio.encode(samples, sampleRate: rate) == expected, "\(name)")
  }
}

@Test func theFailuresAreToldInTheWordsOfTheVector() throws {
  for value in ContractVector.cases(try vector(), "errors") {
    try expectKeys(value, ["error", "text"], "errors")
    let name = try need(value["error"].string, "error")
    let error: any Error
    switch name {
    case "invalidConfiguration":
      error = CloudSpeechError.invalidConfiguration(try need(value["text"].string, "text"))
    case "missingKey": error = CloudSpeechError.missingKey
    case "redirected": error = CloudSpeechError.redirected
    case "responseTooLarge": error = CloudSpeechError.responseTooLarge
    case "timedOut": error = CloudSpeechError.timedOut
    case "badResponse": error = CloudSpeechError.badResponse
    case "notOffered": error = CloudSpeechError.notOffered
    case "emptyText": error = SpeechSynthesisError.emptyText
    case "noVoice": error = SpeechSynthesisError.noVoice
    case "noAudio": error = SpeechSynthesisError.noAudio
    case "unsupportedAudio not a WAV file":
      error = SpeechSynthesisError.unsupportedAudio("not a WAV file")
    default:
      error = CloudSpeechError.rejected(try need(Int(name.dropFirst("rejected ".count)), name))
    }
    #expect(error.localizedDescription == value["text"].string, "\(name)")
  }
}

@Test func kokoroOffersTheVoicesTheVectorListsInTheOrderItListsThem() throws {
  let listed = ContractVector.cases(try vector(), "kokoroVoices")
  for value in listed { try expectKeys(value, ["id", "name", "language"], "kokoroVoices") }
  #expect(KokoroVoices.all.map(\.id) == listed.compactMap { $0["id"].string })
  #expect(KokoroVoices.all.map(\.name) == listed.compactMap { $0["name"].string })
  #expect(KokoroVoices.all.map(\.language) == listed.compactMap { $0["language"].string })
}
