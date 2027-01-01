import Foundation
import Observation
import os

/// An installer error that says whether partial files on disk are at fault and should be wiped on
/// retry instead of resumed.
public protocol DictationModelError: Error {
  var filesAtFault: Bool { get }
}

/// What an engine tells the download plumbing while it fetches and loads its model.
public enum DictationModelStage: Equatable, Sendable {
  /// Fetching the files, `0...1`.
  case downloading(Double)
  /// Everything is on disk; the engine is compiling and loading it.
  case preparing
}

/// Downloads (when needed) and loads an engine's model. It reports its stage through `report`
/// and returns when the engine can listen. It owns the model it loaded: the engine's
/// recognizers use it.
///
/// When the model is already installed it must load it from disk and use no network: the app
/// calls it at launch for every installed model.
public typealias DictationModelInstaller =
  @Sendable (_ report: @escaping @Sendable (DictationModelStage) -> Void) async throws -> Void

/// A copy of a model that an earlier build saved where the app no longer reads.
public struct OlderModelCopy: Sendable {
  public struct Found: Equatable, Sendable {
    public let bytes: Int64
    /// The folders that removing it deletes, as a person reads them.
    public let folder: String

    public init(bytes: Int64, folder: String) {
      self.bytes = bytes
      self.folder = folder
    }
  }

  /// The copy, or nil when there is none.
  public let find: @Sendable () -> Found?
  public let remove: @Sendable () throws -> Void

  public init(
    find: @escaping @Sendable () -> Found?, remove: @escaping @Sendable () throws -> Void
  ) {
    self.find = find
    self.remove = remove
  }
}

/// The model an engine needs on disk before it can listen. An engine with a model is an engine
/// that requires an install: nothing downloads until the person asks for it.
public struct DictationModelInfo: Sendable {
  /// For example "about 642 MB". Shown before the person agrees to the download.
  public let sizeDescription: String
  public let licenseName: String
  public let licenseURL: URL?
  /// Whether the license allows a product to be sold with the model. The configuration screen
  /// labels a model that does not ("research use only") before its first use; nothing enforces
  /// it.
  public let commercialUse: Bool
  public let install: DictationModelInstaller
  /// Whether the whole model is on disk.
  public let isInstalled: @Sendable () -> Bool
  /// Deletes the downloaded files and drops the loaded model.
  public let remove: @Sendable () throws -> Void
  /// Whether any files (complete or partial) exist on disk for this model.
  public let hasFiles: @Sendable () -> Bool
  public let olderCopy: OlderModelCopy?

  public init(
    sizeDescription: String, licenseName: String, licenseURL: URL? = nil,
    commercialUse: Bool = true, install: @escaping DictationModelInstaller,
    isInstalled: @escaping @Sendable () -> Bool,
    remove: @escaping @Sendable () throws -> Void,
    hasFiles: @escaping @Sendable () -> Bool = { false },
    olderCopy: OlderModelCopy? = nil
  ) {
    self.sizeDescription = sizeDescription
    self.licenseName = licenseName
    self.licenseURL = licenseURL
    self.commercialUse = commercialUse
    self.install = install
    self.isInstalled = isInstalled
    self.remove = remove
    self.hasFiles = hasFiles
    self.olderCopy = olderCopy
  }
}

public enum DictationModelPhase: Equatable, Sendable {
  case notInstalled
  case downloading(Double)
  case preparing
  case ready
  case failed(String)

  /// A download or load is under way.
  public var isBusy: Bool {
    switch self {
    case .downloading, .preparing: true
    case .notInstalled, .ready, .failed: false
    }
  }
}

/// The install state of one engine's model, shared by every engine that has one: it runs the
/// installer one at a time, keeps the progress the UI shows, lets a failed attempt retry and
/// removes the files again.
@MainActor @Observable public final class DictationModelStore {
  public private(set) var phase: DictationModelPhase = .notInstalled
  /// The model is on disk, so the engine may be chosen. It stays true after a failed load.
  public private(set) var isInstalled: Bool
  /// Files from a stopped or failed download remain on disk while the model is not installed.
  public private(set) var hasPartialFiles: Bool
  /// Why the last removal failed, until the next one succeeds.
  public private(set) var removalFailure: String?
  /// A copy an earlier build left on disk, until the person removes it.
  public private(set) var olderCopy: OlderModelCopy.Found?
  @ObservationIgnored private let info: DictationModelInfo
  @ObservationIgnored private var running: Task<Void, Never>?
  /// Which run is current, so a run that was cancelled never reports over the next one.
  @ObservationIgnored private var generation = 0
  @ObservationIgnored private var whenReady: (@MainActor () -> Void)?
  /// The last failure blamed the files on disk, so Retry starts from nothing instead of resuming.
  @ObservationIgnored private var wipeOnRetry = false
  /// Cancelled runs that have not yet finished winding down.
  @ObservationIgnored private var windingDown = 0
  /// An install asked for while a cancelled run was still winding down.
  @ObservationIgnored private var pendingInstall = false

  public init(_ info: DictationModelInfo) {
    self.info = info
    let installed = info.isInstalled()
    isInstalled = installed
    hasPartialFiles = !installed && info.hasFiles()
    olderCopy = info.olderCopy?.find()
  }

  public var isReady: Bool { phase == .ready }

  /// The person asked for the model: downloads it when it is missing and loads it. Does
  /// nothing while an install runs or once the model is ready. `whenReady` runs after a
  /// successful install, for example to select the engine.
  public func install(whenReady: (@MainActor () -> Void)? = nil) {
    guard running == nil, !pendingInstall, phase != .ready else { return }
    self.whenReady = whenReady
    removalFailure = nil
    if windingDown > 0 {
      pendingInstall = true
      phase = .downloading(0)
      return
    }
    // Retry after a failed load or a file-level download failure starts from nothing; a network
    // failure keeps partial files so the download resumes.
    if case .failed = phase, isInstalled || wipeOnRetry {
      do {
        try info.remove()
        isInstalled = false
        hasPartialFiles = false
        wipeOnRetry = false
      } catch {
        removalFailure = error.localizedDescription
        return
      }
    }
    run(starting: .downloading(0))
  }

  /// At launch: loads a model that is already on disk. Never downloads, so it does nothing
  /// for a model that is not installed.
  public func loadIfInstalled() {
    guard isInstalled, running == nil, windingDown == 0, !pendingInstall, phase == .notInstalled
    else { return }
    guard info.isInstalled() else {
      isInstalled = false
      hasPartialFiles = info.hasFiles()
      return
    }
    run(starting: .preparing)
  }

  /// The person stopped the install. Files already fetched are kept, so Install resumes where
  /// it stopped; nothing is reported as a failure.
  public func cancel() {
    if let task = running {
      generation += 1
      windingDown += 1
      task.cancel()
      running = nil
    } else if pendingInstall {
      pendingInstall = false
    } else {
      return
    }
    whenReady = nil
    wipeOnRetry = false
    isInstalled = info.isInstalled()
    // Wait for the cancelled run to end before offering partial-file removal.
    hasPartialFiles = false
    phase = .notInstalled
  }

  /// Deletes the downloaded files. Not while an install runs.
  public func remove() {
    guard running == nil, windingDown == 0 else { return }
    do {
      try info.remove()
      removalFailure = nil
      isInstalled = false
      hasPartialFiles = false
      wipeOnRetry = false
      phase = .notInstalled
    } catch {
      removalFailed(error, event: "dictation_model_not_removed")
      isInstalled = info.isInstalled()
      hasPartialFiles = !isInstalled && info.hasFiles()
      // `info.remove()` drops the loaded model before it deletes the files: load what is left.
      phase = .notInstalled
      loadIfInstalled()
    }
  }

  /// Deletes the copy an earlier build left, at the person's request.
  public func removeOlderCopy() {
    guard let left = info.olderCopy else { return }
    do {
      try left.remove()
      removalFailure = nil
    } catch {
      removalFailed(error, event: "dictation_older_model_not_removed")
    }
    olderCopy = left.find()
  }

  /// The row says what the system said; the log only what kind of error it was.
  private func removalFailed(_ error: any Error, event: String) {
    removalFailure = error.localizedDescription
    ClientDiagnostics.failed(event, kind: error)
  }

  private func run(starting stage: DictationModelPhase) {
    phase = stage
    generation += 1
    let mine = generation
    let install = info.install
    let preparing = OSAllocatedUnfairLock(initialState: stage == .preparing)
    running = Task { [weak self] in
      do {
        try await install { reported in
          if case .preparing = reported { preparing.withLock { $0 = true } }
          Task { @MainActor in self?.apply(reported, of: mine) }
        }
        self?.finish(.ready, of: mine)
      } catch is CancellationError {
        // Never the raw text of a cancellation: a stopped install is not a failure.
        self?.finish(.notInstalled, of: mine)
      } catch {
        self?.fail(error, of: mine, preparing: preparing.withLock { $0 })
      }
    }
  }

  private func fail(_ error: any Error, of mine: Int, preparing: Bool) {
    let wipe = Self.filesAtFault(error, preparing: preparing)
    finish(.failed(error.localizedDescription), of: mine, wipeOnRetry: wipe)
  }

  /// Model-reported file errors, file/decoding/CoreML errors, or preparing-stage errors wipe
  /// partial files on retry; network and HTTP errors resume where they stopped.
  static func filesAtFault(_ error: any Error, preparing: Bool) -> Bool {
    if let modelError = error as? any DictationModelError { return modelError.filesAtFault }
    if error is URLError || (error as NSError).domain == NSURLErrorDomain { return false }
    if let cocoa = error as? CocoaError, cocoa.isFileError { return true }
    if error is DecodingError { return true }
    if (error as NSError).domain == "com.apple.CoreML" { return true }
    return preparing
  }

  private func apply(_ stage: DictationModelStage, of mine: Int) {
    guard running != nil, mine == generation else { return }
    switch stage {
    case .downloading(let fraction): phase = .downloading(min(max(fraction, 0), 1))
    case .preparing: phase = .preparing
    }
  }

  private func finish(_ result: DictationModelPhase, of mine: Int, wipeOnRetry: Bool = false) {
    guard mine == generation else {
      windingDown = max(0, windingDown - 1)
      // A run that was cancelled ends after the fact: the disk is what it says.
      if running == nil, windingDown == 0 {
        isInstalled = info.isInstalled()
        hasPartialFiles = !isInstalled && info.hasFiles()
        if pendingInstall {
          pendingInstall = false
          let callback = whenReady
          whenReady = nil
          phase = .notInstalled
          install(whenReady: callback)
        } else {
          loadIfInstalled()
        }
      }
      return
    }
    running = nil
    phase = result
    isInstalled = info.isInstalled()
    hasPartialFiles = !isInstalled && windingDown == 0 && info.hasFiles()
    self.wipeOnRetry = wipeOnRetry
    let callback = whenReady
    whenReady = nil
    if result == .ready { callback?() }
  }
}
