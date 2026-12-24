/// How much two texts have in common at their ends: what lies between is what changed.
enum TextDifference {
  /// How many elements both begin with, and how many both end with. The two do not overlap.
  static func ends<Element: Equatable>(
    _ old: [Element], _ new: [Element]
  ) -> (head: Int, tail: Int) {
    let shorter = min(old.count, new.count)
    var tail = 0
    while tail < shorter, old[old.count - 1 - tail] == new[new.count - 1 - tail] {
      tail += 1
    }
    var head = 0
    while head < shorter - tail, old[head] == new[head] { head += 1 }
    return (head, tail)
  }
}
