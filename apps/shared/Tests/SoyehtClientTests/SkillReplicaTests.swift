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
