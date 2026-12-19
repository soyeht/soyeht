import SoyehtProtocol

/// Which usage ring's details are open while the pointer is over the rail's rings. The rings
/// share one state, so that two balloons are never open together and a ring's late report that
/// the pointer left cannot close the balloon of the ring the pointer is now on.
///
/// The first balloon opens after a short wait, so that a pointer passing over the rail on its way
/// elsewhere opens nothing. Once one is open, the pointer entering another ring swaps it at once.
/// A pointer that leaves a ring closes the balloon after a grace that is shorter than the walk
/// from one ring to the next, and a pointer that is found outside every ring closes it now.
public struct UsageHover: Equatable, Sendable {
  public static let openDelay = Duration.milliseconds(150)
  public static let closeGrace = Duration.milliseconds(120)

  /// What the caller does after a report.
  public enum Step: Equatable, Sendable {
    case none
    /// Call `openElapsed(on:)` for the ring after `openDelay`.
    case openAfterDelay
    /// Call `graceElapsed()` after `closeGrace`.
    case closeAfterGrace
  }

  /// The ring the pointer is on.
  public private(set) var hovered: UsageProvider?
  /// The ring whose balloon is open.
  public private(set) var shown: UsageProvider?

  public init() {}

  public mutating func entered(_ provider: UsageProvider) -> Step {
    hovered = provider
    if shown != nil {
      shown = provider
      return .none
    }
    return .openAfterDelay
  }

  public mutating func left(_ provider: UsageProvider) -> Step {
    // A ring whose pointer left after the pointer reached another one has nothing to say.
    guard hovered == provider else { return .none }
    hovered = nil
    return shown == nil ? .none : .closeAfterGrace
  }

  public mutating func openElapsed(on provider: UsageProvider) {
    if hovered == provider { shown = provider }
  }

  public mutating func graceElapsed() {
    if hovered == nil { shown = nil }
  }

  /// The pointer was looked at directly and found over `provider`, or over no ring. It corrects a
  /// report that never came, and it does so through the same steps as a report: a pointer found
  /// outside every ring has left the ring it was believed to be on, so the balloon closes after
  /// the grace, not at once (the pointer may be in the gap between two rings), and one found over
  /// another ring has entered it.
  public mutating func pointerSeen(over provider: UsageProvider?) -> Step {
    if let provider { return provider == hovered ? .none : entered(provider) }
    guard let hovered else { return .none }
    return left(hovered)
  }

  /// The ring was pressed: nothing is open.
  public mutating func pointerGone() {
    hovered = nil
    shown = nil
  }
}
