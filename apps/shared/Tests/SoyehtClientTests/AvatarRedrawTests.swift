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
  var pose = AvatarPose()
  pose.rot = try step.number("rot")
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
  #expect(abs(try file.number("weightTolerance") - AvatarRedraw.weightTolerance) < 1e-12)
  for item in ContractVector.cases(file, "cases") {
    let name = try item.text("name")
    var redraw = AvatarRedraw()
    for (index, step) in (item["steps"].array ?? []).enumerated() {
      let drawn = redraw.needsPicture(try frame(step), dt: try step.number("dt"))
      #expect(drawn == step["draw"].bool, "\(name) / step \(index)")
    }
  }
}

/// A minute of an idle face, drawn at every step (the stage before this change) and as the rule
/// draws it: what a person sees is the last picture drawn.
private struct IdleMinute {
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
  /// pictures that are drawn one after the other with nothing but the pose between them.
  var worstJump = 0.0
}

/// How far the pose of `b` moves the face from where the pose of `a` has it, at the furthest of a
/// grid of points, in pixels of a picture `scale` times the canvas.
private func jump(
  _ warp: AvatarWarp, from a: AvatarPose, to b: AvatarPose, canvas: Double, scale: Double
)
  -> Double
{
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

private func idleMinute(canvas: Int, side: Int, seed: UInt64, seconds: Int = 20) throws
  -> IdleMinute
{
  let made = try AvatarFixture.make(canvas: canvas)
  let loaded = AvatarLoadedPackage(package: made.package, images: made.images)
  let renderer = try loaded.renderer(maxSide: side)
  var runtime = AvatarRuntime(package: made.package, tune: AvatarTune(), seed: seed)
  var redraw = AvatarRedraw()
  var shown: [UInt8] = []
  var shownPose = AvatarPose()
  var previous: AvatarFrame?
  var result = IdleMinute()
  for _ in 0..<(30 * seconds) {
    let frame = runtime.step(dt: 1.0 / 30, state: .idle, audio: nil)
    let exact = renderer.render(frame).pixels
    result.steps += 1
    if redraw.needsPicture(frame, dt: 1.0 / 30) {
      if let previous, previous.acting.eye == frame.acting.eye {
        result.worstJump = max(
          result.worstJump,
          jump(
            made.package.warp, from: shownPose, to: frame.acting.pose, canvas: Double(canvas),
            scale: Double(side) / Double(canvas)))
      }
      shown = exact
      shownPose = frame.acting.pose
      result.drawn += 1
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

@Test func anIdleStretchDrawsAboutHalfTheFramesAndTheEyesAndMouthAreNeverLate() throws {
  let minute = try idleMinute(canvas: 128, side: 128, seed: 7)
  #expect(minute.steps == 600)
  // Blinks, glances and the settling of the mouth are drawn at the step they begin on; the sway
  // of the head and the breath are drawn every other step.
  #expect(minute.discreteSteps > 0)
  #expect(minute.discreteMisses == 0)
  #expect(minute.drawn <= minute.steps * 55 / 100)
  #expect(minute.drawn >= minute.steps * 45 / 100)
}

@Test func theLastPictureDrawnIsWithinAFewLevelsOfTheOneDrawnAtEveryStep() throws {
  // The head moves a fraction of a pixel in 1/30 s, so the picture of the step before is the
  // picture of this one to within a few levels of one channel, on a test face of stripes and
  // gradients that shows every shift (measured over three seeds of 20 s: 7 to 11), and no point
  // of the face is more than a fifth of a pixel from where the next picture puts it (0.15 to
  // 0.17 on a picture of 128 pixels, the same share of the picture on a larger one).
  for seed in [1, 7, 99] as [UInt64] {
    let minute = try idleMinute(canvas: 128, side: 128, seed: seed)
    #expect(minute.worstLevel <= 16, "seed \(seed): \(minute.worstLevel)")
    #expect(minute.worstJump <= 0.25, "seed \(seed): \(minute.worstJump)")
  }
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
