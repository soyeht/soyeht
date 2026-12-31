import Foundation
import SoyehtProtocol

/// The words of a move (contract 26, sections 9.5 and 10.2): the texts of `x-clientPolicy` with their
/// `{...}` filled by one function, which `contracts/vectors/move.json` tests, so the Mac, the
/// Windows and Linux app and the phone say the same sentence.
public enum MoveWords {
  /// What a sentence of a move names: the other computer, the source as this window calls it
  /// (`moveThisComputer` when it does not know the name), and the agent's harness as the person
  /// knows it. A computer's name is shown and never trusted (contract 22).
  public struct Names: Sendable, Equatable {
    public var machine: String
    public var source: String
    public var harness: String

    public init(
      machine: String = "", source: String = ClientPolicy.moveThisComputer, harness: String = ""
    ) {
      self.machine = machine
      self.source = source
      self.harness = harness
    }
  }

  /// `template` with each `{key}` replaced by its value in `fills`. A `{key}` that has no value is
  /// left as it is. `moveThisComputer` stands for a name the client does not know: it is words and
  /// not a name, so it takes a capital where it opens the sentence. A name is never changed.
  public static func fill(_ template: String, _ fills: [(String, String)]) -> String {
    fills.reduce(template) { text, fill in
      let place = "{\(fill.0)}"
      let filled = text.replacingOccurrences(of: place, with: fill.1)
      guard fill.1 == ClientPolicy.moveThisComputer, text.hasPrefix(place) else { return filled }
      return filled.prefix(1).uppercased() + filled.dropFirst()
    }
  }

  /// What a refusal says, in words (section 7), with what it names filled in.
  public static func refusal(_ finding: MoveFinding, _ names: Names) -> String {
    let subject = finding.subject ?? ""
    return fill(
      refusalTemplate(finding.reason),
      [
        ("machine", names.machine), ("source", names.source), ("harness", names.harness),
        ("name", subject), ("folder", subject), ("operation", subject),
        ("size", bytes(finding.size)), ("limit", bytes(finding.limit)),
      ])
  }

  private static func refusalTemplate(_ reason: MoveRefusal) -> String {
    switch reason {
    case .engine_too_old: ClientPolicy.moveRefusalEngineTooOld
    case .repository_not_found: ClientPolicy.moveRefusalRepositoryNotFound
    case .no_origin: ClientPolicy.moveRefusalNoOrigin
    case .base_missing: ClientPolicy.moveRefusalBaseMissing
    case .harness_not_installed: ClientPolicy.moveRefusalHarnessNotInstalled
    case .harness_needs_login: ClientPolicy.moveRefusalHarnessNeedsLogin
    case .folder_not_trusted: ClientPolicy.moveRefusalFolderNotTrusted
    case .no_space: ClientPolicy.moveRefusalNoSpace
    case .unsafe_path: ClientPolicy.moveRefusalUnsafePath
    case .too_many_moves: ClientPolicy.moveRefusalTooManyMoves
    case .not_an_agent_pane: ClientPolicy.moveRefusalNotAnAgentPane
    case .no_repository: ClientPolicy.moveRefusalNoRepository
    case .detached_head: ClientPolicy.moveRefusalDetachedHead
    case .no_commits: ClientPolicy.moveRefusalNoCommits
    case .git_busy: ClientPolicy.moveRefusalGitBusy
    case .conflicts: ClientPolicy.moveRefusalConflicts
    case .nested_repository: ClientPolicy.moveRefusalNestedRepository
    case .submodule_unpushed: ClientPolicy.moveRefusalSubmoduleUnpushed
    case .lfs_unpushed: ClientPolicy.moveRefusalLfsUnpushed
    case .too_large: ClientPolicy.moveRefusalTooLarge
    case .turn_running: ClientPolicy.moveRefusalTurnRunning
    case .owns_task: ClientPolicy.moveRefusalOwnsTask
    case .has_helpers: ClientPolicy.moveRefusalHasHelpers
    case .changed_since_prepare: ClientPolicy.moveRefusalChangedSincePrepare
    case .already_moving: ClientPolicy.moveRefusalAlreadyMoving
    case .already_moved: ClientPolicy.moveRefusalAlreadyMoved
    case .lease_running: ClientPolicy.moveRefusalLeaseRunning
    case .clone_failed: ClientPolicy.moveRefusalCloneFailed
    case .push_failed: ClientPolicy.moveRefusalPushFailed
    // A reason this build has never heard of (section 9.4).
    case .unknown: ClientPolicy.moveRefusalOther
    }
  }

  /// What a warning of the target says (section 9.6); a kind this build does not know says nothing.
  public static func warning(_ warning: MoveWarning, _ names: Names) -> String {
    let template: String
    switch warning.kind {
    case .folder_shared: template = ClientPolicy.moveWarningFolderShared
    case .model_not_offered: template = ClientPolicy.moveWarningModelNotOffered
    case .effort_not_offered: template = ClientPolicy.moveWarningEffortNotOffered
    case .mode_not_carried: template = ClientPolicy.moveWarningModeNotCarried
    case .worktree_untrusted: template = ClientPolicy.moveWarningWorktreeUntrusted
    case .branch_in_use: template = ClientPolicy.moveWarningBranchInUse
    case .lfs_pointers where warning.subject != nil:
      template = ClientPolicy.moveWarningLfsPointersFrom
    case .lfs_pointers: template = ClientPolicy.moveWarningLfsPointers
    case .unknown: return ""
    }
    let subject = warning.subject ?? ""
    return fill(
      template,
      [
        ("machine", names.machine), ("mode", subject), ("branch", subject), ("name", subject),
        ("original", warning.original ?? ""),
      ])
  }

  /// A count of bytes as the person reads it; a number that is not one is not shown.
  private static func bytes(_ count: String?) -> String {
    guard let count, let value = Int(count) else { return "" }
    return AgentAttachmentPresentation.fileSize(value)
  }

  /// The phase of a running move, in its words (section 10.2).
  public static func phase(_ phase: MovePhase, machine: String) -> String {
    let template: String
    switch phase {
    case .stopping: template = ClientPolicy.moveProgressStopping
    case .packing: template = ClientPolicy.moveProgressPacking
    case .sending: template = ClientPolicy.moveProgressSending
    case .cloning: template = ClientPolicy.moveProgressCloning
    case .unpacking: template = ClientPolicy.moveProgressUnpacking
    default: template = ClientPolicy.moveProgressStarting
    }
    return fill(template, [("machine", machine)])
  }

  /// What a running move says while `end` does not answer (section 8.3). Of the source it says that
  /// the session has not moved only after a phase before the start: with no phase told, the carrier
  /// may be reading a move that already left.
  static func silent(_ end: MoveEnd, after phase: MovePhase?, _ names: Names) -> String {
    switch (end, phase) {
    case (.source, .stopping?), (.source, .cloning?), (.source, .packing?), (.source, .sending?),
      (.source, .unpacking?):
      fill(ClientPolicy.moveSourceSilent, [("source", names.source)])
    case (.source, _): fill(ClientPolicy.moveUnreachable, [("machine", names.source)])
    case (.target, _): fill(ClientPolicy.moveUnreachable, [("machine", names.machine)])
    }
  }

  /// What goes, under the chosen project (section 10.2): the changed and new files and their
  /// size, and how the conversation continues.
  public static func whatGoes(_ summary: MoveSummary) -> [String] {
    return [
      fill(
        ClientPolicy.moveFacts,
        [
          ("changed", String(summary.changedFiles)), ("new", String(summary.newFiles)),
          ("size", bytes(summary.estimatedBytes)),
        ]),
      memory(native: summary.nativeLikely),
    ]
  }

  /// How the conversation continues: with its own memory, or by handing over the last messages.
  public static func memory(native: Bool) -> String {
    native
      ? ClientPolicy.moveMemoryNative
      : fill(
        ClientPolicy.moveMemoryPackage,
        [("count", String(ProtocolLimits.harnessContinuationMessages))])
  }

  /// What stays on this computer (section 5.4): the ignored files counted, the large and the
  /// secret-looking ones named.
  public static func staysBehind(_ summary: MoveSummary) -> [String] {
    let left = summary.leftBehind
    var lines: [String] = []
    if left.ignored > 0 {
      lines.append(fill(ClientPolicy.moveStaysIgnored, [("count", String(left.ignored))]))
    }
    appendListed(&lines, left.large, template: ClientPolicy.moveStaysLarge, kind: "large")
    appendListed(
      &lines, left.secret, template: ClientPolicy.moveStaysSecret, kind: "secret-looking")
    return lines
  }

  private static func appendListed(
    _ lines: inout [String], _ list: MoveFileList, template: String, kind: String
  ) {
    lines += list.names.map { fill(template, [("name", $0)]) }
    let more = Int(list.count) - list.names.count
    if more > 0 {
      lines.append("and \(more) more \(kind) \(more == 1 ? "file" : "files")")
    }
  }

  /// "Sending 12 of 40 MB": the sent count in the unit of the total, with no unit of its own.
  public static func sending(done: UInt64, total: UInt64) -> String {
    let totalText = AgentAttachmentPresentation.fileSize(Int(clamping: total))
    let doneText = AgentAttachmentPresentation.fileSize(Int(clamping: min(done, total)))
    if done == 0 {
      return fill(ClientPolicy.moveProgressSending, [("done", "0"), ("total", totalText)])
    }
    let totalParts = totalText.split(separator: " ", maxSplits: 1).map(String.init)
    let number = totalParts.first ?? totalText
    let unit = totalParts.count > 1 ? totalParts[1] : ""
    let doneParts = doneText.split(separator: " ", maxSplits: 1).map(String.init)
    let sent =
      doneParts.count > 1 && doneParts[1] == unit ? doneParts[0] : doneText
    return fill(ClientPolicy.moveProgressSending, [("done", sent), ("total", "\(number) \(unit)")])
  }

  /// "Moved to {machine}, {time}" on the record, and "Moved to {machine}." where the time is not
  /// known.
  public static func record(machine: String, time: String?) -> String {
    guard let time else { return fill(ClientPolicy.moveDone, [("machine", machine)]) }
    return fill(ClientPolicy.moveRecord, [("machine", machine), ("time", time)])
  }

  /// "Moved here from {machine}, {time}": the marker of an arrival, without the time where it is
  /// not known.
  public static func arrived(machine: String, time: String?) -> String {
    guard let time else { return fill(ClientPolicy.moveArrivedNoTime, [("machine", machine)]) }
    return fill(ClientPolicy.moveArrived, [("machine", machine), ("time", time)])
  }

  /// "A move to {machine} didn't finish.": the banner of section 10.5. `machine` is the computer
  /// the move goes to, on both sides of it.
  public static func unfinished(machine: String) -> String {
    fill(ClientPolicy.moveUnfinished, [("machine", machine)])
  }

  /// How long before `now` something happened, as the record says it: "just now", "5m ago",
  /// "1h 30m ago", "2d 1h ago". Both are seconds since the epoch.
  public static func ago(at: Double, now: Double) -> String {
    let seconds = max(0, now - at)
    if seconds < 60 { return ClientPolicy.moveAgoNow }
    return fill(ClientPolicy.moveAgo, [("duration", UsageTimeText.duration(seconds))])
  }

  /// The same for a time as the engine spells it; none when it is missing or cannot be read.
  static func ago(at: String?, now: Date) -> String? {
    at.flatMap(UsageTimestamp.date(from:)).map {
      ago(at: $0.timeIntervalSince1970, now: now.timeIntervalSince1970)
    }
  }
}
