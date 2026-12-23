import Testing

@testable import SoyehtClient

@Suite struct EngineIdentitiesRules {
  private typealias Holder = EngineIdentities.Holder

  private func identities(
    _ routes: [(String, EngineRouteKind, String?)] = []
  ) -> EngineIdentities {
    var identities = EngineIdentities()
    identities.add(.local, route: .local, recorded: nil)
    for (id, route, recorded) in routes {
      identities.add(.machine(id), route: route, recorded: recorded)
    }
    return identities
  }

  @Test func theFirstIdIsRecordedAndAnotherOneLaterIsAChangedEngine() {
    var identities = identities([("a", .ssh, nil)])
    #expect(identities.admit("e1", holder: .machine("a")).admission == .admitted)
    #expect(identities.recorded(.machine("a")) == "e1")
    #expect(identities.admit("e1", holder: .machine("a")).admission == .admitted)
    #expect(identities.admit("e2", holder: .machine("a")).admission == .changed)
    // Nothing is recorded for the claim that was refused, until the person confirms it.
    #expect(identities.recorded(.machine("a")) == "e1")
    identities.replace(.machine("a"), with: "e2")
    #expect(identities.admit("e2", holder: .machine("a")).admission == .admitted)
  }

  @Test func ofTwoRoutesIntoOneEngineAnSshOneIsTheOneClosed() {
    var identities = identities([
      ("a", .ssh, nil), ("b", .ssh, nil), ("p", .paired, nil), ("q", .paired, nil),
    ])
    #expect(identities.admit("e1", holder: .local).admission == .admitted)
    // An ssh route to the local engine is refused, and so is a second one to another ssh machine.
    #expect(identities.admit("e1", holder: .machine("a")).admission == .sameEngine)
    #expect(identities.admit("e2", holder: .machine("a")).admission == .admitted)
    #expect(identities.admit("e2", holder: .machine("b")).admission == .sameEngine)
    // A paired route to the same engine closes the ssh one, whichever came first.
    let paired = identities.admit("e2", holder: .machine("p"))
    #expect(paired == EngineIdentities.Verdict(admission: .admitted, closes: [.machine("a")]))
    // The local engine arrives with the id an ssh machine had recorded: that machine is closed.
    var late = self.identities([("a", .ssh, "e9")])
    #expect(
      late.admit("e9", holder: .local)
        == EngineIdentities.Verdict(admission: .admitted, closes: [.machine("a")]))
    // Two engines that proved themselves are never merged either.
    #expect(identities.admit("e1", holder: .machine("q")).admission == .sameEngine)
  }

  @Test func anEngineTwoHoldersNameIsGivenOnceByTheOneThatStaysAndOneNeverMetByNone() {
    let identities = identities([
      ("route", .ssh, "x"), ("pair", .paired, "x"), ("unmet", .ssh, nil), ("one", .ssh, "y"),
      ("two", .ssh, "y"),
    ])
    let given = identities.engines(
      in: [.local] + ["route", "pair", "unmet", "one", "two"].map { .machine($0) })
    #expect(given.map(\.holder) == [.machine("pair"), .machine("one")])
    #expect(given.map(\.engineId) == ["x", "y"])
  }

  @Test func theLocalEngineIsNeverTheOneClosed() {
    // A paired machine saved with the id the local engine then answers with: the machine yields.
    var identities = identities([("p", .paired, "e1"), ("a", .ssh, "e1")])
    let verdict = identities.admit("e1", holder: .local)
    #expect(verdict.admission == .admitted)
    #expect(Set(verdict.closes) == [.machine("p"), .machine("a")])
  }
}
