import Foundation

/// Shift pressed twice, which opens Search Everywhere: two taps of Shift and nothing else, neither
/// during a tap nor between them. Shift that types a capital, is part of a shortcut or is held is no tap.
public struct DoubleShiftDetector: Sendable {
  private enum State {
    case waiting
    /// Shift is down, alone so far. `first` is when the tap before it went down.
    case down(since: TimeInterval, first: TimeInterval?)
    /// One tap, which went down then.
    case tapped(TimeInterval)
    /// Shift is down and something else was pressed: nothing counts until it is up.
    case spoiled
  }

  /// From one tap's press to the next one's, and the longest a tap lasts.
  private let window: TimeInterval
  private var state = State.waiting

  public init(window: TimeInterval = 0.35) { self.window = window }

  /// The modifiers held are now these. True when that ends the second tap.
  public mutating func modifiersChanged(shift: Bool, others: Bool, at time: TimeInterval) -> Bool {
    guard !others else {
      start(over: shift)
      return false
    }
    guard shift else {
      guard case .down(let since, let first) = state, isInWindow(from: since, to: time) else {
        state = .waiting
        return false
      }
      state = first == nil ? .tapped(since) : .waiting
      return first != nil
    }
    switch state {
    case .waiting: state = .down(since: time, first: nil)
    case .tapped(let first):
      state = .down(since: time, first: isInWindow(from: first, to: time) ? first : nil)
    // The other Shift key too, or one still held after a shortcut.
    case .down, .spoiled: state = .spoiled
    }
    return false
  }

  /// Counts from nothing, with Shift held or not.
  private mutating func start(over shift: Bool) { state = shift ? .spoiled : .waiting }

  /// A tap is going on or was made: other input ends it.
  private var isCounting: Bool {
    switch state {
    case .waiting, .spoiled: false
    case .down, .tapped: true
    }
  }

  /// A key down or up, a button of the mouse down, or a scroll.
  public mutating func otherInput() {
    switch state {
    case .waiting, .spoiled: break
    case .tapped: state = .waiting
    case .down: state = .spoiled
    }
  }

  private func isInWindow(from start: TimeInterval, to end: TimeInterval) -> Bool {
    (0...window).contains(end - start)
  }
}

#if os(macOS)
  import AppKit

  extension DoubleShiftDetector {
    /// The events `receive` has to see.
    public static let events: NSEvent.EventTypeMask = [
      .flagsChanged, .keyDown, .keyUp, .leftMouseDown, .rightMouseDown, .otherMouseDown,
      .scrollWheel,
    ]

    /// The application is active again, with these modifiers held. One that went down here may have come
    /// up in another application, which saw it.
    public mutating func applicationActivated(holding flags: NSEvent.ModifierFlags) {
      start(over: flags.contains(.shift))
    }

    /// True when `event` ends the second tap.
    public mutating func receive(_ event: NSEvent) -> Bool {
      guard event.type == .flagsChanged else {
        // This runs for each key and each scroll of the application. What goes on scrolling by itself
        // after a flick is nothing the person does.
        if isCounting, event.type != .scrollWheel || event.momentumPhase.isEmpty { otherInput() }
        return false
      }
      let held = event.modifierFlags.intersection(.deviceIndependentFlagsMask)
      // Caps Lock is on, not held. Its key, pressed, is a change of the modifiers like any other.
      return modifiersChanged(
        shift: held.contains(.shift), others: !held.subtracting([.shift, .capsLock]).isEmpty,
        at: event.timestamp)
    }
  }
#endif
