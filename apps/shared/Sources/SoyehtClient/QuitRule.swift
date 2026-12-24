import Foundation
import SoyehtProtocol

/// Whether the app may quit (contract 09, item 14b). Typed text that no engine has is only in the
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

  public func quitRequested(reply: @escaping @MainActor (Bool) -> Void) -> Reply {
    guard holdsEdits || successor != nil else { return .now }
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
  public static func changingEngine(_ title: String, note: String) -> Self {
    Self(
      title: title, message: note, confirmTitle: title, dismissTitle: ClientPolicy.cancel,
      isDestructive: true)
  }

  /// Asked at a quit that would lose what was typed, with the engine's words when it refused it.
  /// Keeping the app open is the primary answer.
  static func quitLosingEdits(in names: [String], refusals: [String] = []) -> Self {
    let said = [EngineClient.unsentEditsSentence(names)] + refusals + [ClientPolicy.quitUnsentLoss]
    return Self(
      title: ClientPolicy.quitUnsentQuestion, message: said.joined(separator: " "),
      confirmTitle: ClientPolicy.quitUnsentConfirm, dismissTitle: ClientPolicy.quitUnsentKeep,
      isDestructive: true)
  }
}

extension EngineClient {
  /// The files whose last changes only this app has, by their paths.
  var unsentEditPaths: [String] { filesWithUnsentEdits.map(\.path) }

  /// What each file of `paths` is called among them, sorted: its name, behind its folder when
  /// another of them has that name.
  nonisolated static func unsentEditNames(_ paths: [String]) -> [String] {
    let names = paths.map(WorkspaceFolderPolicy.name(of:))
    let counts = Dictionary(names.map { ($0, 1) }, uniquingKeysWith: +)
    return zip(paths, names).map { path, name in
      counts[name] == 1 ? name : WorkspaceFolderPolicy.nameInFolder(of: path)
    }.sorted()
  }

  var unsentEditRefusals: [String] {
    filesWithUnsentEdits.compactMap { editorWriteQueues[$0.fileId]?.refusalReason }
  }

  /// What a person about to let this client go is told when files hold changes that only this app
  /// has; nil when none does. `loss` says what loses them.
  public func unsentEditsNote(_ loss: String) -> String? {
    let names = Self.unsentEditNames(unsentEditPaths)
    return names.isEmpty ? nil : "\(Self.unsentEditsSentence(names)) \(loss)"
  }

  /// Names the first few files and counts the others.
  nonisolated static func unsentEditsSentence(_ names: [String]) -> String {
    var files = names.prefix(ClientPolicy.capsQuitFilesNamed).joined(separator: ", ")
    let others = names.count - ClientPolicy.capsQuitFilesNamed
    if others > 0 {
      files = ClientPolicy.unsentEditsMore
        .replacingOccurrences(of: "{files}", with: files)
        .replacingOccurrences(of: "{count}", with: String(others))
    }
    return ClientPolicy.unsentEditsNamed.replacingOccurrences(of: "{files}", with: files)
  }

  /// Sends what was typed and has not reached the engines of `clients`, and waits for it for at
  /// most `bound`: a send that takes longer goes on by itself.
  static func sendUnsentEdits(
    of clients: [EngineClient],
    within bound: Duration = .milliseconds(ClientPolicy.machineProbeMs)
  ) async {
    guard clients.contains(where: { !$0.filesWithUnsentEdits.isEmpty }) else { return }
    let sends = clients.map { client in Task { await client.sendUnsentEdits() } }
    await withCheckedContinuation { continuation in
      let waiting = FirstToFinish(continuation)
      Task {
        for send in sends { await send.value }
        waiting.finish()
      }
      Task {
        do { try await Task.sleep(for: bound) } catch {}  // Nothing cancels this wait.
        waiting.finish()
      }
    }
  }

  /// Edits the engine refuses, or a conflict holds, stay: only the person ends that.
  private func sendUnsentEdits() async {
    let files = filesWithUnsentEdits.map(\.fileId)
    for fileId in files { sendAgainWhatWasUnanswered(fileId) }
    for fileId in files { await settleEditorWrites(fileId) }
  }
}

/// Resumes a wait once, for whichever of the things waited for comes first.
@MainActor private final class FirstToFinish {
  private var continuation: CheckedContinuation<Void, Never>?

  init(_ continuation: CheckedContinuation<Void, Never>) { self.continuation = continuation }

  func finish() {
    continuation?.resume()
    continuation = nil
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
