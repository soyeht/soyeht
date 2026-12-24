import Foundation
import SoyehtProtocol

/// One entry of the control that says what a new terminal runs: a harness, or none.
public struct TerminalHarnessChoice: Identifiable, Equatable, Sendable {
  /// The harness's identifier; empty for a plain shell.
  public let id: String
  public let title: String
  public let selected: Bool
}

/// The harness a new terminal pane may run with its hooks (contract 28, section 3): which ones the
/// new-pane form offers and what it says about the choice. The Mac, iPhone and iPad forms share it.
public enum TerminalHarnessModel {
  public static let plainShell = "Plain shell"
  public static let controlLabel = "Runs in the terminal"

  /// The harnesses a terminal can start, in the agent picker's order: the ones the engine says a
  /// terminal starts (`startsInTerminal`). The state of a harness's agent adapter does not count:
  /// a terminal runs the harness's own program, and is where the person signs in.
  public static func offered(_ harnesses: [HarnessInfo]) -> [HarnessInfo] {
    HarnessPickerModel.sections(harnesses.filter { $0.startsInTerminal == true })
      .flatMap(\.items)
  }

  /// The plain shell, then what is offered. A chosen harness that is no longer offered stays
  /// listed and says so, so that the control always shows what is chosen.
  public static func choices(_ harnesses: [HarnessInfo], chosen: String) -> [TerminalHarnessChoice]
  {
    let listed = offered(harnesses)
    var choices = [
      TerminalHarnessChoice(id: "", title: plainShell, selected: chosen.isEmpty)
    ]
    choices += listed.map {
      TerminalHarnessChoice(id: $0.id, title: $0.name, selected: $0.id == chosen)
    }
    if !chosen.isEmpty, !listed.contains(where: { $0.id == chosen }) {
      choices.append(
        TerminalHarnessChoice(
          id: chosen, title: "\(name(harnesses, id: chosen)) (unavailable)", selected: true))
    }
    return choices
  }

  /// The control's text: the chosen harness, or the plain shell.
  public static func title(_ harnesses: [HarnessInfo], chosen: String) -> String {
    chosen.isEmpty ? plainShell : name(harnesses, id: chosen)
  }

  public static func summary(_ harnesses: [HarnessInfo], chosen: String) -> String {
    chosen.isEmpty
      ? "Open a terminal in the selected folder."
      : "Open \(name(harnesses, id: chosen)) in a terminal in the selected folder."
  }

  /// What the status line of a terminal adds once its program has been started again: a shell
  /// is a new one, a harness was started again.
  public static func restartNote(pane: Pane) -> String? {
    guard pane.generation > 1 else { return nil }
    return TerminalHarnessBadge(pane: pane) == nil ? "· new shell" : "· started again"
  }

  private static func name(_ harnesses: [HarnessInfo], id: String) -> String {
    harnesses.first { $0.id == id }?.name ?? HarnessSwitchModel.readableName(ofHarnessId: id)
  }
}

/// What the header of a terminal pane says about the harness in its foreground
/// (`Pane.terminalHarness`): one Soyeht started there, or one the person typed. `nil` for a shell.
public struct TerminalHarnessBadge: Equatable, Sendable {
  public static let systemImage = "cpu"

  public let title: String
  /// The longer words, for the pointer and for VoiceOver.
  public let help: String

  public init?(pane: Pane) {
    guard pane.mode == .terminal, let harness = pane.terminalHarness else { return nil }
    title = harness.name
    let version = harness.version.map { " \($0)" } ?? ""
    help = "\(harness.name)\(version) runs in this terminal"
  }
}
