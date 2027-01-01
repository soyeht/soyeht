import Foundation
import Observation
import SoyehtProtocol
import SwiftUI

#if os(macOS)
  import AppKit
#endif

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
  /// Tells a switch that started and ended between two looks from none.
  private let switchesStarted: Int

  public init(agent: AgentSession?, switching: Bool, switchesStarted: Int) {
    harness = agent?.harness
    accountItems =
      AgentAccountActions(agent: agent, paneState: nil, connected: true)?.items.map(\.id) ?? []
    self.switching = switching
    self.switchesStarted = switchesStarted
  }
}

/// Whether a control of the popover that ends something acts on a press: not on the second click
/// of a double click, which lands on whatever has just come under the pointer.
public enum PopoverPress {
  /// `clicks` counts the clicks in a row, as the event tells it; a press from the keyboard or
  /// from accessibility is none.
  public static func mayEnd(clicks: Int) -> Bool { clicks <= 1 }

  #if os(macOS)
    /// The press that `event`, the one being handled, made. Only a mouse event counts clicks:
    /// AppKit raises when another kind is asked for them.
    public static func mayEnd(_ event: NSEvent?) -> Bool {
      guard let event, event.type == .leftMouseDown || event.type == .leftMouseUp else {
        return true
      }
      return mayEnd(clicks: event.clickCount)
    }
  #endif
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

  /// The popover that asks for a sign-out is open, so its question is not on screen: what was
  /// asked before is forgotten, and asking again always shows it.
  @MainActor public func forgetsTheQuestion(
    _ item: Binding<AgentAccountItem?>, whenOpened isPresented: Bool
  ) -> some View {
    onChange(of: isPresented) { _, opened in
      if opened { item.wrappedValue = nil }
    }
  }

  /// The question signing out asks, with Cancel.
  @MainActor public func asksBeforeSigningOut(
    _ item: Binding<AgentAccountItem?>, client: EngineClient, paneId: String
  ) -> some View {
    let isPresented = Binding(
      get: { item.wrappedValue != nil }, set: { if !$0 { item.wrappedValue = nil } })
    return confirmationDialog(
      item.wrappedValue?.question?.title ?? "",
      isPresented: isPresented,
      titleVisibility: .visible, presenting: item.wrappedValue
    ) { asked in
      Button(asked.title, role: .destructive) { client.run(asked, paneId: paneId) }
        .accessibilityIdentifier("\(asked.accessibilityIdentifier)-confirm")
      Button(ClientPolicy.cancel, role: .cancel) {}
    } message: { asked in
      Text(asked.question?.detail ?? "")
    }
    .closesWhenItsSubjectChanges(client: client, paneId: paneId, isPresented: isPresented)
  }
}
