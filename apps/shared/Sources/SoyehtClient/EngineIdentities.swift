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
    /// Connections that must end because this one is the engine they are: an `ssh` route that
    /// only claimed an id gives way to the local engine and to a paired one.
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

  /// The verdict on `engineId`, claimed by `holder`; it is recorded when admitted.
  mutating func admit(_ engineId: String, holder: Holder) -> Verdict {
    guard let entry = entries[holder] else { return Verdict(admission: .sameEngine, closes: []) }
    if holder != .local, let known = entry.engineId, known != engineId {
      return Verdict(admission: .changed, closes: [])
    }
    let same = entries.filter { $0.key != holder && $0.value.engineId == engineId }
    // Of two routes into one engine, an `ssh` one is always the one closed: the local engine is
    // the client's own and a paired engine proved itself. Of two `ssh` routes, the later.
    if entry.route == .ssh && !same.isEmpty || same.values.contains(where: { $0.route != .ssh }) {
      return Verdict(admission: .sameEngine, closes: [])
    }
    entries[holder]?.engineId = engineId
    return Verdict(admission: .admitted, closes: Array(same.keys))
  }
}
