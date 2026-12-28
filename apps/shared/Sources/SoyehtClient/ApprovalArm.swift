import SoyehtProtocol
import SwiftUI

/// Decides whether a press on an approval card may send an answer: not before the card has been on
/// screen for `ClientPolicy.approvalArmsMs`, and never twice unless the send fails or drops.
struct ApprovalArm: Sendable {
  private var appearedAt: ContinuousClock.Instant?
  /// Whether an answer is on its way or already sent for this card.
  private(set) var isAnswering = false

  /// Records when the card first appeared on screen. Redrawing the same card does not restart it.
  mutating func appear(at now: ContinuousClock.Instant = .now) {
    if appearedAt == nil { appearedAt = now }
  }

  /// Drops the appearance time when the card leaves the screen so returning to it arms anew.
  mutating func disappear() {
    appearedAt = nil
  }

  /// Claims the one answer this card may send, if it has been on screen long enough.
  mutating func take(at now: ContinuousClock.Instant = .now) -> Bool {
    guard !isAnswering, let appearedAt,
      appearedAt.duration(to: now) >= .milliseconds(ClientPolicy.approvalArmsMs)
    else { return false }
    isAnswering = true
    return true
  }

  /// Releases the claim after a send failed or the connection was lost so the person can try again.
  mutating func release() {
    isAnswering = false
  }
}

/// The handle `ArmedApproval` hands its buttons: `send` runs an action once armed, and `release`
/// unlocks the card when a send fails.
@MainActor public struct ArmedAnswer {
  let isAnswering: Bool
  private let take: () -> Bool
  public let release: @MainActor () -> Void

  fileprivate init(
    isAnswering: Bool, take: @escaping () -> Bool, release: @escaping @MainActor () -> Void
  ) {
    self.isAnswering = isAnswering
    self.take = take
    self.release = release
  }

  /// Runs `action` if the card is armed and not already answered; otherwise ignores the press.
  public func send(_ action: () -> Void) {
    guard take() else { return }
    action()
  }
}

/// Gives an approval card one identity per `requestId`, ignores presses for
/// `ClientPolicy.approvalArmsMs` after it appears, and blocks a second answer until a send fails
/// or the connection drops.
public struct ArmedApproval<Content: View>: View {
  let requestId: String
  let connected: Bool
  let isVisible: Bool
  @ViewBuilder let content: (ArmedAnswer) -> Content

  public init(
    requestId: String, connected: Bool = true, isVisible: Bool = true,
    @ViewBuilder content: @escaping (ArmedAnswer) -> Content
  ) {
    self.requestId = requestId
    self.connected = connected
    self.isVisible = isVisible
    self.content = content
  }

  public var body: some View {
    ArmedApprovalScope(connected: connected, isVisible: isVisible, content: content)
      .id(requestId)
  }
}

private struct ArmedApprovalScope<Content: View>: View {
  let connected: Bool
  let isVisible: Bool
  @ViewBuilder let content: (ArmedAnswer) -> Content
  @State private var arm = ApprovalArm()

  var body: some View {
    content(
      ArmedAnswer(
        isAnswering: arm.isAnswering,
        take: { arm.take() },
        release: { arm.release() }
      )
    )
    .onAppear { if isVisible { arm.appear() } }
    .onDisappear { arm.disappear() }
    .onChange(of: isVisible) { _, visible in
      if visible { arm.appear() } else { arm.disappear() }
    }
    .onChange(of: connected) { _, isConnected in
      if !isConnected { arm.release() }
    }
  }
}
