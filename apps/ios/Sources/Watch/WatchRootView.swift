import SoyehtAvatar
import SoyehtProtocol
import SoyehtTheme
import SoyehtWatchRelay
import SwiftUI
import os

/// The conversation on the wrist: the face, what the avatar says, and the person's answers. Every
/// state it shows is `WatchCompanion`'s.
struct WatchRootView: View {
  let companion: WatchCompanion
  @State private var picking = false
  @State private var stage = WatchStage()

  var body: some View {
    NavigationStack {
      ScrollView {
        VStack(spacing: DesignTokens.Space.x6) {
          WatchFaceView(companion: companion, stage: stage)
          if let line = companion.statusLine {
            Text(line)
              .font(.footnote.weight(.semibold))
              .foregroundStyle(SoyehtThemeColors.warning)
              .multilineTextAlignment(.center)
          }
          if let notice = companion.notice {
            Text(notice).font(.footnote).foregroundStyle(SoyehtThemeColors.secondary)
          }
          if let ask = companion.ask { WatchAskView(companion: companion, ask: ask) }
          if let said = companion.speakingText
            ?? (companion.replyText.isEmpty ? nil : companion.replyText)
          {
            Text(said)
              .font(.footnote)
              .foregroundStyle(SoyehtThemeColors.ink)
              .frame(maxWidth: .infinity, alignment: .leading)
          }
          WatchControls(companion: companion)
        }
      }
      .containerBackground(SoyehtThemeColors.canvas, for: .navigation)
      .toolbar {
        ToolbarItem(placement: .topBarTrailing) {
          Button(
            companion.workspaces.first { $0.workspaceId == companion.selected }?.name ?? "Soyeht"
          ) {
            picking = true
          }
          .disabled(companion.workspaces.isEmpty)
        }
      }
      .sheet(isPresented: $picking) { WatchPickerView(companion: companion, isPresented: $picking) }
    }
    .onChange(of: companion.faceFolder, initial: true) { _, folder in stage.show(folder) }
  }
}

/// The text input, stop, and the answer kept after a failure. The system's own input (dictation,
/// scribble or keyboard) hands the app text; no microphone is opened here.
struct WatchControls: View {
  let companion: WatchCompanion

  var body: some View {
    VStack(spacing: DesignTokens.Space.x4) {
      if let unsent = companion.unsent {
        Text(unsent).font(.footnote).foregroundStyle(SoyehtThemeColors.secondary).lineLimit(3)
        Button("Send again") { Task { await companion.resend() } }.buttonStyle(WatchButtonStyle())
      }
      TextFieldLink(
        prompt: Text("Reply"),
        label: { Text("Reply").frame(maxWidth: .infinity) },
        onSubmit: { text in
          companion.inputOpen = false
          Task { await companion.send(text) }
        }
      )
      .buttonStyle(WatchButtonStyle())
      .simultaneousGesture(TapGesture().onEnded { companion.inputOpen = true })
      if companion.speaking || companion.working {
        Button("Stop") { Task { await companion.stop() } }.buttonStyle(WatchButtonStyle())
      }
    }
  }
}

/// The agent's question, with one button for each answer it offers.
struct WatchAskView: View {
  let companion: WatchCompanion
  let ask: WatchPermissionAsk

  /// An option that says no: the engine's own kinds, a later one's is not read as one.
  private func rejects(_ option: WatchPermissionOption) -> Bool {
    switch PermissionOptionKind(rawValue: option.kind) {
    case .reject_once, .reject_always: true
    default: false
    }
  }

  var body: some View {
    VStack(spacing: DesignTokens.Space.x4) {
      Text(ask.title).font(.footnote.weight(.semibold)).foregroundStyle(SoyehtThemeColors.ink)
      if !ask.detail.isEmpty {
        Text(ask.detail).font(.footnote).foregroundStyle(SoyehtThemeColors.secondary)
      }
      ForEach(ask.options, id: \.optionId) { option in
        Button(option.name) { Task { await companion.answer(option.optionId) } }
          .tint(rejects(option) ? SoyehtThemeColors.danger : SoyehtThemeColors.accent)
      }
    }
  }
}

/// The workspaces that have an avatar.
struct WatchPickerView: View {
  let companion: WatchCompanion
  @Binding var isPresented: Bool

  var body: some View {
    List(companion.workspaces, id: \.workspaceId) { workspace in
      Button(workspace.name) {
        isPresented = false
        Task { await companion.choose(workspace.workspaceId) }
      }
    }
  }
}

/// The look of a button on the wrist: the palette's face and ink, and the control radius.
struct WatchButtonStyle: ButtonStyle {
  func makeBody(configuration: Configuration) -> some View {
    configuration.label
      .font(.footnote.weight(.semibold))
      .foregroundStyle(SoyehtThemeColors.ink)
      .padding(DesignTokens.Space.x8)
      .frame(maxWidth: .infinity)
      .background(
        SoyehtThemeColors.face.opacity(configuration.isPressed ? 0.6 : 1),
        in: RoundedRectangle(cornerRadius: DesignTokens.Radius.control))
  }
}
