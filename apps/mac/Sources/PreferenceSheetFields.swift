import SoyehtClient
import SwiftUI

/// The top of a sheet of Preferences: what it is for, and Cancel.
struct PreferenceSheetHeader: View {
  let title: String
  let summary: String
  var canCancel = true
  let cancel: () -> Void

  var body: some View {
    HStack {
      VStack(alignment: .leading, spacing: MacTheme.Space.x2) {
        Text(title).font(MacTheme.ui(MacTheme.TypeScale.body, weight: .semibold))
        Text(summary).font(MacTheme.ui(MacTheme.TypeScale.caption))
          .foregroundStyle(MacTheme.secondary)
      }
      Spacer()
      Button("Cancel", action: cancel)
        .buttonStyle(.floatingSecondary)
        .disabled(!canCancel)
    }
  }
}

/// Why a sheet of Preferences could not do what was asked, if it could not.
struct PreferenceSheetFailure: View {
  let text: String?

  var body: some View {
    if let text {
      Text(text).font(MacTheme.ui(MacTheme.TypeScale.small, weight: .semibold))
        .foregroundStyle(MacTheme.danger)
    }
  }
}

/// A text under its label in a sheet of Preferences: one line, or an editor of `lines`, which is small
/// unless it `fills` the height the sheet has left.
struct PreferenceSheetField: View {
  private let client: EngineClient
  private let label: String
  @Binding private var text: String
  private let prompt: String
  private let lines: Bool
  private let fills: Bool

  init(
    _ client: EngineClient, _ label: String, text: Binding<String>, prompt: String,
    lines: Bool = false, fills: Bool = false
  ) {
    self.client = client
    self.label = label
    _text = text
    self.prompt = prompt
    self.lines = lines
    self.fills = fills
  }

  var body: some View {
    VStack(alignment: .leading, spacing: MacTheme.Space.x4) {
      Text(label).font(MacTheme.ui(MacTheme.TypeScale.small, weight: .semibold))
        .foregroundStyle(MacTheme.secondary)
      if lines {
        editor
      } else {
        TextField(prompt, text: $text).textFieldStyle(.plain).floatingField()
          .keepsHostPathsOut(of: $text, for: client)
      }
    }
  }

  private var editor: some View {
    let height: CGFloat = 72
    return TextEditor(text: $text).font(MacTheme.mono(MacTheme.TypeScale.small))
      .scrollContentBackground(.hidden)
      .overlay(alignment: .topLeading) {
        if text.isEmpty {
          Text(prompt).font(MacTheme.mono(MacTheme.TypeScale.small))
            .foregroundStyle(MacTheme.muted)
            .padding(.horizontal, MacTheme.Space.x4).padding(.vertical, MacTheme.Space.x8)
            .allowsHitTesting(false)
        }
      }
      .floatingField(textArea: true)
      .frame(minHeight: height, maxHeight: fills ? .infinity : height)
      .keepsHostPathsOut(of: $text, for: client)
  }
}
