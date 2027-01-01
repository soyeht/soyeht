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
  /// answer. When it did not, the sheet says so in place of the question
  /// (`ProjectTrustNotice`) and the folder is not asked about by itself again in this session, so
  /// a refusal can neither trap the person nor loop. A cancelled request is not a failed answer:
  /// the question is put off and nothing is said.
  @discardableResult
  public func setProjectTrust(workspaceId: String, to choice: ProjectTrustChoice) async -> Bool {
    let folder = workspaceFolder(workspaceId)
    let since = projectTrust.version
    let priorTrust = projectTrust.trust(for: workspaceId)
    do {
      let result = try await mutation(
        .projectTrustSet,
        ProjectTrustSetParams(
          workspaceId: workspaceId, trust: choice, idempotencyKey: UUID().uuidString)
      ).decoded(ProjectTrustSetResult.self)
      projectTrust.apply(result, since: since)
      projectTrust.recorded(folder: folder)
      return true
    } catch is CancellationError {
      projectTrust.putOff(workspaceId)
      return false
    } catch {
      // The folder has an answer that came meanwhile: this one's, or one of another device.
      if projectTrust.version != since, projectTrust.lastTrust(for: workspaceId) != priorTrust {
        return false
      }
      projectTrust.notRecorded(
        ProjectTrustPresentation.notice(
          workspaceId: workspaceId, trust: priorTrust, error: error),
        folder: folder)
      return false
    }
  }

  /// What the "Trust this folder?" sheet shows while `selected` is the workspace on screen; `nil`
  /// when it is not up.
  public func projectTrustSheet(selected: String?) -> ProjectTrustSheetContent? {
    if let notice = projectTrust.notice, notice.workspaceId == selected {
      return .notRecorded(notice)
    }
    return projectTrust.promptedWorkspace(
      selected: selected, folder: selected.flatMap { workspaceFolder($0) }
    ).map { .question(workspaceId: $0) }
  }

  /// The person closed the sheet without answering (Escape, a swipe, "OK" under a failure): a
  /// question is put off until relaunch.
  public func closeProjectTrustSheet(selected: String?) {
    switch projectTrustSheet(selected: selected) {
    case .question(let workspaceId): projectTrust.putOff(workspaceId)
    case .notRecorded: projectTrust.closeNotice()
    case nil: break
    }
  }

  /// Whether the sheet is up while `selected` is the workspace on screen.
  public func projectTrustPrompt(selected: String?) -> Binding<Bool> {
    Binding(
      get: { self.projectTrustSheet(selected: selected) != nil },
      set: { presented in
        if !presented { self.closeProjectTrustSheet(selected: selected) }
      })
  }

  func workspaceFolder(_ workspaceId: String) -> String? {
    workspaces.first { $0.workspaceId == workspaceId }?.path
  }
}
