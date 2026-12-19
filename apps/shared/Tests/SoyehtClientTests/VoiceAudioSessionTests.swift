import Foundation
import Testing

@testable import SoyehtClient
@testable import SoyehtVoice

private func silence(seconds: Double, sampleRate: Int = 16_000) -> SynthesizedSpeech {
  SynthesizedSpeech(
    samples: [Float](repeating: 0, count: Int(seconds * Double(sampleRate))), sampleRate: sampleRate
  )
}

/// A speech that outlasts any wait a loaded host can cause. The player runs on the audio thread
/// and keeps playing while the test waits for the main actor: a full run once held a test there
/// for longer than a 30 s speech lasts, which ended it and put its position back at zero.
private func longSpeech() -> SynthesizedSpeech {
  silence(seconds: 600, sampleRate: 8_000)
}

/// Waits until `condition` holds, for as long as a loaded host needs (a deadline that only a hung
/// player reaches), and says whether it did.
@MainActor private func wait(
  until condition: @MainActor () -> Bool, timeout: Duration = .seconds(120)
) async throws -> Bool {
  let deadline = ContinuousClock.now + timeout
  while !condition() {
    guard ContinuousClock.now < deadline else { return false }
    try await Task.sleep(for: .milliseconds(20))
  }
  return true
}

/// Waits until the speech has been heard from its start.
@MainActor private func waitUntilHeard(_ session: VoiceAudioSession) async throws -> Double {
  _ = try await wait { session.playbackPosition > 0.05 }
  return session.playbackPosition
}

@MainActor @Test func theSpeakerAlonePlaysAndItsPositionAdvancesWithNoAudioEngine() async throws {
  let session = VoiceAudioSession()
  try session.startPlayback()
  #expect(!session.engineIsRunning)
  #expect(VoiceAudioSession.active == nil)
  #expect(!session.foreignCaptureActive)
  let playing = Task { try await session.play(longSpeech()) }
  let first = try await waitUntilHeard(session)
  #expect(first > 0.05)
  // The position moves on with the player's own clock, however late the test gets its turn.
  let advanced = try await wait { session.playbackPosition > first }
  #expect(advanced)
  session.stopPlayback()
  try await playing.value
  #expect(!session.engineIsRunning)
  #expect(session.playbackPosition == 0)
  session.stop()
  await #expect(throws: VoiceAudioError.self) { try await session.play(silence(seconds: 0.1)) }
}

@MainActor @Test func anInterruptionOfTheAudioEndsTheSpeechAndTellsTheLoop() async throws {
  // The audio session's notifications are iOS's: this one stands in for them.
  let interruption = Notification.Name("test.audio.interruption")
  let session = VoiceAudioSession(speakerNotifications: [interruption])
  var told: String?
  session.onFailure = { told = $0 }
  try session.startPlayback()
  let playing = Task { try await session.play(longSpeech()) }
  _ = try await waitUntilHeard(session)
  NotificationCenter.default.post(name: interruption, object: nil)
  // The player is paused by the system and tells its delegate nothing: the speech still ends.
  try await playing.value
  #expect(told != nil)
  #expect(session.playbackPosition == 0)
}
