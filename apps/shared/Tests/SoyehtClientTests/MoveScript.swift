import CryptoKit
import Foundation
import SoyehtProtocol
import Testing
import os

@testable import SoyehtClient

/// Two scripted engines and a virtual clock for the move carrier. An engine keeps its half of a move
/// as the contract says (section 8.2), pushes the `move.updated` events a real one does, keeps the
/// answer of each idempotency key as contract 08 R09 says, and fails the calls a case names. Every
/// call is logged, so a case can say what the carrier sent and in what order. The Rust engines of
/// the Windows and Linux app model the same rules (`src/move/tests/script.rs`).

func json(_ text: String) -> JsonValue {
  do { return try JSONDecoder().decode(JsonValue.self, from: Data(text.utf8)) } catch {
    Issue.record("Not JSON: \(text)")
    return .null
  }
}

extension JsonValue {
  /// This object with `key` set.
  func with(_ key: String, _ value: JsonValue) -> JsonValue {
    guard case .object(var fields) = self else { return self }
    fields[key] = value
    return .object(fields)
  }
  var object: [String: JsonValue]? { if case .object(let fields) = self { fields } else { nil } }
  var isNull: Bool { if case .null = self { true } else { false } }
}

/// What one call looked like from outside.
struct MoveEntry: Sendable {
  var call: String
  var failed: Bool
}

/// What the two engines share: the log, the clock, the person's hand, and what each says of the
/// other's state, which the real ones cannot see.
final class MoveWorld: Sendable {
  struct Counters {
    var ids = 0
    var inFlight = 0
    var mostInFlight = 0
    var counts: [String: Int] = [:]
  }

  let scenario: JsonValue
  let log = OSAllocatedUnfairLock(initialState: [MoveEntry]())
  let clock = OSAllocatedUnfairLock(initialState: UInt64(0))
  let control = OSAllocatedUnfairLock(initialState: MoveControl())
  let sourceState = OSAllocatedUnfairLock<MoveState?>(initialState: nil)
  /// A `move.start` reached the target while the source was not committed.
  let startedEarly = OSAllocatedUnfairLock(initialState: false)
  let person: (call: String, count: Int)?
  let counters = OSAllocatedUnfairLock(initialState: Counters())
  /// The parameters of every request, with the label of its call.
  let sent = OSAllocatedUnfairLock(initialState: [(label: String, params: JsonValue)]())
  /// How long a part read takes, so that two can overlap.
  let readTakes = OSAllocatedUnfairLock(initialState: Duration.zero)
  /// Calls that wait for the test before they answer: label, then the gate that holds them once.
  let holds = OSAllocatedUnfairLock(initialState: [String: MoveGate]())

  init(scenario: JsonValue, person: (call: String, count: Int)?) {
    self.scenario = scenario
    self.person = person
  }

  var moveId: String { scenario["moveId"].string ?? "" }

  func record(_ call: String, failed: Bool) {
    log.withLock { $0.append(MoveEntry(call: call, failed: failed)) }
    guard let person, person.call == call else { return }
    let reached = counters.withLock { counters -> Bool in
      counters.counts[call, default: 0] += 1
      return counters.counts[call] == person.count
    }
    if reached { control.withLock { $0 }.cancel() }
  }
}

/// A place a call waits at until the test lets it go.
actor MoveGate {
  private var arrived: CheckedContinuation<Void, Never>?
  private var released: CheckedContinuation<Void, Never>?
  private var isArrived = false
  private var isReleased = false

  /// Called by the engine: tells the test the call is here, then waits to be let go.
  func hold() async {
    isArrived = true
    arrived?.resume()
    arrived = nil
    if isReleased { return }
    await withCheckedContinuation { released = $0 }
  }

  /// Called by the test: waits for the call to be here.
  func untilHeld() async {
    if isArrived { return }
    await withCheckedContinuation { arrived = $0 }
  }

  func release() {
    isReleased = true
    released?.resume()
    released = nil
  }
}

/// The clock of a case: it moves when the carrier waits.
struct MoveClock: MoveTime {
  let world: MoveWorld

  func nowMs() -> UInt64 { world.clock.withLock { $0 } }

  func pause(_ duration: Duration) async {
    let (seconds, attoseconds) = duration.components
    let millis = UInt64(seconds) * 1000 + UInt64(attoseconds / 1_000_000_000_000_000)
    world.clock.withLock { $0 += millis }
    await Task.yield()
  }

  /// The first id names the move, the rest name its runs.
  func newId() -> String {
    let count = world.counters.withLock { counters -> Int in
      defer { counters.ids += 1 }
      return counters.ids
    }
    return count == 0 ? world.moveId : "\(world.moveId)-run-\(count)"
  }
}

struct ScriptPart: Hashable {
  var kind: String
  var index: UInt32
}

/// The bytes of a part: the same for both engines, and for every run.
func movePartData(_ kind: String, _ index: UInt32) -> Data {
  Data(String(repeating: "\(kind)/\(index)/", count: 4).utf8)
}

func hashHex(_ bytes: Data) -> String {
  SHA256.hash(data: bytes).map { String(format: "%02x", $0) }.joined()
}

func scenarioArtifacts(_ scenario: JsonValue) -> [(kind: String, count: UInt32)] {
  (scenario["artifacts"].object ?? [:])
    .map { (kind: $0.key, count: UInt32($0.value.int ?? 0)) }
    .sorted { $0.kind < $1.kind }
}

func scenarioManifest(_ scenario: JsonValue) -> MoveManifest? {
  let artifacts = scenarioArtifacts(scenario).map { artifact -> String in
    let hashes = (0..<artifact.count).map { "\"\(hashHex(movePartData(artifact.kind, $0)))\"" }
    return """
      {"kind": "\(artifact.kind)", "bytes": "\(artifact.count * 16)",
       "sha256": "\(hashHex(Data(artifact.kind.utf8)))", "parts": \(artifact.count),
       "partHashes": [\(hashes.joined(separator: ","))]}
      """
  }
  let manifest = json(
    """
    {"moveId": "\(scenario["moveId"].string ?? "")", "repoKey": "host/a/b",
     "origin": "https://host/a/b", "branch": "feat/x", "head": "abc",
     "artifacts": [\(artifacts.joined(separator: ","))],
     "pane": {"name": "agent", "harness": "claude"},
     "leftBehind": {"ignored": 0, "large": {"names": [], "count": 0},
                    "secret": {"names": [], "count": 0}},
     "sourceName": "Laptop", "at": "2026-12-16T00:00:00Z"}
    """)
  return try? manifest.decoded(MoveManifest.self)  // a failure fails the case that needs it
}

func remote(_ kind: ErrorKind, _ reason: String? = nil, _ end: MoveEnd)
  -> MoveMachineFailure
{
  .remote(
    RpcError(
      code: -32000, message: "refused",
      data: ErrorData(
        kind: kind, moveReason: reason.flatMap { MoveRefusal(rawValue: $0) }, side: end.side)))
}

/// One scripted engine.
final class MoveEngine: MoveMachine {
  struct State {
    var state: MoveState?
    var held: Set<ScriptPart> = []
    var manifest: MoveManifest?
    var commitSeq: String?
    var committedAt: UInt64 = 0
    var reason: String?
    var drops: [String: Int] = [:]
    var flipped = false
  }

  struct Fault {
    var on: String
    var action: String
    var reason: String?
    /// Calls that go through before the fault starts.
    var skip: Int
    var left: Int
  }

  let end: MoveEnd
  let world: MoveWorld
  let config: JsonValue
  let inbox = MoveInbox()
  let state = OSAllocatedUnfairLock(initialState: State())
  /// What the engine answered to each idempotency key, and to which request (contract 08, R09).
  private let keys = OSAllocatedUnfairLock(initialState: [String: (JsonValue, JsonValue)]())
  private let faults: OSAllocatedUnfairLock<[Fault]>
  private let offers: Bool

  init(end: MoveEnd, world: MoveWorld, testCase: JsonValue) {
    self.end = end
    self.world = world
    let name = end == .source ? "source" : "target"
    config = testCase[name]
    faults = OSAllocatedUnfairLock(
      initialState: (testCase["faults"].array ?? []).compactMap { fault in
        guard let on = fault["on"].string, on.hasPrefix(name) else { return nil }
        return Fault(
          on: on, action: fault["do"].string ?? "", reason: fault["reason"].string,
          skip: fault["after"].int ?? 0, left: fault["times"].int ?? 1)
      })
    offers = testCase["capabilities"][name].bool ?? true
    seed(testCase["start"])
  }

  var name: String { end == .source ? "source" : "target" }

  func allParts() -> Set<ScriptPart> {
    Set(
      scenarioArtifacts(world.scenario).flatMap { artifact in
        (0..<artifact.count).map { ScriptPart(kind: artifact.kind, index: $0) }
      })
  }

  private func seed(_ start: JsonValue) {
    guard let text = start[name].string, let seeded = MoveState(rawValue: text) else { return }
    state.withLock { held in
      held.manifest = scenarioManifest(world.scenario)
      if end == .source, let reason = start["reason"].string {
        held.reason = reason
      }
      switch seeded {
      case .prepared where end == .source:
        if start["manifestSeen"].bool != false {
          let manifest = (try? JsonValue.encoded(held.manifest)) ?? .null
          var extra = json("{}").with("manifest", manifest)
          if let reason = held.reason { extra = extra.with("reason", .string(reason)) }
          push(&held, .prepared, extra)
        }
      case .committed:
        held.commitSeq = world.scenario["commitSeq"].string
      case .receiving:
        held.held = Set(
          (start["held"].array ?? []).compactMap { part in
            guard let pair = part.string?.split(separator: " "), pair.count == 2,
              let index = UInt32(pair[1])
            else { return nil }
            return ScriptPart(kind: String(pair[0]), index: index)
          })
      case .received, .arrived, .started:
        held.held = allParts()
      default: break
      }
      held.state = seeded
    }
    if end == .source { world.sourceState.withLock { $0 = seeded } }
  }

  /// Changes the state and tells whoever listens, unless the case loses that event.
  func push(_ held: inout State, _ next: MoveState, _ extra: JsonValue) {
    held.state = next
    if end == .source { world.sourceState.withLock { $0 = next } }
    let label = next.rawValue
    if (config["lostEvents"].array ?? []).contains(where: { $0.string == label }) { return }
    var params = json(
      """
      {"eventId": "1", "at": "t", "moveId": "\(world.moveId)", "side": "\(name)",
       "state": "\(label)"}
      """)
    for (key, value) in extra.object ?? [:] where !value.isNull { params = params.with(key, value) }
    inbox.accept(.moveUpdated, params)
  }

  /// What the target lacks; when it lacks nothing it has received the move.
  func lacking(_ held: inout State) -> JsonValue {
    let missing = missing(held)
    if (missing.array ?? []).isEmpty && held.state == .receiving {
      push(&held, .received, json("{}"))
    }
    return missing
  }

  private func missing(_ held: State) -> JsonValue {
    var lacking: [JsonValue] = []
    for artifact in scenarioArtifacts(world.scenario) {
      let indexes = (0..<artifact.count).filter {
        !held.held.contains(ScriptPart(kind: artifact.kind, index: $0))
      }
      if !indexes.isEmpty {
        lacking.append(
          json(
            "{\"artifact\": \"\(artifact.kind)\", \"indexes\": [\(indexes.map(String.init).joined(separator: ","))]}"
          ))
      }
    }
    return .array(lacking)
  }

  /// The fault a call meets, if its turn has come.
  private func fault(_ label: String) -> (action: String, reason: String?)? {
    faults.withLock { faults in
      guard let at = faults.firstIndex(where: { $0.on == label && $0.left > 0 }) else {
        return nil
      }
      if faults[at].skip > 0 {
        faults[at].skip -= 1
        return nil
      }
      faults[at].left -= 1
      return (faults[at].action, faults[at].reason)
    }
  }

  /// Logs the call and applies its fault. `nil` is a call that goes through.
  private func enter(_ label: String, _ params: JsonValue) throws -> String? {
    world.sent.withLock { $0.append((label, params)) }
    let fault = fault(label)
    world.record(label, failed: fault != nil)
    guard let fault else { return nil }
    switch fault.action {
    case "disconnect": throw MoveMachineFailure.lost
    case "refuse": throw remote(.move_refused, fault.reason, end)
    case "fail": throw remote(.internal_error, nil, end)
    case "gone": throw remote(.not_found, nil, end)
    case "busy": throw remote(.pane_busy, nil, end)
    default: return fault.action
    }
  }

  private func label(_ method: RequestMethod, _ params: JsonValue) -> String {
    if let kind = params["artifact"].string, let index = params["index"].int {
      return "\(name) \(method.rawValue) \(kind) \(index)"
    }
    return "\(name) \(method.rawValue)"
  }

  /// Runs a mutation as contract 08 R09 says: a key answered before returns the first answer for the
  /// same request and `idempotency_conflict` for another; a new key runs it and keeps the answer.
  func keyed(_ params: JsonValue, _ run: () throws -> JsonValue) throws -> JsonValue {
    guard let key = params["idempotencyKey"].string else { return try run() }
    if let (first, answer) = keys.withLock({ $0[key] }) {
      if first == params { return answer }
      throw remote(.idempotency_conflict, nil, end)
    }
    let answer = try run()
    keys.withLock { $0[key] = (params, answer) }
    return answer
  }

  func info(_ held: State) -> JsonValue {
    var info = json(
      """
      {"moveId": "\(world.moveId)", "side": "\(name)", "state": "\(held.state?.rawValue ?? "")"}
      """)
    if let reason = held.reason { info = info.with("reason", .string(reason)) }
    if let seq = held.commitSeq { info = info.with("commitSeq", .string(seq)) }
    // An engine whose status names another commit than its event did.
    if let seq = config["statusCommitSeq"].string { info = info.with("commitSeq", .string(seq)) }
    if end == .target {
      let arrival = world.scenario["arrival"]
      info = info.with("paneId", arrival["paneId"]).with("branch", arrival["branch"])
      if held.state == .started {
        info = info.with("continuation", .string(config["continuation"].string ?? "native"))
      }
    }
    return info
  }

  // MARK: MoveMachine

  func call(_ method: RequestMethod, _ params: JsonValue) async throws -> JsonValue {
    let label = label(method, params)
    if let gate = world.holds.withLock({ $0.removeValue(forKey: label) }) { await gate.hold() }
    let after = try enter(label, params)
    let answer = try keyed(params) { try dispatch(method, params) }
    if after == "lose-answer" { throw MoveMachineFailure.lost }
    return answer
  }

  func upload(_ method: RequestMethod, _ params: JsonValue, bytes: Data) async throws -> JsonValue {
    let label = label(method, params)
    world.counters.withLock { $0.inFlight -= 1 }
    _ = try enter(label, params)
    return try keyed(params) { try put(params, bytes) }
  }

  func download(_ method: RequestMethod, _ params: JsonValue) async throws -> (JsonValue, Data) {
    let label = label(method, params)
    let after = try enter(label, params)
    world.counters.withLock { counters in
      counters.inFlight += 1
      counters.mostInFlight = max(counters.mostInFlight, counters.inFlight)
    }
    let takes = world.readTakes.withLock { $0 }
    if takes > .zero { try? await Task.sleep(for: takes) }  // a cancelled wait only ends sooner
    let kind = params["artifact"].string ?? ""
    let index = UInt32(params["index"].int ?? 0)
    var bytes = movePartData(kind, index)
    let hash = hashHex(bytes)
    if after == "corrupt" { bytes[bytes.startIndex] ^= 1 }
    let size = String(bytes.count)
    let part = json(
      """
      {"index": \(index), "bytes": "\(size)", "sha256": "\(hash)",
       "data": {"attachmentId": "a", "mimeType": "application/octet-stream", "name": "p",
                "bytes": "\(size)"}}
      """)
    return (part, bytes)
  }

  var capabilities: [String]? { offers ? ["session-move"] : [] }

  func nextUpdate(moveId: String, within: Duration) async -> MoveUpdatedEvent? {
    await inbox.next(moveId: moveId, within: .zero)
  }

  func preparedManifest(moveId: String) -> MoveManifest? { inbox.manifest(moveId: moveId) }

  /// What the engine does with a part: it holds it when its hash is the manifest's.
  private func put(_ params: JsonValue, _ bytes: Data) throws -> JsonValue {
    let kind = params["artifact"].string ?? ""
    let index = UInt32(params["index"].int ?? 0)
    return try state.withLock { held in
      // A move the engine cancelled, or never held, is gone.
      if held.state == nil || held.state == .cancelled { throw remote(.not_found, nil, end) }
      guard let manifest = held.manifest,
        let artifact = manifest.artifacts.first(where: { $0.kind.rawValue == kind }),
        Int(index) < artifact.partHashes.count
      else { throw remote(.invalid_params, nil, end) }
      let expected = artifact.partHashes[Int(index)]
      guard hashHex(bytes) == expected, params["sha256"].string == expected else {
        throw remote(.invalid_params, nil, end)
      }
      held.held.insert(ScriptPart(kind: kind, index: index))
      let count = scenarioArtifacts(world.scenario).first { $0.kind == kind }?.count ?? 0
      let complete = (0..<count).allSatisfy {
        held.held.contains(ScriptPart(kind: kind, index: $0))
      }
      if complete, let drops = held.drops[kind], drops > 0 {
        held.drops[kind] = drops - 1
        held.held = held.held.filter { $0.kind != kind }
      }
      let missing = lacking(&held)
      return json("{\"received\": \(held.held.count)}").with("missing", missing)
    }
  }
}

/// The two engines of a case and what they share.
final class MoveRig: Sendable {
  let world: MoveWorld
  let source: MoveEngine
  let target: MoveEngine

  init(scenario: JsonValue, testCase: JsonValue) {
    let person = testCase["person"]["cancelAfter"]
    world = MoveWorld(
      scenario: scenario,
      person: person["call"].string.flatMap { call in
        person["count"].int.map { (call: call, count: $0) }
      })
    target = MoveEngine(end: .target, world: world, testCase: testCase)
    for (kind, times) in testCase["target"]["dropArtifact"].object ?? [:] {
      target.state.withLock { $0.drops[kind] = times.int ?? 0 }
    }
    source = MoveEngine(end: .source, world: world, testCase: testCase)
  }
}
