// The app's one rule about questions and Quit: nothing the app asks holds Quit, and a question
// left unanswered at Quit is not answered.
//
// AppKit refuses Quit, without a word and without asking the application's delegate, while a
// window has a sheet whose `preventsApplicationTerminationWhenModal` is set. SwiftUI writes that
// setting itself, on every sheet and alert it presents and again each time it applies one anew, and
// what it writes unasked holds Quit for any question with more than one button. So the rule is
// told to SwiftUI, here and nowhere else: `appSheet` presents every sheet, and
// `questionsNeverHoldQuit` at the root of the window covers every alert and confirmation dialog.
// The question that Quit itself asks goes over all of those, through `CriticalQuestion`.
import SwiftUI

#if os(macOS)
  import AppKit
#endif

extension View {
  /// The one way a sheet is presented (`scripts/check_mac_questions.py`). Each is counted on
  /// screen while it lives, so a message waits for it to go (`QuestionTurns`).
  public func appSheet<Content: View>(
    isPresented: Binding<Bool>, onDismiss: (() -> Void)? = nil,
    @ViewBuilder content: @escaping () -> Content
  ) -> some View {
    sheet(isPresented: isPresented, onDismiss: onDismiss) {
      content().modifier(NeverHoldsQuit()).sheetOnScreen()
    }
  }

  /// The one way a sheet of an item is presented.
  public func appSheet<Item: Identifiable, Content: View>(
    item: Binding<Item?>, @ViewBuilder content: @escaping (Item) -> Content
  ) -> some View {
    sheet(item: item) { shown in
      content(shown).modifier(NeverHoldsQuit()).sheetOnScreen(showing: AnyHashable(shown.id))
    }
  }

  /// Applied to the root content of every scene of the Mac app: the alerts and confirmation
  /// dialogs under it read the rule from the environment.
  public func questionsNeverHoldQuit() -> some View { modifier(NeverHoldsQuit()) }
}

private struct NeverHoldsQuit: ViewModifier {
  func body(content: Content) -> some View {
    #if os(macOS)
      // Before 15.4 SwiftUI has nothing to be told: `SheetsNeverPreventQuit` holds the rule.
      if #available(macOS 15.4, *) {
        content.dialogPreventsAppTermination(false).presentationPreventsAppTermination(false)
      } else {
        content
      }
    #else
      content
    #endif
  }
}

#if os(macOS)
  extension NSSavePanel {
    /// The one way a file panel, open or save, is run app-modally: Quit works while it is up.
    @MainActor public func runModalLettingQuit() -> NSApplication.ModalResponse {
      preventsApplicationTerminationWhenModal = false
      return runModal()
    }
  }

  /// A question put over whatever a window shows already, its sheets included: the one Quit asks,
  /// which cannot wait for them. It does not hold Quit either.
  @MainActor public enum CriticalQuestion {
    /// Without a window it stands by itself. `dismiss` takes what this returns.
    public static func present(_ content: some View, over window: NSWindow?) -> NSWindow {
      let question = NSWindow(
        contentViewController: NSHostingController(rootView: content.modifier(NeverHoldsQuit())))
      question.preventsApplicationTerminationWhenModal = false
      if let window {
        // A window of its own follows the system's look, not the theme of the one it goes over.
        question.appearance = window.effectiveAppearance
        window.beginCriticalSheet(question, completionHandler: nil)
      } else {
        // Closed, it would never be answered, and the quit that waits for it never end.
        question.styleMask.remove(.closable)
        question.center()
        question.makeKeyAndOrderFront(nil)
      }
      return question
    }

    public static func dismiss(_ question: NSWindow) {
      if let window = question.sheetParent {
        window.endSheet(question)
      } else {
        question.orderOut(nil)
      }
    }
  }

  /// The rule as the window holds it, for the macOS versions whose SwiftUI cannot be told
  /// (15.0 to 15.3): every sheet of every window is let through when it begins, and again on each
  /// of its updates, because SwiftUI may write the setting back when it applies the sheet anew.
  public enum SheetsNeverPreventQuit {
    /// Watches `center`. The observations last until they are removed from it; the app keeps them
    /// for as long as it runs.
    /// The same notices say when the last sheet of `windows` has gone, which ends the count of
    /// sheets on screen (`QuestionTurns`).
    @MainActor @discardableResult
    public static func install(
      on center: NotificationCenter = .default, turns: QuestionTurns = .shared,
      windows: @escaping @MainActor () -> [NSWindow] = { NSApplication.shared.windows }
    ) -> [any NSObjectProtocol] {
      let changes = [NSWindow.willBeginSheetNotification, NSWindow.didEndSheetNotification].map {
        center.addObserver(forName: $0, object: nil, queue: nil) { notice in
          guard let window = notice.object as? NSWindow else { return }
          let ended = notice.name == NSWindow.didEndSheetNotification
          // The notice comes before the sheets change: they are read on the next turn.
          Task { @MainActor in
            for sheet in window.sheets { sheet.preventsApplicationTerminationWhenModal = false }
            if ended, windows().allSatisfy({ $0.sheets.isEmpty }) { turns.noSheetIsLeft() }
          }
        }
      }
      let updates = center.addObserver(
        forName: NSWindow.didUpdateNotification, object: nil, queue: nil
      ) { notice in
        guard let window = notice.object as? NSWindow else { return }
        // AppKit posts a window's update on the main thread.
        MainActor.assumeIsolated {
          guard window.sheetParent != nil else { return }
          window.preventsApplicationTerminationWhenModal = false
        }
      }
      return changes + [updates]
    }
  }
#endif
