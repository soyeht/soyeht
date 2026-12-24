import Foundation
import SoyehtProtocol

/// What the header of an editor pane says of its file. "Saved" is said only of text the engine
/// has and wrote to the disk.
public enum EditorHeaderStatus: String, Sendable {
  case loading, conflict, unsaved, saved
  case notSaved = "not saved"
}

/// Why a file takes no keystrokes: the engine refused what was typed, or too much waits for it.
/// The pane says it for as long as it lasts.
public struct EditorEditRefusal: Equatable, Sendable {
  public let text: String
  /// False when the text the edits were typed on is gone: sent again, they are refused again.
  public let offersRetry: Bool
  /// False while the edits can still reach the file by themselves.
  public let offersDiscard: Bool

  /// As much waits for the engine as the client keeps (`ClientPolicy.capsEditorUnsentBytes`). The
  /// edits are sent as always, and the pane takes keystrokes again once they are.
  static let full = EditorEditRefusal(
    text: ClientPolicy.editorEditsFull, offersRetry: false, offersDiscard: false)

  private init(text: String, offersRetry: Bool, offersDiscard: Bool) {
    self.text = text
    self.offersRetry = offersRetry
    self.offersDiscard = offersDiscard
  }

  /// Nil when `error` is not an answer of the engine: a connection that ends and an answer that
  /// does not come refuse nothing.
  init?(_ error: any Error) {
    guard case ClientFailure.remote(let name, let words, _) = error else { return nil }
    let kind = ErrorKind(rawValue: name)
    offersRetry = kind != .stale_version && kind != .not_found
    offersDiscard = true
    let reason = kind == .stale_version ? ClientPolicy.editorEditsStale : words
    let advice = offersRetry ? ClientPolicy.editorEditsPausedRetry : ClientPolicy.editorEditsPaused
    text = "\(reason) \(advice)"
  }
}

extension EditorFileView {
  public var headerStatus: EditorHeaderStatus {
    if file.conflicted { return .conflict }
    if saveStatus.failure != nil || refusal != nil { return .notSaved }
    return file.dirty ? .unsaved : .saved
  }

  /// Whether a keystroke is taken. While the engine refuses what was typed, or as much waits for
  /// it as the client keeps, another one would have nowhere to go: the text stays, to be selected
  /// and copied.
  public var takesEdits: Bool { refusal == nil }
}

// How what is typed reaches the engine (contract 09, item 14a). `EditorWriteQueue` is what waits.
extension EngineClient {
  /// What an editor pane says while the engine cannot be reached; nil while it can.
  public var editorConnectionNotice: String? { connected ? nil : ClientPolicy.editorNotConnected }

  /// Takes the edits of a keystroke the text view has made. They are sent one after the other;
  /// without a connection they wait, and the replica's page shows them, so a view that is made
  /// again meanwhile has them too.
  public func enqueueEditorEdits(fileId: String, edits: [TextEdit]) {
    guard !edits.isEmpty, let view = editorFiles[fileId] else { return }
    invalidateEditorRefresh(fileId)
    let (base, disk) = (view.textRevision ?? view.file.revision, view.file.diskRevision)
    editorWriteQueues[fileId, default: EditorWriteQueue(base: base, seenDiskRevision: disk)]
      .append(edits, base: base, seenDiskRevision: disk)
    if !view.file.dirty { updateEditor(fileId) { $0.file.dirty = true } }
    // Typing over a conflict on screen is the person's choice of their draft, and a keystroke on a
    // connection that is up tries again what got no answer on it.
    if editorWriteQueues[fileId]?.halt != .refused {
      editorWriteQueues[fileId]?.halt = connected ? nil : .unanswered
    }
    if editorWriteQueues[fileId]?.isFull == true { pauseFull(fileId, view.file) }
    if editorWriteQueues[fileId]?.halt == nil {
      startEditorWriteTask(fileId)
    } else {
      showInPage(edits, of: fileId)
    }
  }

  /// As much waits as the client keeps: the keystroke that reached it is kept, and no more are
  /// taken until the edits are sent (`upsertEditor` ends the pause). A writing pane has no line
  /// for it, so there the person is told.
  private func pauseFull(_ fileId: String, _ file: FileDocument) {
    guard editorFiles[fileId]?.refusal == nil else { return }
    updateEditor(fileId) { $0.refusal = .full }
    if isWriting(file) { tell(ClientFailure.editorCommand(ClientPolicy.editorEditsFull)) }
  }

  func hasUnacknowledgedEdits(_ fileId: String) -> Bool {
    editorWriteQueues[fileId]?.hasUnacknowledged == true
  }

  /// The files with typed text the engine has not acknowledged, which is only in this app.
  var filesWithUnsentEdits: [FileDocument] {
    editorFiles.values.map(\.file).filter { hasUnacknowledgedEdits($0.fileId) }
  }

  /// Waits until nothing is being sent, which ends with the connection and with a request that
  /// gets no answer. Edits may be left: `settleEditorWritesFully` says so.
  func settleEditorWrites(_ fileId: String) async {
    while let task = editorWriteTasks[fileId] { await task.value }
  }

  /// Waits until the engine has every edit, for a request that is about the text on screen.
  func settleEditorWritesFully(_ fileId: String) async throws {
    await settleEditorWrites(fileId)
    guard hasUnacknowledgedEdits(fileId) else { return }
    guard connected else { throw ClientFailure.disconnected }
    throw ClientFailure.editorCommand(ClientPolicy.editorEditsHeld)
  }

  private func startEditorWriteTask(_ fileId: String) {
    guard editorWriteTasks[fileId] == nil else { return }
    editorWriteTasks[fileId] = Task { [weak self] in
      guard let self else { return }
      await self.drainEditorEdits(fileId)
      self.editorWriteTasks[fileId] = nil
      if self.editorWriteQueues[fileId]?.halt == nil, self.hasUnacknowledgedEdits(fileId),
        self.editorFiles[fileId] != nil
      {
        self.startEditorWriteTask(fileId)
      }
    }
  }

  private func drainEditorEdits(_ fileId: String) async {
    while editorWriteQueues[fileId]?.halt == nil, let batch = editorWriteQueues[fileId]?.next,
      let base = editorWriteQueues[fileId]?.base, let file = editorFiles[fileId]?.file
    {
      if editorWriteQueues[fileId]?.meetsUnseenConflict(file) == true, !isWriting(file) {
        halt(fileId, .conflict)
        return
      }
      let connection = connectionRevision
      do {
        editorWriteQueues[fileId]?.sending()
        let result = try await sendEditorWrite(
          fileId: fileId, baseRevision: base, edits: batch.edits, key: batch.key)
        // The queue the answer belongs to is gone when the person discarded it meanwhile.
        guard editorWriteQueues[fileId]?.next?.key == batch.key else { return }
        editorWriteQueues[fileId]?.acknowledge(revision: result.file.revision)
        upsertEditor(result.file) {
          $0.changedLines = result.changedLines
          $0.textRevision = nil
        }
      } catch {
        guard editorWriteQueues[fileId]?.next?.key == batch.key else { return }
        // Only an answer of the engine refuses an edit; anything else leaves it to be sent again.
        if let refusal = EditorEditRefusal(error) { return refuse(fileId, refusal, error) }
        guard connected else { return halt(fileId, .unanswered) }
        // A connection that came back since the request was made takes it at once.
        guard connectionRevision == connection else { continue }
        guard case ClientFailure.requestLineFull = error else {
          // No answer in time: whoever waits for the edits is not held for another one. A failure
          // of any other kind is told once, and the next keystroke or connection tries again.
          halt(fileId, .unanswered)
          if (error as? ClientFailure)?.canRetry == true { return retryEditorWrites(fileId) }
          if editorWriteQueues[fileId]?.failureTold == false { tell(error) }
          editorWriteQueues[fileId]?.failureTold = true
          return
        }
        do { try await Task.sleep(for: Self.editorRetryWait) } catch { return }
      }
    }
    scheduleEditorReload(fileId)
  }

  private static let editorRetryWait = Duration.milliseconds(ClientPolicy.editorSaveRetryMs)

  private func retryEditorWrites(_ fileId: String) {
    Task { [weak self] in
      do { try await Task.sleep(for: Self.editorRetryWait) } catch { return }
      if self?.connected == true { self?.releaseEditorWrites(fileId) }
    }
  }

  /// A document of the writing pane, which shows neither a conflict nor a refusal: there the
  /// draft goes on over a conflict, as the next keystroke always made it.
  private func isWriting(_ file: FileDocument) -> Bool { pane(file.paneId)?.mode == .writing }

  private func sendEditorWrite(
    fileId: String, baseRevision: String, edits: [TextEdit], key: String
  ) async throws -> FileWriteResult {
    guard let actor = connectionActor else { throw ClientFailure.disconnected }
    return try await request(
      .fileWrite,
      .encoded(
        FileWriteParams(
          fileId: fileId, baseRevision: baseRevision, edits: edits,
          author: FileAuthor(actor: actor, name: "you"), idempotencyKey: key))
    ).decoded(FileWriteResult.self)
  }

  private func halt(_ fileId: String, _ halt: EditorWriteQueue.Halt) {
    editorWriteQueues[fileId]?.halt = halt
    guard let queue = editorWriteQueues[fileId] else { return }
    for batch in queue.batches[queue.shown...] { showInPage(batch.edits, of: fileId) }
    editorWriteQueues[fileId]?.shown = queue.batches.count
  }

  /// Makes the edits in the page the replica holds. Only while nothing is sent: with the engine
  /// there, a page it reads replaces the old one shortly after the typing stops.
  private func showInPage(_ edits: [TextEdit], of fileId: String) {
    updateEditor(fileId) {
      guard let page = $0.viewport?.applying(edits) else { return }
      $0.viewport = page
      $0.pageRead = EditorPageOrder.next()
      $0.file.lineCount = page.file.lineCount
    }
    if let count = editorWriteQueues[fileId]?.batches.count {
      editorWriteQueues[fileId]?.shown = count
    }
  }

  /// The engine will not take the edits. In an editor pane they stay, and so does the text, until
  /// the person discards them. A writing pane has nowhere to say it: it tells the person and
  /// reads the engine's text.
  private func refuse(_ fileId: String, _ refusal: EditorEditRefusal, _ error: any Error) {
    guard let file = editorFiles[fileId]?.file, !isWriting(file) else {
      editorWriteQueues[fileId] = nil
      tell(error)
      scheduleEditorReload(fileId)
      return
    }
    halt(fileId, .refused)
    updateEditor(fileId) { $0.refusal = refusal }
  }

  /// The person asks for what the engine refused to be sent again, once: another refusal pauses
  /// the pane again, with its own words.
  public func retryRefusedEditorEdits(_ fileId: String) {
    guard editorWriteQueues[fileId]?.halt == .refused,
      editorFiles[fileId]?.refusal?.offersRetry == true
    else { return }
    editorWriteQueues[fileId]?.halt = connected ? nil : .unanswered
    updateEditor(fileId) { $0.refusal = nil }
    if connected { startEditorWriteTask(fileId) }
  }

  /// The person gives up what the engine refused and takes the file as it is: the only thing that
  /// discards typed text. The page is read first, so a read that fails discards nothing.
  func discardRefusedEditorEdits(_ fileId: String) async throws {
    guard editorWriteQueues[fileId]?.halt == .refused,
      let page = try await readHeldEditorPage(fileId)
    else { return }
    editorWriteQueues[fileId] = nil
    updateEditor(fileId) {
      $0.refusal = nil
      $0.asksToDiscard = false
      $0.textDiscards += 1
    }
    acceptEditorRead(page, requested: EditorViewportPaging.pageLines)
  }

  /// The button and the key ask to give up what the engine refused: the pane asks once first.
  public func askToDiscardRefusedEdits(in fileId: String) {
    guard editorFiles[fileId]?.refusal?.offersDiscard == true else { return }
    updateEditor(fileId) { $0.asksToDiscard = true }
  }

  /// The answer to that question, the only way to a discard: anything but the button that
  /// discards keeps the text.
  public func answerDiscardQuestion(in fileId: String, discards: Bool) {
    guard editorFiles[fileId]?.asksToDiscard == true else { return }
    updateEditor(fileId) { $0.asksToDiscard = false }
    guard discards else { return }
    Task {
      do { try await discardRefusedEditorEdits(fileId) } catch {
        reportEditorFailure(error, fileId: fileId)
      }
    }
  }

  /// The person saw both versions and keeps their draft: what was typed and never sent is part of
  /// it. Nil when nothing waited for that choice.
  func releaseEditsHeldByConflict(_ fileId: String) async throws -> FileWriteResult? {
    guard editorWriteQueues[fileId]?.halt == .conflict, let file = editorFiles[fileId]?.file
    else { return nil }
    editorWriteQueues[fileId]?.chooseDraft(over: file)
    releaseEditorWrites(fileId)
    try await settleEditorWritesFully(fileId)
    guard let page = try await readHeldEditorPage(fileId) else { return nil }
    acceptEditorRead(page, requested: EditorViewportPaging.pageLines)
    // An edit the engine had taken before the connection ended is answered from its receipt,
    // which chooses nothing: the caller chooses then.
    return page.file.conflicted ? nil : FileWriteResult(file: page.file, changedLines: [])
  }

  /// The draft beside the disk's version, with what was typed and is still held here.
  public func previewEditorDraft(_ fileId: String) async throws -> FileReadResult {
    let draft = try await previewEditorFile(fileId: fileId, source: .draft)
    return (editorWriteQueues[fileId]?.unacknowledgedEdits ?? [])
      .reduce(draft) { $0.applying($1) }
  }

  /// The page a read leaves in the replica: the engine's text with the edits it does not have
  /// yet. Nil when those edits were typed on another text, or on lines the read has not, whose
  /// page then stays.
  func pageKeepingEdits(_ read: FileReadResult) -> FileReadResult? {
    let fileId = read.file.fileId
    guard editorWriteQueues[fileId] != nil else { return read }
    editorWriteQueues[fileId]?.drop(upTo: read.file.revision)
    guard let queue = editorWriteQueues[fileId], !queue.batches.isEmpty else {
      editorWriteQueues[fileId] = nil
      return read
    }
    guard queue.continues(from: read.file.revision), let page = queue.shown(in: read) else {
      return nil
    }
    editorWriteQueues[fileId]?.shown = queue.batches.count
    return page
  }

  /// The connection ended: what was typed waits for the next one.
  func holdEditorWrites() {
    for (fileId, queue) in editorWriteQueues {
      halt(fileId, queue.halt ?? .unanswered)
    }
  }

  /// The connection is up, after its snapshot: sends what waited for it, and reads again the
  /// pages that are not of the revision the engine has.
  func resumeEditorWrites() {
    for (fileId, view) in editorFiles {
      releaseEditorWrites(fileId)
      if !hasUnacknowledgedEdits(fileId), let page = view.viewport,
        page.file.revision != view.file.revision
      {
        scheduleEditorReload(fileId)
      }
    }
  }

  /// Sends what waited for a connection or for a choice that is made; a conflict that is still
  /// there holds it again.
  func releaseEditorWrites(_ fileId: String) {
    guard let halt = editorWriteQueues[fileId]?.halt, halt != .refused else { return }
    editorWriteQueues[fileId]?.halt = nil
    startEditorWriteTask(fileId)
  }

  /// A file whose pane is gone takes no edits: the person is told of those it never got, unless
  /// they were asked before the close.
  func dropEditorWrites(_ fileId: String, path: String?) {
    let lost = hasUnacknowledgedEdits(fileId) && editorWriteQueues[fileId]?.closeConfirmed != true
    editorWriteQueues[fileId] = nil
    if lost { problem = "\(ClientPolicy.editorEditsLostWithPane) \(path ?? fileId)" }
  }

  /// Sends what was typed before its pane closes. Without the engine the pane stays, because the
  /// edits are only here; what the engine refuses, or a conflict holds, goes only when `question`,
  /// the one the person answered, said that this file loses them. The error says why it stays and
  /// what ends that.
  func settleEditorWritesBeforeClosing(
    _ fileId: String, answered question: CloseConfirmation?
  ) async throws {
    if closingLosesEdits(fileId), question?.losingEditsIn.contains(fileId) == true {
      editorWriteQueues[fileId]?.closeConfirmed = true
      return
    }
    await settleEditorWrites(fileId)
    guard hasUnacknowledgedEdits(fileId), let file = editorFiles[fileId]?.file else { return }
    let why = connected ? ClientPolicy.editorEditsCloseHeld : ClientPolicy.editorEditsCloseOffline
    throw ClientFailure.editorCommand("\(WorkspaceFolderPolicy.name(of: file.path)): \(why)")
  }

  /// The close the person answered for did not happen: the next one asks again.
  func forgetCloseAnswer(_ question: CloseConfirmation?) {
    for fileId in question?.losingEditsIn ?? [] {
      editorWriteQueues[fileId]?.closeConfirmed = false
    }
  }

  /// Whether closing the file's pane loses what was typed, so the person is asked.
  func closingLosesEdits(_ fileId: String) -> Bool {
    editorWriteQueues[fileId]?.needsWordToClose == true
  }

  /// Says a failure of something the person did in the editor. A lost connection is not said
  /// here: the pane shows it for as long as it lasts.
  public func reportEditorFailure(_ error: any Error, fileId: String) {
    settleUnrequested(error, kind: "editor", key: fileId)
  }
}
