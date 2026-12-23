import Foundation
import SoyehtProtocol

/// Why the conversation of a terminal pane does not type into the pane (contract 28, section 5). A
/// message ends in Enter, which a dialog of the harness takes as the choice it shows, so the engine
/// types it (`pane.view.say`) and the conversation asks only when it can know that no dialog is
/// there; the terminal face always types.
public enum RenderedInputBlock: Equatable, Sendable {
  case disconnected
  /// The pane's process ended.
  case ended
  /// The harness waits on a question.
  case question
  /// The view does not follow a live session: before its first record a harness may be asking to
  /// trust a folder or to sign in, and a view that cannot be read says nothing of a dialog.
  case notLive
  /// Something the engine told of the view is still being read; it may be a question.
  case reading
  /// The harness's dialogs are not reported, or it is not what runs in the pane now.
  case unreportedHarness
  /// Longer than one piece of terminal input: a failure part way would leave the paste open.
  case tooLong
  /// The computer's engine has no `pane.view.say`: this view types no message to it.
  case olderEngine
  /// The harness was not seen at its prompt since it started, or since the engine did.
  case notStarted
}

/// The message a person sent from a pane's conversation, while it is not in the pane.
public struct RenderedMessage: Equatable, Sendable {
  public let text: String
  public let state: RenderedDelivery
}

public enum RenderedDelivery: Equatable, Sendable {
  case sending
  /// The harness was busy: the message goes when a page says it waits at its prompt.
  case waiting
  case refused(RenderedRefusal)

  /// What the answer of `pane.view.say` leaves of a message: `nil` when it is in the pane.
  init?(_ result: PaneViewSayResult) {
    if result.complete { return nil }
    let nothing = result.acceptedBytes == 0 && result.refused == nil
    self = .refused(nothing ? .notTyped : .noEnter)
  }

  /// What a `pane.view.say` that failed leaves of a message (the table of section 5).
  init(failure: Error) {
    guard case ClientFailure.remote(let kind, _, _) = failure else {
      self = .refused(.unknown)
      return
    }
    switch ErrorKind(rawValue: kind) ?? .unknown(kind) {
    case .harness_busy: self = .waiting
    case .terminal_only: self = .refused(.terminalOnly)
    case .pane_busy: self = .refused(.unread)
    case .stale_reference: self = .refused(.stale)
    case .invalid_params: self = .refused(.invalid)
    default: self = .refused(.unknown)
    }
  }
}

public enum RenderedRefusal: Equatable, Sendable {
  /// The engine types nothing into the pane now: its screen shows no prompt it knows, say.
  case terminalOnly
  /// The engine could not read the pane's screen.
  case unread
  /// The view moved under the message.
  case stale
  /// Nothing of it can be typed.
  case invalid
  /// Nothing reached the terminal.
  case notTyped
  /// Typed with no Enter: the text may be in the terminal's input line.
  case noEnter
  /// It may or may not have arrived: it is never sent again by itself.
  case unknown
}

/// What the composer of a pane's conversation offers.
public struct RenderedComposerState: Equatable, Sendable {
  /// The action is stop: a turn runs and nothing is typed.
  public let stops: Bool
  public let enabled: Bool
  /// Why nothing can be typed, to say beside the composer.
  public let notice: RenderedInputBlock?

  /// `keys` blocks the stop key (`EngineClient.renderedInputBlock`) and `message` the draft
  /// (`renderedMessageBlock`). A view that is being read says nothing and keeps the button, or it
  /// would blink at every change of a running turn; a tap then is refused and the screen says why.
  public init(
    keys: RenderedInputBlock?, message: RenderedInputBlock?, sending: Bool, draftIsEmpty: Bool,
    turnRunning: Bool
  ) {
    let stoppable = keys == nil || keys == .reading
    let open = message == nil || message == .reading
    stops = stoppable && draftIsEmpty && turnRunning
    enabled = stops || (open && !draftIsEmpty && !sending)
    notice = message == .reading ? nil : message
  }
}

enum RenderedInputPolicy {
  /// What blocks typing whatever the message is; `current` is `RenderedViewReplica.isCurrent`.
  static func block(connected: Bool, pane: Pane?, view: RenderedView, current: Bool)
    -> RenderedInputBlock?
  {
    if !connected { return .disconnected }
    guard let pane, pane.state != .dead else { return .ended }
    if view.waitingQuestion != nil { return .question }
    guard view.status == .live, !view.readFailed else { return .notLive }
    guard let harness = view.harness, ClientPolicy.renderedDialogHarnesses.contains(harness),
      pane.terminalHarness?.id == harness
    else { return .unreportedHarness }
    return current ? nil : .reading
  }
}

/// The bytes a message is typed as (contract 28, section 5): the engine types them, and the client
/// counts them.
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

  static func isTooLong(_ text: String) -> Bool {
    (message(text)?.count ?? 0) > ClientPolicy.terminalInputChunkBytes
  }
}
