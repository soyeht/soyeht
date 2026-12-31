import Foundation
import Observation
import SoyehtVoice

/// The "test voice" button of the avatar screen: speaks one sample line with the chosen voice, so
/// the person hears it before choosing it. It plays on the speaker alone, never opens the
/// microphone and leaves nothing running when it ends.
@MainActor @Observable public final class AvatarVoiceTest {
  public enum State: Equatable, Sendable {
    case idle
    case speaking
    case failed(String)
  }

  public private(set) var state = State.idle

  @ObservationIgnored private let makeAudio: @MainActor () -> any VoiceAudio
  @ObservationIgnored private var audio: (any VoiceAudio)?
  @ObservationIgnored private var task: Task<Void, Never>?
  /// Which start the running task belongs to, so one that was stopped never ends the next.
  @ObservationIgnored private var run = 0

  init(makeAudio: @escaping @MainActor () -> any VoiceAudio) {
    self.makeAudio = makeAudio
  }

  public var isSpeaking: Bool { state == .speaking }

  func fail(_ reason: String) { reset(to: .failed(reason)) }

  /// Starts the sample, or stops it when it is speaking.
  func toggle(
    speaking text: String, with synthesizer: any SpeechSynthesizing,
    options: SpeechSynthesisOptions
  ) {
    if isSpeaking {
      stop()
      return
    }
    state = .speaking
    run += 1
    let mine = run
    task = Task { [weak self] in
      do {
        let speech = try await synthesizer.synthesize(text, options: options)
        try Task.checkCancellation()
        guard let self else { return }
        let audio = self.makeAudio()
        self.audio = audio
        try audio.startPlayback()
        try await audio.play(speech) {}
        self.finish(.idle, of: mine)
      } catch is CancellationError {
        self?.finish(.idle, of: mine)
      } catch {
        self?.finish(.failed(error.localizedDescription), of: mine)
      }
    }
  }

  /// Cuts the sample short, and closes the screen's audio.
  public func stop() { reset(to: .idle) }

  private func reset(to next: State) {
    run += 1
    task?.cancel()
    audio?.stopPlayback()
    finish(next, of: run)
  }

  private func finish(_ next: State, of mine: Int) {
    guard mine == run else { return }
    audio?.stop()
    audio = nil
    task = nil
    state = next
  }
}
