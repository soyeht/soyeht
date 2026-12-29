import Foundation
import SoyehtProtocol

/// What the strip at the top of a terminal pane shows for messages from other agents
/// (contract 29, R25).
public struct TerminalMessageStrip: Equatable, Sendable {
  public let paneId: String
  public let messageId: String
  public let sourcePaneId: String
  public let senderName: String
  public let headline: String
  public let moreText: String?
  public let reasonText: String
  public let needsYou: Bool
  public let canPaste: Bool
  public let canDismiss: Bool
  public let dismissAllTitle: String?
  public let busy: Bool
  public let failure: String?
}

struct TerminalMessageCallState: Equatable, Sendable {
  let id: UUID
  /// The message the strip showed when the call began: its failure is about that one.
  let messageId: String?
  var busy = false
  var failure: String?
}

public enum TerminalMessagesPolicy {
  /// Whether a message state is final and leaves the pane's list.
  public static func isEnded(_ state: TerminalMessageState) -> Bool {
    switch state {
    case .delivered, .unconfirmed, .dismissed, .expired, .closed: true
    default: false
    }
  }

  /// Whether a message is held for the person to paste by hand.
  public static func isHeld(_ item: TerminalMessageItem) -> Bool {
    guard item.state == .queued else { return false }
    switch item.reason {
    case .by_hand, .unverified, .no_paste: return true
    default: return false
    }
  }

  /// Whether a message asks for the person's attention in the needs-you list and badge.
  public static func needsPerson(_ item: TerminalMessageItem) -> Bool {
    item.state == .needs_you || isHeld(item)
  }

  /// Whether a terminal pane has a message that makes it count in the needs-you list and badge.
  public static func needsPerson(_ pane: Pane) -> Bool {
    pane.mode == .terminal && (pane.terminalMessages ?? []).contains(where: needsPerson)
  }

  /// Summary line for the needs-you list when a terminal pane needs the person for a message.
  static func attentionLine(for pane: Pane) -> String? {
    guard pane.mode == .terminal,
      let item = shown(in: pane.terminalMessages ?? []),
      needsPerson(item)
    else { return nil }
    return headline(item)
  }

  /// The sender and the start of the message, on one line.
  private static func headline(_ item: TerminalMessageItem) -> String {
    let words = item.preview.split(whereSeparator: \.isNewline).joined(separator: " ")
    return "\(item.source.name): \(words)"
  }

  private static func isShownInStrip(_ item: TerminalMessageItem) -> Bool {
    item.state != .typing && item.state != .typed
  }

  /// The one message the strip shows: first `needs_you`, else first held, else first shown.
  public static func shown(in messages: [TerminalMessageItem]) -> TerminalMessageItem? {
    let visible = messages.filter(isShownInStrip)
    return visible.first { $0.state == .needs_you }
      ?? visible.first(where: isHeld)
      ?? visible.first
  }

  public static func canPaste(_ item: TerminalMessageItem) -> Bool {
    item.state == .queued && item.reason != .not_running
  }

  public static func canDismiss(_ item: TerminalMessageItem) -> Bool {
    switch item.state {
    case .queued, .pasted, .needs_you: true
    default: false
    }
  }

  /// The smaller line below the preview explaining why the message is there.
  public static func reasonText(for item: TerminalMessageItem) -> String {
    switch item.state {
    case .queued:
      switch item.reason {
      case .busy, .turn_end: "Waits for the turn to end"
      case .draft: "Waits: the input line holds a draft"
      case .question: "Waits for your answer to the question"
      case .starting: "Waits for the program to start"
      case .behind: "Waits behind another message"
      case .not_running: "Waits for the program to run again"
      case .by_hand, .unverified, .no_paste:
        "Soyeht cannot type it here. Paste it, then press Enter."
      default: "Waits"
      }
    case .pasted: "Pasted. Press Enter in the terminal to send it."
    case .needs_you: "It may still be in the input line. Check it there."
    default: "Waits"
    }
  }

  /// Applies a `pane.message` item to the pane's list, keeping open items before `pasted` ones.
  public static func applying(
    _ message: TerminalMessageItem, to current: [TerminalMessageItem]
  ) -> [TerminalMessageItem] {
    if isEnded(message.state) {
      return current.filter { $0.messageId != message.messageId }
    }
    var next = current
    if let index = next.firstIndex(where: { $0.messageId == message.messageId }) {
      next[index] = message
    } else {
      next.append(message)
    }
    return next.filter { $0.state != .pasted } + next.filter { $0.state == .pasted }
  }

  public static func strip(
    for pane: Pane, busy: Bool = false, failure: String? = nil
  ) -> TerminalMessageStrip? {
    guard pane.mode == .terminal,
      let messages = pane.terminalMessages?.filter(isShownInStrip),
      let item = shown(in: messages)
    else { return nil }
    let extra = messages.count - 1
    let dismissableFromSender = messages.count {
      $0.source.paneId == item.source.paneId && canDismiss($0)
    }
    return TerminalMessageStrip(
      paneId: pane.paneId,
      messageId: item.messageId,
      sourcePaneId: item.source.paneId,
      senderName: item.source.name,
      headline: headline(item),
      moreText: extra > 0 ? "+\(extra) more" : nil,
      reasonText: reasonText(for: item),
      needsYou: item.state == .needs_you,
      canPaste: canPaste(item),
      canDismiss: canDismiss(item),
      dismissAllTitle: dismissableFromSender > 1
        ? "Dismiss all from \(item.source.name)" : nil,
      busy: busy,
      failure: failure)
  }
}
