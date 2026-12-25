import Observation
import SwiftUI

/// The sheets on screen. A window presents one at a time, and one asked for while another leaves
/// has no certain order, so a message raised then waits until that one has gone.
@MainActor @Observable public final class QuestionTurns {
  public static let shared = QuestionTurns()

  /// Held by a sheet's content while it is on screen and for as long as it lives. A sheet torn
  /// down with what presented it may never report that it went: releasing this says so, and wakes
  /// whoever waits. It holds nothing that changes, so its release is right on any thread.
  public final class Sheet: Sendable {
    private let turns: QuestionTurns
    private let key = UUID()

    public init(in turns: QuestionTurns) { self.turns = turns }

    @MainActor public func appeared(showing item: AnyHashable?) {
      turns.shown[key] = Shown(item: item)
    }

    @MainActor public func disappeared() { turns.left(key) }

    deinit {
      // The list is read and written on the main actor only.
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

  /// The third way a sheet stops counting, for one SwiftUI keeps alive without ever saying it
  /// went: AppKit reports that no window has a sheet (`SheetsNeverPreventQuit`). One that shows
  /// again appears again.
  func noSheetIsLeft() {
    if !shown.isEmpty { shown = [:] }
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
  func sheetOnScreen(showing item: AnyHashable? = nil) -> some View {
    modifier(SheetOnScreen(item: item))
  }
}

@MainActor private struct SheetOnScreen: ViewModifier {
  let item: AnyHashable?
  /// Made when the content appears: SwiftUI evaluates a default value far more often than it
  /// keeps one.
  @State private var sheet: QuestionTurns.Sheet?

  func body(content: Content) -> some View {
    content
      .onAppear {
        let held = sheet ?? QuestionTurns.Sheet(in: .shared)
        sheet = held
        held.appeared(showing: item)
      }
      .onDisappear { sheet?.disappeared() }
  }
}
