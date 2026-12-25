import SoyehtClient
import SoyehtProtocol
import SwiftUI

/// A line under the header with a reason and a button: a conflict to compare, or a save that
/// failed and can be tried again, or edits the engine refused. Closing the tab is the tab bar's.
struct EditorBanner: View {
  let text: String
  /// Empty when there is nothing for the person to do but wait.
  let actionTitle: String
  var actionHelp = ""
  /// A second thing the person can do, before `actionTitle`.
  var retry: (() -> Void)?
  let action: () -> Void

  var body: some View {
    HStack(spacing: MacTheme.Space.x8) {
      Image(systemName: "exclamationmark.triangle.fill")
        .font(.system(size: MacTheme.TypeScale.control, weight: .semibold)).foregroundStyle(
          MacTheme.danger)
      Text(text)
        .font(MacTheme.ui(MacTheme.TypeScale.caption, weight: .semibold))
        .foregroundStyle(MacTheme.ink).lineLimit(2).help(text)
      Spacer(minLength: 0)
      if let retry {
        Button(ClientPolicy.tryAgain, action: retry)
          .font(MacTheme.ui(MacTheme.TypeScale.small, weight: .bold))
          .buttonStyle(.paneSecondary)
      }
      if !actionTitle.isEmpty {
        Button(actionTitle, action: action)
          .font(MacTheme.ui(MacTheme.TypeScale.small, weight: .bold))
          .buttonStyle(.paneSecondary).help(actionHelp)
      }
    }
    .padding(.horizontal, MacTheme.Space.x10).frame(minHeight: 34)
    .paneWell(radius: MacTheme.Radius.compact)
  }
}

/// Asked once before what the engine refused is given up. Return and Escape keep the text.
private struct EditorDiscardSheet: ViewModifier {
  let client: EngineClient
  let view: EditorFileView?

  func body(content: Content) -> some View {
    content.appSheet(
      isPresented: Binding(
        get: { view?.asksToDiscard == true }, set: { if !$0 { answer(discards: false) } })
    ) {
      VStack(alignment: .leading, spacing: MacTheme.Space.x18) {
        Text(ClientPolicy.editorDiscardQuestion)
          .font(MacTheme.ui(MacTheme.TypeScale.heading, weight: .semibold))
        Text(ClientPolicy.editorDiscardNote)
          .font(MacTheme.ui(MacTheme.TypeScale.control))
          .foregroundStyle(MacTheme.secondary)
        HStack(spacing: MacTheme.Space.x10) {
          Button(ClientPolicy.editorEditsDiscard, role: .destructive) { answer(discards: true) }
            .buttonStyle(.floatingDanger)
          Spacer()
          Button(ClientPolicy.editorDiscardKeep) { answer(discards: false) }
            .buttonStyle(.floatingPrimary)
            .keyboardShortcut(.defaultAction)
        }
      }
      .padding(MacTheme.Space.x18)
      .macSheetSurface(.editorDiscard)
      .closesOnEscape { answer(discards: false) }
      .accessibilityElement(children: .contain)
      .accessibilityIdentifier("editor-discard-sheet")
    }
  }

  private func answer(discards: Bool) {
    guard let view else { return }
    client.answerDiscardQuestion(in: view.file.fileId, discards: discards)
  }
}

extension View {
  /// Asks before the refused edits of `view` are discarded.
  func editorDiscardSheet(client: EngineClient, view: EditorFileView?) -> some View {
    modifier(EditorDiscardSheet(client: client, view: view))
  }
}
