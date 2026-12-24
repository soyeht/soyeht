import CoreGraphics
import Foundation
import SwiftUI
import Testing
import os

@testable import SoyehtAvatar
@testable import SoyehtClient

private let seen = AvatarSight(onScreen: true, appActive: true)
private let behind = AvatarSight(onScreen: true, appActive: false)
private let gone = AvatarSight(onScreen: false, appActive: true)
private let states: [AvatarState] = [.idle, .listening, .thinking, .speaking]

@Test func theRuleOfWhichFacesMoveAndHowFastIsThisTable() {
  let long = Double.infinity
  let table: [(AvatarState, AvatarSight, Bool, Bool, Double, AvatarPace)] = [
    (.idle, seen, false, false, long, .idle),
    (.idle, behind, false, false, long, .still),
    (.idle, seen, false, false, 0, .attentive),
    (.idle, behind, false, false, 1.4, .attentive),
    (.idle, behind, false, false, 1.5, .still),
    (.idle, seen, false, false, 1.5, .idle),
    (.listening, seen, false, false, long, .attentive),
    (.listening, behind, false, false, long, .attentive),
    (.thinking, seen, false, false, long, .attentive),
    (.thinking, behind, false, false, long, .attentive),
    (.speaking, seen, false, false, long, .speaking),
    (.speaking, behind, false, false, long, .speaking),
    (.idle, seen, true, false, long, .still),
    (.speaking, seen, true, false, long, .still),
    (.listening, behind, false, true, long, .still),
    (.idle, gone, false, false, 0, .none),
    (.speaking, gone, false, false, 0, .none),
    (.thinking, gone, true, true, long, .none),
  ]
  for (row, (state, sight, reduces, holds, since, pace)) in table.enumerated() {
    #expect(
      AvatarPace.of(
        state: state, sight: sight, reducesMotion: reduces, holdsStill: holds, sinceChange: since)
        == pace, "row \(row)")
  }
  // Three ways a face used to move with nobody to see it, from what a view knows to the timer.
  let room = CGSize(width: 100, height: 100)
  let gaps: [(CGSize, ScenePhase, Bool, AvatarPace)] = [
    // A phone's scene that is not the active one.
    (room, .inactive, false, .none),
    // A pane too small for the avatar.
    (.zero, .active, false, .none),
    // Reduce Motion.
    (room, .active, true, .still),
  ]
  let settings = AvatarStageSettings(
    logger: Logger(subsystem: "com.soyeht.next.tests", category: "avatar"))
  for (row, (size, scene, reduces, pace)) in gaps.enumerated() {
    let onScreen = AvatarSight.onScreen(
      visible: true, size: size, scene: scene, inactiveSceneHides: true)
    let made = AvatarPace.of(
      state: .idle, sight: AvatarSight(onScreen: onScreen, appActive: true),
      reducesMotion: reduces, holdsStill: false, sinceChange: .infinity)
    #expect(made == pace, "gap \(row)")
    #expect(made.interval(settings) == nil, "gap \(row)")
  }
  // Nothing unseen ever moves, whatever else holds.
  for state in states {
    for reduces in [false, true] {
      for since in [0, long] {
        let sight = AvatarSight(onScreen: false, appActive: reduces)
        #expect(
          AvatarPace.of(
            state: state, sight: sight, reducesMotion: reduces, holdsStill: false,
            sinceChange: since) == AvatarPace.none)
      }
    }
  }
}

@Test func aStageIsOnScreenWhenItsHostItsRoomAndItsSceneSaySo() {
  let room = CGSize(width: 100, height: 100)
  let table: [(Bool, CGSize, ScenePhase, Bool, Bool)] = [
    (true, room, .active, false, true),
    (true, room, .active, true, true),
    (false, room, .active, false, false),
    (true, .zero, .active, false, false),
    (true, CGSize(width: 100, height: 0), .active, false, false),
    (true, CGSize(width: 0, height: 100), .active, false, false),
    // A Mac's window is seen in a scene that is not the active one; a phone's is not.
    (true, room, .inactive, false, true),
    (true, room, .inactive, true, false),
    (true, room, .background, false, false),
    (true, room, .background, true, false),
  ]
  for (row, (visible, size, scene, hides, shown)) in table.enumerated() {
    #expect(
      AvatarSight.onScreen(visible: visible, size: size, scene: scene, inactiveSceneHides: hides)
        == shown, "row \(row)")
  }
}

@Test func theIntervalsOfThePacesAreTheStagesAndOneIdleRate() {
  let logger = Logger(subsystem: "com.soyeht.next.tests", category: "avatar")
  let standard = AvatarStageSettings(logger: logger)
  #expect(AvatarPace.none.interval(standard) == nil)
  #expect(AvatarPace.still.interval(standard) == nil)
  #expect(AvatarPace.idle.interval(standard) == 0.1)
  #expect(AvatarPace.attentive.interval(standard) == 1.0 / 30)
  #expect(AvatarPace.speaking.interval(standard) == 1.0 / 60)
  // A stage that is slower than the idle rate keeps its own pace.
  let slow = AvatarStageSettings(logger: logger, interval: 0.2)
  #expect(AvatarPace.idle.interval(slow) == 0.2)
}

/// A stage on the small test package, driven by a clock the test moves.
@MainActor private struct Stage {
  let clock = AvatarManualClock()
  let model: AvatarStageModel
  let viewer = UUID()

  init(seed: UInt64 = 1) throws {
    let made = try AvatarFixture.make(canvas: 64)
    model = AvatarStageModel(
      loaded: AvatarLoadedPackage(package: made.package, images: made.images), seed: seed,
      settings: AvatarStageSettings(
        logger: Logger(subsystem: "com.soyeht.next.tests", category: "avatar"), maxSide: 64),
      clock: AvatarStageClock(clock))
  }

  /// The clock's time, in seconds.
  var time: Double {
    let t = clock.now.offset.components
    return Double(t.seconds) + Double(t.attoseconds) * 1e-18
  }

  func show(appActive: Bool = true) { model.setViewing(viewer, true, appActive: appActive) }
  func hide() { model.setViewing(viewer, false) }

  /// Waits for the loop to have done what it was doing: it waits on the clock, or it ended.
  func settled() async throws {
    try await waitUntil { model.image != nil && (clock.sleepers == 1 || !model.isRunning) }
  }

  /// Runs the loop for `seconds` of the clock and counts the pictures it showed.
  func run(seconds: Double) async throws -> Int {
    let end = clock.now.advanced(by: .seconds(seconds))
    var shown = model.image
    var pictures = 0
    while model.isRunning, clock.now < end {
      clock.wake()
      try await waitUntil { clock.sleepers == 1 || !model.isRunning }
      if model.image !== shown {
        pictures += 1
        shown = model.image
      }
    }
    if clock.now < end { clock.pass(clock.now.duration(to: end)) }
    return pictures
  }

  /// A voice whose level follows `level` of the time.
  func speaks(_ level: @escaping @MainActor (Double) -> Float) {
    let clock = clock
    model.voice = {
      let t = clock.now.offset.components
      let now = Double(t.seconds) + Double(t.attoseconds) * 1e-18
      return AvatarStageVoice(position: now, level: level(now))
    }
  }
}

/// Pictures a second over ten seconds, after the face has settled into the state.
@MainActor private func rate(_ state: AvatarState, appActive: Bool) async throws -> Double {
  let stage = try Stage()
  stage.model.state = state
  if state == .speaking { stage.speaks { Float(0.15 + 0.14 * sin($0 * 25)) } }
  stage.show(appActive: appActive)
  try await stage.settled()
  _ = try await stage.run(seconds: AvatarPace.settleSeconds + 0.5)
  let pictures = try await stage.run(seconds: 10)
  stage.hide()
  return Double(pictures) / 10
}

@MainActor @Test func aWaitingFaceOfTheActiveAppIsDrawnTenTimesASecond() async throws {
  let drawn = try await rate(.idle, appActive: true)
  #expect((9.0...10.2).contains(drawn), "\(drawn)")
}

@MainActor @Test func aWaitingFaceOfAnAppThatIsNotActiveRestsWithNoTimer() async throws {
  let stage = try Stage()
  stage.show(appActive: false)
  try await stage.settled()
  #expect(!stage.model.isRunning && stage.clock.sleepers == 0)
  let rest = stage.model.shownFrame
  #expect(rest?.acting.eye == AvatarEye(gaze: .center, lid: .open, soft: false))
  #expect(rest?.weights.visemes.allSatisfy { $0 == 0 } == true)
  let atRest = try await stage.run(seconds: 30)
  #expect(atRest == 0)
  // The app comes to the front: the face lives again.
  stage.show(appActive: true)
  try await waitUntil { stage.clock.sleepers == 1 }
  let alive = try await stage.run(seconds: 5)
  #expect(alive >= 40)
  // And goes to rest at once when the person leaves for another app.
  stage.show(appActive: false)
  try await waitUntil { !stage.model.isRunning }
  #expect(stage.clock.sleepers == 0)
  #expect(stage.model.shownFrame?.acting.eye.lid == .open)
  stage.hide()
}

@MainActor @Test func aFaceThatSpeaksListensOrThinksMovesWhileTheAppIsNotActive() async throws {
  let speaking = try await rate(.speaking, appActive: false)
  #expect((55.0...60.2).contains(speaking), "\(speaking)")
  let listening = try await rate(.listening, appActive: false)
  #expect((28.0...30.2).contains(listening), "\(listening)")
  let thinking = try await rate(.thinking, appActive: false)
  #expect((13.0...22.0).contains(thinking), "\(thinking)")
}

@MainActor @Test func aFaceNobodySeesAsksForNoFrameAndKeepsNoTimerInAnyState() async throws {
  for state in states {
    let stage = try Stage()
    stage.model.state = state
    if state == .speaking { stage.speaks { _ in 0.3 } }
    stage.show()
    try await stage.settled()
    _ = try await stage.run(seconds: 1)
    stage.hide()
    #expect(!stage.model.isRunning, "\(state)")
    #expect(stage.clock.sleepers == 0, "\(state)")
    let held = stage.model.image
    let unseen = try await stage.run(seconds: 30)
    #expect(unseen == 0, "\(state)")
    // Nothing that changes while it is unseen starts it again.
    stage.model.state = state == .idle ? .thinking : .idle
    stage.model.reducesMotion = true
    stage.model.holdsStill = true
    try await Task.sleep(for: .milliseconds(50))
    #expect(!stage.model.isRunning && stage.clock.sleepers == 0, "\(state)")
    #expect(stage.model.image === held, "\(state)")
  }
}

@MainActor @Test func withReduceMotionAFaceIsOnePicturePerStateAndNoTimer() async throws {
  let stage = try Stage()
  stage.model.reducesMotion = true
  stage.show()
  try await stage.settled()
  for state in states {
    let before = stage.model.image
    stage.model.state = state
    try await waitUntil { !stage.model.isRunning }
    #expect((stage.model.image !== before) == (state != .idle), "\(state)")
    #expect(stage.model.shownFrame?.acting.eye.lid == .open)
    #expect(stage.clock.sleepers == 0)
    let more = try await stage.run(seconds: 30)
    #expect(more == 0, "\(state)")
  }
  stage.hide()
}

@MainActor @Test func aFaceThatStopsSpeakingBehindAnotherAppSettlesAndThenRests() async throws {
  let stage = try Stage()
  stage.model.state = .speaking
  stage.speaks { _ in 0.3 }
  stage.show(appActive: false)
  try await stage.settled()
  _ = try await stage.run(seconds: 1)
  stage.model.voice = nil
  stage.model.state = .idle
  try await waitUntil { stage.clock.sleepers == 1 }
  // The mouth closes through the frames in between, and then the face is still.
  let settling = try await stage.run(seconds: 1)
  #expect(settling >= 15, "\(settling)")
  _ = try await stage.run(seconds: 2)
  #expect(!stage.model.isRunning && stage.clock.sleepers == 0)
  #expect(stage.model.shownFrame?.weights.visemes.allSatisfy { $0 == 0 } == true)
  let atRest = try await stage.run(seconds: 30)
  #expect(atRest == 0)
  stage.hide()
}

@MainActor @Test func aWaitingFaceStartsToSpeakWithoutWaitingForItsNextSlowStep() async throws {
  let stage = try Stage()
  stage.show()
  try await stage.settled()
  _ = try await stage.run(seconds: 1)
  let (before, time) = (stage.model.image, stage.time)
  stage.speaks { _ in 0.3 }
  stage.model.state = .speaking
  // The clock does not move: only the change of state can have made this picture.
  try await waitUntil { stage.model.image !== before }
  #expect(stage.time == time)
  #expect(stage.model.shownFrame?.acting.state == .speaking)
  stage.hide()
}

/// The mouth of a voice that has been at `level` for a long time.
private func mouth(at level: Float) throws -> AvatarMorphWeights {
  let db = try #require(AvatarStageVoice(position: 0, level: level).audio.db)
  return AvatarMorphWeights(params: try #require(AvatarClip.energyTarget(db: db)))
}

private func distance(_ a: AvatarMorphWeights, _ b: AvatarMorphWeights) -> Double {
  zip(a.visemes, b.visemes).map { abs($0 - $1) }.max() ?? 0
}

@MainActor @Test func theFirstPictureOfAFaceSeenAgainWhileItSpeaksHasTheMouthOfThatMoment()
  async throws
{
  let (loud, soft): (Float, Float) = (0.3, 0.006)
  let stage = try Stage()
  stage.model.state = .speaking
  // Loud for the first two seconds, then soft.
  stage.speaks { $0 < 2 ? loud : soft }
  stage.show()
  try await stage.settled()
  _ = try await stage.run(seconds: 1.5)
  let before = try #require(stage.model.shownFrame?.weights)
  let (loudMouth, softMouth) = (try mouth(at: loud), try mouth(at: soft))
  #expect(distance(before, loudMouth) < 0.05)
  #expect(distance(before, softMouth) > 0.3)
  stage.hide()
  _ = try await stage.run(seconds: 5)
  let old = stage.model.image
  stage.show()
  try await waitUntil { stage.model.image !== old && stage.clock.sleepers == 1 }
  let first = try #require(stage.model.shownFrame?.weights)
  let off = distance(first, softMouth)
  #expect(off < 0.05, "\(off)")
  stage.hide()
}

@Test func aPictureThatStaysIsNeverOfABlinkAndAWaitingFaceLooksAhead() async throws {
  let made = try AvatarFixture.make(canvas: 64)
  let loaded = AvatarLoadedPackage(package: made.package, images: made.images)
  let settings = AvatarStageSettings(
    logger: Logger(subsystem: "com.soyeht.next.tests", category: "avatar"), maxSide: 64)
  for seed in UInt64(0)..<120 {
    let engine = try AvatarStageEngine(loaded: loaded, seed: seed, settings: settings)
    // Some seconds of life first, a different number for each seed: blinks and glances are
    // somewhere along the way.
    for _ in 0..<(20 + Int(seed)) {
      _ = await engine.frame(dt: 0.1, state: .idle, allowed: 1)
    }
    let picture = try #require(await engine.stillFrame(state: .idle))
    #expect(picture.frame.acting.eye.lid == .open, "seed \(seed)")
    #expect(picture.frame.acting.eye.gaze == .center, "seed \(seed)")
  }
}
