import Foundation
import SoyehtProtocol
import Testing

@testable import SoyehtClient

private typealias Fixture = RenderedViewFixture

/// An engine that answers `pane.view.read` from a script and records what it was asked.
@MainActor private final class ViewEngine {
  var asked: [PaneViewReadParams] = []
  var answers: [@MainActor (PaneViewReadParams) async throws -> PaneViewPage] = []

  func answer(_ next: @escaping @MainActor (PaneViewReadParams) async throws -> PaneViewPage) {
    answers.append(next)
  }

  func answer(_ page: PaneViewPage) { answer { _ in page } }

  func serve(_ method: RequestMethod, _ params: JsonValue) async throws -> JsonValue {
    guard method == .paneViewRead else { return .object([:]) }
    let read = try params.decoded(PaneViewReadParams.self)
    asked.append(read)
    guard !answers.isEmpty else { throw ClientFailure.remote("internal_error", "nothing scripted") }
    return try .encoded(try await answers.removeFirst()(read))
  }
}

@MainActor private func client(_ engine: ViewEngine) -> EngineClient {
  let client = EngineClient(socket: "/tmp/rendered-view/engine.sock")
  client.renderedViews.beatInterval = .seconds(3600)
  client.connected = true
  client.upsertPane(PaneLayoutFixture.pane("p", workspace: "w", mode: .terminal))
  client.requestStub = { method, params in try await engine.serve(method, params) }
  return client
}

@MainActor private func until(_ condition: () -> Bool) async {
  for _ in 0..<1000 where !condition() { try? await Task.sleep(for: .milliseconds(5)) }
}

/// Lets what is already queued run: a read that should not happen has had its chance.
@MainActor private func quiet() async { try? await Task.sleep(for: .milliseconds(80)) }

/// A client whose view of `p` is shown, after the engine was asked `reads` times and the reads
/// that followed have settled.
@MainActor private func showing(_ engine: ViewEngine, reads: Int) async -> (
  EngineClient, RenderedViewOwner
) {
  let shown = client(engine)
  let owner = RenderedViewOwner()
  shown.showRenderedView("p", owner: owner)
  await until { engine.asked.count == reads }
  await quiet()
  return (shown, owner)
}

@MainActor @Test func showingAViewReadsEveryPageWithTheCursorTheContractGives() async {
  let engine = ViewEngine()
  engine.answer(
    Fixture.page(
      items: [Fixture.item("a", seq: 1), Fixture.item("b", seq: 2)], lastSeq: 5, hasMore: true))
  engine.answer(Fixture.page(items: [Fixture.item("c", seq: 5)], lastSeq: 5))
  let (client, owner) = await showing(engine, reads: 2)

  #expect(engine.asked.map(\.afterSeq) == [nil, "2"])
  #expect(engine.asked.map(\.epoch) == [nil, "e1"])
  #expect(Fixture.ids(client.renderedViews.view(of: "p")) == ["a", "b", "c"])
  #expect(client.renderedViews.view(of: "p").status == .live)
  #expect(client.problem == nil)
  client.hideRenderedView("p", owner: owner)
}

@MainActor @Test func theChangeEventReadsAgainAfterTheLastItemHeld() async {
  let engine = ViewEngine()
  engine.answer(Fixture.page(items: [Fixture.item("a", seq: 1)]))
  engine.answer(Fixture.page(items: [Fixture.item("b", seq: 2)]))
  let (client, owner) = await showing(engine, reads: 1)

  try? client.receive(message: Fixture.changed(lastSeq: 2))
  await until { engine.asked.count == 2 }
  #expect(engine.asked[1].afterSeq == "1" && engine.asked[1].epoch == "e1")
  await until { client.renderedViews.view(of: "p").items.count == 2 }
  #expect(Fixture.ids(client.renderedViews.view(of: "p")) == ["a", "b"])

  // The view holds everything the event names: it is not read for nothing.
  try? client.receive(message: Fixture.changed(lastSeq: 2))
  await quiet()
  #expect(engine.asked.count == 2)
  client.hideRenderedView("p", owner: owner)
}

@MainActor @Test func aStateTheEventSaysShowsBeforeTheReadAnswers() async {
  let engine = ViewEngine()
  engine.answer(Fixture.page(state: .pending, items: [], lastSeq: 0))
  engine.answer { _ in
    try await Task.sleep(for: .milliseconds(200))
    return Fixture.page(state: .live, items: [Fixture.item("a", seq: 1)])
  }
  let client = client(engine)
  let owner = RenderedViewOwner()
  client.showRenderedView("p", owner: owner)
  await until { client.renderedViews.view(of: "p").status == .pending }

  try? client.receive(message: Fixture.changed(state: .live, lastSeq: 1))
  #expect(client.renderedViews.view(of: "p").status == .live)
  #expect(client.renderedViews.view(of: "p").items.isEmpty)
  await until { !client.renderedViews.view(of: "p").items.isEmpty }
  client.hideRenderedView("p", owner: owner)
}

@MainActor @Test func anEngineThatStartedOverIsReadFromItsNewViewWithNoOldItemLeft() async {
  let engine = ViewEngine()
  engine.answer(
    Fixture.page(items: (1...5).map { Fixture.item("old\($0)", seq: UInt64($0)) }))
  engine.answer(
    Fixture.page(
      epoch: "e2", items: [Fixture.item("fresh", seq: 1)], reset: true))
  let (client, owner) = await showing(engine, reads: 1)

  // The engine's view is numbered again from 1: its lastSeq is below ours.
  try? client.receive(message: Fixture.changed(lastSeq: 1))
  await until { engine.asked.count == 2 }
  #expect(engine.asked[1].afterSeq == "5" && engine.asked[1].epoch == "e1", "the stale cursor")
  await until { Fixture.ids(client.renderedViews.view(of: "p")) == ["fresh"] }
  #expect(Fixture.ids(client.renderedViews.view(of: "p")) == ["fresh"])
  client.hideRenderedView("p", owner: owner)
}

@MainActor @Test func aPageOfAnotherEpochThatIsNoResetIsReadAgainFromTheStart() async {
  let engine = ViewEngine()
  engine.answer(Fixture.page(items: [Fixture.item("a", seq: 1)]))
  engine.answer(Fixture.page(epoch: "e2", items: [Fixture.item("z", seq: 9)], lastSeq: 9))
  engine.answer(Fixture.page(epoch: "e2", items: [Fixture.item("y", seq: 1)], lastSeq: 1))
  let (client, owner) = await showing(engine, reads: 1)

  try? client.receive(message: Fixture.changed(lastSeq: 9))
  await until { engine.asked.count == 3 }
  await quiet()
  #expect(engine.asked[2].afterSeq == nil && engine.asked[2].epoch == nil)
  #expect(Fixture.ids(client.renderedViews.view(of: "p")) == ["y"])
  client.hideRenderedView("p", owner: owner)
}

@MainActor @Test func aViewTheEngineStartsAnewAtEveryReadIsNotReadInALoop() async {
  let engine = ViewEngine()
  var epoch = 0
  for _ in 0..<20 {
    engine.answer { _ in
      epoch += 1
      return Fixture.page(epoch: "e\(epoch)", items: [Fixture.item("a", seq: 1)])
    }
  }
  let client = client(engine)
  let owner = RenderedViewOwner()
  client.showRenderedView("p", owner: owner)
  await quiet()
  #expect(engine.asked.count <= 5, "a read gives up after a few restarts and leaves it to the beat")
  client.hideRenderedView("p", owner: owner)
}

@MainActor @Test func aBurstOfChangesIsAtMostOneReadRunningAndOneWaiting() async {
  let engine = ViewEngine()
  engine.answer(Fixture.page(items: [Fixture.item("a", seq: 1)]))
  engine.answer { _ in
    try await Task.sleep(for: .milliseconds(150))
    return Fixture.page(items: [Fixture.item("b", seq: 2)])
  }
  engine.answer(Fixture.page(items: [Fixture.item("c", seq: 40)], lastSeq: 40))
  let (client, owner) = await showing(engine, reads: 1)

  for next in 2...40 { try? client.receive(message: Fixture.changed(lastSeq: UInt64(next))) }
  await until { engine.asked.count == 3 }
  await quiet()
  #expect(engine.asked.count == 3, "the 39 events made two reads, not 39")
  #expect(Fixture.ids(client.renderedViews.view(of: "p")) == ["a", "b", "c"])
  client.hideRenderedView("p", owner: owner)
}

@MainActor @Test func nothingIsReadAfterTheLastViewLetsGoAndTheViewIsGone() async {
  let engine = ViewEngine()
  engine.answer(Fixture.page(items: [Fixture.item("a", seq: 1)]))
  let client = client(engine)
  let (first, second) = (RenderedViewOwner(), RenderedViewOwner())
  client.showRenderedView("p", owner: first)
  client.showRenderedView("p", owner: second)
  await until { engine.asked.count == 1 }
  await quiet()
  #expect(engine.asked.count == 1, "the second view of a pane starts no second reading")

  client.hideRenderedView("p", owner: first)
  #expect(client.renderedViews.view(of: "p").items.count == 1)
  client.hideRenderedView("p", owner: second)
  #expect(client.renderedViews.view(of: "p").items.isEmpty)
  try? client.receive(message: Fixture.changed(lastSeq: 9))
  await quiet()
  #expect(engine.asked.count == 1)
}

@MainActor @Test func aFailedReadIsTheViewsStatusAndNeverAnAlert() async {
  let engine = ViewEngine()
  engine.answer { _ in throw ClientFailure.remote("internal_error", "Engine failed") }
  let client = client(engine)
  let owner = RenderedViewOwner()
  client.showRenderedView("p", owner: owner)
  await until { client.renderedViews.view(of: "p").readFailed }
  #expect(client.renderedViews.view(of: "p").status == .unavailable)
  #expect(client.problem == nil)

  // The next read, from the beat or an event, answers and clears it.
  engine.answer(Fixture.page(items: [Fixture.item("a", seq: 1)]))
  try? client.receive(message: Fixture.changed(lastSeq: 1))
  await until { !client.renderedViews.view(of: "p").items.isEmpty }
  #expect(!client.renderedViews.view(of: "p").readFailed)
  client.hideRenderedView("p", owner: owner)
}

@MainActor @Test func aPaneTheEngineDoesNotHoldLeavesWithItsViewAndRaisesNothing() async {
  let engine = ViewEngine()
  engine.answer { _ in throw ClientFailure.remote(ErrorKind.not_found.rawValue, "No such pane") }
  let client = client(engine)
  client.showRenderedView("p", owner: RenderedViewOwner())
  await until { client.pane("p") == nil }
  #expect(client.pane("p") == nil && client.problem == nil)
  #expect(client.renderedViews.shownPaneIds.isEmpty)
}

@MainActor @Test func aClosedPaneForgetsItsView() async {
  let engine = ViewEngine()
  engine.answer(Fixture.page(items: [Fixture.item("a", seq: 1)]))
  let client = client(engine)
  client.showRenderedView("p", owner: RenderedViewOwner())
  await until { !client.renderedViews.view(of: "p").items.isEmpty }
  client.removePane("p")
  #expect(client.renderedViews.view(of: "p").items.isEmpty)
  #expect(client.renderedViews.shownPaneIds.isEmpty)
}

@MainActor @Test func aNewConnectionReadsTheShownViewAgainFromItsCursor() async {
  let engine = ViewEngine()
  engine.answer(Fixture.page(items: [Fixture.item("a", seq: 1)], lastSeq: 1))
  engine.answer(Fixture.page(items: [Fixture.item("b", seq: 2)], lastSeq: 2, earlier: true))
  let (client, owner) = await showing(engine, reads: 1)

  client.disconnect()
  client.connected = true
  client.resumeRenderedViews()
  await until { engine.asked.count == 2 }
  #expect(engine.asked[1].afterSeq == "1" && engine.asked[1].epoch == "e1")
  await until { client.renderedViews.view(of: "p").items.count == 2 }
  client.hideRenderedView("p", owner: owner)
}

@MainActor @Test func aViewShownWithNoConnectionIsReadWhenTheConnectionIsMade() async {
  let engine = ViewEngine()
  engine.answer(Fixture.page(items: [Fixture.item("a", seq: 1)]))
  let client = client(engine)
  client.connected = false
  let owner = RenderedViewOwner()
  client.showRenderedView("p", owner: owner)
  await quiet()
  #expect(engine.asked.isEmpty)

  client.connected = true
  client.resumeRenderedViews()
  await until { client.renderedViews.view(of: "p").status == .live }
  #expect(engine.asked.count == 1)
  client.hideRenderedView("p", owner: owner)
}
