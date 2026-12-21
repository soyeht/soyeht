import Foundation
import Observation

/// What a terminal pane shows on a paired device (contract 28, section 1): the conversation, the raw
/// terminal one tap away, or neither yet.
public enum PaneFace: Equatable, Sendable {
  case loading
  case conversation
  case terminal
}

public enum PaneFacePolicy {
  /// Whether there is a conversation to show: the engine knows the pane's session, or it held items
  /// of one that can no longer be read.
  public static func offersConversation(status: RenderedViewStatus, hasItems: Bool) -> Bool {
    switch status {
    case .live, .pending: true
    case .unreadable: hasItems
    case .loading, .unbound, .unknown, .unavailable: false
    }
  }

  /// The conversation is what a pane with one shows, unless the person chose its terminal. A pane
  /// with none (a plain shell, a harness the engine cannot render yet) shows the terminal. Until the
  /// first answer a pane that runs a harness waits, so a terminal is not sized and then swapped out.
  public static func face(
    status: RenderedViewStatus, hasItems: Bool, prefersTerminal: Bool, runsHarness: Bool
  ) -> PaneFace {
    if prefersTerminal { return .terminal }
    if offersConversation(status: status, hasItems: hasItems) { return .conversation }
    return status == .loading && runsHarness ? .loading : .terminal
  }
}

/// The panes whose terminal the person chose over the conversation, kept on this device.
@MainActor @Observable
public final class PaneFaceStore {
  public static let shared = PaneFaceStore()

  private var chosen: [String: Bool] = [:]
  @ObservationIgnored private let preferences: any ClientPreferenceStore

  public convenience init() { self.init(preferences: UserDefaultsClientPreferenceStore()) }

  public init(preferences: any ClientPreferenceStore) {
    self.preferences = preferences
  }

  public func prefersTerminal(_ paneId: String) -> Bool {
    chosen[paneId] ?? preferences.bool(forKey: Self.key(paneId))
  }

  public func setPrefersTerminal(_ prefers: Bool, for paneId: String) {
    chosen[paneId] = prefers
    preferences.set(prefers, forKey: Self.key(paneId))
  }

  private static func key(_ paneId: String) -> String { "soyeht.paneFace.terminal.\(paneId)" }
}
