import Foundation
import Observation
import SoyehtProtocol
import SwiftUI
import Testing

@testable import SoyehtClient

private func entry(_ workspaceId: String, _ trust: ProjectTrust) -> ProjectTrustEntry {
  ProjectTrustEntry(workspaceId: workspaceId, trust: trust)
}

private func changed(_ ids: [String], _ trust: ProjectTrust) -> ProjectTrustChangedEvent {
  ProjectTrustChangedEvent(
    eventId: "1", at: "2026-11-06T12:00:00Z", workspaceIds: ids, trust: trust)
}

@MainActor @Test func trustLoadsFromTheSnapshotAndReplacesWhatWasThere() {
  let replica = ProjectTrustReplica()
  replica.load([entry("a", .undecided), entry("b", .trusted)])
  #expect(replica.trust(for: "a") == .undecided)
  #expect(replica.trust(for: "b") == .trusted)
  replica.load([entry("b", .restricted)])
  #expect(replica.trust(for: "a") == nil)
  #expect(replica.trust(for: "b") == .restricted)
}

@MainActor @Test func theChangedEventSetsEveryWorkspaceOverTheSameFolder() {
  let replica = ProjectTrustReplica()
  replica.load([entry("a", .undecided), entry("b", .undecided)])
  replica.apply(changed(["a", "b", "late"], .trusted))
  #expect(replica.trust(for: "a") == .trusted)
  #expect(replica.trust(for: "b") == .trusted)
  // The engine sends the answer right after `workspace.created`, before any snapshot.
  #expect(replica.trust(for: "late") == .trusted)
  #expect(!replica.needsDecision("a"))
}

@MainActor @Test func aWorkspaceCreatedMidSessionNeedsADecisionFromItsFirstEvent() {
  let replica = ProjectTrustReplica()
  replica.load([entry("a", .trusted)])
  #expect(!replica.needsDecision("new"))
  // The engine always sends the answer right after `workspace.created`, undecided included.
  replica.apply(changed(["new"], .undecided))
  #expect(replica.trust(for: "new") == .undecided)
  #expect(replica.needsDecision("new"))
  #expect(replica.isRestricted("new"))
  #expect(replica.promptedWorkspace(selected: "new", folder: nil) == "new")
}

@MainActor @Test func undecidedBehavesAsRestrictedAndAnUnlistedWorkspaceIsNotClaimed() {
  let replica = ProjectTrustReplica()
  replica.load([entry("u", .undecided), entry("r", .restricted), entry("t", .trusted)])
  #expect(replica.isRestricted("u"))
  #expect(replica.isRestricted("r"))
  #expect(!replica.isRestricted("t"))
  #expect(!replica.isRestricted("unknown"))
  #expect(!replica.needsDecision("unknown"))
}

@MainActor @Test func onlyAnUndecidedFolderNeedsADecision() {
  let replica = ProjectTrustReplica()
  replica.load([entry("u", .undecided), entry("r", .restricted), entry("t", .trusted)])
  #expect(replica.needsDecision("u"))
  #expect(!replica.needsDecision("r"))
  #expect(!replica.needsDecision("t"))
}

@MainActor @Test func notNowDefersUntilRelaunchEvenAcrossADisconnect() {
  let replica = ProjectTrustReplica()
  replica.load([entry("u", .undecided)])
  replica.putOff("u")
  #expect(!replica.needsDecision("u"))
  #expect(replica.promptedWorkspace(selected: "u", folder: nil) == nil)
  replica.reset()
  replica.load([entry("u", .undecided)])
  #expect(!replica.needsDecision("u"))
}

@MainActor @Test func resetForgetsTheEnginesAnswersAndTheReviewRequest() {
  let replica = ProjectTrustReplica()
  replica.load([entry("u", .undecided)])
  replica.requestReview("u")
  replica.reset()
  #expect(replica.entries.isEmpty)
  #expect(replica.requested == nil)
}

@MainActor @Test func theSheetAsksAboutTheSelectedWorkspaceOnceAndAReviewReopensIt() {
  let replica = ProjectTrustReplica()
  replica.load([entry("u", .undecided), entry("r", .restricted)])
  #expect(replica.promptedWorkspace(selected: "u", folder: nil) == "u")
  #expect(replica.promptedWorkspace(selected: "r", folder: nil) == nil)
  #expect(replica.promptedWorkspace(selected: nil, folder: nil) == nil)

  replica.putOff("u")
  #expect(replica.promptedWorkspace(selected: "u", folder: nil) == nil)
  replica.requestReview("r")
  #expect(replica.promptedWorkspace(selected: "r", folder: nil) == "r")
  replica.requestReview("u")
  #expect(replica.needsDecision("u"))

  replica.apply(changed(["u"], .restricted))
  #expect(replica.requested == nil)
  #expect(replica.promptedWorkspace(selected: "u", folder: nil) == nil)
}

@MainActor @Test func closingAWorkspaceDropsItsTrust() {
  let replica = ProjectTrustReplica()
  replica.load([entry("u", .undecided)])
  replica.putOff("u")
  replica.forget("u")
  #expect(replica.trust(for: "u") == nil)
  replica.load([entry("u", .undecided)])
  #expect(replica.needsDecision("u"))
}

@MainActor @Test func theClientOwnsTheReplicaAndResetsItOnADisconnect() {
  let client = EngineClient(socket: "/tmp/project-trust-replicas.sock")
  #expect(client.replicas.contains { $0 === client.projectTrust })
  client.projectTrust.load([entry("u", .undecided)])
  for replica in client.replicas { replica.reset() }
  #expect(client.projectTrust.entries.isEmpty)
}

@MainActor @Test func theSnapshotAssemblyKeepsTheTrustSection() throws {
  var assembly = SnapshotAssembly()
  let items = [entry("a", .undecided), entry("b", .trusted)]
  let data = JsonValue.array(try items.map { try .encoded($0) })
  try assembly.append(
    StateSnapshotPartEvent(snapshotId: "s", index: 0, of: 1, section: .trust, data: data))
  let sections = try assembly.finish(StateSnapshotResult(snapshotId: "s", cursor: "3", parts: 1))
  let client = EngineClient(socket: "/tmp/project-trust-snapshot.sock")
  try client.applyProjectTrustSnapshot(sections)
  #expect(client.projectTrust.trust(for: "a") == .undecided)
  #expect(client.projectTrust.trust(for: "b") == .trusted)

  // A snapshot with no trust section (an engine that predates it) clears the old answers.
  try client.applyProjectTrustSnapshot([:])
  #expect(client.projectTrust.entries.isEmpty)
}

@MainActor @Test func theChangedEventDecodesFromTheWireParams() throws {
  let client = EngineClient(socket: "/tmp/project-trust-event.sock")
  try client.applyProjectTrustEvent(try .encoded(changed(["a"], .restricted)))
  #expect(client.projectTrust.trust(for: "a") == .restricted)
  #expect(throws: (any Error).self) {
    try client.applyProjectTrustEvent(.object(["workspaceIds": .array([]), "trust": .string("?")]))
  }
}

@MainActor @Test func theSetRequestSendsTheContractParamsAndAppliesTheResult() async throws {
  let client = EngineClient(socket: "/tmp/project-trust-set.sock")
  client.projectTrust.load([entry("a", .undecided), entry("b", .undecided)])
  var seen: [(RequestMethod, JsonValue)] = []
  client.requestStub = { method, params in
    seen.append((method, params))
    return try .encoded(ProjectTrustSetResult(workspaceIds: ["a", "b"], trust: .trusted))
  }

  let accepted = await client.setProjectTrust(workspaceId: "a", to: .trusted)

  #expect(accepted)
  #expect(seen.count == 1)
  #expect(seen[0].0 == RequestMethod.projectTrustSet)
  let params = try seen[0].1.decoded(ProjectTrustSetParams.self)
  #expect(params.workspaceId == "a")
  #expect(params.trust == .trusted)
  #expect(!params.idempotencyKey.isEmpty)
  #expect(client.projectTrust.trust(for: "a") == .trusted)
  #expect(client.projectTrust.trust(for: "b") == .trusted)
  #expect(client.problem == nil)
}

@MainActor @Test func eachAnswerCarriesItsOwnIdempotencyKey() async throws {
  let client = EngineClient(socket: "/tmp/project-trust-keys.sock")
  var keys: [String] = []
  client.requestStub = { _, params in
    keys.append(params["idempotencyKey"].string ?? "")
    return try .encoded(ProjectTrustSetResult(workspaceIds: ["a"], trust: .restricted))
  }
  await client.setProjectTrust(workspaceId: "a", to: .restricted)
  await client.setProjectTrust(workspaceId: "a", to: .restricted)
  #expect(keys.count == 2)
  #expect(Set(keys).count == 2)
}

private let refusalWords =
  "This engine does not carry the Soyeht signature, so it cannot tell the Soyeht app from other programs and takes no trust answer; install the signed engine (docs/dev-local.md)"

private let refusal = ClientFailure.remote(ErrorKind.forbidden_role.rawValue, refusalWords)

/// A client connected to a scripted engine that answered nothing yet about two workspaces over
/// one folder (`a`, `b`) and one over another (`c`). The engine fails every answer with `failure`.
@MainActor private func undecidedClient(failing failure: ClientFailure) -> EngineClient {
  let client = EngineClient(socket: "/tmp/project-trust-\(UUID().uuidString.prefix(8)).sock")
  client.connected = true
  for (id, path) in [("a", "/work/one"), ("b", "/work/one"), ("c", "/work/two")] {
    client.upsertWorkspace(
      Workspace(workspaceId: id, name: id, path: path, layout: .object([:])))
  }
  client.projectTrust.load(["a", "b", "c"].map { entry($0, .undecided) })
  client.requestStub = { _, _ in throw failure }
  return client
}

/// The connection ends in the middle of an answer: the replicas forget what the engine said.
@MainActor private func losingConnectionClient() -> EngineClient {
  let client = undecidedClient(failing: .disconnected)
  client.requestStub = { [unowned client] _, _ in
    for replica in client.replicas { replica.reset() }
    throw ClientFailure.disconnected
  }
  return client
}

private func notice(
  _ message: String, reason: String? = nil, about workspaceId: String = "a"
) -> ProjectTrustSheetContent {
  .notRecorded(ProjectTrustNotice(workspaceId: workspaceId, message: message, reason: reason))
}

/// Whether what `read` looks at tells the views it changed while `change` runs: without that, a
/// sheet on screen stays as it was drawn.
@MainActor private func redraws(
  _ read: () -> Void, when change: @MainActor () async -> Void
) async -> Bool {
  nonisolated(unsafe) var changed = false
  withObservationTracking(read) { changed = true }
  await change()
  return changed
}

@MainActor @Test func puttingTheQuestionOffRedrawsTheSheet() async {
  let client = undecidedClient(failing: refusal)
  let prompt = client.projectTrustPrompt(selected: "a")
  #expect(prompt.wrappedValue)
  let redrawn = await redraws(
    { _ = prompt.wrappedValue }, when: { prompt.wrappedValue = false })
  #expect(redrawn)
  #expect(!prompt.wrappedValue)
  #expect(client.projectTrust.trust(for: "a") == .undecided)
}

@MainActor @Test func aRefusedAnswerRedrawsTheSheet() async {
  let client = undecidedClient(failing: refusal)
  let redrawn = await redraws(
    { _ = client.projectTrust.promptedWorkspace(selected: "a", folder: nil) },
    when: { await client.setProjectTrust(workspaceId: "a", to: .trusted) })
  #expect(redrawn)
  #expect(client.projectTrust.promptedWorkspace(selected: "a", folder: nil) == nil)
}

@MainActor @Test func aRefusedAnswerIsSaidInPlaceOfTheQuestionAndCanBeClosed() async {
  let client = undecidedClient(failing: refusal)
  #expect(client.projectTrustSheet(selected: "a") == .question(workspaceId: "a"))

  #expect(await !client.setProjectTrust(workspaceId: "a", to: .trusted))

  #expect(
    client.projectTrustSheet(selected: "a")
      == notice(ClientPolicy.projectTrustRefusedRestricted, reason: refusalWords))
  #expect(client.projectTrust.trust(for: "a") == .undecided)
  #expect(client.projectTrust.isRestricted("a"))
  // The sheet says it: no second alert waits behind it.
  #expect(client.problem == nil)

  client.projectTrustPrompt(selected: "a").wrappedValue = false
  #expect(client.projectTrustSheet(selected: "a") == nil)
  #expect(!client.projectTrustPrompt(selected: "a").wrappedValue)
}

@MainActor @Test func aRefusedFolderIsNotAskedAboutAgainInTheRun() async {
  let client = undecidedClient(failing: refusal)
  await client.setProjectTrust(workspaceId: "a", to: .restricted)
  client.closeProjectTrustSheet(selected: "a")

  // The same workspace selected again, another over its folder, and both after a reconnect.
  #expect(client.projectTrustSheet(selected: "a") == nil)
  #expect(client.projectTrustSheet(selected: "b") == nil)
  for replica in client.replicas { replica.reset() }
  client.projectTrust.load(["a", "b", "c"].map { entry($0, .undecided) })
  #expect(client.projectTrustSheet(selected: "a") == nil)
  #expect(client.projectTrustSheet(selected: "b") == nil)
  // Another folder has its own question.
  #expect(client.projectTrustSheet(selected: "c") == .question(workspaceId: "c"))
}

@MainActor @Test func theQuestionOpenedAgainTakesALaterAcceptedAnswer() async {
  let client = undecidedClient(failing: refusal)
  await client.setProjectTrust(workspaceId: "a", to: .trusted)
  client.closeProjectTrustSheet(selected: "a")

  client.projectTrust.requestReview("a")
  #expect(client.projectTrustSheet(selected: "a") == .question(workspaceId: "a"))
  client.requestStub = { _, _ in
    try .encoded(ProjectTrustSetResult(workspaceIds: ["a", "b"], trust: .trusted))
  }
  #expect(await client.setProjectTrust(workspaceId: "a", to: .trusted))

  #expect(client.projectTrustSheet(selected: "a") == nil)
  #expect(client.projectTrust.trust(for: "a") == .trusted)
  // The folder has an answer now: a later workspace over it that is undecided is asked about.
  addUndecided("d", to: client)
  #expect(client.projectTrustSheet(selected: "d") == .question(workspaceId: "d"))
}

@MainActor @Test func aRefusedReviewOfATrustedFolderSaysItStaysTrusted() async {
  let client = undecidedClient(failing: refusal)
  client.projectTrust.load([entry("a", .trusted)])
  client.projectTrust.requestReview("a")

  await client.setProjectTrust(workspaceId: "a", to: .restricted)

  #expect(
    client.projectTrustSheet(selected: "a")
      == notice(ClientPolicy.projectTrustRefusedTrusted, reason: refusalWords))
  client.closeProjectTrustSheet(selected: "a")
  #expect(client.projectTrustSheet(selected: "a") == nil)
}

@MainActor @Test func aConnectionLostInTheMiddleOfAnAnswerLeavesASheetThatCloses() async {
  let client = losingConnectionClient()

  #expect(await !client.setProjectTrust(workspaceId: "a", to: .trusted))

  // Nothing is claimed about the folder: the engine may have taken the answer.
  #expect(
    client.projectTrustSheet(selected: "a")
      == notice(
        ClientPolicy.projectTrustFailed, reason: ClientFailure.disconnected.localizedDescription))
  client.closeProjectTrustSheet(selected: "a")
  client.projectTrust.load([entry("a", .undecided)])
  #expect(client.projectTrustSheet(selected: "a") == nil)
}

/// Whatever an answer fails with, the question gives way to a sheet that says why and closes.
@MainActor
@Test(
  arguments: [
    ClientFailure.remote(ErrorKind.internal_error.rawValue, "database is locked"),
    ClientFailure.requestTimeout("project.trust.set"),
    ClientFailure.requestLineFull("project.trust.set"),
    ClientFailure.disconnected, URLError(.timedOut),
  ] as [any Error & Sendable])
func everyFailedAnswerFreesTheQuestionAndSaysWhy(_ failure: any Error & Sendable) async {
  let client = undecidedClient(failing: refusal)
  client.requestStub = { _, _ in throw failure }

  #expect(await !client.setProjectTrust(workspaceId: "a", to: .trusted))

  #expect(
    client.projectTrustSheet(selected: "a")
      == notice(ClientPolicy.projectTrustFailed, reason: failure.localizedDescription))
  #expect(client.problem == nil, "nothing waits behind the sheet")
  client.closeProjectTrustSheet(selected: "a")
  #expect(client.projectTrustSheet(selected: "a") == nil)
}

/// Putting a question off lasts as long as the app runs: the engine still has the folder
/// undecided, so the next launch asks.
@MainActor @Test func aFailedAnswerIsAskedAgainAtTheNextLaunch() async {
  let first = undecidedClient(failing: refusal)
  await first.setProjectTrust(workspaceId: "a", to: .trusted)
  first.closeProjectTrustSheet(selected: "a")
  #expect(first.projectTrustSheet(selected: "a") == nil)

  let next = undecidedClient(failing: refusal)
  #expect(next.projectTrustSheet(selected: "a") == .question(workspaceId: "a"))
}

@MainActor @Test func aCancelledAnswerFreesTheQuestionAndSaysNothing() async {
  let client = undecidedClient(failing: refusal)
  client.requestStub = { _, _ in throw CancellationError() }

  #expect(await !client.setProjectTrust(workspaceId: "a", to: .trusted))

  #expect(client.projectTrustSheet(selected: "a") == nil)
  #expect(client.projectTrust.notice == nil)
  #expect(client.problem == nil)
}

/// After a timeout the engine may have taken the answer, and says so with the change event.
@MainActor @Test func aTrustChangeForTheWorkspaceEndsWhatTheSheetHadToSay() async {
  let client = undecidedClient(failing: .requestTimeout("project.trust.set"))
  await client.setProjectTrust(workspaceId: "a", to: .trusted)

  client.projectTrust.apply(changed(["elsewhere"], .trusted))
  #expect(client.projectTrust.notice != nil)

  client.projectTrust.apply(changed(["a"], .trusted))
  #expect(client.projectTrust.notice == nil)
  #expect(client.projectTrustSheet(selected: "a") == nil)
}

/// Quitting, or any other way the question leaves the screen without a button, is not an answer:
/// nothing is sent, and the next launch asks.
@MainActor @Test func leavingTheQuestionSendsNoAnswerAndTheNextLaunchAsks() async {
  let client = undecidedClient(failing: refusal)
  var sent = 0
  client.requestStub = { _, _ in
    sent += 1
    throw refusal
  }

  client.projectTrustPrompt(selected: "a").wrappedValue = false
  // A request started by the dismissal would be on its way by the end of this wait.
  await settle(within: .zero) { sent > 0 }

  #expect(client.projectTrustSheet(selected: "a") == nil)
  #expect(sent == 0)
  #expect(client.projectTrust.trust(for: "a") == .undecided)
  let next = undecidedClient(failing: refusal)
  #expect(next.projectTrustSheet(selected: "a") == .question(workspaceId: "a"))
}

@MainActor @Test func closingAWorkspaceDropsWhatItsSheetHadToSay() async {
  let client = undecidedClient(failing: refusal)
  await client.setProjectTrust(workspaceId: "a", to: .trusted)
  client.forgetWorkspace("a")
  #expect(client.projectTrust.notice == nil)
}

@Test func theSheetSaysWhatTheClientPolicySays() {
  #expect(ProjectTrustPresentation.title == ClientPolicy.projectTrustTitle)
  #expect(ProjectTrustPresentation.summary == ClientPolicy.projectTrustSummary)
  #expect(
    ProjectTrustPresentation.choices.map(\.label)
      == [ClientPolicy.projectTrustRestrict, ClientPolicy.projectTrustTrust])
}

@Test func keepingTheFolderRestrictedIsTheOnlyProminentChoice() {
  let prominent = ProjectTrustPresentation.choices.filter(\.isProminent)
  #expect(prominent.map(\.choice) == [.restricted])
  #expect(ProjectTrustPresentation.choices.map(\.choice) == [.restricted, .trusted])
}

private func server(
  _ state: LspState, detail: String? = nil, safeMode: Bool? = nil
) -> LspServerStatus {
  LspServerStatus(
    language: .rust, state: state, generation: 1, detail: detail, safeMode: safeMode)
}

@Test func theLanguageMarkerKeepsItsLineForAServerThatIsNotRestricted() {
  #expect(ProjectTrustPresentation.languageServerHelp(nil) == "No language server is active")
  #expect(
    ProjectTrustPresentation.languageServerHelp(server(.ready)) == "Language server: ready")
  #expect(
    ProjectTrustPresentation.languageServerHelp(server(.starting, detail: "indexing"))
      == "Language server: starting · indexing")
  #expect(
    ProjectTrustPresentation.languageServerHelp(server(.ready, safeMode: false))
      == "Language server: ready")
}

@Test func aRestrictedServerOrOneInSafeModeSaysWhy() {
  let restricted = ProjectTrustPresentation.languageServerHelp(
    server(.restricted, detail: "folder not trusted"))
  #expect(restricted.hasPrefix("Language server: restricted · folder not trusted"))
  #expect(restricted.hasSuffix(ClientPolicy.projectTrustRestrictedNote))
  let safe = ProjectTrustPresentation.languageServerHelp(server(.ready, safeMode: true))
  #expect(safe.hasPrefix("Language server: ready"))
  #expect(safe.hasSuffix(ClientPolicy.projectTrustRestrictedNote))
}

/// Two windows of an iPad share the client: each asks about its own workspace only.
@MainActor @Test func aReviewOrAFailureOfAnotherWorkspaceDoesNotHideTheQuestion() async {
  let client = undecidedClient(failing: refusal)
  client.projectTrust.load([entry("a", .restricted), entry("c", .undecided)])

  client.projectTrust.requestReview("a")
  #expect(client.projectTrustSheet(selected: "a") == .question(workspaceId: "a"))
  #expect(client.projectTrustSheet(selected: "c") == .question(workspaceId: "c"))
  #expect(client.projectTrustSheet(selected: nil) == nil)

  await client.setProjectTrust(workspaceId: "a", to: .trusted)
  #expect(client.projectTrust.notice?.workspaceId == "a")
  #expect(client.projectTrustSheet(selected: "c") == .question(workspaceId: "c"))

  client.projectTrust.leave("c")
  #expect(client.projectTrust.notice?.workspaceId == "a")
  client.projectTrust.leave("a")
  #expect(client.projectTrustSheet(selected: "a") == nil)
}

@MainActor @Test func aReconnectSnapshotClearsTheNoticeWhenTrustChangedOrTheWorkspaceClosed() async
{
  let client = losingConnectionClient()
  #expect(await !client.setProjectTrust(workspaceId: "a", to: .trusted))
  #expect(client.projectTrust.notice?.workspaceId == "a")

  client.projectTrust.load([entry("a", .undecided)])
  #expect(client.projectTrust.notice?.workspaceId == "a")

  client.projectTrust.load([entry("a", .trusted)])
  #expect(client.projectTrust.notice == nil)
  #expect(client.projectTrustSheet(selected: "a") == nil)

  let refused = undecidedClient(failing: refusal)
  #expect(await !refused.setProjectTrust(workspaceId: "a", to: .trusted))
  refused.projectTrust.reset()
  refused.projectTrust.load([entry("a", .undecided)])
  #expect(refused.projectTrust.notice?.workspaceId == "a")
  refused.projectTrust.load([])
  #expect(refused.projectTrust.notice == nil)
}

@MainActor @Test func aLateSetResultDoesNotOverwriteANewerEventOrDismissANewReview() async {
  let client = undecidedClient(failing: refusal)
  client.requestStub = { [unowned client] _, _ in
    client.projectTrust.apply(changed(["a"], .trusted))
    client.projectTrust.apply(changed(["a"], .restricted))
    client.projectTrust.requestReview("a")
    return try .encoded(ProjectTrustSetResult(workspaceIds: ["a"], trust: .trusted))
  }

  #expect(await client.setProjectTrust(workspaceId: "a", to: .trusted))
  #expect(client.projectTrust.trust(for: "a") == .restricted)
  #expect(client.projectTrust.requested == "a")

  client.requestStub = { _, _ in
    try .encoded(ProjectTrustSetResult(workspaceIds: ["a"], trust: .restricted))
  }
  #expect(await client.setProjectTrust(workspaceId: "a", to: .restricted))
  #expect(client.projectTrust.requested == nil)
  #expect(client.projectTrustSheet(selected: "a") == nil)
}

@MainActor private func addUndecided(
  _ workspaceId: String, path: String = "/work/one", to client: EngineClient
) {
  client.upsertWorkspace(
    Workspace(workspaceId: workspaceId, name: workspaceId, path: path, layout: .object([:])))
  client.projectTrust.apply(changed([workspaceId], .undecided))
}

@MainActor @Test func aTrustChangeBeforeAFailedSetDoesNotReopenAFailureSheet() async {
  let client = undecidedClient(failing: .requestTimeout("project.trust.set"))
  client.requestStub = { [unowned client] _, _ in
    client.projectTrust.apply(changed(["a", "b"], .trusted))
    throw ClientFailure.requestTimeout("project.trust.set")
  }
  #expect(await !client.setProjectTrust(workspaceId: "a", to: .trusted))
  #expect(client.projectTrust.notice == nil)
  #expect(client.projectTrustSheet(selected: "a") == nil)
  client.projectTrust.load([entry("a", .trusted), entry("b", .trusted)])
  #expect(client.projectTrust.notice == nil)
  addUndecided("d", to: client)
  #expect(client.projectTrustSheet(selected: "d") == .question(workspaceId: "d"))

  let dropped = undecidedClient(failing: .disconnected)
  dropped.requestStub = { [unowned dropped] _, _ in
    dropped.projectTrust.apply(changed(["a"], .trusted))
    for replica in dropped.replicas { replica.reset() }
    throw ClientFailure.disconnected
  }
  #expect(await !dropped.setProjectTrust(workspaceId: "a", to: .trusted))
  #expect(dropped.projectTrust.notice == nil)
  dropped.projectTrust.load([entry("a", .trusted)])
  #expect(dropped.projectTrust.notice == nil)

  let unrelated = undecidedClient(failing: refusal)
  unrelated.requestStub = { [unowned unrelated] _, _ in
    unrelated.projectTrust.apply(changed(["c"], .trusted))
    for replica in unrelated.replicas { replica.reset() }
    throw refusal
  }
  #expect(await !unrelated.setProjectTrust(workspaceId: "a", to: .trusted))
  #expect(
    unrelated.projectTrustSheet(selected: "a")
      == notice(ClientPolicy.projectTrustRefusedRestricted, reason: refusalWords))
  unrelated.projectTrust.load([entry("a", .trusted)])
  #expect(unrelated.projectTrust.notice == nil)
}
