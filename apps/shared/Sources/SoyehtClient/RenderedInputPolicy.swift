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
  /// The engine types no message into this program: its dialogs are not all told to it, or the
  /// computer types none.
  case notTypable

  /// What the client says beside the field.
  public var sentence: String {
    switch self {
    case .disconnected: ClientPolicy.renderedBlockDisconnected
    case .ended: ClientPolicy.renderedBlockEnded
    case .question: ClientPolicy.renderedBlockQuestion
    case .notLive: ClientPolicy.renderedBlockNotLive
    case .reading: ClientPolicy.renderedBlockReading
    case .unreportedHarness: ClientPolicy.renderedBlockUnreportedHarness
    case .tooLong: ClientPolicy.renderedBlockTooLong
    case .olderEngine: ClientPolicy.renderedBlockOlderEngine
    case .notStarted: ClientPolicy.renderedBlockNotStarted
    case .notTypable: ClientPolicy.renderedBlockNotTypable
    }
  }

  /// The terminal face takes what this one refuses.
  public var terminalHelps: Bool {
    switch self {
    case .disconnected, .ended, .reading: false
    case .question, .notLive, .unreportedHarness, .tooLong, .olderEngine, .notStarted,
      .notTypable:
      true
    }
  }
}

/// The message a person sent from a pane's conversation, while it is not in the pane.
public struct RenderedMessage: Equatable, Sendable {
  public let text: String
  public internal(set) var state: RenderedDelivery
  /// The `epoch` of the view it was sent against.
  let epoch: String?
  /// False once that view closed, started again or lost the connection while the message was on
  /// its way: it may not wait then.
  var mayWait = true
  /// Where the view ended when this was typed: only a message of the person that stands after it
  /// can be this one. `nil` when that cannot be told.
  var after: RenderedEnd?
}

/// The end of a view: its newest item, or a record that holds nothing yet.
enum RenderedEnd: Equatable {
  case empty
  case item(String)
}

public enum RenderedDelivery: Equatable, Sendable {
  case sending
  /// The harness was busy: the message goes when a page says it waits at its prompt.
  case waiting
  case refused(RenderedRefusal)

  /// What the answer of `pane.view.say` leaves of a message: `nil` when it is in the pane.
  init?(_ result: PaneViewSayResult) {
    if result.complete { return nil }
    // `refused` says the message was pasted and its Enter withheld; with none, the terminal
    // stopped taking input part way, or took none of it.
    if result.refused != nil {
      self = .refused(.noEnter)
    } else {
      self = .refused(result.acceptedBytes == 0 ? .notTyped : .partial)
    }
  }

  /// Whether the text may be with the program although the send did not say so: in its input
  /// line, where the person can submit it, or already taken.
  var mayHaveArrived: Bool {
    switch self {
    case .sending, .waiting: false
    case .refused(.noEnter), .refused(.partial), .refused(.inputLeft), .refused(.unknown): true
    case .refused(.terminalOnly), .refused(.unread), .refused(.stale), .refused(.invalid),
      .refused(.notTyped), .refused(.givenUp):
      false
    }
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
    case .input_left: self = .refused(.inputLeft)
    case .stale_reference: self = .refused(.stale)
    case .invalid_params: self = .refused(.invalid)
    default: self = .refused(.unknown)
    }
  }

  /// What the client says beside the field.
  public var sentence: String {
    switch self {
    case .sending: ClientPolicy.renderedSending
    case .waiting: ClientPolicy.renderedWaiting
    case .refused(.terminalOnly): ClientPolicy.renderedTerminalOnly
    case .refused(.unread): ClientPolicy.renderedNotRead
    case .refused(.stale): ClientPolicy.renderedViewChanged
    case .refused(.invalid): ClientPolicy.renderedInvalid
    case .refused(.notTyped): ClientPolicy.renderedNotTyped
    case .refused(.partial): ClientPolicy.terminalNotTakingInput
    case .refused(.noEnter): ClientPolicy.renderedNoEnter
    case .refused(.inputLeft): ClientPolicy.renderedInputLeft
    case .refused(.givenUp): ClientPolicy.renderedGivenUp
    case .refused(.unknown): ClientPolicy.renderedUnknown
    }
  }

  /// The person goes on in the terminal face.
  public var terminalHelps: Bool {
    switch self {
    case .sending, .waiting: false
    case .refused(.unread), .refused(.stale), .refused(.notTyped), .refused(.givenUp): false
    case .refused(.terminalOnly), .refused(.invalid), .refused(.partial), .refused(.noEnter),
      .refused(.inputLeft), .refused(.unknown):
      true
    }
  }
}

public enum RenderedRefusal: Equatable, Sendable {
  /// The engine types nothing into the pane now: its screen shows no prompt it knows, say.
  case terminalOnly
  /// The engine could not take the message just then: it did not read the pane's screen, or the
  /// pane is recovering or moving.
  case unread
  /// The view moved under the message.
  case stale
  /// Nothing of it can be typed.
  case invalid
  /// Nothing reached the terminal.
  case notTyped
  /// Pasted with its Enter withheld: the text may be in the program's input line.
  case noEnter
  /// A message pasted before may still be in the program's input line, so nothing was typed.
  case inputLeft
  /// The terminal stopped taking input part way: what came after that point was not sent.
  case partial
  /// It waited, and the wait ended with nothing sent for a reason other than the person's.
  case givenUp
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
  /// Whether a send action (including a hardware send key) can submit the draft now.
  var sends: Bool { !stops && enabled }

  /// `keys` blocks the stop key (`EngineClient.renderedInputBlock`) and `message` the draft
  /// (`renderedMessageBlock`). A view that is being read says nothing and keeps the button, or it
  /// would blink at every change of a running turn; a tap then is refused and the screen says why.
  public init(
    keys: RenderedInputBlock?, message: RenderedInputBlock?, sending: Bool, waiting: Bool,
    draftIsEmpty: Bool, turnRunning: Bool
  ) {
    let stoppable = keys == nil || keys == .reading
    let open = message == nil || message == .reading
    // A message that waits is still in the field, and the turn it waits for can be stopped.
    stops = stoppable && turnRunning && (draftIsEmpty || waiting)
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
  /// `nil` for a message of nothing but blanks.
  static func message(_ text: String) -> Data? {
    self.text(text).map {
      Data(
        (ClientPolicy.renderedInputPasteStart + $0 + ClientPolicy.renderedInputPasteEnd
          + ClientPolicy.renderedInputSubmit).utf8)
    }
  }

  /// What `text` is typed as between the paste's marks; `nil` for nothing but blanks. The control
  /// characters a person cannot see are left out, so no text ends the paste early or types a key
  /// of its own; line breaks and tabs stay.
  static func text(_ text: String) -> String? {
    let lines = text.replacingOccurrences(of: "\r\n", with: "\n")
      .replacingOccurrences(of: "\r", with: "\n")
    var clean = String.UnicodeScalarView()
    clean.append(
      contentsOf: lines.unicodeScalars.filter {
        $0.properties.generalCategory != .control || $0 == "\n" || $0 == "\t"
      })
    let message = String(clean).trimmingCharacters(in: .whitespacesAndNewlines)
    return message.isEmpty ? nil : message
  }

  static func isTooLong(_ text: String) -> Bool {
    (message(text)?.count ?? 0) > ClientPolicy.terminalInputChunkBytes
  }
}
