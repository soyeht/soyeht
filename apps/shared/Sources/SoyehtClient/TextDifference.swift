import Foundation

/// How much two texts have in common at their ends: what lies between is what changed.
enum TextDifference {
  /// How many UTF-16 units both begin with, and how many both end with. The two do not overlap.
  static func ends(_ old: String, _ new: String) -> (head: Int, tail: Int) {
    let (before, after) = (units(of: old), units(of: new))
    let shorter = min(before.count, after.count)
    return before.withUnsafeBufferPointer { before in
      after.withUnsafeBufferPointer { after in
        guard let before = before.baseAddress, let after = after.baseAddress else { return (0, 0) }
        let (oldEnd, newEnd) = (before + (old as NSString).length, after + (new as NSString).length)
        let head = most(shorter) { memcmp(before, after, $0 * unit) == 0 }
        let tail = most(shorter - head) { memcmp(oldEnd - $0, newEnd - $0, $0 * unit) == 0 }
        return (head, tail)
      }
    }
  }

  private static let unit = MemoryLayout<unichar>.size

  private static func units(of text: String) -> [unichar] {
    let text = text as NSString
    var units = [unichar](repeating: 0, count: text.length)
    text.getCharacters(&units, range: NSRange(location: 0, length: text.length))
    return units
  }

  /// The most units, up to `limit`, that are the same: of fewer all are too.
  private static func most(_ limit: Int, areSame: (Int) -> Bool) -> Int {
    var (same, other) = (0, limit + 1)
    while other - same > 1 {
      let middle = (same + other) / 2
      if areSame(middle) { same = middle } else { other = middle }
    }
    return same
  }
}
