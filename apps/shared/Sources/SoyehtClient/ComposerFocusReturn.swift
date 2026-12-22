import SwiftUI

/// Gives the keyboard back to the agent composer. Closing a popover leaves nothing focused, and
/// the window then hands the keyboard (and a system focus ring) to its first focusable control,
/// the workspaces button, so the next typed text would land away from the composer. A popover that
/// opens from a pane's composer calls this when it closes; outside a composer it does nothing.
/// The composer takes the keyboard only while its pane is still the selected one
/// (`PopoverFocusReturn.reachesComposer`).
public struct ComposerFocusReturn {
  let action: () -> Void

  public init(_ action: @escaping () -> Void = {}) { self.action = action }

  public func callAsFunction() { action() }
}

extension EnvironmentValues {
  @Entry public var composerFocusReturn = ComposerFocusReturn()
}

/// When a popover gives the keyboard back: once, as it goes from open to closed.
public enum PopoverFocusReturn {
  public static func isDue(wasPresented: Bool, isPresented: Bool) -> Bool {
    wasPresented && !isPresented
  }

  /// A click in another pane closes a popover too. It selected that pane and gave it the keyboard,
  /// which the composer of `composerPane` then leaves there.
  public static func reachesComposer(of composerPane: String, selectedPane: String?) -> Bool {
    selectedPane == nil || selectedPane == composerPane
  }
}

extension View {
  /// Returns the keyboard to the composer when `isPresented` turns off.
  public func returnsFocusToComposer(whenClosed isPresented: Bool) -> some View {
    modifier(ComposerFocusReturnModifier(isPresented: isPresented))
  }
}

private struct ComposerFocusReturnModifier: ViewModifier {
  let isPresented: Bool
  @Environment(\.composerFocusReturn) private var composerFocusReturn

  func body(content: Content) -> some View {
    content.onChange(of: isPresented) { old, new in
      if PopoverFocusReturn.isDue(wasPresented: old, isPresented: new) { composerFocusReturn() }
    }
  }
}

/// The composer that holds the keyboard when the app opens. A window that opens with nothing
/// focused hands the keyboard, and a system focus ring, to its first focusable control, the
/// workspaces button; the person opens the app to talk to the agent, so the selected pane's
/// composer takes it, once. Later changes of the selected pane are the person's own.
@MainActor public final class InitialComposerFocus {
  public static let shared = InitialComposerFocus()
  private var claimed = false

  /// Whether this composer takes the keyboard now: the first time one is selected and shown.
  public func claim(selectedAndShown: Bool) -> Bool {
    guard selectedAndShown, !claimed else { return false }
    claimed = true
    return true
  }
}
