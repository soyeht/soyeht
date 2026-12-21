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
    startRenderedViewReading(paneId)
  }

  /// The view of `paneId` stopped showing it. The last one to go ends the reading: the engine
  /// stops following the record by itself, and the client holds nothing of the view.
  public func hideRenderedView(_ paneId: String, owner: AnyObject) {
    _ = renderedViews.detach(owner, paneId: paneId)
  }

  /// Types a message into the pane as a harness reads it (contract 28, section 5): a bracketed
  /// paste and Enter, on the terminal's own input path. False, with nothing typed, for an empty
  /// message, a pane that has ended or one whose harness waits on a question: its dialog would take
  /// the keys of the message as its answer.
  @discardableResult
  public func sendRenderedMessage(_ text: String, to paneId: String) -> Bool {
    guard pane(paneId)?.state != .dead, renderedViews.view(of: paneId).waitingQuestion == nil,
      let bytes = RenderedInput.message(text)
    else { return false }
    return type(bytes, into: paneId)
  }

  /// The harness's own interrupt.
  public func interruptRenderedTurn(_ paneId: String) {
    type(Data(ClientPolicy.renderedInputInterrupt.utf8), into: paneId)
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
      case .done, .dropped: return
      }
    }
  }
}

/// The bytes a message is typed as (contract 28, section 5).
enum RenderedInput {
  /// `nil` for a message of nothing but blanks. The control characters a person cannot see are
  /// left out, so no text ends the paste early or types a key of its own; line breaks and tabs stay.
  static func message(_ text: String) -> Data? {
    let lines = text.replacingOccurrences(of: "\r\n", with: "\n")
      .replacingOccurrences(of: "\r", with: "\n")
    var clean = String.UnicodeScalarView()
    clean.append(
      contentsOf: lines.unicodeScalars.filter {
        $0.properties.generalCategory != .control || $0 == "\n" || $0 == "\t"
      })
    let message = String(clean).trimmingCharacters(in: .whitespacesAndNewlines)
    guard !message.isEmpty else { return nil }
    return Data(
      (ClientPolicy.renderedInputPasteStart + message + ClientPolicy.renderedInputPasteEnd
        + ClientPolicy.renderedInputSubmit).utf8)
  }
}
