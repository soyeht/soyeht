import Foundation

/// Decides, for each frame the runtime steps, whether a new picture is drawn (contract 20,
/// section 6; `contracts/vectors/avatar-redraw.json`, which the Windows and Linux app passes too).
///
/// The runtime is stepped at the frame rate whatever this says: a blink, a glance or a word is
/// found at the step it begins on. Drawing is what costs (the warp of the whole picture, and the
/// system's colour conversion of every picture handed to the view), and most idle frames differ
/// from the one before only by the sway of the head and the breath, a fraction of a pixel in a
/// second. So a frame is drawn when
/// - there is none drawn yet;
/// - the eyes, the state or the mouth are not what the last picture drew (the mouth by more than
///   `weightTolerance` in any weight, half a level of an 8-bit pixel: the resting mouth settles
///   towards its drawing for seconds, and each of those frames would else be drawn);
/// - the avatar speaks and anything moved (the mouth is what is looked at: no slower pace);
/// - only the pose moved, and `slowAfter` seconds have passed since the last picture (15 a second
///   at a pace of 30 steps; 0.05 and not 1/15 so that a step that comes a little early or late
///   does not turn 15 into 10).
/// A frame equal to the last one drawn is never drawn again, and the picture is not given to the
/// view again.
struct AvatarRedraw: Sendable {
  /// The least time between two pictures that differ only by the pose, in seconds.
  static let slowAfter = 0.05
  /// How far a morph weight may be from the drawn one before the mouth is drawn again.
  static let weightTolerance = 0.5 / 255

  private var drawn: AvatarFrame?
  private var elapsed = 0.0

  /// Whether `frame`, `dt` seconds after the one before it, is drawn.
  mutating func needsPicture(_ frame: AvatarFrame, dt: Double) -> Bool {
    elapsed += dt.isFinite ? max(dt, 0) : 0
    guard let last = drawn else { return draw(frame) }
    if frame.acting.eye != last.acting.eye || frame.acting.state != last.acting.state
      || !Self.sameMouth(frame.weights, last.weights)
    {
      return draw(frame)
    }
    if frame.acting.pose == last.acting.pose { return false }
    if frame.acting.state == .speaking || elapsed >= Self.slowAfter { return draw(frame) }
    return false
  }

  private mutating func draw(_ frame: AvatarFrame) -> Bool {
    drawn = frame
    elapsed = 0
    return true
  }

  /// Whether two mouths are the same to a pixel.
  static func sameMouth(_ a: AvatarMorphWeights, _ b: AvatarMorphWeights) -> Bool {
    a.visemes.count == b.visemes.count
      && zip(a.visemes, b.visemes).allSatisfy { abs($0 - $1) <= weightTolerance }
  }
}
