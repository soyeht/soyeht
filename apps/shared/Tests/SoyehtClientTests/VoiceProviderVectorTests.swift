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

/// A configuration as the vector writes it, built through the initializer (the vector omits the
/// languages, which have a default).
private func configuration(_ value: JsonValue) throws -> CloudSpeechConfiguration {
  try ContractVector.expectKeys(
    value,
    [
      "id", "name", "baseURL", "transcriptionModel", "speechModel", "voices", "requiresKey",
    ], "configuration")
  return CloudSpeechConfiguration(
    id: try need(value["id"].string, "id"), name: try need(value["name"].string, "name"),
    baseURL: try need(URL(string: try need(value["baseURL"].string, "baseURL")), "a URL"),
    transcriptionModel: value["transcriptionModel"].string,
    speechModel: value["speechModel"].string,
    voices: try ContractVector.strings(value["voices"], "voices"),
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
    try ContractVector.expectKeys(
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

@MainActor @Test func aNameBecomesTheSlugOfAnIdAsTheVectorSays() throws {
  for value in ContractVector.cases(try vector(), "slugs") {
    try ContractVector.expectKeys(value, ["name", "slug"], "slugs")
    let name = try need(value["name"].string, "name")
    #expect(CloudSpeechStore.slug(name) == value["slug"].string, "\(name)")
  }
}

private func form(_ value: JsonValue) throws -> CloudSpeechForm {
  try ContractVector.expectKeys(
    value,
    ["name", "address", "hearingModel", "speechModel", "voices", "requiresKey", "key"], "form")
  var form = CloudSpeechForm()
  form.name = try need(value["name"].string, "name")
  form.address = try need(value["address"].string, "address")
  form.hearingModel = try need(value["hearingModel"].string, "hearingModel")
  form.speechModel = try need(value["speechModel"].string, "speechModel")
  form.voices = try need(value["voices"].string, "voices")
  form.requiresKey = try need(value["requiresKey"].bool, "requiresKey")
  form.key = try need(value["key"].string, "key")
  return form
}

@Test func theFormMakesAProviderOrSaysWhyNotAsTheVectorSays() throws {
  for value in ContractVector.cases(try vector(), "forms") {
    try ContractVector.expectKeys(value, ["name", "form", "problem", "configuration"], "forms")
    let name = try need(value["name"].string, "name")
    let result = try form(value["form"]).configuration(id: "cloud.example")
    switch result {
    case .failure(let problem):
      #expect(problem.message == value["problem"].string, "\(name)")
    case .success(let made):
      #expect(value["problem"].string == nil, "\(name)")
      let want = value["configuration"]
      try ContractVector.expectKeys(
        want,
        ["name", "baseURL", "transcriptionModel", "speechModel", "voices", "requiresKey"],
        "configuration")
      #expect(made.name == want["name"].string, "\(name)")
      #expect(made.baseURL.absoluteString == want["baseURL"].string, "\(name)")
      #expect(made.transcriptionModel == want["transcriptionModel"].string, "\(name)")
      #expect(made.speechModel == want["speechModel"].string, "\(name)")
      #expect(made.voices == (try ContractVector.strings(want["voices"], "voices")), "\(name)")
      #expect(made.requiresKey == want["requiresKey"].bool, "\(name)")
    }
  }
}

@Test func theVoicesOfAFormAreListedAsTheVectorSays() throws {
  for value in ContractVector.cases(try vector(), "voiceLists") {
    try ContractVector.expectKeys(value, ["text", "voices"], "voiceLists")
    var form = CloudSpeechForm()
    form.voices = try need(value["text"].string, "text")
    #expect(form.voiceList == (try ContractVector.strings(value["voices"], "voices")))
  }
}

@Test func aProviderSaysWhatItOffersAsTheVectorSays() throws {
  for value in ContractVector.cases(try vector(), "offers") {
    try ContractVector.expectKeys(
      value, ["transcriptionModel", "speechModel", "label"], "offers")
    let configuration = CloudSpeechConfiguration(
      id: "cloud.example", name: "Example",
      baseURL: try need(URL(string: "https://speech.example.com/v1"), "a URL"),
      transcriptionModel: value["transcriptionModel"].string,
      speechModel: value["speechModel"].string, voices: ["river"], requiresKey: true)
    #expect(configuration.offers == value["label"].string)
  }
}

@Test func whatAProviderReceivesIsSaidAsTheVectorSays() throws {
  for value in ContractVector.cases(try vector(), "disclosures") {
    try ContractVector.expectKeys(
      value, ["host", "sends", "sentUnencrypted", "sentence"], "disclosures")
    let sends = try ContractVector.strings(value["sends"], "sends").compactMap(CloudPayload.init)
    let info = CloudProviderInfo(
      host: try need(value["host"].string, "host"), sends: Set(sends),
      sentUnencrypted: try need(value["sentUnencrypted"].bool, "sentUnencrypted"))
    #expect(AvatarProviderRow.disclosure(of: info) == value["sentence"].string)
  }
}

@MainActor
@Test func theSavedListIsReadAndKeptAsTheVectorSays() throws {
  for value in ContractVector.cases(try vector(), "lists") {
    try ContractVector.expectKeys(
      value, ["name", "saved", "ids", "failure", "add", "keeps"], "lists")
    let name = try need(value["name"].string, "name")
    let suite = "soyeht-vector-lists-\(UUID().uuidString)"
    let defaults = try need(UserDefaults(suiteName: suite), "defaults")
    defer { defaults.removePersistentDomain(forName: suite) }
    if value["saved"] != .null {
      defaults.set(try JSONEncoder().encode(value["saved"]), forKey: CloudSpeechStore.defaultsKey)
    }
    let store = CloudSpeechStore(defaults: defaults, vault: MemoryProviderKeyVault())
    #expect(store.configurations.map(\.id) == (try ContractVector.strings(value["ids"], "ids")))
    #expect(store.failure == value["failure"].string, "\(name)")
    var added = CloudSpeechForm()
    added.name = "Added"
    added.address = "https://speech.example.com/v1"
    added.hearingModel = "listen-1"
    added.key = "sk-test-1"
    let id = store.add(added)
    let want = try need(value["add"].string, "add")
    if want == "ok" {
      #expect(id != nil, "\(name)")
    } else {
      #expect(id == nil && store.failure == want, "\(name)")
    }
    let written = try defaults.data(forKey: CloudSpeechStore.defaultsKey).map {
      try JSONDecoder().decode(JsonValue.self, from: $0)
    }
    for keep in try need(value["keeps"].array, "keeps") {
      try ContractVector.expectKeys(keep, ["id", "field", "value"], "keeps")
      let entry = written?.array?.first { $0["id"].string == keep["id"].string }
      let field = try need(keep["field"].string, "field")
      #expect(entry?[field] == keep["value"], "\(name): \(field)")
    }
  }
}

@Test func theKeyIsReadAsTheVectorSays() throws {
  for value in ContractVector.cases(try vector(), "credentials") {
    try ContractVector.expectKeys(
      value, ["name", "configuration", "vault", "expect", "reads"], "credentials")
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
    try ContractVector.expectKeys(
      value, ["name", "configuration", "language", "vocabulary", "fields"], "request")
    let name = try need(value["name"].string, "name")
    let transport = FakeSpeechTransport { _ in (200, Data(#"{"text":" hello \n"}"#.utf8)) }
    let text = try await requests(try configuration(value["configuration"]), transport).transcribe(
      [0, 0.5], language: value["language"].string,
      vocabulary: try ContractVector.strings(value["vocabulary"], "vocabulary"))
    #expect(text == "hello", "\(name)")
    let body = String(
      decoding: try need(transport.requests.first?.httpBody, "a body"), as: UTF8.self)
    var named: Set<String> = []
    for pair in try need(value["fields"].array, "fields") {
      let field = try ContractVector.strings(pair, "a field")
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
    try ContractVector.expectKeys(
      value, ["name", "configuration", "text", "voice", "speed", "body"], "request")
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
    try ContractVector.expectKeys(value, ["tag", "code"], "primaryLanguages")
    let tag = try need(value["tag"].string, "tag")
    #expect(CloudSpeechRequests.primaryLanguage(tag) == value["code"].string)
  }
  for value in ContractVector.cases(try vector(), "prompts") {
    try ContractVector.expectKeys(value, ["name", "vocabulary", "prompt"], "prompts")
    let vocabulary = try ContractVector.strings(value["vocabulary"], "vocabulary")
    let name = try need(value["name"].string, "name")
    #expect(CloudSpeechRequests.prompt(from: vocabulary) == value["prompt"].string, "\(name)")
  }
  for value in ContractVector.cases(try vector(), "deadlines") {
    try ContractVector.expectKeys(value, ["bytes", "seconds"], "deadlines")
    let bytes = try need(value["bytes"].int, "bytes")
    let seconds = try need(value["seconds"].double, "seconds")
    #expect(abs(URLSessionSpeechTransport.deadline(forBodyBytes: bytes) - seconds) < 1e-6)
  }
  for value in ContractVector.cases(try vector(), "speeds") {
    try ContractVector.expectKeys(value, ["speed", "kept"], "speeds")
    let speed = value["speed"].double ?? .nan
    #expect(SpeechSynthesisOptions(speed: speed).speed == value["kept"].double)
  }
}

@Test func theWaveFilesAreWrittenAndReadAsTheVectorSays() throws {
  for value in ContractVector.cases(try vector(), "decodes") {
    let name = try need(value["name"].string, "name")
    let data = hex(try need(value["hex"].string, "hex"))
    if let kind = value["error"].string {
      try ContractVector.expectKeys(value, ["name", "hex", "error", "reason"], "decodes")
      do {
        _ = try WaveAudio.decode(data)
        Issue.record("\(name) decoded")
      } catch SpeechSynthesisError.noAudio {
        #expect(kind == "noAudio", "\(name)")
      } catch SpeechSynthesisError.unsupportedAudio(let reason) {
        #expect(kind == "unsupportedAudio" && reason == value["reason"].string, "\(name)")
      }
    } else {
      try ContractVector.expectKeys(value, ["name", "hex", "sampleRate", "samples"], "decodes")
      let speech = try WaveAudio.decode(data)
      #expect(speech.sampleRate == value["sampleRate"].int, "\(name)")
      let want = try need(value["samples"].array, "samples").compactMap(\.double)
      #expect(speech.samples.count == want.count, "\(name)")
      for (got, want) in zip(speech.samples, want) { #expect(abs(Double(got) - want) < 1e-6) }
    }
  }
  for value in ContractVector.cases(try vector(), "encodes") {
    try ContractVector.expectKeys(value, ["name", "sampleRate", "samples", "hex"], "encodes")
    let samples = try need(value["samples"].array, "samples").map { Float($0.double ?? .nan) }
    let rate = try need(value["sampleRate"].int, "sampleRate")
    let expected = hex(try need(value["hex"].string, "hex"))
    let name = try need(value["name"].string, "name")
    #expect(WaveAudio.encode(samples, sampleRate: rate) == expected, "\(name)")
  }
}

@Test func theFailuresAreToldInTheWordsOfTheVector() throws {
  for value in ContractVector.cases(try vector(), "errors") {
    try ContractVector.expectKeys(value, ["error", "text"], "errors")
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
  for value in listed {
    try ContractVector.expectKeys(value, ["id", "name", "language"], "kokoroVoices")
  }
  #expect(KokoroVoices.all.map(\.id) == listed.compactMap { $0["id"].string })
  #expect(KokoroVoices.all.map(\.name) == listed.compactMap { $0["name"].string })
  #expect(KokoroVoices.all.map(\.language) == listed.compactMap { $0["language"].string })
}
