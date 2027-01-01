import Foundation
import SoyehtProtocol

/// What the composer's "/" list is built from: Soyeht skill listings by
/// workspace (the key `""` holds the user's skills alone) and the commands
/// each agent pane's harness advertised.
public struct SlashSources: Sendable {
  public internal(set) var skills: [String: SkillsListResult] = [:]
  public internal(set) var commands: [String: [AgentCommand]] = [:]
  /// Changes of skills told so far: a listing asked for before one of them may not have it.
  var skillChanges = 0

  mutating func forgetWorkspace(_ workspaceId: String) {
    guard !workspaceId.isEmpty else { return }
    skills.removeValue(forKey: workspaceId)
  }

  mutating func forgetPane(_ paneId: String) {
    commands.removeValue(forKey: paneId)
  }

  /// Keeps the user's listing (`""`) and open workspaces, plus commands of live panes.
  mutating func retainOnly(workspaceIds: Set<String>, paneIds: Set<String>) {
    skills = skills.filter { $0.key.isEmpty || workspaceIds.contains($0.key) }
    commands = commands.filter { paneIds.contains($0.key) }
  }
}

extension EngineClient {
  public func slashCatalog(paneId: String) -> SlashCatalog {
    let workspaceId = panes.first { $0.paneId == paneId }?.workspaceId ?? ""
    let listing = slashSources.skills[workspaceId] ?? slashSources.skills[""]
    return SlashCatalog(
      skills: listing?.items ?? [], commands: slashSources.commands[paneId] ?? [])
  }

  /// Loads the skills of the pane's workspace and the pane's commands.
  public func loadSlashSources(paneId: String) async {
    guard let workspaceId = panes.first(where: { $0.paneId == paneId })?.workspaceId else {
      return
    }
    do {
      try await loadSkills(workspaceId: workspaceId)
    } catch {
      // A workspace the engine no longer holds is on its way out of the replica (its close
      // event follows); its pane and its listing are not at fault, so nothing is raised.
      if Self.isNotFound(error) { return }
      settleUnrequested(error, kind: "slash_skills", key: workspaceId)
    }
    do {
      try await loadCommands(paneId: paneId)
    } catch {
      if !absorbMissingPane(paneId, error) {
        settleUnrequested(error, kind: "slash_commands", key: paneId)
      }
    }
  }

  /// The user's skills with `nil`, or the user's and the workspace's.
  /// Listing a workspace also makes the engine announce its changes.
  public func loadSkills(workspaceId: String?) async throws {
    let key = workspaceId ?? ""
    var isCurrent = false
    while !isCurrent {
      let asked = slashSources.skillChanges
      let result = try await request(
        .skillsList, .encoded(SkillsListParams(workspaceId: workspaceId))
      ).decoded(SkillsListResult.self)
      if let workspaceId, !workspaces.contains(where: { $0.workspaceId == workspaceId }) {
        return
      }
      isCurrent = asked == slashSources.skillChanges
      // Until the next answer an old list is better than none, but never than a newer one.
      if isCurrent || slashSources.skills[key] == nil { slashSources.skills[key] = result }
    }
  }

  func loadCommands(paneId: String) async throws {
    let result = try await request(
      .paneCommandsList, .encoded(PaneCommandsListParams(paneId: paneId))
    ).decoded(PaneCommandsListResult.self)
    guard pane(paneId) != nil else { return }
    slashSources.commands[paneId] = result.items
  }

  public func createSkill(
    name: String, description: String, instructions: String, workspaceId: String? = nil
  ) async throws -> Skill {
    let result = try await mutation(
      .skillsCreate,
      SkillsCreateParams(
        name: name, description: description, instructions: instructions,
        workspaceId: workspaceId, idempotencyKey: UUID().uuidString)
    ).decoded(SkillMutationResult.self)
    await refreshSkills(workspaceId: workspaceId)
    return result.skill
  }

  public func deleteSkill(_ skill: Skill) async throws {
    _ = try await mutation(
      .skillsDelete,
      SkillsDeleteParams(
        name: skill.name, workspaceId: skill.workspaceId, idempotencyKey: UUID().uuidString))
    await refreshSkills(workspaceId: skill.workspaceId)
  }

  /// After a reconnect: the engine watches the folders for the connection that asked for them.
  func reloadSkills() async {
    for key in Array(slashSources.skills.keys) where !Task.isCancelled {
      await refreshSkills(workspaceId: key.isEmpty ? nil : key)
    }
  }

  private func refreshSkills(workspaceId: String?) async {
    do {
      try await loadSkills(workspaceId: workspaceId)
    } catch is CancellationError {
      // ignored: cancelled reload stops without reporting a failure
    } catch {
      if Self.isNotFound(error) {
        if let workspaceId { slashSources.forgetWorkspace(workspaceId) }
      } else {
        settleUnrequested(error, kind: "skills_refresh", key: workspaceId ?? "")
      }
    }
  }

  func applySlashEvent(_ eventName: EventName, _ params: JsonValue) throws {
    switch eventName {
    case .skillsChanged:
      let event = try params.decoded(SkillsChangedEvent.self)
      slashSources.skillChanges += 1
      // A user skill is part of every listing; a workspace skill of its own.
      let keys = slashSources.skills.keys.filter {
        event.scope == .user || $0 == event.workspaceId
      }
      for key in keys {
        performUnrequested(kind: "skills_changed", key: key) {
          do {
            try await self.loadSkills(workspaceId: key.isEmpty ? nil : key)
          } catch  where Self.isNotFound(error) {
            // ignored: closed workspace is dropped instead of surfacing an error
            self.slashSources.forgetWorkspace(key)
          }
        }
      }
    case .paneCommandsChanged:
      let event = try params.decoded(PaneCommandsChangedEvent.self)
      guard panes.contains(where: { $0.paneId == event.paneId && $0.mode == .agent }) else {
        return
      }
      refresh(onPane: event.paneId, kind: "commands_changed") {
        try await self.loadCommands(paneId: event.paneId)
      }
    default:
      break
    }
  }
}
