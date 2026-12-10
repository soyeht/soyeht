import Foundation
import SoyehtProtocol

/// Slows the text of a growing reply down to one message each `watchReplyIntervalMs`: the
/// first text of a reply and its end go at once, and what comes between is sent when the
/// interval is over, as the latest text. Time is a parameter.
public struct WatchReplyCoalescer: Sendable {
  public struct Item: Equatable, Sendable {
    public let id: String
    public let text: String
    public let final: Bool

    public init(id: String, text: String, final: Bool) {
      self.id = id
      self.text = text
      self.final = final
    }
  }

  private var sentId: String?
  private var sentAtMs: Int64 = 0
  private var held: Item?
  private let intervalMs: Int64

  public init(intervalMs: Int = ClientPolicy.watchReplyIntervalMs) {
    self.intervalMs = Int64(intervalMs)
  }

  /// The item to send now, or nil when it waits for its time.
  public mutating func offer(_ item: Item, atMs: Int64) -> Item? {
    if item.final || item.id != sentId || atMs - sentAtMs >= intervalMs {
      held = nil
      sentId = item.id
      sentAtMs = atMs
      return item
    }
    held = item
    return nil
  }

  /// When the held item is due, or nil when none is held.
  public var dueAtMs: Int64? { held == nil ? nil : sentAtMs + intervalMs }

  /// The held item, when its time has come.
  public mutating func due(atMs: Int64) -> Item? {
    guard let item = held, atMs - sentAtMs >= intervalMs else { return nil }
    held = nil
    sentAtMs = atMs
    return item
  }
}
