#if os(macOS)
  import AppKit
  import SwiftUI

  /// Gives Escape, and Command-period with it, to `action`, and takes no part in the keyboard's
  /// order. A button made for the shortcut alone, however small and unseen, keeps a focus stop
  /// with macOS keyboard navigation on.
  public struct EscapeKey: NSViewRepresentable {
    private let action: @MainActor () -> Void

    public init(_ action: @escaping @MainActor () -> Void) { self.action = action }

    public func makeNSView(context: Context) -> NSView { EscapeKeyView(action) }

    public func updateNSView(_ view: NSView, context: Context) {
      (view as? EscapeKeyView)?.action = action
    }
  }

  extension NSWindow {
    /// An input method is composing a word in what has the keyboard: Escape and Return belong to it.
    var composesText: Bool { (firstResponder as? any NSTextInputClient)?.hasMarkedText() == true }
  }

  /// Draws nothing, takes no click and refuses the keyboard: it only sees the window's key
  /// equivalents.
  final class EscapeKeyView: NSView {
    var action: @MainActor () -> Void

    init(_ action: @escaping @MainActor () -> Void) {
      self.action = action
      super.init(frame: .zero)
      setAccessibilityElement(false)
    }

    @available(*, unavailable) required init?(coder: NSCoder) { nil }

    override var acceptsFirstResponder: Bool { false }
    override var canBecomeKeyView: Bool { false }
    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    override func performKeyEquivalent(with event: NSEvent) -> Bool {
      guard event.type == .keyDown, Self.cancels(event), window?.composesText != true else {
        return super.performKeyEquivalent(with: event)
      }
      action()
      return true
    }

    private static func cancels(_ event: NSEvent) -> Bool {
      let held = event.modifierFlags.intersection([.command, .option, .control, .shift])
      switch event.charactersIgnoringModifiers {
      case "\u{1B}": return held.isEmpty
      case ".": return held == .command
      default: return false
      }
    }
  }
#endif
