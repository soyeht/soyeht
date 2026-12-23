import Foundation

/// Which engine each connection of a window may be (contract 22, section 3). The engine id is
/// what the other side claims: it is never the key of anything, only checked against what the
/// client itself recorded.
struct EngineIdentities {
  enum Holder: Hashable, Sendable {
    case local
    case machine(String)
  }

  struct Verdict: Equatable {
    let admission: EngineAdmission
    /// Connections that must end because this one is the engine they are: a route to a saved
    /// machine gives way to the local engine, and an `ssh` one to a paired one.
    let closes: [Holder]
  }

  private struct Entry {
    var route: EngineRouteKind
    var engineId: String?
  }

  private var entries: [Holder: Entry] = [:]

  mutating func add(_ holder: Holder, route: EngineRouteKind, recorded: String?) {
    entries[holder] = Entry(route: route, engineId: recorded)
  }

  mutating func remove(_ holder: Holder) { entries[holder] = nil }

  /// Records `engineId` for a holder that answers with another id than the one recorded, once the
  /// person confirmed it.
  mutating func replace(_ holder: Holder, with engineId: String) {
    entries[holder]?.engineId = engineId
  }

  /// Whether a connection that is not an `ssh` one already reaches `engineId`: the local engine, or
  /// a paired machine.
  func holds(_ engineId: String, otherThan route: EngineRouteKind) -> Bool {
    entries.values.contains { $0.engineId == engineId && $0.route != route }
  }

  func recorded(_ holder: Holder) -> String? { entries[holder]?.engineId }

  /// Each engine a holder of `order` has recorded, once, with the holder whose connection stays when
  /// two name it: the local one, then a paired one, then the first of the list.
  func engines(in order: [Holder]) -> [(holder: Holder, engineId: String)] {
    let recorded = order.compactMap { holder in
      entries[holder].flatMap { entry in
        entry.engineId.map { (holder: holder, engineId: $0, route: entry.route) }
      }
    }
    let ranked = [EngineRouteKind.local, .paired, .ssh].flatMap { route in
      recorded.filter { $0.route == route }
    }
    return recorded.filter { one in
      ranked.first { $0.engineId == one.engineId }?.holder == one.holder
    }.map { ($0.holder, $0.engineId) }
  }

  /// The verdict on `engineId`, claimed by `holder`; it is recorded when admitted.
  mutating func admit(_ engineId: String, holder: Holder) -> Verdict {
    guard let entry = entries[holder] else { return Verdict(admission: .sameEngine, closes: []) }
    if holder != .local, let known = entry.engineId, known != engineId {
      return Verdict(admission: .changed, closes: [])
    }
    let same = entries.filter { $0.key != holder && $0.value.engineId == engineId }
    // Of two routes into one engine, the local one is never closed: it is the client's own. Then
    // an `ssh` one gives way to a paired one, which proved itself. Of two of a kind, the later.
    if holder != .local
      && (entry.route == .ssh && !same.isEmpty || same.values.contains { $0.route != .ssh })
    {
      return Verdict(admission: .sameEngine, closes: [])
    }
    entries[holder]?.engineId = engineId
    return Verdict(admission: .admitted, closes: Array(same.keys))
  }
}
