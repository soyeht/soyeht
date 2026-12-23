import SoyehtClient
import SwiftUI

/// One question (`QuestionPresentation`) on the flat surface of the app's sheets: one ink button,
/// Return for it, Escape for the answer that changes nothing. Only an answer takes it away.
private struct QuestionSheet: View {
  let question: QuestionPresentation
  let answer: (QuestionPresentation.Answer) -> Void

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
    // Escape, also when the answer that changes nothing is the primary button: a button takes
    // one keyboard shortcut, and that one takes Return.
    .background {
      Button(question.dismissTitle) { answer(.dismiss) }
        .keyboardShortcut(.cancelAction)
        .frame(width: 0, height: 0)
        .opacity(0)
        .focusable(false)
        .accessibilityHidden(true)
    }
    .interactiveDismissDisabled()
    .accessibilityElement(children: .contain)
    .accessibilityLabel(question.title)
    .accessibilityIdentifier("question-sheet")
  }

  @ViewBuilder private func button(_ choice: QuestionPresentation.Answer) -> some View {
    let kind = question.kind(of: choice)
    let button = Button(
      question.label(of: choice),
      role: choice == .dismiss ? .cancel : question.isDestructive ? .destructive : nil
    ) { answer(choice) }
    switch kind {
    case .primary: button.buttonStyle(.floatingPrimary).keyboardShortcut(.defaultAction)
    case .secondary: button.buttonStyle(.floatingSecondary)
    case .destructive: button.buttonStyle(.floatingDanger)
    }
  }
}

extension View {
  /// Asks `question` in a sheet while there is one. The state that makes the question decides when
  /// the sheet shows, so an answer must change that state.
  func questionSheet(
    _ question: QuestionPresentation?, answer: @escaping (QuestionPresentation.Answer) -> Void
  ) -> some View {
    sheet(isPresented: Binding(get: { question != nil }, set: { _ in })) {
      if let question { QuestionSheet(question: question, answer: answer) }
    }
  }
}
