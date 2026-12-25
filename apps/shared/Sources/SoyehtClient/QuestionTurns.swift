import Observation
import SwiftUI

/// The sheets on screen. A window presents one at a time, and one asked for while another leaves
/// has no certain order, so a message raised then waits until that one has gone.
@MainActor @Observable public final class QuestionTurns {
  public static let shared = QuestionTurns()

  /// Held by a sheet's content for as long as it lives. A sheet torn down with what presented it
  /// may never report that it went: releasing this says so, and wakes whoever waits.
  public final class Sheet {
    private let turns: QuestionTurns
    private let key = UUID()
    /// SwiftUI makes more of these than it keeps: one that never appeared has nothing to say.
    private var appeared = false

    public init(in turns: QuestionTurns) { self.turns = turns }

    @MainActor public func appeared(showing item: AnyHashable?) {
      appeared = true
      turns.shown[key] = Shown(item: item)
    }

    @MainActor public func disappeared() {
      appeared = false
      turns.left(key)
    }

    deinit {
      guard appeared else { return }
      // A release can come from any thread; the list is read and written on the main one.
      let (list, id) = (turns, key)
      Task { @MainActor in list.left(id) }
    }
  }

  private struct Shown {
    /// What the sheet shows, when it shows one thing with an identity.
    let item: AnyHashable?
  }

  private var shown: [UUID: Shown] = [:]

  public init() {}

  private func left(_ key: UUID) {
    if shown.index(forKey: key) != nil { shown[key] = nil }
  }

  /// `message`, once no other sheet is on screen; one already up stays up. What raised it keeps
  /// it until it is answered, so waiting never loses it.
  public func turn(of message: QuestionPresentation?) -> QuestionPresentation? {
    guard let message else { return nil }
    let own = AnyHashable(message.id)
    let onlyItsOwn = shown.isEmpty || shown.values.contains(where: { $0.item == own })
    return onlyItsOwn ? message : nil
  }
}

extension View {
  /// Counts a sheet's content as on screen, `item` being what it shows (`QuestionTurns`).
  public func sheetOnScreen(showing item: AnyHashable? = nil) -> some View {
    modifier(SheetOnScreen(item: item))
  }
}

@MainActor private struct SheetOnScreen: ViewModifier {
  let item: AnyHashable?
  @State private var sheet = QuestionTurns.Sheet(in: .shared)

  func body(content: Content) -> some View {
    content
      .onAppear { sheet.appeared(showing: item) }
      .onDisappear { sheet.disappeared() }
  }
}
