import CoreGraphics
import Foundation
import SoyehtProtocol
import SoyehtTheme
import SwiftUI
import Testing
import os

@testable import SoyehtAvatar
@testable import SoyehtClient

private let states: [AvatarState] = [.idle, .listening, .thinking, .speaking]

@Test func theRuleOfWhichFacesMoveAndHowFastIsTheSharedVector() throws {
  let paces: [String: AvatarPace] = [
    "none": .none, "still": .still, "idle": .idle, "attentive": .attentive, "speaking": .speaking,
  ]
  let cases = ContractVector.cases(try ContractVector.load("avatar-pace"), "cases")
  #expect(cases.count >= 20)
  for item in cases {
    let name = try item.text("name")
    try ContractVector.expectKeys(
      item,
      [
        "name", "state", "onScreen", "appActive", "reducedMotion", "held", "sinceChange", "pace",
      ], name)
    let made = AvatarPace.of(
      state: try need(AvatarState(rawValue: item.text("state")), "state"),
      sight: AvatarSight(
        onScreen: try item.flag("onScreen"), appActive: try item.flag("appActive")),
      reducesMotion: try item.flag("reducedMotion"), holdsStill: try item.flag("held"),
      sinceChange: item["sinceChange"].double ?? .infinity)
    #expect(made == (try need(paces[item.text("pace")], "pace")), "\(name)")
  }
}

@Test func whatAViewKnowsSaysWhetherTheStageIsOnScreenAndItsAppActive() {
  let room = CGSize(width: 100, height: 100)
  // visible, room, scene, the host says active, an inactive scene is behind; on screen, active.
  let table: [(Bool, CGSize, ScenePhase, Bool, Bool, Bool, Bool)] = [
    (true, room, .active, true, false, true, true),
    (true, room, .active, true, true, true, true),
    (true, room, .active, false, false, true, false),
    (false, room, .active, true, false, false, true),
    (true, .zero, .active, true, false, false, true),
    (true, CGSize(width: 100, height: 0), .active, true, false, false, true),
    (true, CGSize(width: 0, height: 100), .active, true, false, false, true),
    // A Mac says by other means whether its app is active. A phone behind an alert, Control
    // Center or the app switcher still shows the stage, in an app that is not the active one.
    (true, room, .inactive, true, false, true, true),
    (true, room, .inactive, true, true, true, false),
    (true, room, .background, true, false, false, true),
    (true, room, .background, true, true, false, false),
  ]
  for (row, (visible, size, scene, host, behind, onScreen, active)) in table.enumerated() {
    #expect(
      AvatarSight.of(
        visible: visible, size: size, scene: scene, appActive: host,
        inactiveSceneIsBehind: behind) == AvatarSight(onScreen: onScreen, appActive: active),
      "row \(row)")
  }
}

@Test func theIntervalsOfThePacesAreThePolicysAndTheStages() {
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
  _ = try await stage.run(seconds: ClientPolicy.avatarSettleSeconds + 0.5)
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
  // And goes to rest at once when the person leaves for another app, where it is: the runtime is
  // not stepped further, so the head does not jump to another place.
  let engine = try await stage.model.engine()
  let moving = try #require(await engine.stepped)
  stage.show(appActive: false)
  try await waitUntil { !stage.model.isRunning }
  #expect(stage.clock.sleepers == 0)
  #expect(stage.model.shownFrame?.acting.eye.lid == .open)
  #expect(stage.model.shownFrame?.acting.pose == moving.acting.pose)
  stage.hide()
}

@MainActor @Test func behindAnotherAppAFaceThatSpeaksOrListensKeepsItsPaceAndOneThatThinksGoesSlow()
  async throws
{
  let speaking = try await rate(.speaking, appActive: false)
  #expect((55.0...60.2).contains(speaking), "\(speaking)")
  let listening = try await rate(.listening, appActive: false)
  #expect((28.0...30.2).contains(listening), "\(listening)")
  let thinking = try await rate(.thinking, appActive: false)
  #expect((7.0...10.2).contains(thinking), "\(thinking)")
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
  var shown = try #require(stage.model.shownFrame?.weights)
  let closed = AvatarMorphWeights(
    visemes: Array(repeating: 0, count: AvatarMorphWeights.visemeCount))
  let open = distance(shown, closed)
  #expect(open > 0.4, "\(open)")
  stage.model.voice = nil
  stage.model.state = .idle
  try await waitUntil { stage.clock.sleepers == 1 }
  // The mouth closes through the pictures in between, and the last one, which forces it closed,
  // finds it so already.
  var changes: [Double] = []
  while stage.model.isRunning {
    stage.clock.wake()
    try await waitUntil { stage.clock.sleepers == 1 || !stage.model.isRunning }
    let now = try #require(stage.model.shownFrame?.weights)
    changes.append(distance(now, shown))
    shown = now
  }
  #expect(changes.count >= 30, "\(changes.count)")
  #expect(try #require(changes.max()) < 0.75 * open, "\(changes.max() ?? 0) of \(open)")
  #expect(try #require(changes.last) < 0.1, "\(changes.last ?? 0)")
  #expect(shown == closed)
  #expect(stage.clock.sleepers == 0)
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
    // A face whose mouth is still open comes to rest with it closed.
    var open: AvatarStagePicture?
    while open == nil {
      open = await engine.frame(
        dt: 0.1, state: .idle, audio: AvatarAudio(position: 0.1, db: -10), allowed: 1)
    }
    #expect(open?.frame.weights.visemes.contains { $0 > 0.1 } == true, "seed \(seed)")
    let shut = try #require(await engine.stillFrame(state: .idle, resting: true))
    #expect(shut.frame.weights.visemes.allSatisfy { $0 == 0 }, "seed \(seed)")
    // Once where the face is, and once a second further on.
    for resting in [true, false] {
      let picture = try #require(await engine.stillFrame(state: .idle, resting: resting))
      #expect(picture.frame.acting.eye.lid == .open, "seed \(seed)")
      #expect(picture.frame.acting.eye.gaze == .center, "seed \(seed)")
    }
  }
}

/// Holds the engine's actor, so that a test can act while a picture is being asked for.
private final class EngineGate: Sendable {
  private let entered = OSAllocatedUnfairLock(initialState: false)
  private let release = DispatchSemaphore(value: 0)
  var isHeld: Bool { entered.withLock { $0 } }
  func open() { release.signal() }
  func block() {
    entered.withLock { $0 = true }
    release.wait()
  }
}

extension AvatarStageEngine {
  fileprivate func hold(_ gate: EngineGate) { gate.block() }
}

@MainActor @Test func aStillPictureThatNobodyWasShownIsMadeAgain() async throws {
  let stage = try Stage()
  stage.model.reducesMotion = true
  stage.show()
  try await stage.settled()
  try await waitUntil { !stage.model.isRunning }
  stage.hide()
  stage.model.state = .thinking
  let engine = try await stage.model.engine()
  let gate = EngineGate()
  let held = Task { await engine.hold(gate) }
  try await waitUntil { gate.isHeld }
  stage.show()
  // The loop has asked for the still picture and waits for the engine.
  try await waitUntil { !stage.model.unseen }
  let cancelled = try #require(stage.model.loop)
  stage.hide()
  gate.open()
  await held.value
  await cancelled.value
  stage.show()
  try await waitUntil { !stage.model.isRunning }
  #expect(stage.model.shownFrame?.acting.state == .thinking)
  stage.hide()
}

#if os(macOS)
  @MainActor @Test func aPaneWhoseFacePackageChangesStopsTheOldModelAndStartsTheNewOne()
    async throws
  {
    let (old, new) = (try Stage(), try Stage(seed: 2))
    let session = AvatarPaneSession(
      paneId: "p", workspaceId: "w", avatarId: "a1", host: AvatarPaneFakeHost(), stage: old.model,
      preferences: scratchDefaults("avatar-pace"),
      makeLoop: {
        VoiceLoopController(
          audio: FakeAudio(), recognizer: { LoopFakeRecognizer() }, synthesizer: FakeVoice(),
          activity: ScriptedActivity())
      })
    let (host, window) = offscreenHost(
      AvatarPaneStage(
        session: session,
        style: .pane(SoyehtThemeColorSet(palette: TerminalColorTheme.neoMilk.palette)),
        background: .clear
      ).environment(\.scenePhase, .active))
    /// SwiftUI reports a view's appearance on its own turns of the main loop.
    func laidOut(_ done: @MainActor () -> Bool) async throws {
      try await waitUntil {
        host.layoutSubtreeIfNeeded()
        return done()
      }
    }
    try await laidOut { old.model.isRunning }
    session.replaceStage(new.model)
    try await laidOut { new.model.isRunning && !old.model.isRunning }
    withExtendedLifetime(window) {}
    session.close()
    new.hide()
  }
#endif
