import SoyehtProtocol
import Testing

@testable import SoyehtClient

/// The cases of `contracts/vectors/readiness.json`, which the desktop client passes as well.
@Test func everySharedCaseGivesTheSameChecklist() throws {
  let cases = ContractVector.cases(try ContractVector.load("readiness"), "cases")
  #expect(cases.count >= 11)
  for item in cases {
    let name = item["name"].string ?? ""
    let result =
      item["result"] == .null ? nil : try item["result"].decoded(EngineReadinessResult.self)
    let checklist = ReadinessChecklist.make(
      connected: item["connected"].bool ?? false, result: result)
    let expected = item["expected"]
    #expect(
      checklist.rows == (try expected["rows"].decoded([ReadinessChecklist.Row].self)), "\(name)")
    #expect(checklist.complete == expected["complete"].bool, "\(name)")
    #expect(checklist.blockers == expected["blockers"].int, "\(name)")
    #expect(checklist.headline == expected["headline"].string, "\(name)")
  }
}

@Test func missingAgentsStopWarningOnceOneAgentIsReady() {
  let down = ReadinessChecklist.make(connected: false, result: nil)
  #expect(down.rows.map(down.warns(for:)) == [true])

  /// What warns of a missing required tool, a missing optional one and two agents.
  func warnings(firstAgentFound found: Bool) -> [Bool] {
    let items = [
      ReadinessItem(id: "git", name: "git", kind: .tool, required: true, found: false),
      ReadinessItem(id: "opt", name: "opt", kind: .tool, required: false, found: false),
      ReadinessItem(id: "a", name: "a", kind: .harness, required: false, found: found),
      ReadinessItem(id: "b", name: "b", kind: .harness, required: false, found: false),
    ]
    let result = EngineReadinessResult(system: .macos, items: items)
    let checklist = ReadinessChecklist.make(connected: true, result: result)
    return checklist.rows.filter { $0.kind != .engine }.map(checklist.warns(for:))
  }
  #expect(warnings(firstAgentFound: false) == [true, false, true, true])
  #expect(warnings(firstAgentFound: true) == [true, false, false, false])
}
