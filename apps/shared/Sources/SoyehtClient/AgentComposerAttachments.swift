import Foundation
import Observation
import UniformTypeIdentifiers

/// The composer's attachments: files from the attach button, drops and pastes,
/// staged off the main actor and kept within the engine's limits. A refused
/// file leaves a notice instead of the chip.
@MainActor @Observable public final class AgentComposerAttachments {
  public private(set) var list = AgentAttachmentList()
  public private(set) var notice: String?
  private var preparingCount = 0
  /// How long a dropped item or picked photo may take before counting as unreadable.
  @ObservationIgnored let loadTimeout: Duration
  /// True on the engine's Mac, where a non-image file is linked in place.
  let linkHostFiles: Bool
  /// The files staged outside this list (picked web elements), which share its two limits.
  @ObservationIgnored var others: () -> (count: Int, bytes: Int) = { (0, 0) }

  public init(linkHostFiles: Bool, loadTimeout: Duration = .seconds(60)) {
    self.linkHostFiles = linkHostFiles
    self.loadTimeout = loadTimeout
  }

  /// What a drop may carry: files, images and PDFs. Not plain data or text, so
  /// the pane, editor-tab and task drags keep reaching their own targets.
  public static let droppedTypes: [UTType] = [.fileURL, .image, .pdf]

  public var items: [AgentAttachmentDraft] { list.items }
  public var isPreparing: Bool { preparingCount > 0 }

  public func remove(_ id: UUID) {
    list.remove(id)
    notice = nil
  }

  /// Hands the drafts to the prompt being sent and empties the composer.
  public func take() -> [AgentAttachmentDraft] {
    defer {
      list.removeAll()
      notice = nil
    }
    return list.items
  }

  /// Puts back the drafts of a prompt the engine did not accept, in front of any staged since.
  /// Drafts whose ids are in `earlier` stay ahead of these, so failed prompts return in the order
  /// they were sent. The limits of a prompt still hold: when both do not fit, the earlier drafts
  /// stay and the later ones are left out, with the notice saying why.
  func restore(_ drafts: [AgentAttachmentDraft], after earlier: Set<UUID> = []) {
    let others = others()
    guard !drafts.isEmpty || others.count > 0 else { return }
    var restored = AgentAttachmentList()
    notice = nil
    let split = list.items.firstIndex { !earlier.contains($0.id) } ?? list.items.endIndex
    for draft in list.items[..<split] + drafts + list.items[split...] {
      do {
        try restored.add(draft, others: others)
      } catch {
        notice = error.message
      }
    }
    list = restored
  }

  public func add(_ results: [AgentAttachmentResult]) {
    if preparingCount == 0 { notice = nil }
    apply(results)
  }

  private func apply(_ results: [AgentAttachmentResult]) {
    let others = others()
    for result in results {
      do {
        try list.add(result.get(), others: others)
      } catch {
        notice = error.message
      }
    }
  }

  /// Handles the result of the system file picker; a failure is shown, the person's cancel is not.
  public func handleImport(_ result: Result<[URL], any Error>) {
    switch result {
    case .success(let urls):
      attach(urls: urls)
    case .failure(let error):
      guard !Self.isUserCancelled(error) else { return }
      notice = "The file picker could not open: \(error.localizedDescription)"
    }
  }

  static func isUserCancelled(_ error: any Error) -> Bool {
    if error is CancellationError { return true }
    let nsError = error as NSError
    return nsError.domain == NSCocoaErrorDomain && nsError.code == NSUserCancelledError
  }

  public func attach(urls: [URL]) {
    guard !urls.isEmpty else { return }
    let link = linkHostFiles
    stage {
      urls.map { url in
        Result { () throws(AgentAttachmentRejection) in
          try AgentAttachmentStaging.file(at: url, linkHostFiles: link)
        }
      }
    }
  }

  public func attach(data: Data, type: UTType, name: String?) {
    stage { [Self.stageData(data, type: type, name: name)] }
  }

  /// Attaches a paste of files or an image; false leaves it to the text view.
  @discardableResult public func paste(_ content: AgentPasteboardContent) -> Bool {
    guard content.offersAttachments else { return false }
    let link = linkHostFiles
    stage { content.drafts(linkHostFiles: link) }
    return true
  }

  /// Accepts dropped files and images as one ordered batch; false when nothing in the drop is
  /// attachable.
  public func attach(providers: [NSItemProvider]) -> Bool {
    let attachable = providers.filter { provider in
      Self.droppedTypes.contains { type in
        provider.hasItemConformingToTypeIdentifier(type.identifier)
      }
    }
    guard !attachable.isEmpty else { return false }
    let link = linkHostFiles
    let timeout = loadTimeout
    stageBatch {
      var results: [AgentAttachmentResult] = []
      for provider in attachable {
        results.append(await Self.stageProvider(provider, linkHostFiles: link, timeout: timeout))
      }
      return results
    }
    return true
  }

  /// Runs an async batch while marking the composer as preparing, then applies all results in
  /// order in one step so chips stay ordered and a refusal notice is preserved.
  func stageBatch(_ work: @escaping @MainActor () async -> [AgentAttachmentResult]) {
    if preparingCount == 0 { notice = nil }
    preparingCount += 1
    Task { [weak self] in
      let results = await work()
      guard let self else { return }
      self.preparingCount = max(0, self.preparingCount - 1)
      self.apply(results)
    }
  }

  private static func stageProvider(
    _ provider: NSItemProvider, linkHostFiles: Bool, timeout: Duration
  ) async -> AgentAttachmentResult {
    if provider.hasItemConformingToTypeIdentifier(UTType.fileURL.identifier) {
      guard let data = await Self.data(provider, type: .fileURL, timeout: timeout),
        let rawURL = URL(dataRepresentation: data, relativeTo: nil)
      else { return .failure(.unreadable(name: provider.suggestedName ?? "File")) }
      let url = (rawURL as NSURL).filePathURL ?? rawURL
      return await Task.detached(priority: .userInitiated) {
        Result { () throws(AgentAttachmentRejection) in
          try AgentAttachmentStaging.file(at: url, linkHostFiles: linkHostFiles)
        }
      }.value
    }
    let type =
      provider.registeredContentTypes.first { type in
        Self.droppedTypes.contains { type.conforms(to: $0) }
      } ?? .data
    guard let data = await Self.data(provider, type: type, timeout: timeout) else {
      return .failure(.unreadable(name: provider.suggestedName ?? "File"))
    }
    let name = provider.suggestedName
    return await Task.detached(priority: .userInitiated) {
      Self.stageData(data, type: type, name: name)
    }.value
  }

  private nonisolated static func stageData(
    _ data: Data, type: UTType, name: String?
  ) -> AgentAttachmentResult {
    Result { () throws(AgentAttachmentRejection) in
      if AgentAttachmentStaging.kind(of: type) == .image, name == nil {
        return try AgentAttachmentStaging.stageImage(data, name: nil)
      }
      return try AgentAttachmentStaging.bytes(data, name: name ?? "Attachment", type: type)
    }
  }

  private static func data(
    _ provider: NSItemProvider, type: UTType, timeout: Duration
  ) async -> Data? {
    await loadWithin(timeout) { finish, setCancel in
      nonisolated(unsafe) let progress = provider.loadDataRepresentation(for: type) { data, _ in
        finish(data)
      }
      setCancel { progress.cancel() }
    }
  }

  /// Awaits a callback- or task-driven load with a deadline, returning `nil` on timeout.
  static func loadWithin<T: Sendable>(
    _ timeout: Duration,
    _ start: (
      @escaping @Sendable (T?) -> Void, @escaping @Sendable (@escaping @Sendable () -> Void) -> Void
    ) -> Void
  ) async -> T? {
    await withCheckedContinuation { continuation in
      let gate = LoadGate(continuation)
      let timer = Task {
        do {
          try await Task.sleep(for: timeout)
        } catch {
          return
        }
        gate.timeout()
      }
      start(
        { value in
          timer.cancel()
          gate.finish(value)
        },
        { cancel in gate.setCancel(cancel) })
    }
  }

  /// Reads and encodes off the main actor, then adds the result in order.
  private func stage(
    _ work: @escaping @Sendable () -> [AgentAttachmentResult]
  ) {
    stageBatch {
      await Task.detached(priority: .userInitiated) { work() }.value
    }
  }
}

private final class LoadGate<T: Sendable>: @unchecked Sendable {
  private let lock = NSLock()
  private var continuation: CheckedContinuation<T?, Never>?
  private var cancelAction: (@Sendable () -> Void)?

  init(_ continuation: CheckedContinuation<T?, Never>) {
    self.continuation = continuation
  }

  func setCancel(_ action: @escaping @Sendable () -> Void) {
    lock.withLock { cancelAction = action }
  }

  func finish(_ value: T?) {
    end().continuation?.resume(returning: value)
  }

  func timeout() {
    let ended = end()
    ended.cancel?()
    ended.continuation?.resume(returning: nil)
  }

  /// What is still to be answered and stopped, once: whoever comes second gets nothing.
  private func end() -> (
    continuation: CheckedContinuation<T?, Never>?, cancel: (@Sendable () -> Void)?
  ) {
    lock.withLock {
      defer {
        continuation = nil
        cancelAction = nil
      }
      return (continuation, cancelAction)
    }
  }
}
