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
    /// Something else was pressed: nothing counts until every modifier is up.
    case spoiled
  }

  /// From one tap's press to the next one's, and the longest a tap lasts.
  private let window: TimeInterval
  private var state = State.waiting

  public init(window: TimeInterval = 0.35) { self.window = window }

  /// The modifiers held are now these. True when that ends the second tap.
  public mutating func modifiersChanged(shift: Bool, others: Bool, at time: TimeInterval) -> Bool {
    guard !others else {
      state = .spoiled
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

  /// A key or a button of the mouse, down or up.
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
    ]

    /// True when `event` ends the second tap.
    public mutating func receive(_ event: NSEvent) -> Bool {
      guard event.type == .flagsChanged else {
        otherInput()
        return false
      }
      let held = event.modifierFlags.intersection(.deviceIndependentFlagsMask)
      return modifiersChanged(
        shift: held.contains(.shift), others: !held.subtracting(.shift).isEmpty,
        at: event.timestamp)
    }
  }
#endif
