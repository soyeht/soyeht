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

public struct CloudSpeechFormProblem: Error, LocalizedError, Equatable, Sendable {
  public let message: String
  init(_ message: String) { self.message = message }
  public var errorDescription: String? { message }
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

/// Which providers have a key in the vault, kept where the availability of a provider can read it
/// from any thread: a list of providers never asks the keychain, and never reads a key.
final class KeyPresence: @unchecked Sendable {
  private let lock = NSLock()
  private var ids: Set<String> = []

  func contains(_ id: String) -> Bool { lock.withLock { ids.contains(id) } }
  func insert(_ id: String) { lock.withLock { _ = ids.insert(id) } }
  func remove(_ id: String) { lock.withLock { _ = ids.remove(id) } }
  func replace(with new: Set<String>) { lock.withLock { ids = new } }
}

/// The vault the descriptors and requests of the store use: keys are read from the real one only
/// when a request is made, and "is there a key" is answered from `presence`.
struct PresenceVault: ProviderKeyVault {
  let base: any ProviderKeyVault
  let presence: KeyPresence

  func key(for provider: String) throws -> String? { try base.key(for: provider) }

  func save(_ key: String, for provider: String) throws {
    try base.save(key, for: provider)
    presence.insert(provider)
  }

  func forget(provider: String) throws {
    try base.forget(provider: provider)
    presence.remove(provider)
  }

  func hasKey(for provider: String) throws -> Bool { presence.contains(provider) }
}

/// The real network, made when the first request is: a store that is only listed never opens a
/// session.
final class LazySpeechTransport: SpeechHTTPTransport, @unchecked Sendable {
  private let lock = NSLock()
  private var made: URLSessionSpeechTransport?

  func send(_ request: URLRequest) async throws -> (Data, HTTPURLResponse) {
    let transport = lock.withLock { () -> URLSessionSpeechTransport in
      if let made { return made }
      let new = URLSessionSpeechTransport()
      made = new
      return new
    }
    return try await transport.send(request)
  }
}

/// The cloud speech providers the person added on this device (ADR 0166 section 5): an address,
/// the models and the voices are kept in the preferences, and the key only in the vault, which is
/// the device's own. The address, the models and the key never go to the engine; what the avatar's
/// binding carries to it is the provider's id (a slug of its name and a random suffix) and the
/// name of the voice. Nothing here is a log line.
///
/// The avatar screen lists them beside the catalogue's providers, and the loop of an avatar
/// reaches them through `AvatarVoiceKit`. Requests go through the transport the store was made
/// with, which holds the rules of the network: HTTPS (or this computer) for a key, no redirect.
@MainActor @Observable public final class CloudSpeechStore {
  public private(set) var configurations: [CloudSpeechConfiguration] = []
  /// Why the last change or the reading of the saved providers failed.
  public private(set) var failure: String?
  public private(set) var checks: [String: CloudSpeechCheckState] = [:]
  /// Changes when the keys that are present may have changed, for the views that show it.
  private var keysRevision = 0

  @ObservationIgnored private let defaults: UserDefaults
  @ObservationIgnored private let base: any ProviderKeyVault
  @ObservationIgnored private let presence = KeyPresence()
  @ObservationIgnored private let transport: any SpeechHTTPTransport
  /// Saved entries this version could not read, kept as they are and written back with the rest,
  /// so a list is never cut short by the next change and no key is left without its entry.
  @ObservationIgnored private var unreadable: [Any] = []
  /// The saved list is not a list at all: nothing is written over it.
  @ObservationIgnored private var locked = false

  nonisolated static let defaultsKey = "soyeht.cloud-speech.providers"

  public init(
    defaults: UserDefaults = .standard,
    vault: any ProviderKeyVault = KeychainProviderKeyVault(),
    transport: (any SpeechHTTPTransport)? = nil
  ) {
    self.defaults = defaults
    base = vault
    self.transport = transport ?? LazySpeechTransport()
    load()
  }

  private var vault: PresenceVault { PresenceVault(base: base, presence: presence) }

  /// The dictation engines of the providers that transcribe.
  var engines: [DictationEngine] {
    configurations.compactMap { .cloud($0, vault: vault, transport: transport) }
  }

  /// The voices of the providers that speak.
  var speechProviders: [SpeechSynthesisProvider] {
    configurations.compactMap { .cloud($0, vault: vault, transport: transport) }
  }

  public func hasKey(_ id: String) -> Bool {
    _ = keysRevision
    return presence.contains(id)
  }

  /// Asks the keychain which providers have a key (attributes only, never the key), for a screen
  /// that has just appeared: a key removed elsewhere is noticed.
  public func refreshKeys() {
    var present: Set<String> = []
    for configuration in configurations where configuration.requiresKey {
      do {
        if try base.hasKey(for: configuration.id) { present.insert(configuration.id) }
      } catch {
        failure = error.localizedDescription
      }
    }
    presence.replace(with: present)
    keysRevision += 1
  }

  /// Keeps a new provider: its key goes to the vault first, then the rest to the preferences.
  /// Returns the new provider's id, or nil with `failure` saying why nothing was kept.
  @discardableResult
  public func add(_ form: CloudSpeechForm) -> String? {
    var id = ""
    repeat {
      id = "cloud.\(Self.slug(form.name))-\(UUID().uuidString.prefix(6).lowercased())"
    } while configurations.contains { $0.id == id }
    switch form.configuration(id: id) {
    case .failure(let problem):
      failure = problem.message
      return nil
    case .success(let configuration):
      do {
        if configuration.requiresKey {
          try vault.save(form.cleanKey, for: id)
          keysRevision += 1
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
      keysRevision += 1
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
    keysRevision += 1
    // The key of a provider that was not kept is dropped too; if that fails it is logged, and
    // the person sees the failure that stopped the add.
    _ = ClientDiagnostics.attempt("cloud_speech_key_forget_failed", key: "cloud-speech") {
      try vault.forget(provider: id)
    }
  }

  /// Reads the saved list entry by entry: an entry this version cannot read is kept untouched
  /// (and written back with the rest), and a list that is not a list is never written over.
  private func load() {
    guard let data = defaults.data(forKey: Self.defaultsKey) else { return }
    let entries: [Any]
    do {
      guard let list = try JSONSerialization.jsonObject(with: data) as? [Any] else {
        throw ProviderKeyFailure.invalidKey
      }
      entries = list
    } catch {
      locked = true
      failure = "The saved cloud providers could not be read, so they are left as they are."
      return
    }
    for entry in entries {
      do {
        let one = try JSONSerialization.data(withJSONObject: entry)
        configurations.append(try JSONDecoder().decode(CloudSpeechConfiguration.self, from: one))
      } catch {
        unreadable.append(entry)
      }
    }
    if !unreadable.isEmpty {
      failure =
        "\(unreadable.count) saved cloud provider(s) could not be read and are kept as they are."
    }
    refreshKeys()
  }

  private func persist() throws {
    guard !locked else { throw CloudSpeechFormProblem(Self.lockedMessage) }
    let written = try JSONSerialization.jsonObject(with: JSONEncoder().encode(configurations))
    let list = (written as? [Any] ?? []) + unreadable
    defaults.set(try JSONSerialization.data(withJSONObject: list), forKey: Self.defaultsKey)
  }

  private static let lockedMessage =
    "The saved cloud providers could not be read, so nothing was changed."

  /// "My Provider!" becomes `my-provider`: readable in the vault, never empty.
  static func slug(_ name: String) -> String {
    let words = name.lowercased().split(whereSeparator: { !$0.isLetter && !$0.isNumber })
    let slug = words.joined(separator: "-")
    return slug.isEmpty ? "provider" : String(slug.prefix(24))
  }
}
