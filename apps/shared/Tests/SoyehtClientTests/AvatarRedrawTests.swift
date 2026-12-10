import Foundation
import SoyehtAvatarRaster
import SoyehtProtocol
import Testing

@testable import SoyehtAvatar
@testable import SoyehtClient

/// `contracts/vectors/avatar-redraw.json`: when a frame the runtime stepped is drawn, which the
/// Windows and Linux app passes too.
private func frame(_ step: JsonValue) throws -> AvatarFrame {
  var visemes = [Double](repeating: 0, count: AvatarMorphWeights.visemeCount)
  visemes[1] = try step.number("mouth")
  visemes[7] = try step.number("mouthLdt")
  var pose = AvatarPose()
  pose.rot = try step.number("rot")
  pose.breath = try step.number("breath")
  pose.zoom = try step.number("zoom")
  return AvatarFrame(
    mouth: AvatarParams(o: 0, w: 0.5, r: 0, c: 0, f: 0),
    weights: AvatarMorphWeights(visemes: visemes),
    acting: AvatarActingFrame(
      pose: pose,
      eye: AvatarEye(
        gaze: try need(AvatarGaze(rawValue: step.text("gaze")), "gaze"),
        lid: try need(AvatarLid(rawValue: step.text("lid")), "lid"),
        soft: try need(step["soft"].bool, "soft")),
      state: try need(AvatarState(rawValue: step.text("state")), "state")))
}

@Test func aFrameIsDrawnWhenTheSharedVectorSaysSo() throws {
  let file = try ContractVector.load("avatar-redraw")
  #expect(try file.number("slowAfter") == AvatarRedraw.slowAfter)
  #expect(try file.number("settleAfterChange") == AvatarRedraw.settleAfterChange)
  #expect(abs(try file.number("weightTolerance") - AvatarRedraw.weightTolerance) < 1e-12)
  let cases = ContractVector.cases(file, "cases")
  #expect(cases.count >= 22)
  for item in cases {
    let name = try item.text("name")
    var redraw = AvatarRedraw()
    for (index, step) in (item["steps"].array ?? []).enumerated() {
      let drawn = redraw.needsPicture(try frame(step), dt: try step.number("dt"))
      #expect(drawn == step["draw"].bool, "\(name) / step \(index)")
    }
  }
}

/// What one run of a face, drawn at every step (the stage before this rule) and as the rule draws
/// it, shows: a person sees the last picture drawn.
private struct Run: Sendable {
  var steps = 0
  var drawn = 0
  /// The largest difference of one 8-bit channel between the picture shown and the one drawn at
  /// every step, over all pixels and steps.
  var worstLevel = 0
  /// Steps that changed the eyes, the state or the mouth, and in which the shown picture was not
  /// the drawn one.
  var discreteMisses = 0
  var discreteSteps = 0
  /// The furthest, in pixels of the picture, that any point of the face moves between two
  /// pictures that are drawn one after the other with a skipped step between them (nothing but
  /// the pose moved), and the furthest a skipped step is from the picture on screen.
  var worstJump = 0.0
  var worstSkipOffset = 0.0
}

/// How far the pose of `b` moves the face from where the pose of `a` has it, at the furthest of a
/// grid of points, in pixels of a picture `scale` times the canvas.
private func jump(
  _ warp: AvatarWarp, from a: AvatarPose, to b: AvatarPose, canvas: Double, scale: Double
) -> Double {
  var worst = 0.0
  for i in 0...15 {
    for j in 0...15 {
      let (x, y) = (canvas * Double(i) / 15, canvas * Double(j) / 15)
      let (p, q) = (warp.sourcePoint(pose: a, x: x, y: y), warp.sourcePoint(pose: b, x: x, y: y))
      worst = max(worst, hypot(p.x - q.x, p.y - q.y) * scale)
    }
  }
  return worst
}

/// Runs of the test face. A schedule says the state of each second; `Run` is measured over all of
/// them. The runs are made once, for all the tests that read them.
private let canvas = 96

private func run(seed: UInt64, states: [AvatarState], seconds: Int) throws -> Run {
  let made = try AvatarFixture.make(canvas: canvas)
  let loaded = AvatarLoadedPackage(package: made.package, images: made.images)
  let renderer = try loaded.renderer(maxSide: canvas)
  var runtime = AvatarRuntime(package: made.package, tune: AvatarTune(), seed: seed)
  var redraw = AvatarRedraw()
  var shown: [UInt8] = []
  var shownFrame: AvatarFrame?
  var skipped = 0
  var previous: AvatarFrame?
  var result = Run()
  for step in 0..<(30 * seconds) {
    let state = states[min(step / 30, states.count - 1)]
    let frame = runtime.step(dt: 1.0 / 30, state: state, audio: nil)
    let exact = renderer.render(frame).pixels
    result.steps += 1
    let moved = { (from: AvatarFrame) in
      jump(
        made.package.warp, from: from.acting.pose, to: frame.acting.pose, canvas: Double(canvas),
        scale: 1)
    }
    if redraw.needsPicture(frame, dt: 1.0 / 30) {
      if let shownFrame, skipped > 0, shownFrame.acting.eye == frame.acting.eye,
        shownFrame.acting.state == frame.acting.state
      {
        result.worstJump = max(result.worstJump, moved(shownFrame))
      }
      shown = exact
      shownFrame = frame
      skipped = 0
      result.drawn += 1
    } else if let shownFrame {
      skipped += 1
      result.worstSkipOffset = max(result.worstSkipOffset, moved(shownFrame))
    }
    if let previous,
      previous.acting.eye != frame.acting.eye || previous.acting.state != frame.acting.state
        || !AvatarRedraw.sameMouth(previous.weights, frame.weights)
    {
      result.discreteSteps += 1
      if shown != exact { result.discreteMisses += 1 }
    }
    previous = frame
    for (a, b) in zip(shown, exact) {
      result.worstLevel = max(result.worstLevel, abs(Int(a) - Int(b)))
    }
  }
  return result
}

private let idle = Result {
  try [UInt64]([1, 7]).map { try run(seed: $0, states: [.idle], seconds: 15) }
}
private let thinking = Result { try run(seed: 7, states: [.thinking], seconds: 10) }
private let listening = Result { try run(seed: 7, states: [.listening], seconds: 10) }
/// Every state in turn, one second each, so that the steps where the state changes are in it.
private let changing = Result {
  try run(
    seed: 3,
    states: [
      .idle, .listening, .thinking, .idle, .listening, .idle, .thinking, .listening, .idle,
      .thinking, .listening, .thinking, .idle, .listening, .thinking,
    ], seconds: 15)
}

@Test func anIdleFaceIsDrawnAboutEveryOtherStepAndTheEyesAndMouthAreNeverLate() throws {
  for run in try idle.get() + [try thinking.get()] {
    #expect(run.steps >= 300)
    // Blinks, glances and the settling of the mouth are drawn at the step they begin on; the
    // sway of the head and the breath are drawn every other step.
    #expect(run.discreteMisses == 0)
    #expect(run.drawn <= run.steps * 55 / 100)
    #expect(run.drawn >= run.steps * 45 / 100)
  }
  #expect(try idle.get().map(\.discreteSteps).min() ?? 0 > 0)
}

private func expectWithinTheBounds(_ run: Run) {
  #expect(run.worstLevel <= 12, "\(run.worstLevel)")
  #expect(run.worstJump <= 0.15, "\(run.worstJump)")
  #expect(run.worstSkipOffset <= 0.08, "\(run.worstSkipOffset)")
}

@Test func theLastPictureDrawnIsWithinAFewLevelsOfTheOneDrawnAtEveryStep() throws {
  // The head moves a fraction of a pixel in 1/30 s, so the picture of the step before is the
  // picture of this one to within a few levels of one channel on a test face of stripes and
  // gradients that shows every shift, and no point of the face is further from where the next
  // picture puts it, nor is a skipped step further from the picture on screen, than a small share
  // of the picture. Measured on a picture of 96 pixels, over two seeds of 15 s of idle and 10 s of
  // thinking: 8 levels, 0.12 pixels between pictures (0.6 on 512 pixels) and 0.06 pixels from a
  // skipped step (0.3 on 512). The bounds leave room.
  for run in try idle.get() + [try thinking.get()] { expectWithinTheBounds(run) }
}

@Test func aListeningFaceIsDrawnAtEveryStepThatMovedItAndSoIsTheOneThatDrew() throws {
  // The nods of listening are what is looked at: nothing is slowed, and the picture shown is
  // the picture drawn at every step.
  let run = try listening.get()
  #expect(run.worstLevel == 0)
  #expect(run.discreteMisses == 0)
  #expect(run.drawn >= run.steps * 95 / 100)
}

@Test func aFaceThatChangesStateIsNeverLateAtAChangeAndKeepsTheBoundWhereItIsSlowed() throws {
  let run = try changing.get()
  #expect(run.discreteSteps > 0)
  #expect(run.discreteMisses == 0)
  // Listening is drawn at every step, so only idle and thinking can be off by the pose.
  expectWithinTheBounds(run)
}

@Test func everyFrameOfASpeechIsDrawnAsBefore() throws {
  let made = try AvatarFixture.make(canvas: 128)
  var runtime = AvatarRuntime(package: made.package, tune: AvatarTune(), seed: 3)
  var redraw = AvatarRedraw()
  // Two seconds of a voice that rises and falls, at the 60 steps a second of speech.
  for step in 0..<120 {
    let level = 0.5 + 0.5 * sin(Double(step) * 0.4)
    let audio = AvatarAudio(position: Double(step) / 60, db: 20 * log10(max(level * 0.3, 1e-4)))
    let frame = runtime.step(dt: 1.0 / 60, state: .speaking, audio: audio)
    let drawn = redraw.needsPicture(frame, dt: 1.0 / 60)
    #expect(drawn, "step \(step)")
  }
}
