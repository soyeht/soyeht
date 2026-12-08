import Foundation
import SoyehtProtocol
import Testing

@testable import SoyehtClient

private let frame = ClientPolicy.agentPartialFlushSeconds

/// Delivers frames `every` seconds apart, each costing `cpu` seconds of the main thread, and
/// returns the pacer with the clocks where the last frame left them.
private func paced(
  frames: Int, every: Double, cpu: Double, share: Double = AgentFramePacer.defaultShare
) -> (pacer: AgentFramePacer, wall: Double) {
  var pacer = AgentFramePacer(share: share)
  var wall = 100.0
  var used = 5.0
  for _ in 0..<frames {
    pacer.delivered(wall: wall, cpu: used)
    wall += every
    used += cpu
  }
  return (pacer, wall - every)
}

private func seconds(_ duration: Duration) -> Double {
  let parts = duration.components
  return Double(parts.seconds) + Double(parts.attoseconds) / 1e18
}

@Test func aFrameWaitsForTheDisplayWhileDrawingIsCheap() {
  // 1 ms of the main thread in each 16 ms frame is far under the share.
  let (pacer, wall) = paced(frames: 20, every: frame, cpu: 0.001)
  #expect(abs(seconds(pacer.wait(wall: wall)) - frame) < 1e-9)
  // Nothing delivered yet: the first partial update waits one frame.
  #expect(abs(seconds(AgentFramePacer().wait(wall: 0)) - frame) < 1e-9)
}

@Test func framesSpreadSoTheStreamTakesItsShareOfTheMainThread() {
  // Each frame costs 30 ms of the main thread: at a 25% share they are 120 ms apart.
  let (pacer, wall) = paced(frames: 20, every: 0.12, cpu: 0.03)
  #expect(abs(seconds(pacer.wait(wall: wall)) - 0.12) < 0.005)
  // The wait is what is left of the period, counted from the last frame.
  #expect(abs(seconds(pacer.wait(wall: wall + 0.1)) - 0.02) < 0.005)
  // A period already over: the next frame goes at the display's pace.
  #expect(abs(seconds(pacer.wait(wall: wall + 0.2)) - frame) < 1e-9)
}

@Test func aStreamStillMovesWhenAFrameCostsAlmostASecond() {
  let (pacer, wall) = paced(frames: 20, every: AgentFramePacer.longestPeriod, cpu: 0.9)
  #expect(seconds(pacer.wait(wall: wall)) <= AgentFramePacer.longestPeriod + 1e-9)
}

@Test func aPauseInTheStreamForgetsWhatTheFramesBeforeItCost() {
  var (pacer, wall) = paced(frames: 20, every: 0.12, cpu: 0.03)
  // The stream stops for a while, with the main thread busy elsewhere, and starts again.
  wall += 5
  pacer.delivered(wall: wall, cpu: 5 + 20 * 0.03 + 3)
  #expect(abs(seconds(pacer.wait(wall: wall + 0.001)) - frame) < 0.001)
}

@Test func theShareIsWhatBoundsTheMainThreadWhateverAFrameCosts() {
  for cost in [0.005, 0.02, 0.05] {
    var pacer = AgentFramePacer()
    var wall = 0.0
    var used = 0.0
    var busy = 0.0
    while wall < 30 {
      pacer.delivered(wall: wall, cpu: used)
      used += cost
      busy += cost
      wall += max(seconds(pacer.wait(wall: wall)), 0) + 0.0001
    }
    #expect(busy / wall <= AgentFramePacer.defaultShare + 0.05, "a frame of \(cost) s")
  }
}
