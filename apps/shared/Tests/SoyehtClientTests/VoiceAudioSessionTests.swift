import Foundation
import Testing

@testable import SoyehtClient
@testable import SoyehtVoice

@MainActor @Test func theSpeakerAloneStartsNoAudioEngineSoNoMicrophoneIsAsked() async throws {
  let session = VoiceAudioSession()
  try session.startPlayback()
  #expect(!session.engineIsRunning)
  #expect(VoiceAudioSession.active == nil)
  #expect(!session.foreignCaptureActive)
  // A speech plays, or is cut short on a host with no output, and ends: it never needs the engine.
  try await session.play(
    SynthesizedSpeech(samples: [Float](repeating: 0, count: 800), sampleRate: 16_000))
  #expect(!session.engineIsRunning)
  #expect(session.playbackPosition == 0)
  session.stop()
  await #expect(throws: VoiceAudioError.self) {
    try await session.play(SynthesizedSpeech(samples: [0], sampleRate: 16_000))
  }
}
