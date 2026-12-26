import SoyehtClient
import SwiftUI

struct TaskField: View {
  let client: EngineClient
  let title: String
  @Binding var text: String

  var body: some View {
    VStack(alignment: .leading, spacing: MacTheme.Space.x14) {
      DialogFieldLabel(title: title)
      TextField("", text: $text).font(MacTheme.ui(MacTheme.TypeScale.label, weight: .semibold))
        .textFieldStyle(.plain).floatingField().keepsHostPathsOut(of: $text, for: client)
    }
  }
}

struct TaskEditor: View {
  let client: EngineClient
  let title: String
  @Binding var text: String
  var showsAccessories = false
  var accessoryAction: (() -> Void)? = nil

  var body: some View {
    VStack(alignment: .leading, spacing: MacTheme.Space.x14) {
      DialogFieldLabel(title: title)
      ZStack(alignment: .bottomLeading) {
        TextEditor(text: $text).font(MacTheme.ui(MacTheme.TypeScale.caption))
          .scrollContentBackground(.hidden)
          .padding(
            EdgeInsets(
              top: 8, leading: 10, bottom: showsAccessories ? 28 : 8, trailing: 10)
          )
          .keepsHostPathsOut(of: $text, for: client)
        if showsAccessories { editorAccessories }
      }.floatingField(textArea: true).frame(height: DesignTokens.Layout.taskEditorHeight)
    }
  }

  private var editorAccessories: some View {
    HStack(spacing: MacTheme.Space.x8) {
      if let accessoryAction {
        Button(action: accessoryAction) {
          Image(systemName: "paperclip").font(
            .system(size: MacTheme.TypeScale.label, weight: .medium))
        }.buttonStyle(.plain).help("Edit verification notes")
          .accessibilityLabel("Edit verification notes")
      } else {
        Image(systemName: "paperclip").font(
          .system(size: MacTheme.TypeScale.label, weight: .medium))
      }
      Image(systemName: "at").font(.system(size: MacTheme.TypeScale.label, weight: .medium))
    }
    .foregroundStyle(MacTheme.muted)
    .padding(.leading, MacTheme.Space.x14).padding(.bottom, MacTheme.Space.x10)
    .accessibilityHidden(accessoryAction == nil)
  }
}

struct DialogFieldLabel: View {
  let title: String

  var body: some View {
    Text(title).font(MacTheme.ui(MacTheme.TypeScale.small, weight: .semibold))
      .foregroundStyle(MacTheme.secondary)
  }
}

struct WorkspaceDefaultToggle: View {
  @Binding var isOn: Bool

  var body: some View {
    Button {
      isOn.toggle()
    } label: {
      HStack(spacing: MacTheme.Space.x6) {
        Text("Use workspace default")
          .font(MacTheme.ui(MacTheme.TypeScale.control, weight: .semibold))
        PreferenceToggle(isOn: isOn)
      }.foregroundStyle(MacTheme.secondary)
    }
    .buttonStyle(.plain).accessibilityValue(isOn ? "On" : "Off")
  }
}

struct DialogOptionLabel: View {
  let title: String
  let icon: String

  var body: some View {
    HStack(spacing: MacTheme.Space.x5) {
      Image(systemName: icon).font(.system(size: MacTheme.TypeScale.control, weight: .medium))
      Text(title).font(MacTheme.ui(MacTheme.TypeScale.control, weight: .semibold)).lineLimit(1)
      Image(systemName: "chevron.down").font(
        .system(size: MacTheme.TypeScale.small, weight: .medium)
      )
      .foregroundStyle(MacTheme.muted)
    }
    .foregroundStyle(MacTheme.secondary)
    .floatingField()
  }
}
