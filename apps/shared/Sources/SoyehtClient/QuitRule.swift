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

  private let clients: @MainActor () -> [EngineClient]
  private let ask: @MainActor (QuestionPresentation) async -> QuestionPresentation.Answer
  private let bound: Duration
  private var deciding = false

  public init(
    clients: @escaping @MainActor () -> [EngineClient],
    bound: Duration = .milliseconds(ClientPolicy.machineProbeMs),
    ask: @escaping @MainActor (QuestionPresentation) async -> QuestionPresentation.Answer
  ) {
    self.clients = clients
    self.bound = bound
    self.ask = ask
  }

  /// Whether quitting now would lose something typed.
  public var holdsEdits: Bool { clients().contains { !$0.filesWithUnsentEdits.isEmpty } }

  public func quitRequested(reply: @escaping @MainActor (Bool) -> Void) -> Reply {
    guard holdsEdits else { return .now }
    // A request that comes while one is decided is answered by that decision.
    if !deciding {
      deciding = true
      Task {
        let quits = await decide()
        deciding = false
        reply(quits)
      }
    }
    return .later
  }

  private func decide() async -> Bool {
    await EngineClient.sendUnsentEdits(of: clients(), within: bound)
    let names = clients().flatMap(\.unsentEditNames).sorted()
    guard !names.isEmpty else { return true }
    return await ask(.quitLosingEdits(in: names)) == .confirm
  }
}

extension QuestionPresentation {
  /// Before a machine's changed engine is accepted while files hold changes only this app has.
  public static func changingEngine(_ title: String, note: String) -> Self {
    Self(
      title: title, message: note, confirmTitle: title, dismissTitle: ClientPolicy.cancel,
      isDestructive: true)
  }

  /// Asked at a quit that would lose what was typed. Keeping the app open is the primary answer.
  static func quitLosingEdits(in names: [String]) -> Self {
    Self(
      title: ClientPolicy.quitUnsentQuestion,
      message: "\(EngineClient.unsentEditsSentence(names)) \(ClientPolicy.quitUnsentLoss)",
      confirmTitle: ClientPolicy.quitUnsentConfirm, dismissTitle: ClientPolicy.quitUnsentKeep,
      isDestructive: true)
  }
}

extension EngineClient {
  /// The files whose last changes only this app has, by name.
  var unsentEditNames: [String] {
    filesWithUnsentEdits.map { WorkspaceFolderPolicy.name(of: $0.path) }.sorted()
  }

  /// What a person about to let this client go is told when files hold changes that only this app
  /// has; nil when none does. `loss` says what loses them.
  public func unsentEditsNote(_ loss: String) -> String? {
    let names = unsentEditNames
    return names.isEmpty ? nil : "\(Self.unsentEditsSentence(names)) \(loss)"
  }

  /// Names the first few files and counts the others.
  static func unsentEditsSentence(_ names: [String]) -> String {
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
