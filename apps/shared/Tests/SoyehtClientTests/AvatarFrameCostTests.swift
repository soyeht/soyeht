import Foundation
import Testing

@testable import SoyehtAvatar
@testable import SoyehtClient

/// The cost of a frame (the runtime's step, the renderer, and the `CGImage` the view draws) at the
/// sides a client draws, in the milliseconds of one thread's CPU time. It is a measurement, not a
/// check: it runs only when `SOYEHT_FRAME_COST` is set, and prints a line for each side. Run it
/// with the optimiser on, on a quiet host:
///
///     SOYEHT_FRAME_COST=1 swift test -Xswiftc -O --package-path apps/shared --filter frameCost
///
/// `SOYEHT_FRAME_CANVAS` (default 1024) is the canvas of the package, `SOYEHT_FRAME_SIDES` (default
/// `192,256,320,384,512`) the sides, and `SOYEHT_FRAME_COUNT` (default 900) the frames of each.
private enum FrameCost {
  static let environment = ProcessInfo.processInfo.environment

  static func cpuMilliseconds() -> Double {
    Double(clock_gettime_nsec_np(CLOCK_THREAD_CPUTIME_ID)) / 1e6
  }

  static func summary(_ costs: [Double]) -> String {
    let sorted = costs.sorted()
    let median = sorted[sorted.count / 2]
    let p95 = sorted[Int(Double(sorted.count) * 0.95)]
    return String(format: "median %.2f p95 %.2f", median, p95)
  }
}

@Test func frameCost() throws {
  let environment = FrameCost.environment
  guard environment["SOYEHT_FRAME_COST"] != nil else { return }
  let canvas = Int(environment["SOYEHT_FRAME_CANVAS"] ?? "") ?? 1024
  // The first 60 frames warm the buffers and are not counted: fewer would measure nothing.
  let frames = max(Int(environment["SOYEHT_FRAME_COUNT"] ?? "") ?? 900, 61)
  let sides = (environment["SOYEHT_FRAME_SIDES"] ?? "192,256,320,384,512")
    .split(separator: ",").compactMap { Int($0) }
  let made = try AvatarFixture.make(canvas: canvas)
  for side in sides {
    let start = FrameCost.cpuMilliseconds()
    let renderer = try AvatarRenderer(package: made.package, images: made.images, maxSide: side)
    let loaded = FrameCost.cpuMilliseconds() - start
    var runtime = AvatarRuntime(package: made.package, tune: AvatarTune(), seed: 7)
    var costs: [Double] = []
    var time = 0.0
    for index in 0..<frames {
      time += 1.0 / 30
      let before = FrameCost.cpuMilliseconds()
      let level = -30 + 20 * sin(time * 9)
      let frame = runtime.step(
        dt: 1.0 / 30, state: .speaking, audio: AvatarAudio(position: time, db: level))
      _ = renderer.render(frame).cgImage
      // The first frames warm the buffers.
      if index >= 60 { costs.append(FrameCost.cpuMilliseconds() - before) }
    }
    print(
      "frame cost: canvas \(canvas) side \(renderer.outputSide), renderer made in "
        + String(format: "%.1f", loaded) + " ms, frame \(FrameCost.summary(costs)) ms")
  }
}
