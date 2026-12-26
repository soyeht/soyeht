import AppKit
import SoyehtClient
import SwiftUI

/// Wires the question the system puts before it terminates the app to `QuitRule` (contract 09,
/// item 14c), which holds every rule of it. A logout or a restart of the Mac waits for the answer.
@MainActor final class QuitDelegate: NSObject, NSApplicationDelegate {
  private var rule: QuitRule?
  private var reopen: (@MainActor () -> Void)?

  func wire(rule: QuitRule, reopen: @escaping @MainActor () -> Void) {
    self.rule = rule
    self.reopen = reopen
  }

  func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
    // What an input method is still composing is typed text too: committed, it is sent or asked
    // about with the rest.
    for window in sender.windows {
      if let input = window.firstResponder as? any NSTextInputClient, input.hasMarkedText() {
        input.unmarkText()
      }
    }
    AgentPromptDrafts.shared.flush()
    let reply = rule?.quitRequested { sender.reply(toApplicationShouldTerminate: $0) }
    return reply == .later ? .terminateLater : .terminateNow
  }

  func applicationWillTerminate(_ notification: Notification) {
    AgentPromptDrafts.shared.flush()
  }

  /// Closing the one window quits the app, as it does without a delegate. While typed text is only
  /// in the app, the window comes back and the quit goes through the rule above.
  func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool {
    guard rule?.holdsEdits == true else { return true }
    reopen?()
    // A quit being decided answers for this close too: a second request would ask again.
    if rule?.isDeciding == false { sender.terminateFromRunLoop() }
    return false
  }

  /// The question over the app's window, whatever that window shows already.
  static func ask(_ question: QuestionPresentation) async -> QuestionPresentation.Answer {
    NSApp.unhide(nil)
    NSApp.activate()
    // Under an app-modal panel only that panel takes clicks.
    let window =
      NSApp.modalWindow
      ?? NSApp.mainWindow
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

/// Gives the delegate the app's rule and the way, known to the views, to bring the window back.
struct QuitWiring: ViewModifier {
  let delegate: QuitDelegate
  let rule: QuitRule
  @Environment(\.openWindow) private var openWindow

  func body(content: Content) -> some View {
    content.onAppear {
      delegate.wire(rule: rule, reopen: { [openWindow] in openWindow(id: "main") })
    }
  }
}
