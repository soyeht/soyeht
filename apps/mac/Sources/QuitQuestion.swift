import AppKit
import SoyehtClient
import SwiftUI

/// Wires the question the system puts before it terminates the app to `QuitRule` (contract 09,
/// item 14b), which holds every rule of it. A logout or a restart of the Mac waits for the answer.
@MainActor final class QuitDelegate: NSObject, NSApplicationDelegate {
  private var rule: QuitRule?
  private var reopen: (@MainActor () -> Void)?

  func wire(
    clients: @escaping @MainActor () -> [EngineClient], reopen: @escaping @MainActor () -> Void
  ) {
    self.reopen = reopen
    guard rule == nil else { return }
    rule = QuitRule(clients: clients, ask: Self.ask)
  }

  func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
    let reply = rule?.quitRequested { sender.reply(toApplicationShouldTerminate: $0) }
    return reply == .later ? .terminateLater : .terminateNow
  }

  /// Closing the one window quits the app, as it does without a delegate. While typed text is only
  /// in the app, the window comes back and the quit goes through the rule above.
  func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool {
    guard rule?.holdsEdits == true else { return true }
    reopen?()
    sender.terminateFromRunLoop()
    return false
  }

  /// The question over the app's window, whatever that window shows already.
  private static func ask(_ question: QuestionPresentation) async -> QuestionPresentation.Answer {
    NSApp.unhide(nil)
    NSApp.activate()
    let window =
      NSApp.mainWindow
      ?? NSApp.windows.first {
        $0.canBecomeMain && $0.sheetParent == nil && ($0.isVisible || $0.isMiniaturized)
      }
    window?.deminiaturize(nil)
    let asked = AskedQuestion()
    return await withCheckedContinuation { continuation in
      asked.continuation = continuation
      asked.sheet = CriticalQuestion.present(
        questionContent(question) { asked.give($0) }, over: window)
    }
  }
}

/// The question on screen and what waits for its answer. The first answer is the answer.
@MainActor private final class AskedQuestion {
  var sheet: NSWindow?
  var continuation: CheckedContinuation<QuestionPresentation.Answer, Never>?

  func give(_ answer: QuestionPresentation.Answer) {
    guard let continuation else { return }
    self.continuation = nil
    if let sheet { CriticalQuestion.dismiss(sheet) }
    sheet = nil
    continuation.resume(returning: answer)
  }
}

/// Gives the delegate what it needs from the views: the machines of the window, and the way to
/// bring the window back.
struct QuitWiring: ViewModifier {
  let delegate: QuitDelegate
  let machines: MachineRegistry
  @Environment(\.openWindow) private var openWindow

  func body(content: Content) -> some View {
    content.onAppear {
      delegate.wire(
        clients: { [machines] in machines.clients },
        reopen: { [openWindow] in openWindow(id: "main") })
    }
  }
}
