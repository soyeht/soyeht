import Foundation
import SoyehtProtocol

/// Whether the app may quit (contract 09, item 14c). Typed text that no engine has is only in the
/// running app, so a quit sends it first and, when it cannot, asks. The Mac wires the question the
/// system puts before it terminates the app to this.
@MainActor public final class QuitRule {
  /// What the application answers the request with at once.
  public enum Reply: Equatable, Sendable {
    case now
    /// The answer comes through `reply`.
    case later
  }

  /// The client of every engine the app reaches.
  public var clients: @MainActor () -> [EngineClient]
  private let ask: @MainActor (QuestionPresentation) async -> QuestionPresentation.Answer
  private let bound: Duration
  /// A quit was asked for and is not answered yet.
  public private(set) var isDeciding = false
  private var successor: (@MainActor () async -> Bool)?
  /// While `mayEnd` decides, what a quit asked meanwhile is answered through.
  private var isEnding = false
  private var meanwhile: (@MainActor (Bool) -> Void)?
  /// The person agreed to lose what is held, for the quit that follows.
  private var lossAccepted = false

  public init(
    clients: @escaping @MainActor () -> [EngineClient] = { [] },
    bound: Duration = .milliseconds(ClientPolicy.machineProbeMs),
    ask: @escaping @MainActor (QuestionPresentation) async -> QuestionPresentation.Answer
  ) {
    self.clients = clients
    self.bound = bound
    self.ask = ask
  }

  /// Whether quitting now would lose something typed.
  public var holdsEdits: Bool { clients().contains { !$0.filesWithUnsentEdits.isEmpty } }

  /// `start` opens the copy that takes over from this one (ADR 0120). It runs once, when a quit
  /// is certain and not before, so that two copies never use one data directory: until then this
  /// one stays the only one. A quit stops when it answers false.
  public func startAtQuit(_ start: @escaping @MainActor () async -> Bool) { successor = start }

  /// For what ends the app and cannot be called off once begun, the uninstall: typed text is sent,
  /// and asked about, before it begins. After a yes the quit that follows does not ask again.
  public func mayEnd() async -> Bool {
    guard !isDeciding else { return false }
    (isDeciding, isEnding) = (true, true)
    let may = await mayLeaveEdits()
    (isDeciding, isEnding) = (false, false)
    lossAccepted = may && holdsEdits
    meanwhile?(false)
    meanwhile = nil
    return may
  }

  /// What was to end the app did not begin after all.
  public func stays() { lossAccepted = false }

  public func quitRequested(reply: @escaping @MainActor (Bool) -> Void) -> Reply {
    if lossAccepted, successor == nil {
      lossAccepted = false
      return .now
    }
    guard holdsEdits || successor != nil || isEnding else { return .now }
    if isEnding { meanwhile = reply }
    // A request that comes while one is decided is answered by that decision.
    if !isDeciding {
      isDeciding = true
      Task {
        let quits = await decide()
        isDeciding = false
        reply(quits)
      }
    }
    return .later
  }

  private func decide() async -> Bool {
    guard await mayLeaveEdits() else { return false }
    guard let start = successor else { return true }
    successor = nil
    return await start()
  }

  /// Whether the app may go as far as typed text is concerned.
  private func mayLeaveEdits() async -> Bool {
    let holding = clients()
    for client in holding { client.keepsRefusedEdits = true }
    defer { for client in holding { client.keepsRefusedEdits = false } }
    await EngineClient.sendUnsentEdits(of: holding, within: bound)
    let names = EngineClient.unsentEditNames(holding.flatMap(\.unsentEditPaths))
    guard !names.isEmpty else { return true }
    let refusals = Set(holding.flatMap(\.unsentEditRefusals)).sorted()
    return await ask(.quitLosingEdits(in: names, refusals: refusals)) == .confirm
  }
}

extension QuestionPresentation {
  /// Before a machine's changed engine is accepted while files hold changes only this app has.
  public static func changingEngine(_ title: String, note: String, about id: String) -> Self {
    Self(
      id: "change-engine:" + id, title: title, message: note, confirmTitle: title,
      dismissTitle: ClientPolicy.cancel, isDestructive: true)
  }

  /// Asked at a quit that would lose what was typed, with the engine's words when it refused it.
  /// Keeping the app open is the primary answer.
  static func quitLosingEdits(in names: [String], refusals: [String] = []) -> Self {
    let said = [EngineClient.unsentEditsSentence(names)] + refusals + [ClientPolicy.quitUnsentLoss]
    return Self(
      id: "quit-unsent-edits", title: ClientPolicy.quitUnsentQuestion,
      message: said.joined(separator: " "),
      confirmTitle: ClientPolicy.quitUnsentConfirm, dismissTitle: ClientPolicy.quitUnsentKeep,
      isDestructive: true)
  }
}

#if os(macOS)
  import AppKit

  extension NSApplication {
    /// Quits from a pass of the run loop, never from inside a task of the main actor: when the quit
    /// waits for an answer (`QuitRule`), AppKit waits inside `terminate`, and the tasks that would
    /// answer wait for that task to end.
    @MainActor public func terminateFromRunLoop() {
      perform(#selector(NSApplication.terminate(_:)), with: nil, afterDelay: 0)
    }
  }
#endif
