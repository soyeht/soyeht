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

  /// `ends` moved out to where no character of either text is cut: one that is stored in two
  /// halves, or a letter with an accent of its own.
  static func wholeCharacters(
    _ ends: (head: Int, tail: Int), _ old: String, _ new: String
  ) -> (head: Int, tail: Int) {
    var (head, tail) = ends
    var moved = true
    while moved {
      moved = false
      for text in [old as NSString, new as NSString] {
        if let cut = character(cutAt: head, in: text) { (head, moved) = (cut.location, true) }
        if let cut = character(cutAt: text.length - tail, in: text) {
          (tail, moved) = (text.length - NSMaxRange(cut), true)
        }
      }
    }
    return (head, tail)
  }

  /// The character that goes on both sides of `place`.
  private static func character(cutAt place: Int, in text: NSString) -> NSRange? {
    guard place > 0, place < text.length else { return nil }
    let character = text.rangeOfComposedCharacterSequence(at: place)
    return character.location < place ? character : nil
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
