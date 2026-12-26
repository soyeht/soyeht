import Foundation
import SoyehtProtocol
import Testing

@testable import SoyehtClient

/// The cases of the `carrier` section of `contracts/vectors/move.json`, which the Rust carrier of the
/// Windows and Linux app passes as well: what the carrier sent to two scripted engines, in what
/// order, and how it ended.

private func describe(_ outcome: MoveOutcome) -> JsonValue {
  switch outcome {
  case .moved(let arrival):
    var moved = json("{\"kind\": \"moved\"}").with(
      "continuation", arrival.continuation.map { .string($0.rawValue) } ?? .null)
    if let reason = arrival.reason { moved = moved.with("reason", .string(reason)) }
    return moved
  case .refused(let refused):
    return json("{\"kind\": \"refused\"}")
      .with("side", .string(refused.side.rawValue))
      .with(
        "reasons",
        .array(
          refused.findings.map { finding in
            // A reason this build does not know is the one word `unknown`, in both carriers.
            if case .unknown = finding.reason { return .string("unknown") }
            return .string(finding.reason.rawValue)
          }))
  case .stopped(let cause, let tryAgain):
    let name: String
    switch cause {
    case .changedSinceCapture: name = "changed_since_prepare"
    case .artifactHash: name = "artifact_hash"
    case .notCommitted: name = "not_committed"
    case .cancelled: name = "cancelled"
    case .forced: name = "forced"
    case .released: name = "released"
    case .failed: name = "failed"
    }
    return json("{\"kind\": \"stopped\"}").with("tryAgain", .bool(tryAgain))
      .with("cause", .string(name))
  case .paused(.cancellingHere(let committed)):
    return json("{\"kind\": \"paused\"}").with("at", .string("cancelling_here"))
      .with("committed", .bool(committed))
  case .paused(let pause):
    let name: String
    switch pause {
    case .copying: name = "copying"
    case .nowhere: name = "nowhere"
    case .cannotFinish: name = "cannot_finish"
    case .tooSoon: name = "too_soon"
    case .cancelling: name = "cancelling"
    case .cancellingHere: name = "cancelling_here"
    case .committing: name = "committing"
    }
    return json("{\"kind\": \"paused\"}").with("at", .string(name))
  }
}

private func peer(_ name: String) -> MovePeer { MovePeer(engineId: "engine-\(name)", name: name) }

func moveChoice(_ scenario: JsonValue) -> MoveChoice {
  var choice = MoveChoice()
  choice.paneId = scenario["paneId"].string ?? ""
  choice.workspaceId = scenario["workspaceId"].string ?? ""
  choice.trustWorktree = true
  choice.continueWork = true
  return choice
}

/// A carrier over the two engines of a rig, which a case keeps for all its actions: what it learned
/// of an engine that did not answer is what a forced release is judged by.
func moveCarrier(_ rig: MoveRig, report: @escaping @Sendable (MoveReport) -> Void = { _ in })
  -> MoveCarrier
{
  MoveCarrier(
    source: MoveParty(machine: rig.source, peer: peer("laptop")),
    target: MoveParty(machine: rig.target, peer: peer("server")),
    time: MoveClock(world: rig.world), report: report)
}

/// Runs one action of a case and says how it ended.
func act(_ carrier: MoveCarrier, _ rig: MoveRig, _ scenario: JsonValue, _ action: String)
  async -> JsonValue
{
  await actWith(carrier, rig, scenario, moveChoice(scenario), action)
}

private func actWith(
  _ carrier: MoveCarrier, _ rig: MoveRig, _ scenario: JsonValue, _ choice: MoveChoice,
  _ action: String
) async -> JsonValue {
  if action.hasPrefix("wait:"), let millis = UInt64(action.dropFirst(5)) {
    rig.world.clock.withLock { $0 += millis }
    return json("{\"kind\": \"waited\"}")
  }
  let id = scenario["moveId"].string ?? ""
  // The person's hand on this call: each action has its own.
  let control = MoveControl()
  rig.world.control.withLock { $0 = control }
  switch action {
  case "check":
    switch await carrier.check(paneId: choice.paneId) {
    case .checked: return json("{\"kind\": \"checked\"}")
    case .stopped(let outcome): return describe(outcome)
    }
  case "run": return describe(await carrier.run(control, choice))
  case "finish":
    return describe(await carrier.finish(control, moveId: id, choice: choice, decision: .finish))
  case "cancel":
    return describe(await carrier.finish(control, moveId: id, choice: choice, decision: .cancel))
  case "force":
    return describe(await carrier.finish(control, moveId: id, choice: choice, decision: .force))
  case "cancelAlone":
    return describe(
      await carrier.finish(control, moveId: id, choice: choice, decision: .cancelAlone))
  case "forceAlone":
    return describe(
      await carrier.finish(control, moveId: id, choice: choice, decision: .forceAlone))
  default:
    Issue.record("unknown action \(action)")
    return .null
  }
}

/// The log as a case says it: parts are one entry, and their calls are told apart.
private func callsAndParts(_ rig: MoveRig) -> (calls: [String], parts: [String: [String]]) {
  var calls: [String] = []
  var parts: [String: [String]] = [:]
  var inParts = false
  for entry in rig.world.log.withLock({ $0 }) {
    let words = entry.call.split(separator: " ").map(String.init)
    let isPart = words.count > 1 && (words[1] == "move.part.get" || words[1] == "move.part.put")
    if !isPart {
      calls.append(entry.call)
      inParts = false
      continue
    }
    if !inParts {
      calls.append("parts")
      inParts = true
    }
    let step = String(words[1].dropFirst("move.part.".count)) + (entry.failed ? "!" : "")
    parts["\(words[2]) \(words[3])", default: []].append(step)
  }
  return (calls, parts)
}

private func strings(_ value: JsonValue) -> [String] { (value.array ?? []).compactMap(\.string) }

/// Runs `testCase`, in the form of the vector's cases, over `scenario`, and compares what the carrier
/// did with what the case says.
func expectCase(_ testCase: JsonValue, over scenario: JsonValue) async {
  let name = testCase["name"].string ?? "?"
  let rig = MoveRig(scenario: scenario, testCase: testCase)
  let carrier = moveCarrier(rig)
  let choice: MoveChoice
  if testCase["noChoice"].bool == true {
    var empty = MoveChoice()
    empty.paneId = scenario["paneId"].string ?? ""
    choice = empty
  } else {
    choice = moveChoice(scenario)
  }
  var outcomes: [JsonValue] = []
  for action in strings(testCase["actions"]) {
    outcomes.append(await actWith(carrier, rig, scenario, choice, action))
  }
  for (outcome, expected) in zip(outcomes, testCase["outcomes"].array ?? []) {
    for (key, value) in expected.object ?? [:] {
      #expect(outcome[key] == value, "\(name): \(key) of \(outcome)")
    }
  }
  let (calls, parts) = callsAndParts(rig)
  #expect(calls == strings(testCase["calls"]), "\(name): calls")
  var expectedParts: [String: [String]] = [:]
  for (part, steps) in testCase["parts"].object ?? [:] { expectedParts[part] = strings(steps) }
  if testCase["onlyTheseParts"].bool == true {
    for (part, steps) in expectedParts {
      #expect(parts[part] == steps, "\(name): part \(part)")
    }
  } else {
    #expect(parts == expectedParts, "\(name): parts")
  }
  for (side, engine) in [("source", rig.source), ("target", rig.target)] {
    if let state = testCase["states"][side].string {
      #expect(engine.state.withLock { $0.state?.rawValue } == state, "\(name): the \(side)'s state")
    }
  }
  #expect(!rig.world.startedEarly.withLock { $0 }, "\(name): the target started before the commit")
}

@Suite("The carrier passes the vector of the move")
struct MoveVectorTests {
  @Test("every case of the carrier section")
  func everyCase() async throws {
    let vector = try ContractVector.load("move")
    let cases = ContractVector.cases(vector["carrier"], "cases")
    #expect(cases.count >= 65)
    for testCase in cases { await expectCase(testCase, over: vector["carrier"]["scenario"]) }
  }
}
