import Foundation
import SoyehtProtocol
import Testing

@testable import SoyehtClient

private func harness(_ entry: JsonValue) throws -> HarnessInfo {
  HarnessInfo(
    id: try need(entry["id"].string, "id"), name: try need(entry["name"].string, "name"),
    available: entry["available"].bool ?? false, installed: entry["installed"].bool,
    capabilities: [], options: [], authMethods: [],
    setupState: try entry["setupState"].string.map {
      try need(HarnessSetupState(rawValue: $0), "setupState")
    })
}

private func task(_ entry: JsonValue) throws -> TaskRecord {
  TaskRecord(
    workspaceId: try need(entry["workspaceId"].string, "workspaceId"),
    taskId: try need(entry["taskId"].string, "taskId"), title: "", description: "",
    mustNotChange: "", state: try need(TaskState(rawValue: entry["state"].string ?? ""), "state"),
    priority: .medium, ownerPaneId: entry["ownerPaneId"].string, dependencies: [],
    currentAttempt: 0, prContract: false, createdAt: "", createdBy: "", version: 1, phrase: "",
    raceId: entry["raceId"].string)
}

@Test func theLabelsAndTitlesOfARaceAreTheSharedVector() throws {
  let vector = try ContractVector.load("harness-race")
  for entry in ContractVector.cases(vector, "labels") {
    let prompt = try need(entry["prompt"].string, "prompt")
    #expect(HarnessRace.label(for: prompt) == entry["label"].string, "\(prompt)")
  }
  for entry in ContractVector.cases(vector, "titles") {
    let title = HarnessRace.title(
      label: try need(entry["label"].string, "label"),
      harness: try need(entry["harness"].string, "harness"))
    #expect(title == entry["title"].string)
  }
}

@Test func theHarnessesARaceCanStartAreTheReadyOnesOfTheSharedVector() throws {
  let vector = try ContractVector.load("harness-race")
  for entry in ContractVector.cases(vector, "candidates") {
    let found = HarnessRace.candidates(try need(entry["harnesses"].array, "harnesses").map(harness))
    #expect(
      found.map(\.id) == (try ContractVector.strings(entry["ids"], "ids")), "\(entry["name"])")
  }
  for entry in ContractVector.cases(vector, "start") {
    let can = HarnessRace.canStart(
      prompt: try need(entry["prompt"].string, "prompt"),
      selected: try need(entry["selected"].int, "selected"))
    #expect(can == entry["canStart"].bool, "\(entry)")
  }
}

@Test func keepingOnePaneOfARaceIsThePlanOfTheSharedVector() throws {
  let vector = try ContractVector.load("harness-race")
  for entry in ContractVector.cases(vector, "keep") {
    let tasks = try need(entry["tasks"].array, "tasks").map(task)
    let plan = HarnessRace.Index(tasks).keepPlan(
      keeping: try need(entry["keeping"].string, "keeping"))
    let name = entry["name"].string ?? "?"
    guard case .object = entry["plan"] else {
      #expect(plan == nil, "\(name)")
      continue
    }
    #expect(plan?.raceId == entry["plan"]["raceId"].string, "\(name)")
    #expect(plan?.keptTaskId == entry["plan"]["keptTaskId"].string, "\(name)")
    #expect(
      plan?.others.map(\.taskId)
        == (try ContractVector.strings(entry["plan"]["cancelTaskIds"], "ids")),
      "\(name)")
    #expect(
      plan?.closePaneIds == (try ContractVector.strings(entry["plan"]["closePaneIds"], "ids")),
      "\(name)")
    if let confirm = entry["confirm"].string { #expect(plan?.confirmTitle == confirm, "\(name)") }
  }
}

@Test func selectedHarnessesExcludeThoseNoLongerReady() {
  let ready = HarnessRace.candidates([
    HarnessInfo(
      id: "a", name: "Alpha", available: true, installed: true, capabilities: [], options: [],
      authMethods: [], setupState: HarnessSetupState(rawValue: "ready")),
    HarnessInfo(
      id: "b", name: "Beta", available: false, installed: true, capabilities: [], options: [],
      authMethods: [], setupState: HarnessSetupState(rawValue: "sign_in")),
    HarnessInfo(
      id: "c", name: "Charlie", available: true, installed: true, capabilities: [], options: [],
      authMethods: [], setupState: HarnessSetupState(rawValue: "ready")),
  ])
  let chosen: Set<String> = ["a", "b"]
  let kept = HarnessRace.selected(chosen, among: ready)
  #expect(kept.map(\.id) == ["a"])
  #expect(!HarnessRace.canStart(prompt: "Fix it", selected: kept.count))
}

private func harness(_ id: String, ready: Bool = true) -> HarnessInfo {
  HarnessInfo(
    id: id, name: id.uppercased(), available: ready, installed: true, capabilities: [],
    options: [], authMethods: [],
    setupState: HarnessSetupState(rawValue: ready ? "ready" : "sign_in"))
}

@Test func togglingPrunesUnreadyHarnessesSoReturningOneCannotExceedMax() {
  let limit = ClientPolicy.raceMaxHarnesses
  let ids = (0...limit).map { "h\($0)" }
  let allReady = HarnessRace.candidates(ids.map { harness($0) })
  let readyIds = allReady.map(\.id)
  var chosen: Set<String> = []
  for id in readyIds.prefix(limit) {
    HarnessRaceSheet.toggle(id, in: &chosen, among: allReady)
  }
  #expect(chosen.count == limit)

  let dropped = readyIds[1]
  let withoutDropped = HarnessRace.candidates(ids.map { harness($0, ready: $0 != dropped) })
  HarnessRaceSheet.toggle(readyIds[limit], in: &chosen, among: withoutDropped)

  let selected = HarnessRace.selected(chosen, among: allReady)
  #expect(selected.map(\.id) == readyIds.filter { $0 != dropped })
  #expect(HarnessRace.canStart(prompt: "Fix it", selected: selected.count))
}

@Test func aRaceLeavesOutAnAgentWhosePackageWasNotAccepted() {
  func entry(
    _ id: String, state: HarnessSetupState, package: String?, locked: Bool? = nil
  ) -> HarnessInfo {
    HarnessInfo(
      id: id, name: id.uppercased(), available: true, installed: true, capabilities: [],
      options: [], authMethods: [], source: .built_in, setupState: state,
      package: package, packageLocked: locked)
  }

  let found = HarnessRace.candidates([
    entry("unchecked-unstarted", state: .not_checked, package: "pkg@1.0.0", locked: false),
    entry("unchecked-ready", state: .ready, package: "pkg@1.0.0", locked: false),
    entry("locked-unstarted", state: .not_checked, package: "locked@1.0.0", locked: true),
    entry("plain-unstarted", state: .not_checked, package: nil),
  ])

  #expect(found.map(\.id) == ["locked-unstarted", "plain-unstarted", "unchecked-ready"])
}
