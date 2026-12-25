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
  /// The pane says `EngineClient.editorPauseText`, which knows what a full pane waits for.
  let text: String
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

  /// Which text the page has: a view that shows another one draws the page again. Text the person
  /// gave up leaves a page of the revision the view shows already, so the discards count too.
  public var pageIdentity: String {
    "\(file.fileId):\(viewport?.file.revision ?? ""):\(textDiscards)"
  }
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
    noteEditorCommand(fileId, nil)
    invalidateEditorRefresh(fileId)
    let (base, disk) = (view.textRevision ?? view.file.revision, view.file.diskRevision)
    let queue = EditorWriteQueue(base: base, seenDiskRevision: disk, page: view.viewport)
    editorWriteQueues[fileId, default: queue].append(edits, base: base, seenDiskRevision: disk)
    if !connected { editorWriteQueues[fileId]?.waitedForConnection = true }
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
    if isWriting(file), let text = editorFiles[fileId].flatMap(editorPauseText) {
      tell(ClientFailure.editorCommand(text))
    }
  }

  /// Why typing is paused, and what ends it; nil while it is not. As much waiting as the client
  /// keeps is no refusal, and what it waits for is the connection, the engine or the person.
  public func editorPauseText(_ view: EditorFileView) -> String? {
    guard view.refusal == .full else { return view.refusal?.text }
    let waitsForChoice = editorWriteQueues[view.file.fileId]?.meetsUnseenConflict(view.file) == true
    if waitsForChoice, !isWriting(view.file) { return ClientPolicy.editorEditsFullConflict }
    return connected ? ClientPolicy.editorEditsFullSending : ClientPolicy.editorEditsFull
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
    sendAgainWhatWasUnanswered(fileId)
    await settleEditorWrites(fileId)
    guard hasUnacknowledgedEdits(fileId) else { return }
    guard connected else { throw ClientFailure.disconnected }
    throw ClientFailure.editorCommand(ClientPolicy.editorEditsHeld)
  }

  /// A command that changes text through the engine is asked for only while the engine answers
  /// (contract 09, item 14a): a frozen one keeps what it is sent, and does it when nobody expects
  /// it any more.
  func requireEngineAnswer() async throws {
    guard connected, await engineAnswers(within: ReconnectBackoff.liveProbe.deadline) else {
      throw ClientFailure.disconnected
    }
  }

  /// The person asks for a command on the text of `fileId`: it goes on once the engine answered
  /// and has every edit. When it does not go on for want of the engine, the pane says so.
  func takeEditorCommand(_ fileId: String) async throws {
    noteEditorCommand(fileId, nil)
    do {
      try await requireEngineAnswer()
      try await settleEditorWritesFully(fileId)
    } catch ClientFailure.disconnected {
      noteEditorCommand(fileId, ClientPolicy.editorCommandNotDone)
      throw ClientFailure.disconnected
    }
  }

  /// Sends such a command once: tried again on the next connection it would change the text long
  /// after the person asked for it.
  func sendEditorCommand<T: Encodable>(
    _ method: RequestMethod, _ params: T, of fileId: String? = nil,
    attachments: [WebHostAttachment] = []
  ) async throws -> JsonValue {
    do {
      return try await request(method, .encoded(params), attachments: attachments)
    } catch let failure as ClientFailure where failure.canRetry {
      if let fileId { noteEditorCommand(fileId, ClientPolicy.editorCommandUnanswered) }
      throw failure
    }
  }

  func noteEditorCommand(_ fileId: String, _ notice: String?) {
    guard editorFiles[fileId]?.commandNotice != notice else { return }
    updateEditor(fileId) { $0.commandNotice = notice }
  }

  /// The person asks for something that needs the edits in the file: on a connection that is up,
  /// what got no answer is sent once more for it.
  func sendAgainWhatWasUnanswered(_ fileId: String) {
    if connected, editorWriteQueues[fileId]?.halt == .unanswered { releaseEditorWrites(fileId) }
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
        if let refusal = EditorEditRefusal(error) {
          if await placeRefusedEdits(fileId, error) { continue }
          guard editorWriteQueues[fileId]?.next?.key == batch.key else { return }
          guard connected else { return halt(fileId, .unanswered) }
          return refuse(fileId, refusal, error)
        }
        guard connected else { return halt(fileId, .unanswered) }
        // A connection that came back since the request was made takes it at once.
        guard connectionRevision == connection else { continue }
        guard case ClientFailure.requestLineFull = error else {
          // No answer in time: whoever waits for the edits is not held for another one. A failure
          // of any other kind is told once, and the next keystroke or connection tries again; a
          // pane that is full takes no keystroke until the last edit is taken, so there it goes
          // on by itself too.
          halt(fileId, .unanswered)
          let passes = (error as? ClientFailure)?.canRetry == true
          if !passes, editorWriteQueues[fileId]?.failureTold == false {
            editorWriteQueues[fileId]?.failureTold = true
            tell(error)
          }
          if passes || editorFiles[fileId]?.refusal == .full {
            retryEditorWrites(fileId, afterNoAnswer: passes)
          }
          return
        }
        do { try await Task.sleep(for: Self.editorRetryWait) } catch { return }
      }
    }
    scheduleEditorReload(fileId)
  }

  /// Puts the edits the engine refused on the text another writer made of the one they were typed
  /// on, and shows it with them. False when they stay refused: `error` is another reason, or their
  /// place there is not sure.
  private func placeRefusedEdits(_ fileId: String, _ error: any Error) async -> Bool {
    guard case ClientFailure.remote(ErrorKind.stale_version.rawValue, _, _) = error,
      let refused = editorWriteQueues[fileId], refused.mayBePlaced
    else { return false }
    let read: FileReadResult
    do {
      guard let page = try await readHeldEditorPage(fileId) else { return false }
      read = page
    } catch {
      // The refusal is what the person is told, and it holds the edits.
      return false
    }
    // More can have been typed meanwhile, on the same old text.
    guard let queue = editorWriteQueues[fileId], queue.next?.key == refused.next?.key,
      queue.mayBePlaced, !read.file.conflicted, let placed = queue.placed(on: read)
    else { return false }
    editorWriteQueues[fileId] = placed.queue
    acceptEditorRead(read, requested: EditorViewportPaging.pageLines)
    updateEditor(fileId) {
      let move = EditorLineMove(page: $0.pageRead, from: placed.from, by: placed.by)
      $0.lineMove = move
      editorPlaces.move($0.file, by: move)
      if let target = editorNavigationTarget?.following(move, in: $0.file) {
        editorNavigationTarget = target
      }
    }
    return true
  }

  private static let editorRetryWait = Duration.milliseconds(ClientPolicy.editorSaveRetryMs)

  private func retryEditorWrites(_ fileId: String, afterNoAnswer: Bool) {
    guard let wait = editorWriteQueues[fileId]?.takeRetry(afterNoAnswer: afterNoAnswer) else {
      return
    }
    Task { [weak self] in
      do { try await Task.sleep(for: wait) } catch { return }
      self?.editorWriteQueues[fileId]?.retryWaits = false
      self?.sendAgainWhatWasUnanswered(fileId)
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
    guard editorWriteQueues[fileId]?.halt == .refused else { return }
    guard let page = try await readHeldEditorPage(fileId) else {
      throw ClientFailure.editorCommand(ClientPolicy.editorDiscardFailed)
    }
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
  /// discards keeps the text. A discard that could not be made is said, also without a connection:
  /// the person asked for it, and the text they gave up is still there.
  public func answerDiscardQuestion(in fileId: String, discards: Bool) {
    guard editorFiles[fileId]?.asksToDiscard == true else { return }
    updateEditor(fileId) { $0.asksToDiscard = false }
    guard discards else { return }
    Task {
      do { try await discardRefusedEditorEdits(fileId) } catch {
        let passes = (error as? ClientFailure)?.isTransient == true
        tell(passes ? ClientFailure.editorCommand(ClientPolicy.editorDiscardFailed) : error)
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
    editorWriteQueues[fileId]?.page = read
    return page
  }

  /// The connection ended: what was typed waits for the next one.
  func holdEditorWrites() {
    for (fileId, queue) in editorWriteQueues {
      halt(fileId, queue.halt ?? .unanswered)
      editorWriteQueues[fileId]?.closeStopped = false
      if queue.hasUnacknowledged { editorWriteQueues[fileId]?.waitedForConnection = true }
    }
  }

  /// The connection is up, after its snapshot: sends what waited for it, and reads again the
  /// pages that are not of the revision the engine has.
  func resumeEditorWrites() {
    for (fileId, view) in editorFiles {
      noteEditorCommand(fileId, nil)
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
  /// edits are only here; what the engine refuses, a conflict holds, or a close already sent with
  /// no answer goes only when `question`, the one the person answered, said that this file loses
  /// them. The error says why it stays and what ends that.
  func settleEditorWritesBeforeClosing(
    _ fileId: String, answered question: CloseConfirmation?
  ) async throws {
    if closingLosesEdits(fileId), question?.losingEditsIn.contains(fileId) == true {
      editorWriteQueues[fileId]?.closeConfirmed = true
      return
    }
    sendAgainWhatWasUnanswered(fileId)
    await settleEditorWrites(fileId)
    guard hasUnacknowledgedEdits(fileId), let view = editorFiles[fileId] else { return }
    let why =
      if !connected {
        ClientPolicy.editorEditsCloseOffline
      } else if editorWriteQueues[fileId]?.halt == .conflict {
        ClientPolicy.editorEditsCloseConflict
      } else if view.refusal?.offersDiscard == true {
        ClientPolicy.editorEditsCloseHeld
      } else {
        ClientPolicy.editorEditsCloseAgain
      }
    if connected, editorWriteQueues[fileId]?.halt == .unanswered {
      editorWriteQueues[fileId]?.closeStopped = true
    }
    throw ClientFailure.editorCommand("\(WorkspaceFolderPolicy.name(of: view.file.path)): \(why)")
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
