import SwiftUI

/// What a sheet says when a call of its own did not succeed: the sentence, and why when there is a
/// second one to say.
public struct SheetNotice: Equatable, Sendable {
  public let message: String
  public let reason: String?

  public init(message: String, reason: String? = nil) {
    self.message = message
    self.reason = reason
  }

  /// Both, as the window's alert says it.
  var sentence: String { [message, reason].compactMap { $0 }.joined(separator: " ") }
}

/// The failure of a sheet that waits on the engine.
///
/// The window's alert is not shown while a sheet is attached, so a sheet says the failures of its
/// own calls itself, for as long as it is up. A call that fails after its sheet was closed is still
/// told: the window says it. The owner of the sheet calls `close` when the sheet goes.
@MainActor @Observable public final class SheetFailure {
  public private(set) var notice: SheetNotice?
  /// Counts the times the sheet was closed: a call belongs to the showing that asked for it.
  private var closings = 0
  /// The showing whose call is in flight, so closing and reopening does not inherit it.
  private var runningShowing: Int?

  /// True while a call started by this showing of the sheet is still waiting.
  public var isBusy: Bool { runningShowing == closings }

  public init() {}

  public func close() {
    closings += 1
    notice = nil
  }

  func show(_ notice: SheetNotice) { self.notice = notice }

  /// The sheet's own button closes it: what a call answers while the sheet animates out is said by
  /// the window, not to a sheet that is going.
  public func close(then dismiss: () -> Void) {
    close()
    dismiss()
  }

  /// Runs a call of the sheet. What it said before goes, and a failure is said by the sheet, or by
  /// the window of `client` when the sheet was closed meanwhile: in the engine's words, or under
  /// the sheet's own sentence, `headline`, when it has one.
  @discardableResult public func run(
    in client: EngineClient, saying headline: String? = nil,
    _ call: @escaping @MainActor () async throws -> Void
  ) -> Task<Void, Never> {
    run(in: client, saying: headline, call, ifStillOpen: { _ in })
  }

  /// Runs a call of the sheet, then `ifStillOpen` only if the sheet has not been closed meanwhile.
  @discardableResult public func run<T>(
    in client: EngineClient, saying headline: String? = nil,
    _ call: @escaping @MainActor () async throws -> T,
    ifStillOpen: @escaping @MainActor (T) throws -> Void
  ) -> Task<Void, Never> {
    notice = nil
    let showing = closings
    runningShowing = showing
    return Task {
      defer {
        if runningShowing == showing { runningShowing = nil }
      }
      do {
        let result = try await call()
        if showing == closings { try ifStillOpen(result) }
      } catch is CancellationError {
        // Whoever cancelled the call knows: there is nothing to say.
      } catch {
        let words = error.localizedDescription
        let said =
          headline.map { SheetNotice(message: $0, reason: words) } ?? SheetNotice(message: words)
        if showing == closings { notice = said } else { client.problem = said.sentence }
      }
    }
  }
}

extension View {
  /// Has a screen reader say `words` when they come up, which it does not do for a text that
  /// appears while the person is on the button that failed.
  public func announced(_ words: String) -> some View {
    onChange(of: words, initial: true) { _, words in
      AccessibilityNotification.Announcement(words).post()
    }
  }
}

/// Where a sheet draws its failure: flat, in the palette's roles, and nothing while there is none.
public struct SheetFailureText: View {
  private let failure: SheetFailure
  private let style: AgentConversationStyle

  public init(_ failure: SheetFailure, style: AgentConversationStyle) {
    self.failure = failure
    self.style = style
  }

  public var body: some View {
    if let notice = failure.notice {
      VStack(alignment: .leading, spacing: PaneInteriorMetrics.tightSpacing) {
        Text(notice.message).font(style.bodyFont).foregroundStyle(style.danger)
        if let reason = notice.reason {
          Text(reason).font(style.captionFont).foregroundStyle(style.secondary)
        }
      }
      .fixedSize(horizontal: false, vertical: true)
      .accessibilityElement(children: .combine)
      .accessibilityIdentifier("sheet-failure")
      .announced(notice.sentence)
    }
  }
}
