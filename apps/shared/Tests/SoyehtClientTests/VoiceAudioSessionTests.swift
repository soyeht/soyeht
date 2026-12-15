import Foundation
import Testing

@testable import SoyehtClient
@testable import SoyehtVoice

private func silence(seconds: Double) -> SynthesizedSpeech {
  SynthesizedSpeech(
    samples: [Float](repeating: 0, count: Int(seconds * 16_000)), sampleRate: 16_000)
}

/// Waits, for as long as a loaded host needs, until the speech has been heard from its start.
@MainActor private func waitUntilHeard(_ session: VoiceAudioSession) async throws -> Double {
  for _ in 0..<300 {
    if session.playbackPosition > 0.05 { return session.playbackPosition }
    try await Task.sleep(for: .milliseconds(20))
  }
  return session.playbackPosition
}

@MainActor @Test func theSpeakerAlonePlaysAndItsPositionAdvancesWithNoAudioEngine() async throws {
  let session = VoiceAudioSession()
  try session.startPlayback()
  #expect(!session.engineIsRunning)
  #expect(VoiceAudioSession.active == nil)
  #expect(!session.foreignCaptureActive)
  let playing = Task { try await session.play(silence(seconds: 30)) }
  let first = try await waitUntilHeard(session)
  try await Task.sleep(for: .milliseconds(100))
  #expect(first > 0.05 && session.playbackPosition > first)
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
  let playing = Task { try await session.play(silence(seconds: 30)) }
  _ = try await waitUntilHeard(session)
  NotificationCenter.default.post(name: interruption, object: nil)
  // The player is paused by the system and tells its delegate nothing: the speech still ends.
  try await playing.value
  #expect(told != nil)
  #expect(session.playbackPosition == 0)
}
