import SoyehtClient
import SwiftUI

/// One question (`QuestionPresentation`) on the flat surface of the app's sheets: one ink button,
/// and the keys the question names. Only an answer, or the state that asked, takes it away.
private struct QuestionSheet: View {
  let question: QuestionPresentation
  /// False while the sheet goes away: it still draws its last question and answers nothing.
  let asking: Bool
  let answer: @MainActor (QuestionPresentation.Answer) async -> Void
  /// An answer is being applied: another press waits for it.
  @State private var answering = false
  @FocusState private var focused: QuestionPresentation.Answer?
  /// Whether macOS, with keyboard navigation on, has given the keyboard to a button yet.
  @State private var keyboardStarted = false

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
    // shortcut is Return.
    .background {
      ForEach(question.answers.filter { question.keys(of: $0).contains(.escape) }, id: \.self) {
        choice in
        Button(question.label(of: choice)) { give(choice) }
          .keyboardShortcut(.cancelAction)
          .disabled(answering || !asking)
          .frame(width: 0, height: 0)
          .opacity(0)
          .focusable(false)
          .accessibilityHidden(true)
      }
    }
    .interactiveDismissDisabled()
    .onChange(of: focused) { _, now in
      if now != nil { keyboardStarted = true }
    }
    .accessibilityElement(children: .contain)
    .accessibilityLabel(question.title)
    .accessibilityIdentifier("question-sheet")
  }

  @ViewBuilder private func button(_ choice: QuestionPresentation.Answer) -> some View {
    let button = Button(
      question.label(of: choice),
      role: choice == .dismiss ? .cancel : question.isDestructive ? .destructive : nil
    ) { give(choice) }
    .disabled(answering || !asking)
    .focused($focused, equals: choice)
    .keyboardShortcut(shortcut(of: choice))
    // macOS starts the keyboard on the first button that can take it, and neither
    // `.defaultFocus` nor a write to the focus state moves it from there. So the button that
    // loses something cannot take it until another one has; Tab then reaches it.
    let skips = !question.takesKeyboard(choice, started: keyboardStarted)
    switch question.kind(of: choice) {
    case .primary: button.buttonStyle(.floatingPrimary)
    case .secondary: button.buttonStyle(.floatingSecondary)
    case .destructive: button.buttonStyle(.floatingDanger).skippingKeyboardFocus(skips)
    }
  }

  /// The shortcut the button itself takes. A button takes one, so Escape is given above.
  private func shortcut(of choice: QuestionPresentation.Answer) -> KeyboardShortcut? {
    let keys = question.keys(of: choice)
    if keys.contains(.returnKey) { return .defaultAction }
    return keys.contains(.commandDelete) ? KeyboardShortcut(.delete, modifiers: .command) : nil
  }

  private func give(_ choice: QuestionPresentation.Answer) {
    answering = true
    Task {
      await answer(choice)
      answering = false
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
  /// The last question asked, drawn while the sheet goes away.
  @State private var last: QuestionPresentation?

  func body(content: Content) -> some View {
    content
      .onChange(of: question, initial: true) { _, now in
        if let now { last = now }
      }
      .appSheet(isPresented: Binding(get: { question != nil }, set: { _ in })) {
        if let shown = question ?? last {
          // Another question is another sheet, so its keyboard starts over.
          QuestionSheet(question: shown, asking: question != nil, answer: answer)
            .id(shown.title)
        }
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
}
