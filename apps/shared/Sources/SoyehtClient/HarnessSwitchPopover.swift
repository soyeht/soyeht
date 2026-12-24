import Foundation
import Observation
import SoyehtProtocol
import SwiftUI

/// The rules of the popover that switches a pane's agent: what a press may do, when the popover
/// closes by itself, and what is asked before something ends. The Windows and Linux app has the
/// same rules (`soyeht_client::switch`).

/// One picker's request to switch a pane's agent, from the press to the answer. The answer comes
/// only when the switch is over, so this is what keeps a second press from asking again, and what
/// holds the reason of a request the engine did not take (no switch started, so the pane says
/// nothing and the picker does).
@MainActor @Observable public final class HarnessSwitchSubmission {
  /// The harness asked for, while the request is on its way.
  public private(set) var requested: String?
  public private(set) var refusal: String?

  public init() {}

  /// `nil` when a request is already on its way: nothing was asked.
  @discardableResult
  public func submit(
    _ target: HarnessInfo, _ request: () async -> HarnessSwitchOutcome
  ) async -> HarnessSwitchOutcome? {
    guard requested == nil else { return nil }
    requested = target.id
    refusal = nil
    defer { requested = nil }
    let outcome = await request()
    if case .failed(let message) = outcome { refusal = message }
    return outcome
  }

  /// The person moved on: another choice, or the failure was read.
  public func clearRefusal() { refusal = nil }
}

/// What a popover of the harness chip was opened on. Its rows keep their places while it is open:
/// an event that would add or remove one (the pane's agent changes, a sign-in completes) or that
/// starts a switch closes it instead.
public struct HarnessPopoverSubject: Equatable, Sendable {
  private let harness: String?
  private let accountItems: [String]
  private let switching: Bool

  public init(agent: AgentSession?, switching: Bool) {
    harness = agent?.harness
    accountItems =
      AgentAccountActions(agent: agent, paneState: nil, connected: true)?.items.map(\.id) ?? []
    self.switching = switching
  }
}

/// The presses a popover has had, so that the second click of a double click never ends something
/// that has just come under the pointer. Times are seconds of one monotonic clock.
public struct PopoverPresses: Equatable, Sendable {
  private var last: TimeInterval?

  public init() {}

  /// A control of the popover was pressed.
  public mutating func pressed(at time: TimeInterval) { last = time }

  /// Whether a control that ends something acts on a press at `time`: not within `interval` of
  /// another press.
  public mutating func mayEnd(at time: TimeInterval, interval: TimeInterval) -> Bool {
    defer { last = time }
    guard let last else { return true }
    return time - last >= interval
  }
}

extension AgentAccountItem {
  /// What is asked before the item runs: signing out always asks.
  public var question: (title: String, detail: String)? {
    switch action {
    case .signOut: (ClientPolicy.signOutQuestion, ClientPolicy.signOutDetail)
    case .switchTo: nil
    }
  }
}

/// A modifier, so that the subject is read, and observed, each time SwiftUI draws it.
private struct ClosingPopover: ViewModifier {
  let client: EngineClient
  let paneId: String
  @Binding var isPresented: Bool

  func body(content: Content) -> some View {
    content.onChange(of: client.harnessPopoverSubject(paneId)) { _, _ in
      isPresented = false
    }
  }
}

extension View {
  /// Closes the popover `isPresented` shows when what it was opened on changes: a switch starts
  /// (the pane says the rest, so the person is not held waiting), or an event would move its rows
  /// under the pointer.
  @MainActor public func closesWhenItsSubjectChanges(
    client: EngineClient, paneId: String, isPresented: Binding<Bool>
  ) -> some View {
    modifier(ClosingPopover(client: client, paneId: paneId, isPresented: isPresented))
  }

  /// The question signing out asks, with Cancel.
  @MainActor public func asksBeforeSigningOut(
    _ item: Binding<AgentAccountItem?>, client: EngineClient, paneId: String
  ) -> some View {
    confirmationDialog(
      item.wrappedValue?.question?.title ?? "",
      isPresented: Binding(
        get: { item.wrappedValue != nil }, set: { if !$0 { item.wrappedValue = nil } }),
      titleVisibility: .visible, presenting: item.wrappedValue
    ) { asked in
      Button(asked.title, role: .destructive) { client.run(asked, paneId: paneId) }
        .accessibilityIdentifier("\(asked.accessibilityIdentifier)-confirm")
      Button("Cancel", role: .cancel) {}
    } message: { asked in
      Text(asked.question?.detail ?? "")
    }
  }
}
