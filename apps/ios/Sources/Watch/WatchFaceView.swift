import SoyehtAvatar
import SoyehtProtocol
import SoyehtTheme
import SoyehtWatchRelay
import SwiftUI
import os

/// The stage of the face being shown: made again when the package changes, and sized for a watch
/// (contract 21 section 8: the package is the phone's, reduced as it loads).
@MainActor @Observable
final class WatchStage {
  private(set) var model: AvatarStageModel?
  private var folder: URL?

  func show(_ folder: URL?) {
    guard folder != self.folder else { return }
    self.folder = folder
    model = folder.map {
      AvatarStageModel(
        folder: $0,
        settings: AvatarStageSettings(
          logger: watchLogger, maxSide: ClientPolicy.watchFaceMaxSide,
          interval: ClientPolicy.watchFaceIdleSeconds,
          speakingInterval: ClientPolicy.watchFaceSpeakingSeconds))
    }
  }

  func reload() {
    let current = folder
    folder = nil
    show(current)
  }
}

/// The face: it follows the companion's mood, hears the sentence that plays, holds still when it
/// cannot reach the phone and does not draw while the watch is dimmed.
struct WatchFaceView: View {
  let companion: WatchCompanion
  let stage: WatchStage
  @Environment(\.isLuminanceReduced) private var dimmed

  var body: some View {
    Group {
      if let model = stage.model {
        if let failure = model.failureText {
          VStack(spacing: DesignTokens.Space.x4) {
            Text(failure)
              .font(.footnote)
              .foregroundStyle(SoyehtThemeColors.secondary)
              .multilineTextAlignment(.center)
            Button("Try again") { stage.reload() }.buttonStyle(WatchButtonStyle())
          }
        } else {
          AvatarStageView(model: model, visible: !dimmed)
            .onAppear {
              model.voice = {
                companion.voiceHeard().map {
                  AvatarStageVoice(position: $0.position, level: $0.level)
                }
              }
            }
            .onChange(of: companion.mood, initial: true) { _, mood in
              model.state = AvatarState(rawValue: mood.rawValue) ?? .idle
            }
            .onChange(of: companion.isStill, initial: true) { _, still in model.holdsStill = still }
            // A new model is a new view: the stage starts, and the old one stops, in its own
            // appearance, and the voice, the state and the stillness are set for it.
            .id(ObjectIdentifier(model))
        }
      } else {
        Text("No face yet").font(.footnote).foregroundStyle(SoyehtThemeColors.secondary)
      }
    }
    .frame(maxWidth: .infinity)
  }
}
