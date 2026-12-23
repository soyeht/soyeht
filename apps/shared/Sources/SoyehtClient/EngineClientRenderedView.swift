import Foundation
import SoyehtProtocol

/// The rendered view of a terminal pane on the wire (contract 28): `EngineClient` asks the engine
/// for the pages while a view shows the pane, and `RenderedViewReplica` keeps them.
extension EngineClient {
  /// How often a read that was told to start over may do so before it gives the view up for this
  /// round (the beat reads again): a view the engine starts anew at every read is not read in a
  /// loop.
  private static let renderedViewRestarts = 3

  /// A view shows the rendered view of the terminal pane `paneId`. The first view of a pane starts
  /// the reading; `owner` is the view (or its model), which `hideRenderedView` names again.
  public func showRenderedView(_ paneId: String, owner: AnyObject) {
    guard renderedViews.attach(owner, paneId: paneId) else { return }
    // What is said of a message goes with the next change of the field, made with no view up too.
    let draft = AgentPromptDrafts.shared.text(for: paneId)
    renderedDraftChanged(draft, in: paneId)
    startRenderedViewReading(paneId)
  }

  /// The view of `paneId` stopped showing it. The last one to go ends the reading: the engine
  /// stops following the record by itself, and the client holds nothing of the view.
  public func hideRenderedView(_ paneId: String, owner: AnyObject) {
    _ = renderedViews.detach(owner, paneId: paneId)
  }

  /// Why the conversation of `paneId` does not type the harness's keys into it now; `nil` when it
  /// does.
  public func renderedInputBlock(_ paneId: String) -> RenderedInputBlock? {
    RenderedInputPolicy.block(
      connected: connected, pane: pane(paneId), view: renderedViews.view(of: paneId),
      current: renderedViews.isCurrent(paneId))
  }

  /// Why the conversation of `paneId` does not send `message` now; `nil` when it does.
  public func renderedMessageBlock(_ paneId: String, message: String = "") -> RenderedInputBlock? {
    let keys = renderedInputBlock(paneId)
    if keys == .disconnected || keys == .ended { return keys }
    if !engineOffers(.view_say) { return .olderEngine }
    if let keys { return keys }
    let view = renderedViews.view(of: paneId)
    if !view.reportsQuestions { return .notTypable }
    if !view.started { return .notStarted }
    return RenderedInput.isTooLong(message) ? .tooLong : nil
  }

  /// Sends `text`, the message in the field of the conversation of `paneId`, with `pane.view.say`
  /// (contract 28, section 5): the engine types it, checked against the pane's screen. False, with
  /// nothing sent, for an empty message, while one is on its way and for whatever
  /// `renderedMessageBlock` names. What became of it is `renderedViews.message(of:)`; the field is
  /// emptied when it was typed.
  @discardableResult
  public func sendRenderedMessage(_ text: String, to paneId: String) -> Bool {
    guard renderedMessageBlock(paneId, message: text) == nil, RenderedInput.message(text) != nil,
      renderedViews.beginMessage(paneId, text: text)
    else { return false }
    Task { @MainActor in await sayRenderedMessage(text, to: paneId) }
    return true
  }

  /// The person changed the field of `paneId` to `draft`: a message that waits is not the one
  /// they see any more.
  public func renderedDraftChanged(_ draft: String, in paneId: String) {
    if renderedViews.message(of: paneId)?.text != draft { renderedViews.dropMessage(paneId) }
  }

  /// The person gave up the message that waits.
  public func dropRenderedMessage(_ paneId: String) {
    renderedViews.dropMessage(paneId)
  }

  private func sayRenderedMessage(_ text: String, to paneId: String) async {
    guard let cursor = renderedViews.readCursor(of: paneId) else {
      renderedViews.finishMessage(paneId, .refused(.stale))
      return
    }
    // One key for the message: a try after `pane_busy` or a lost connection types it once.
    let params = PaneViewSayParams(
      paneId: paneId, epoch: cursor.epoch, afterSeq: cursor.afterSeq, text: text,
      idempotencyKey: UUID().uuidString)
    var left: RenderedDelivery?
    for attempt in 1...ClientPolicy.capsRenderedSayTries {
      do {
        let answer = try await mutation(.paneViewSay, params).decoded(PaneViewSayResult.self)
        left = RenderedDelivery(answer)
      } catch ClientFailure.remote(let kind, _, _)
        where kind == ErrorKind.pane_busy.rawValue && attempt < ClientPolicy.capsRenderedSayTries
      {
        do {
          try await Task.sleep(for: .milliseconds(ClientPolicy.renderedSayRetryMs))
          continue
        } catch {
          left = .refused(.unread)
        }
      } catch {
        left = RenderedDelivery(failure: error)
        if left == .refused(.unknown) {
          ClientDiagnostics.reportOnce("rendered_say_failed", key: paneId, error: error)
        }
      }
      break
    }
    let unchanged = AgentPromptDrafts.shared.text(for: paneId) == text
    // A message the person wrote over does not wait: it was not typed, and the field says so.
    if left == .waiting, !unchanged { left = .refused(.notTyped) }
    let changedUnderWay = renderedViews.finishMessage(paneId, left)
    if left == nil, unchanged { AgentPromptDrafts.shared.set("", for: paneId) }
    // A refusal says the view is behind. A busy harness tells its change itself, and a read with
    // none told would send the message again at once.
    if left != .waiting || changedUnderWay { readRenderedView(paneId) }
  }

  /// A message the person submitted after all, in the terminal for one, does not stay in the
  /// field, where a tap would type it a second time.
  private func emptyArrivedMessage(_ paneId: String) {
    guard let text = renderedViews.takeArrivedMessage(paneId),
      AgentPromptDrafts.shared.text(for: paneId) == text
    else { return }
    AgentPromptDrafts.shared.set("", for: paneId)
  }

  /// Sends the message that waited, now that the view just read says the harness takes it.
  private func sendWaitingMessage(_ paneId: String) {
    guard let text = renderedViews.takeWaitingMessage(paneId) else { return }
    // Only what the person still sees in the field.
    let unchanged = AgentPromptDrafts.shared.text(for: paneId) == text
    guard unchanged, renderedMessageBlock(paneId, message: text) == nil else {
      // The person's own change of the field needs no word; anything else does.
      renderedViews.finishMessage(paneId, unchanged ? .refused(.givenUp) : nil)
      return
    }
    Task { @MainActor in await sayRenderedMessage(text, to: paneId) }
  }

  /// The harness's own interrupt.
  @discardableResult
  public func interruptRenderedTurn(_ paneId: String) -> Bool {
    guard renderedInputBlock(paneId) == nil else { return false }
    return type(Data(ClientPolicy.renderedInputInterrupt.utf8), into: paneId)
  }

  /// Answers the harness's question with the option the person chose (contract 28, section 7). The
  /// engine types the option's keys only while that question is the one it holds, so a question is
  /// answered once: a second tap, or an answer to a question that is over, types nothing.
  @discardableResult
  public func answerRenderedQuestion(_ paneId: String, itemId: String, optionId: String) -> Bool {
    guard connected, renderedViews.beginAnswer(paneId, itemId: itemId, optionId: optionId) else {
      return false
    }
    Task { @MainActor in
      var outcome = RenderedAnswer.answered
      do {
        _ = try await mutation(
          .paneViewAnswer,
          PaneViewAnswerParams(
            paneId: paneId, itemId: itemId, optionId: optionId,
            idempotencyKey: UUID().uuidString))
      } catch ClientFailure.remote(let kind, _, _)
        where kind == ErrorKind.stale_reference.rawValue
        || kind == ErrorKind.invalid_params.rawValue
      {
        outcome = .over
      } catch {
        outcome = .failed
        ClientDiagnostics.reportOnce("rendered_answer_failed", key: paneId, error: error)
      }
      renderedViews.finishAnswer(paneId, itemId: itemId, outcome)
      readRenderedView(paneId)
    }
    return true
  }

  func applyRenderedViewEvent(_ params: JsonValue) throws {
    let event = try params.decoded(PaneViewChangedEvent.self)
    if renderedViews.noteChange(event) { readRenderedView(event.paneId) }
  }

  /// After a connection is made: every view that is shown is read again, from its own cursor (an
  /// engine that started over says so with a new epoch).
  func resumeRenderedViews() {
    for paneId in renderedViews.shownPaneIds { startRenderedViewReading(paneId) }
  }

  private func startRenderedViewReading(_ paneId: String) {
    renderedViews.startBeat(paneId) { [weak self] in self?.readRenderedView(paneId) }
    readRenderedView(paneId)
  }

  /// Reads the view of `paneId` after what it holds. Reads of one pane do not pile up: one runs
  /// and one more waits for it (`ReadFlights`).
  private func readRenderedView(_ paneId: String) {
    guard connected, renderedViews.isShown(paneId) else { return }
    readFlights.run("\(RequestMethod.paneViewRead.rawValue):\(paneId)") { [self] in
      do {
        try await loadRenderedView(paneId)
      } catch is CancellationError {
      } catch {
        // The view says it could not be read; nothing nobody asked for becomes an alert, and the
        // beat asks again.
        if !absorbMissingPane(paneId, error) {
          if Self.isRefused(error) {
            renderedViews.noteRefused(paneId)
          } else {
            renderedViews.noteFailure(of: paneId)
          }
          ClientDiagnostics.reportOnce(
            "rendered_view_read_failed", key: paneId, error: error)
        }
      }
    }
  }

  /// The engine answers a pane that is not a terminal pane, or not a pane, with `invalid_params`.
  private static func isRefused(_ error: Error) -> Bool {
    guard case ClientFailure.remote(let kind, _, _) = error else { return false }
    return kind == ErrorKind.invalid_params.rawValue
  }

  /// Reads pages until the view holds what the engine did.
  private func loadRenderedView(_ paneId: String) async throws {
    var restarts = 0
    while let params = renderedViews.nextRead(of: paneId) {
      let page = try await request(.paneViewRead, .encoded(params)).decoded(PaneViewPage.self)
      guard page.paneId == paneId else { throw ClientFailure.invalidFrame }
      switch try renderedViews.apply(page, answering: params) {
      case .more: continue
      case .restart, .stale:
        restarts += 1
        if restarts > Self.renderedViewRestarts { return }
      case .done:
        emptyArrivedMessage(paneId)
        sendWaitingMessage(paneId)
        return
      case .dropped: return
      }
    }
  }
}
