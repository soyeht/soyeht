import AudioCommon
import Foundation
@preconcurrency import NemotronStreamingASR
import SoyehtClient

/// The Nemotron model: its files on disk and the copy loaded in this process. The weights live
/// outside the app bundle (`ModelCacheLocation`), so the app does not grow, and nothing is
/// fetched until the person installs the engine.
///
/// The model and its sessions are not safe for concurrent inference. `NemotronInference` runs
/// every call on one serial queue, so two windows with a dictation each cannot overlap.
final class NemotronModelHolder: LocalModelHolder<NemotronStreamingASRModel>, @unchecked Sendable {
  static let shared = NemotronModelHolder()

  /// The files `NemotronStreamingASRModel.fromPretrained` fetches, at the pinned revision of
  /// `speech-swift`. It downloads into the downloader's own folder and takes no other, so the
  /// download and the load are asked for separately here.
  private static let files = [
    "encoder.mlmodelc/**", "decoder.mlmodelc/**", "joint.mlmodelc/**", "vocab.json",
    "tokenizer.model", "*_tokenizer.model", "vocab.txt", "*_vocab.txt", "languages.json",
    "config.json",
  ]

  init(
    location: ModelCacheLocation = ModelCacheLocation(
      modelId: NemotronStreamingASRModel.defaultModelId)
  ) {
    super.init(location: location) { installed, directory, report in
      if !installed {
        try await HuggingFaceDownloader.downloadWeights(
          modelId: location.modelId, to: directory, additionalFiles: Self.files
        ) { report(.downloading($0)) }
      }
      return try await NemotronStreamingASRModel.fromLocal(
        bundleDir: directory, computeUnits: .all
      ) { _, _ in report(.preparing) }
    }
  }
}

/// One streaming session, serialized.
final class NemotronInference: @unchecked Sendable {
  private static let queue = DispatchQueue(label: "com.soyeht.dictation.nemotron")
  private let session: StreamingSession

  init(_ session: StreamingSession) {
    self.session = session
  }

  /// The newest transcript so far after feeding `samples`, or nil when no chunk completed.
  func push(_ samples: [Float]) async throws -> String? {
    try await run { try $0.pushAudio(samples).last?.text }
  }

  /// Flushes the audio below one chunk and returns the closed transcript.
  func finalize() async throws -> String? {
    try await run { try $0.finalize().last?.text }
  }

  private func run(_ work: @escaping @Sendable (StreamingSession) throws -> String?) async throws
    -> String?
  {
    try await withCheckedThrowingContinuation { continuation in
      Self.queue.async { [session] in
        continuation.resume(with: Result { try work(session) })
      }
    }
  }
}
