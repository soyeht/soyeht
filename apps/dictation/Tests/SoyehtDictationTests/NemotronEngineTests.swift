import Foundation
import SoyehtClient
import Testing

@testable import SoyehtDictation

@Test func theCatalogueListsAppleFirstAsTheFallbackThenNemotron() {
  let engines = DictationCatalogue.registry.engines
  #expect(engines.map(\.id) == ["apple", "nemotron"])
  #expect(DictationCatalogue.registry.fallback.model == nil)
}

@Test func nemotronDeclaresWhatPreferencesShows() {
  let engine = NemotronEngine.engine
  #expect(engine.platforms == Set(DictationPlatform.allCases))
  #expect(engine.usesVocabulary)
  #expect(engine.languages.prefix(2).map(\.id) == ["system", "auto"])
  #expect(engine.languages.map(\.id).contains("pt-BR"))
  #expect(engine.model?.licenseName == "OpenMDW-1.1")
  #expect(engine.model?.sizeDescription == "about 642 MB")
  #expect(engine.model != nil)
}

@MainActor @Test func appleIsTheDefaultEngineAndNemotronIsOptIn() {
  let defaults = UserDefaults(suiteName: "nemotron-tests-\(UUID().uuidString)") ?? .standard
  let store = DictationEngineStore(
    registry: DictationCatalogue.registry, defaults: defaults, platform: .mac)
  #expect(store.selected.id == "apple")
  #expect(store.active.id == "apple")
  // Choosing it without installing it selects nothing and downloads nothing.
  store.select("nemotron")
  #expect(store.selected.id == "apple")
}

@Test func nemotronNeedsAppleSiliconAndSaysSo() {
  #if arch(arm64)
    #expect(NemotronEngine.availability() == .available)
  #else
    #expect(NemotronEngine.availability() == .unavailable("Needs Apple silicon"))
  #endif
}

@MainActor @Test func nemotronRefusesToListenBeforeItsModelIsLoaded() {
  let recognizer = NemotronRecognizer()
  #expect(throws: NemotronRecognizer.Failure.self) {
    try recognizer.start(SpeechSessionOptions()) { _ in }
  }
}

@MainActor @Test func finalizeReturningNothingKeepsTheLastPartialTranscript() async {
  let (samples, continuation) = AsyncThrowingStream.makeStream(of: [Float].self)
  continuation.yield([0.1])
  continuation.yield([0.2])
  continuation.finish()
  var events: [SpeechEvent] = []
  await NemotronRecognizer.transcribe(
    samples,
    push: { chunk in chunk == [0.1] ? "hello" : "hello world" },
    finalize: { nil },
    onEvent: { events.append($0) })
  #expect(events == [.partial("hello"), .partial("hello world"), .final("hello world")])
}

@MainActor private final class TranscribeSpy {
  var pushed = 0
  var finalized = 0
  var events: [SpeechEvent] = []
  var task: Task<Void, Never>?
}

@MainActor @Test(arguments: [1, 3])
func cancelledTranscribeStopsDrainingBufferedAudioAndSkipsFinalize(chunks: Int) async {
  let (samples, continuation) = AsyncThrowingStream.makeStream(of: [Float].self)
  for index in 0..<chunks { continuation.yield([Float(index)]) }
  continuation.finish()
  let spy = TranscribeSpy()
  spy.task = Task {
    await NemotronRecognizer.transcribe(
      samples,
      push: { _ in
        await MainActor.run {
          spy.pushed += 1
          spy.task?.cancel()
        }
        return "hello"
      },
      finalize: {
        await MainActor.run { spy.finalized += 1 }
        return "closed"
      },
      onEvent: { spy.events.append($0) })
  }
  await spy.task?.value
  #expect(spy.pushed == 1 && spy.finalized == 0 && spy.events.isEmpty)
}
