import Foundation
import SoyehtProtocol

/// Starting an avatar pane's conversation over (`pane.session.reset`): where it is offered and
/// the question asked first. The clients pass `contracts/vectors/pane-reset.json`.
public enum PaneResetPolicy {
  /// The words of the menu item that asks for it.
  public static let action = "New conversation"

  /// The question asked first: nothing brings the conversation back.
  public static let confirmation = CloseConfirmation(
    title: "Start a new conversation?",
    message: "This conversation is deleted and cannot be brought back. A running turn is stopped"
      + " and waiting messages are dropped.",
    confirmTitle: action)

  /// Only the avatar's pane: it is given its persona again, while another agent pane's
  /// instructions were messages of the conversation that would go.
  public static func isOffered(mode: PaneMode, isAvatar: Bool) -> Bool {
    mode == .agent && isAvatar
  }

  /// Whether the engine takes the reset now, as far as the pane says: it answers `pane_busy` to
  /// one that starts, waits for a sign-in, has a change pending, has failed or is being moved.
  public static func isAvailable(_ pane: Pane) -> Bool {
    guard let agent = pane.agent, pane.move == nil else { return false }
    return ![PaneState.starting, .recovering, .dead].contains(pane.state)
      && agent.operation == nil && agent.harnessSwitch == nil && agent.login == nil
      && agent.authMethods.isEmpty
  }
}
