import AppKit
import SoyehtClient
import SwiftUI

/// One question (`QuestionPresentation`) on the flat surface of the app's sheets: one ink button,
/// and the keys the question names. Only an answer, or the state that asked, takes it away.
private struct QuestionSheet: View {
  let question: QuestionPresentation
  /// False while the sheet goes away: it still draws its last question and answers nothing.
  let asking: Bool
  let answer: @MainActor (QuestionPresentation.Answer) async -> Void
  @State private var answering = QuestionAnswering()
  @FocusState private var focused: QuestionPresentation.Answer?
  @State private var keyboard = QuestionKeyboard()

  var body: some View {
    VStack(alignment: .leading, spacing: MacTheme.Space.x18) {
      Text(question.title)
        .font(MacTheme.ui(MacTheme.TypeScale.heading, weight: .semibold))
        .fixedSize(horizontal: false, vertical: true)
        .accessibilityAddTraits(.isHeader)
      Text(question.message)
        .font(MacTheme.ui(MacTheme.TypeScale.control))
        .foregroundStyle(MacTheme.secondary)
        .fixedSize(horizontal: false, vertical: true)
      HStack(spacing: MacTheme.Space.x10) {
        Spacer()
        ForEach(question.answers, id: \.self) { button($0) }
      }
    }
    .padding(MacTheme.Space.x18)
    .macSheetSurface(.question)
    .foregroundStyle(MacTheme.ink)
    // Escape, also when the answer that changes nothing is the primary button, whose one
    // shortcut is Return. It is not a button, so Tab never stops on it.
    .background {
      EscapeKey {
        let escape = question.answers.first { question.keys(of: $0).contains(.escape) }
        if asking, let escape { give(escape) }
      }
    }
    .interactiveDismissDisabled()
    .onChange(of: focused) { _, now in
      if now != nil { keyboard.gave(question) }
    }
    .accessibilityElement(children: .contain)
    .accessibilityLabel(question.title)
    .accessibilityIdentifier("question-sheet")
  }

  private func button(_ choice: QuestionPresentation.Answer) -> some View {
    let button = Button(
      question.label(of: choice),
      role: choice == .dismiss ? .cancel : question.isDestructive ? .destructive : nil
    ) { give(choice) }
    .disabled(answering.isGiving || !asking)
    .focused($focused, equals: choice)
    .keyboardShortcut(shortcut(of: choice))
    // macOS starts the keyboard on the first button that can take it, and neither
    // `.defaultFocus` nor a write to the focus state moves it from there. So a button that
    // loses something cannot take it until another one has; Tab then reaches it.
    return styled(button, question.kind(of: choice))
      .skippingKeyboardFocus(!keyboard.takes(choice, of: question))
  }

  @ViewBuilder private func styled(
    _ button: some View, _ kind: QuestionPresentation.ButtonKind
  ) -> some View {
    switch kind {
    case .primary: button.buttonStyle(.floatingPrimary)
    case .secondary: button.buttonStyle(.floatingSecondary)
    case .destructive: button.buttonStyle(.floatingDanger)
    }
  }

  /// The shortcut the button itself takes. A button takes one, so Escape is given above.
  private func shortcut(of choice: QuestionPresentation.Answer) -> KeyboardShortcut? {
    let keys = question.keys(of: choice)
    if keys.contains(.returnKey) { return .defaultAction }
    return keys.contains(.commandDelete) ? KeyboardShortcut(.delete, modifiers: .command) : nil
  }

  private func give(_ choice: QuestionPresentation.Answer) {
    guard answering.begin(asking: asking, repeatedKey: NSEvent.currentIsRepeatedKey) else {
      return
    }
    Task {
      await answer(choice)
      answering.end()
    }
  }
}

/// The same surface for a question put outside the view tree (`QuitDelegate`).
@MainActor func questionContent(
  _ question: QuestionPresentation,
  answer: @escaping @MainActor (QuestionPresentation.Answer) async -> Void
) -> some View {
  QuestionSheet(question: question, asking: true, answer: answer)
}

private struct QuestionSheetHost: ViewModifier {
  let question: QuestionPresentation?
  let answer: @MainActor (QuestionPresentation.Answer) async -> Void

  func body(content: Content) -> some View {
    // Keyed on the question's identity: one shown in place of another is a sheet of its own,
    // which macOS gives the keyboard as it does any new one.
    content.appSheet(item: Binding(get: { question }, set: { _ in })) { shown in
      // The words as they are now; nil while the sheet goes away with its last ones.
      let current = question?.id == shown.id ? question : nil
      QuestionSheet(question: current ?? shown, asking: current != nil, answer: answer)
    }
  }
}

extension View {
  /// Asks `question` in a sheet while there is one. The state that makes the question decides when
  /// the sheet shows, so an answer must change that state.
  func questionSheet(
    _ question: QuestionPresentation?,
    answer: @escaping @MainActor (QuestionPresentation.Answer) async -> Void
  ) -> some View {
    modifier(QuestionSheetHost(question: question, answer: answer))
  }

  /// Closes a form sheet on Escape (or when Cancel sets `asking`): at once while unchanged, or
  /// after asking "Discard your changes?" when a field differs from what the sheet opened with.
  func confirmsDiscardOnClose(
    _ sheetId: String, hasChanges: Bool, canClose: Bool = true,
    asking: Binding<Bool>, close: @escaping () -> Void
  ) -> some View {
    modifier(
      ConfirmDiscardOnClose(
        sheetId: sheetId, hasChanges: hasChanges, canClose: canClose,
        asking: asking, close: close))
  }
}

private struct ConfirmDiscardOnClose: ViewModifier {
  let sheetId: String
  let hasChanges: Bool
  let canClose: Bool
  @Binding var asking: Bool
  let close: () -> Void

  func body(content: Content) -> some View {
    content
      .interactiveDismissDisabled(!canClose || hasChanges)
      .closesOnEscape {
        guard canClose else { return }
        if hasChanges { asking = true } else { close() }
      }
      .questionSheet(asking ? .discardingChanges(about: sheetId) : nil) { answer in
        asking = false
        if answer == .confirm { close() }
      }
  }
}
