import SoyehtProtocol
import Testing

@testable import SoyehtClient

@MainActor private func client(
  _ answer: @escaping (RequestMethod) throws -> JsonValue
) -> EngineClient {
  let client = EngineClient(socket: "/tmp/skill-replica/engine.sock")
  client.connected = true
  client.upsertPane(PaneLayoutFixture.pane("a", workspace: "w", mode: .agent))
  client.requestStub = { method, _ in try answer(method) }
  return client
}

@MainActor @Test func aSkillThatWasCreatedIsNoFailureWhenTheListCannotBeReadAgain() async throws {
  let skill = Skill(name: "notes", scope: .user, path: "/skills/notes")
  let client = client { method in
    guard method == .skillsCreate else { throw ClientFailure.requestTimeout(method.rawValue) }
    return try .encoded(SkillMutationResult(skill: skill))
  }
  let made = try await client.createSkill(name: "notes", description: "d", instructions: "i")
  #expect(made.name == "notes")
}

@MainActor @Test func theCommandsAreReadWhenTheSkillsCannotBe() async throws {
  let client = client { method in
    guard method == .paneCommandsList else { throw ClientFailure.requestTimeout(method.rawValue) }
    return try .encoded(
      PaneCommandsListResult(
        paneId: "a", items: [AgentCommand(name: "review", description: "Reviews.")]))
  }
  await client.loadSlashSources(paneId: "a")
  #expect(client.slashCatalog(paneId: "a").commands.map { $0.name } == ["review"])
}

private func listing(_ items: [Skill]) -> SkillsListResult {
  SkillsListResult(items: items, userDirectory: "/skills")
}

@MainActor @Test func reconnectReloadsRetainedSkillListings() async throws {
  let old = Skill(name: "old", scope: .workspace, path: "/skills/old")
  let fresh = Skill(name: "fresh", scope: .workspace, path: "/skills/fresh")
  let client = client { _ in try .encoded(listing([old])) }
  for id in ["w", "closed"] {
    client.upsertWorkspace(
      Workspace(workspaceId: id, name: id, path: "/\(id)", layout: .object([:])))
  }
  try await client.loadSkills(workspaceId: nil)
  try await client.loadSkills(workspaceId: "w")
  try await client.loadSkills(workspaceId: "closed")
  client.slashSources.retainOnly(workspaceIds: ["w"], paneIds: ["a"])

  var requested: [String?] = []
  client.requestStub = { method, params in
    #expect(method == .skillsList)
    requested.append(params["workspaceId"].string)
    return try .encoded(listing([fresh]))
  }
  await client.reloadSkills()

  #expect(Set(requested) == [nil, "w"])
  #expect(client.slashCatalog(paneId: "a").skills.map { $0.name } == ["fresh"])
}

@MainActor @Test func lateRepliesDoNotResurrectClosedSourcesAndNotFoundDropsWorkspace()
  async throws
{
  let client = client { _ in .object([:]) }
  client.upsertWorkspace(Workspace(workspaceId: "w", name: "w", path: "/w", layout: .object([:])))
  var skillReply: CheckedContinuation<JsonValue, any Error>?
  var commandReply: CheckedContinuation<JsonValue, any Error>?
  client.requestStub = { method, _ in
    try await withCheckedThrowingContinuation { continuation in
      if method == .skillsList { skillReply = continuation } else { commandReply = continuation }
    }
  }
  let skillsTask = Task { try await client.loadSkills(workspaceId: "w") }
  let commandsTask = Task { try await client.loadCommands(paneId: "a") }
  try await until { skillReply != nil && commandReply != nil }

  client.applyWorkspaceClosed(.object(["workspaceId": .string("w")]))
  try client.applyPaneEvent(.paneClosed, .object(["paneId": .string("a")]))
  let skill = Skill(name: "late", scope: .workspace, path: "/skills/late")
  skillReply?.resume(returning: try .encoded(listing([skill])))
  commandReply?.resume(
    returning: try .encoded(
      PaneCommandsListResult(paneId: "a", items: [AgentCommand(name: "late", description: "d")])))
  try await skillsTask.value
  try await commandsTask.value
  #expect(client.slashSources.skills["w"] == nil)
  #expect(client.slashSources.commands["a"] == nil)

  client.slashSources.skills["gone"] = listing([])
  var attempts = 0
  client.requestStub = { _, _ in
    attempts += 1
    throw ClientFailure.remote(ErrorKind.not_found.rawValue, "workspace not found")
  }
  try client.applySlashEvent(
    .skillsChanged, .encoded(SkillsChangedEvent(scope: .workspace, workspaceId: "gone")))
  try await until { attempts == 1 && client.slashSources.skills["gone"] == nil }
  #expect(client.quietFailures == 0)
  #expect(client.problem == nil)
}

@MainActor @Test func skillsChangedDuringInitialLoadTriggersAFollowUpRead() async throws {
  let stale = Skill(name: "stale", scope: .workspace, path: "/skills/stale")
  let fresh = Skill(name: "fresh", scope: .workspace, path: "/skills/fresh")
  let client = client { _ in .object([:]) }
  client.upsertWorkspace(Workspace(workspaceId: "w", name: "w", path: "/w", layout: .object([:])))
  var replies: [CheckedContinuation<JsonValue, any Error>] = []
  client.requestStub = { method, _ in
    #expect(method == .skillsList)
    return try await withCheckedThrowingContinuation { replies.append($0) }
  }

  let load = Task { try await client.loadSkills(workspaceId: "w") }
  try await until { replies.count == 1 }
  try client.applySlashEvent(
    .skillsChanged, .encoded(SkillsChangedEvent(scope: .workspace, workspaceId: "w")))
  replies[0].resume(returning: try .encoded(listing([stale])))
  try await until { replies.count == 2 }
  replies[1].resume(returning: try .encoded(listing([fresh])))
  try await load.value
  #expect(client.slashSources.skills["w"]?.items.map(\.name) == ["fresh"])
}
