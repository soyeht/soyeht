import AVFoundation
import Foundation
import Testing

@testable import SoyehtClient
@testable import SoyehtVoice

/// The speaker of a test: it opens no audio device, its clock moves when the test moves it, and it
/// can refuse to start.
@MainActor private final class FakeSpeechPlayer: SpeechPlayer {
  weak var delegate: (any AVAudioPlayerDelegate)?
  var currentTime: TimeInterval = 0
  var startable = true
  private(set) var isPlaying = false

  func prepareToPlay() -> Bool { startable }

  func play() -> Bool {
    isPlaying = startable
    return startable
  }

  /// Like the real player, it keeps its position when it stops.
  func stop() { isPlaying = false }
}

private let sentence = SynthesizedSpeech(samples: [0, 0, 0, 0], sampleRate: 8_000)

/// `play` on a task of its own, and whether it has returned: a test waits for that before it takes
/// the outcome, so a speech that never ends fails the test instead of hanging the run.
@MainActor private final class Speaking {
  private var returned = false
  private var task: Task<Void, any Error>?

  init(on session: VoiceAudioSession) {
    task = Task {
      defer { returned = true }
      try await session.play(sentence)
    }
  }

  func outcome() async throws {
    try #require(await settle { returned })
    try await task?.value
  }
}

@MainActor @Test func theSpeakerAlonePlaysAndItsPositionAdvancesWithNoAudioEngine() async throws {
  let player = FakeSpeechPlayer()
  let session = VoiceAudioSession(speakerNotifications: [], makePlayer: { _ in player })
  try session.startPlayback()
  #expect(!session.engineIsRunning)
  #expect(VoiceAudioSession.active == nil)
  #expect(!session.foreignCaptureActive)
  let speaking = Speaking(on: session)
  try await waitUntil { player.isPlaying }
  player.currentTime = 0.5
  #expect(session.playbackPosition == 0.5)
  player.currentTime = 1.25
  #expect(session.playbackPosition == 1.25)
  #expect(!session.engineIsRunning)
  session.stopPlayback()
  try await speaking.outcome()
  #expect(!player.isPlaying)
  #expect(session.playbackPosition == 0)
  session.stop()
  await #expect(throws: VoiceAudioError.notRunning) { try await Speaking(on: session).outcome() }
  #expect(!player.isPlaying)
}

@MainActor @Test func anInterruptionOfTheAudioEndsTheSpeechAndTellsTheLoop() async throws {
  // The audio session's notifications are iOS's: this one stands in for them.
  let interruption = Notification.Name("test.audio.interruption")
  let player = FakeSpeechPlayer()
  let session = VoiceAudioSession(
    speakerNotifications: [interruption], makePlayer: { _ in player })
  var told: [String] = []
  session.onFailure = { told.append($0) }
  try session.startPlayback()
  let speaking = Speaking(on: session)
  try await waitUntil { player.isPlaying }
  player.currentTime = 0.5
  NotificationCenter.default.post(name: interruption, object: nil)
  // The player is paused by the system and tells its delegate nothing: the speech still ends.
  try await speaking.outcome()
  #expect(told.count == 1)
  #expect(!player.isPlaying)
  #expect(session.playbackPosition == 0)
}

@MainActor @Test func aPlayerThatCannotStartIsAnErrorAndNotASentencePlayedInNoTime() async throws {
  let player = FakeSpeechPlayer()
  player.startable = false
  let session = VoiceAudioSession(speakerNotifications: [], makePlayer: { _ in player })
  try session.startPlayback()
  let speaking = Speaking(on: session)
  await #expect(throws: VoiceAudioError.noOutput) { try await speaking.outcome() }
  #expect(session.playbackPosition == 0)
}
