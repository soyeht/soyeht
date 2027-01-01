import Foundation
import Observation
import SoyehtProtocol

/// What the engine last said about the trust of each open workspace's folder, and the prompt
/// rules the clients share: an undecided folder is asked about once per app session; "Not now",
/// a dismissed sheet or an answer the engine did not record is not asked again until the app
/// starts over. It owns no connection: `EngineClient` hands it the engine's answers and the
/// request to answer with.
@MainActor @Observable
public final class ProjectTrustReplica: ClientReplica {
  /// The trust of each workspace the engine listed; a workspace it did not list is absent.
  public private(set) var entries: [String: ProjectTrust] = [:]
  /// The workspace whose sheet the person asked to see again (the editor's restricted marker).
  public private(set) var requested: String?
  /// The answer the engine did not record, which the sheet says until the person closes it or the
  /// engine reports a trust change for that workspace. A disconnect keeps it: it is often what
  /// the sheet has to say.
  public private(set) var notice: ProjectTrustNotice?
  @ObservationIgnored private var noticePriorTrust: ProjectTrust?
  @ObservationIgnored private var entriesBeforeReset: [String: ProjectTrust] = [:]
  /// Counts what the engine said by itself: an answer older than that says nothing new.
  @ObservationIgnored private(set) var version = 0
  /// Workspaces whose prompt was dismissed in this app session. A disconnect keeps them: the
  /// answer is owed to the person, not to the connection. Observed, because putting a question
  /// off is what closes the sheet.
  private var deferred: Set<String> = []
  /// Folders whose answer was not recorded in this app session: no workspace over one of them
  /// asks by itself.
  private var unrecordedFolders: Set<String> = []

  /// Replaces every entry with the engine's list.
  func load(_ items: [ProjectTrustEntry]) {
    version += 1
    entriesBeforeReset = [:]
    entries = Dictionary(items.map { ($0.workspaceId, $0.trust) }) { _, last in last }
    if let notice {
      let current = entries[notice.workspaceId]
      if current == nil || current != noticePriorTrust { self.notice = nil }
    }
  }

  /// A change for the workspace a notice is about ends the notice: after a timeout the engine may
  /// have taken the answer after all.
  func apply(_ event: ProjectTrustChangedEvent) {
    version += 1
    apply(workspaceIds: event.workspaceIds, trust: event.trust)
    if let notice, event.workspaceIds.contains(notice.workspaceId) { self.notice = nil }
  }

  /// The answer to a choice asked at `since`. The engine sends the change itself before the
  /// answer, so once anything arrived the entries are already as new as it, or newer.
  func apply(_ result: ProjectTrustSetResult, since: Int) {
    guard version == since else { return }
    apply(workspaceIds: result.workspaceIds, trust: result.trust)
  }

  private func apply(workspaceIds: [String], trust: ProjectTrust) {
    for workspaceId in workspaceIds { entries[workspaceId] = trust }
    if let requested, workspaceIds.contains(requested) { self.requested = nil }
  }

  func forget(_ workspaceId: String) {
    version += 1
    entries[workspaceId] = nil
    entriesBeforeReset[workspaceId] = nil
    deferred.remove(workspaceId)
    if requested == workspaceId { requested = nil }
    if notice?.workspaceId == workspaceId { notice = nil }
  }

  func reset() {
    if !entries.isEmpty { entriesBeforeReset = entries }
    entries = [:]
    requested = nil
  }

  func cancelInFlight() {}

  /// What the engine says about `workspaceId`; `nil` when it said nothing (an engine that does
  /// not know the question).
  public func trust(for workspaceId: String) -> ProjectTrust? {
    entries[workspaceId]
  }

  /// As `trust(for:)`, and what it was when the connection was lost until the next list.
  func lastTrust(for workspaceId: String) -> ProjectTrust? {
    entries[workspaceId] ?? entriesBeforeReset[workspaceId]
  }

  /// Whether the folder runs without code execution: undecided behaves as restricted. A folder
  /// the engine did not list is not claimed to be restricted.
  public func isRestricted(_ workspaceId: String) -> Bool {
    switch entries[workspaceId] {
    case .undecided, .restricted: true
    case .trusted, nil: false
    }
  }

  /// Whether the person has yet to be asked: the folder is undecided and was not put off in this
  /// app session.
  public func needsDecision(_ workspaceId: String) -> Bool {
    entries[workspaceId] == .undecided && !deferred.contains(workspaceId)
  }

  /// The workspace to ask about while `selected` is the one on screen: `selected`, when the person
  /// asked to review it or it needs a decision and no answer about its `folder` failed. A review
  /// of another workspace waits for that one: a second window may show it.
  public func promptedWorkspace(selected: String?, folder: String?) -> String? {
    guard let selected else { return nil }
    if requested == selected { return selected }
    guard needsDecision(selected) else { return nil }
    if let folder, unrecordedFolders.contains(folder) { return nil }
    return selected
  }

  /// Shows the sheet of `workspaceId` again, whatever was answered before.
  public func requestReview(_ workspaceId: String) {
    deferred.remove(workspaceId)
    notice = nil
    requested = workspaceId
  }

  /// The engine did not record an answer about `folder`: the sheet says `notice` in place of the
  /// question, and the question is put off.
  func notRecorded(_ notice: ProjectTrustNotice, folder: String?) {
    putOff(notice.workspaceId)
    if let folder { unrecordedFolders.insert(folder) }
    noticePriorTrust = lastTrust(for: notice.workspaceId)
    self.notice = notice
  }

  /// The engine recorded an answer about `folder`.
  func recorded(folder: String?) {
    notice = nil
    if let folder { unrecordedFolders.remove(folder) }
  }

  /// The person closed the sheet that said an answer was not recorded.
  public func closeNotice() {
    notice = nil
  }

  /// A window went from `workspaceId` to another one: a review or a failure left on screen there
  /// does not come back when the person returns.
  public func leave(_ workspaceId: String) {
    if requested == workspaceId { requested = nil }
    if notice?.workspaceId == workspaceId { notice = nil }
  }

  /// "Not now": the sheet closes and the folder is not asked about again until relaunch.
  public func putOff(_ workspaceId: String) {
    deferred.insert(workspaceId)
    if requested == workspaceId { requested = nil }
  }
}
