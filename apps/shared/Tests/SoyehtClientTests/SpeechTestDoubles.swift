import AVFoundation
import Foundation
import Testing

@testable import SoyehtClient

/// A vault in memory. The tests never touch the person's keychain.
final class MemoryProviderKeyVault: ProviderKeyVault, @unchecked Sendable {
  private let lock = NSLock()
  private var keys: [String: String]
  private(set) var reads = 0

  init(_ keys: [String: String] = [:]) { self.keys = keys }

  func key(for provider: String) throws -> String? {
    lock.withLock {
      reads += 1
      return keys[provider]
    }
  }

  /// Asking whether a key exists is not reading it.
  func hasKey(for provider: String) throws -> Bool {
    lock.withLock { keys[provider] != nil }
  }

  func save(_ key: String, for provider: String) throws {
    lock.withLock { keys[provider] = key }
  }

  func forget(provider: String) throws {
    lock.withLock { keys[provider] = nil }
  }
}

/// A provider's answer, given in place of the network. It records every request.
final class FakeSpeechTransport: SpeechHTTPTransport, @unchecked Sendable {
  private let lock = NSLock()
  private var recorded: [URLRequest] = []
  private let answer: @Sendable (URLRequest) throws -> (Int, Data)

  init(_ answer: @escaping @Sendable (URLRequest) throws -> (Int, Data)) { self.answer = answer }

  var requests: [URLRequest] { lock.withLock { recorded } }

  func send(_ request: URLRequest) async throws -> (Data, HTTPURLResponse) {
    lock.withLock { recorded.append(request) }
    let (status, data) = try answer(request)
    guard let url = request.url,
      let response = HTTPURLResponse(
        url: url, statusCode: status, httpVersion: nil, headerFields: nil)
    else { throw CloudSpeechError.badResponse }
    return (data, response)
  }
}

func cloudConfiguration(
  requiresKey: Bool = true, base: String = "https://speech.example.com/v1", termsURL: URL? = nil
) -> CloudSpeechConfiguration {
  CloudSpeechConfiguration(
    id: "cloud.example", name: "Example speech", baseURL: URL(string: base)!,
    transcriptionModel: "listen-1", speechModel: "speak-1", voices: ["river", "stone"],
    requiresKey: requiresKey, termsURL: termsURL)
}

/// A mono 16 kHz buffer of `count` frames of silence, as the microphone tap would deliver.
func silentBuffer(frames count: Int = 1_600) throws -> AVAudioPCMBuffer {
  let format = AVAudioFormat(
    commonFormat: .pcmFormatFloat32, sampleRate: 16_000, channels: 1, interleaved: false)
  guard let format,
    let buffer = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: AVAudioFrameCount(count))
  else { throw CloudSpeechError.badResponse }
  buffer.frameLength = AVAudioFrameCount(count)
  return buffer
}

/// Preferences that live in memory: a test writes to them and nothing reaches the person's
/// `~/Library/Preferences`, where a suite's file stays even after its domain is removed. It
/// answers the accessors the app's stores use.
final class MemoryDefaults: UserDefaults, @unchecked Sendable {
  private let lock = NSLock()
  private var values: [String: Any] = [:]

  init() { super.init(suiteName: "soyeht-tests-memory-defaults-never-written")! }

  private func value(_ key: String) -> Any? { lock.withLock { values[key] } }

  override func object(forKey key: String) -> Any? { value(key) }
  override func string(forKey key: String) -> String? { value(key) as? String }
  override func data(forKey key: String) -> Data? { value(key) as? Data }
  override func bool(forKey key: String) -> Bool { value(key) as? Bool ?? false }
  override func integer(forKey key: String) -> Int { value(key) as? Int ?? 0 }
  override func array(forKey key: String) -> [Any]? { value(key) as? [Any] }
  override func stringArray(forKey key: String) -> [String]? { value(key) as? [String] }

  override func set(_ value: Any?, forKey key: String) {
    lock.withLock { values[key] = value }
  }
  override func set(_ value: Bool, forKey key: String) { set(value as Any?, forKey: key) }
  override func set(_ value: Int, forKey key: String) { set(value as Any?, forKey: key) }
  override func removeObject(forKey key: String) {
    lock.withLock { _ = values.removeValue(forKey: key) }
  }
}

/// Preferences for one test, in memory.
func scratchDefaults(_ name: String) -> UserDefaults { MemoryDefaults() }
