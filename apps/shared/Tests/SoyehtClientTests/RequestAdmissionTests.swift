import Foundation
import Testing

@testable import SoyehtClient

private final class Started: @unchecked Sendable {
  private let lock = NSLock()
  private var ids: [String] = []
  var values: [String] { lock.withLock { ids } }
  func add(_ id: String) { lock.withLock { ids.append(id) } }
}

/// Enters `ids` in order. Each start records its id, then runs what `inside` holds for it.
private func enter(
  _ ids: [String], into admission: RequestAdmission, _ started: Started,
  inside: [String: @Sendable () -> Void] = [:]
) {
  for id in ids {
    admission.enter(id: id, lane: .normal) {
      started.add(id)
      inside[id]?()
    }
  }
}

@Suite struct RequestAdmissionTests {
  @Test func aFullLineRefusesTheNextRequestAndAFreedPlaceTakesOneAgain() {
    let admission = RequestAdmission(1, lineLimit: 2)
    let started = Started()
    #expect(admission.enter(id: "a", lane: .normal) { started.add("a") })
    #expect(admission.enter(id: "b", lane: .normal) { started.add("b") })
    #expect(admission.enter(id: "c", lane: .normal) { started.add("c") })
    #expect(!admission.enter(id: "d", lane: .normal) { started.add("d") }, "the line is full")
    #expect(admission.waiting == 2)
    admission.finish("a")
    #expect(started.values == ["a", "b"] && admission.waiting == 1)
    #expect(admission.enter(id: "e", lane: .normal) { started.add("e") })
    #expect(
      admission.enter(id: "key", lane: .priority) { started.add("key") }, "keys skip the line")
    #expect(!started.values.contains("d"))
  }

  @Test func onlyAsManyAsTheLimitStartAndTheRestStartInTheOrderTheyWereMade() {
    let admission = RequestAdmission(2)
    let started = Started()
    enter(["a", "b", "c", "d"], into: admission, started)
    #expect(started.values == ["a", "b"])
    admission.finish("a")
    #expect(started.values == ["a", "b", "c"])
    admission.finish("b")
    admission.finish("c")
    #expect(started.values == ["a", "b", "c", "d"])
    admission.finish("d")
    // Every slot is free again: the next two start at once.
    admission.enter(id: "e", lane: .normal) { started.add("e") }
    admission.enter(id: "f", lane: .normal) { started.add("f") }
    #expect(started.values.suffix(2) == ["e", "f"])
  }

  @Test func aPriorityRequestStartsAtOnceAndTakesNoSlot() {
    let admission = RequestAdmission(1)
    let started = Started()
    admission.enter(id: "a", lane: .normal) { started.add("a") }
    admission.enter(id: "b", lane: .normal) { started.add("b") }
    admission.enter(id: "key", lane: .priority) { started.add("key") }
    #expect(started.values == ["a", "key"])
    admission.finish("key")  // it held nothing
    #expect(started.values == ["a", "key"])
    admission.finish("a")
    #expect(started.values == ["a", "key", "b"])
  }

  @Test func aRequestThatLeavesBeforeItStartedTakesNoSlotAndLeavesTheLine() {
    let admission = RequestAdmission(1)
    let started = Started()
    enter(["a", "b", "c"], into: admission, started)
    admission.finish("b")  // timed out while it waited
    #expect(admission.waiting == 1)
    admission.finish("a")
    #expect(started.values == ["a", "c"])
  }

  @Test func aRequestThatFindsAFreePlaceWhileWaitersAreBeingStartedGoesOutBehindThem() {
    let admission = RequestAdmission(2)
    let started = Started()
    // Inside the start of c, which the thread that starts waiters runs: d is handed a place, and
    // c's own place is freed too, so a place is free while d is not on the wire yet.
    enter(
      ["a", "b", "c", "d"], into: admission, started,
      inside: [
        "c": {
          admission.finish("b")
          admission.finish("c")
          admission.enter(id: "e", lane: .normal) { started.add("e") }
        }
      ])
    admission.finish("a")
    #expect(started.values == ["a", "b", "c", "d", "e"])
  }

  @Test func aWaiterThatFinishedBeforeItWasStartedDoesNotGoOut() {
    let admission = RequestAdmission(1)
    let started = Started()
    // c is handed b's place, and finishes before the thread that starts waiters reaches it.
    enter(
      ["a", "b", "c"], into: admission, started,
      inside: [
        "b": {
          admission.finish("b")
          admission.finish("c")
        }
      ])
    admission.finish("a")
    #expect(started.values == ["a", "b"])
    #expect(admission.waiting == 0)
    admission.enter(id: "d", lane: .normal) { started.add("d") }
    #expect(started.values == ["a", "b", "d"])
  }
}
