import Foundation
import Observation
import SoyehtVoice

/// What the person types to add a cloud speech provider: an address, the models it offers and a
/// key. The key lives here only until `CloudSpeechStore.add` moves it into the vault; the form is
/// dropped after that.
public struct CloudSpeechForm: Equatable, Sendable {
  public var name = ""
  public var address = ""
  /// The model that transcribes; empty when the provider does not.
  public var hearingModel = ""
  /// The model that speaks; empty when the provider does not.
  public var speechModel = ""
  /// The voices the provider speaks with, separated by commas or lines.
  public var voices = ""
  public var requiresKey = true
  public var key = ""

  public init() {}

  /// The key without the blanks around it, as the vault keeps it.
  var cleanKey: String { key.trimmingCharacters(in: .whitespacesAndNewlines) }

  var voiceList: [String] {
    var seen = Set<String>()
    return voices.split(whereSeparator: { $0 == "," || $0.isNewline })
      .map { $0.trimmingCharacters(in: .whitespaces) }
      .filter { !$0.isEmpty && seen.insert($0).inserted }
  }

  /// The configuration this form describes under `id`, or why it cannot be one. The address and
  /// the models are checked by the configuration itself (`problem`), so the rules are the ones
  /// a request is held to.
  func configuration(id: String) -> Result<CloudSpeechConfiguration, CloudSpeechFormProblem> {
    let name = name.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !name.isEmpty else { return .failure(.init("Give the provider a name.")) }
    guard
      let url = URL(string: address.trimmingCharacters(in: .whitespacesAndNewlines)),
      url.scheme != nil
    else { return .failure(.init(CloudSpeechConfiguration.addressProblem)) }
    let configuration = CloudSpeechConfiguration(
      id: id, name: name, baseURL: url,
      transcriptionModel: Self.trimmed(hearingModel), speechModel: Self.trimmed(speechModel),
      voices: voiceList, requiresKey: requiresKey)
    if let problem = configuration.problem { return .failure(.init(problem)) }
    if requiresKey {
      if key.isEmpty { return .failure(.init("Paste the provider's API key.")) }
      if cleanKey.isEmpty || cleanKey.rangeOfCharacter(from: .whitespacesAndNewlines) != nil {
        return .failure(.init(ProviderKeyFailure.invalidKey.localizedDescription))
      }
    }
    return .success(configuration)
  }

  private static func trimmed(_ text: String) -> String? {
    let value = text.trimmingCharacters(in: .whitespacesAndNewlines)
    return value.isEmpty ? nil : value
  }
}

public struct CloudSpeechFormProblem: Error, Equatable, Sendable {
  public let message: String
  init(_ message: String) { self.message = message }
}

/// One line of what a provider's test found.
public struct CloudSpeechCheckLine: Equatable, Sendable {
  /// "Hearing" or "Voice".
  public let what: String
  /// Nil when the provider answered; else why it did not (never the provider's own text).
  public let problem: String?
}

public enum CloudSpeechCheckState: Equatable, Sendable {
  case running
  case finished([CloudSpeechCheckLine])
}

/// The cloud speech providers the person added on this device (ADR 0166 section 5): an address,
/// the models and the voices are kept in the preferences, and the key only in the vault, which is
/// the device's own. Nothing here goes to the engine, a setting that travels or a log.
///
/// The avatar screen lists them beside the catalogue's providers, and the loop of an avatar
/// reaches them through `AvatarVoiceKit`. Requests go through the transport the store was made
/// with, which holds the rules of the network: HTTPS (or this computer) for a key, no redirect.
@MainActor @Observable public final class CloudSpeechStore {
  public private(set) var configurations: [CloudSpeechConfiguration] = []
  /// Why the last change or the reading of the saved providers failed.
  public private(set) var failure: String?
  public private(set) var checks: [String: CloudSpeechCheckState] = [:]
  /// The providers that have a key in the vault, read once and kept up to date here.
  private var keyed: Set<String> = []

  @ObservationIgnored private let defaults: UserDefaults
  @ObservationIgnored private let vault: any ProviderKeyVault
  @ObservationIgnored private let transport: any SpeechHTTPTransport

  static let defaultsKey = "soyeht.cloud-speech.providers"

  public init(
    defaults: UserDefaults = .standard,
    vault: any ProviderKeyVault = KeychainProviderKeyVault(),
    transport: any SpeechHTTPTransport = URLSessionSpeechTransport()
  ) {
    self.defaults = defaults
    self.vault = vault
    self.transport = transport
    load()
  }

  /// The dictation engines of the providers that transcribe.
  var engines: [DictationEngine] {
    configurations.compactMap { .cloud($0, vault: vault, transport: transport) }
  }

  /// The voices of the providers that speak.
  var speechProviders: [SpeechSynthesisProvider] {
    configurations.compactMap { .cloud($0, vault: vault, transport: transport) }
  }

  public func hasKey(_ id: String) -> Bool { keyed.contains(id) }

  /// Keeps a new provider: its key goes to the vault first, then the rest to the preferences.
  /// Returns the new provider's id, or nil with `failure` saying why nothing was kept.
  @discardableResult
  public func add(_ form: CloudSpeechForm) -> String? {
    let id = "cloud.\(Self.slug(form.name))-\(UUID().uuidString.prefix(6).lowercased())"
    switch form.configuration(id: id) {
    case .failure(let problem):
      failure = problem.message
      return nil
    case .success(let configuration):
      do {
        if configuration.requiresKey {
          try vault.save(form.cleanKey, for: id)
          keyed.insert(id)
        }
        configurations.append(configuration)
        try persist()
        failure = nil
        return id
      } catch {
        undoAdd(id)
        failure = error.localizedDescription
        return nil
      }
    }
  }

  /// Drops a provider and its key.
  public func remove(_ id: String) {
    do {
      try vault.forget(provider: id)
      keyed.remove(id)
      configurations.removeAll { $0.id == id }
      checks[id] = nil
      try persist()
      failure = nil
    } catch {
      failure = error.localizedDescription
    }
  }

  /// Asks the provider for one answer of each thing it offers, with nothing the person said: a
  /// second of silence to transcribe and a short word to speak. Sends to the provider's own
  /// address, as every use of it does.
  public func check(_ id: String) async {
    guard let configuration = configurations.first(where: { $0.id == id }), checks[id] != .running
    else { return }
    checks[id] = .running
    let requests = CloudSpeechRequests(
      configuration: configuration, vault: vault, transport: transport)
    var lines: [CloudSpeechCheckLine] = []
    if configuration.transcribes {
      let silence = [Float](repeating: 0, count: WaveAudio.recordingSampleRate)
      lines.append(
        await Self.line("Hearing") {
          _ = try await requests.transcribe(silence, language: nil, vocabulary: [])
        })
    }
    if configuration.speaks {
      lines.append(
        await Self.line("Voice") {
          _ = try await requests.speak("Hello.", options: SpeechSynthesisOptions())
        })
    }
    checks[id] = .finished(lines)
  }

  private static func line(_ what: String, _ attempt: () async throws -> Void) async
    -> CloudSpeechCheckLine
  {
    do {
      try await attempt()
      return CloudSpeechCheckLine(what: what, problem: nil)
    } catch {
      return CloudSpeechCheckLine(what: what, problem: error.localizedDescription)
    }
  }

  private func undoAdd(_ id: String) {
    configurations.removeAll { $0.id == id }
    keyed.remove(id)
    // The key of a provider that was not kept is dropped too; if that fails it is logged, and
    // the person sees the failure that stopped the add.
    _ = ClientDiagnostics.attempt("cloud_speech_key_forget_failed", key: "cloud-speech") {
      try vault.forget(provider: id)
    }
  }

  private func load() {
    guard let data = defaults.data(forKey: Self.defaultsKey) else { return }
    do {
      configurations = try JSONDecoder().decode([CloudSpeechConfiguration].self, from: data)
    } catch {
      failure = "The saved cloud providers could not be read."
      return
    }
    for configuration in configurations where configuration.requiresKey {
      do {
        if try vault.key(for: configuration.id) != nil { keyed.insert(configuration.id) }
      } catch {
        failure = error.localizedDescription
      }
    }
  }

  private func persist() throws {
    defaults.set(try JSONEncoder().encode(configurations), forKey: Self.defaultsKey)
  }

  /// "My Provider!" becomes `my-provider`: readable in the vault, never empty.
  static func slug(_ name: String) -> String {
    let words = name.lowercased().split(whereSeparator: { !$0.isLetter && !$0.isNumber })
    let slug = words.joined(separator: "-")
    return slug.isEmpty ? "provider" : String(slug.prefix(24))
  }
}
