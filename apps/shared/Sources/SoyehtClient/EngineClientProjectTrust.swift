import Foundation
import SoyehtProtocol
import SwiftUI

/// The project trust domain on the wire: `EngineClient` asks, `ProjectTrustReplica` keeps the
/// answers. Only the signed Mac app or a paired device may answer; the engine refuses the rest.
extension EngineClient {
  func applyProjectTrustSnapshot(_ sections: [String: [JsonValue]]) throws {
    projectTrust.load(
      try (sections[SnapshotSection.trust.rawValue] ?? []).map {
        try $0.decoded(ProjectTrustEntry.self)
      })
  }

  func applyProjectTrustEvent(_ params: JsonValue) throws {
    projectTrust.apply(try params.decoded(ProjectTrustChangedEvent.self))
  }

  /// The events of the domains that live in a replica (ADR 0146): `receive` hands them over in one
  /// case, so its length stays under the ratchet.
  func applyReplica(_ eventName: EventName, _ params: JsonValue) throws {
    switch eventName {
    case .usageChanged: try applyUsageEvent(params)
    case .projectTrustChanged: try applyProjectTrustEvent(params)
    case .powerChanged: try power.apply(params)
    case .paneViewChanged: try applyRenderedViewEvent(params)
    default: break
    }
  }

  /// Answers the trust question of `workspaceId`'s folder and returns whether the engine took the
  /// answer. A refusal is shown (the engine's words for a refused role, else the policy's failure
  /// text) and the sheet is not asked again in this session, so a refusal cannot loop.
  @discardableResult
  public func setProjectTrust(workspaceId: String, to choice: ProjectTrustChoice) async -> Bool {
    do {
      let result = try await mutation(
        .projectTrustSet,
        ProjectTrustSetParams(
          workspaceId: workspaceId, trust: choice, idempotencyKey: UUID().uuidString)
      ).decoded(ProjectTrustSetResult.self)
      projectTrust.apply(result)
      return true
    } catch is CancellationError {
      return false
    } catch {
      projectTrust.putOff(workspaceId)
      problem = Self.projectTrustFailure(error)
      return false
    }
  }

  /// What the person is told when the engine did not take the answer. A refusal for the role
  /// (`forbidden_role`) is the engine saying it cannot tell this app from another program, because
  /// it or the app is not signed as the other expects: its own words say which, and they are
  /// shown, so that an answer that is never kept is not a mystery. Any other failure is the
  /// policy's.
  static func projectTrustFailure(_ error: Error) -> String {
    if case ClientFailure.remote(let kind, let message, _) = error,
      kind == ErrorKind.forbidden_role.rawValue, !message.isEmpty
    {
      return message
    }
    return ClientPolicy.projectTrustFailed
  }

  /// Whether the "Trust this folder?" sheet is up while `selected` is the workspace on screen.
  /// Closing it any other way than an answer puts the question off until relaunch.
  public func projectTrustPrompt(selected: String?) -> Binding<Bool> {
    Binding(
      get: { self.projectTrust.promptedWorkspace(selected: selected) != nil },
      set: { presented in
        if !presented, let id = self.projectTrust.promptedWorkspace(selected: selected) {
          self.projectTrust.putOff(id)
        }
      })
  }
}
