import SoyehtProtocol

/// Where the text of a pane that edits a file stands with the disk (contract 09 §3, items 14 and
/// 15). The editor pane and the writing panes read this one rule, so no pane looks saved while the
/// engine says the text is not on the disk.
public enum FileState: Equatable, Sendable {
  case loading
  case saved
  case unsaved
  case notSaved
  case conflict

  /// How much a header has to draw the eye to a state. Each screen gives it a palette role.
  public enum Tone: Equatable, Sendable {
    /// Nothing is pending.
    case quiet
    /// The text is on its way to the disk.
    case pending
    /// The text will not reach the disk unless something changes, so the person has to know.
    case attention
  }

  public init(_ view: EditorFileView?) {
    guard let view else {
      self = .loading
      return
    }
    if view.file.conflicted {
      self = .conflict
    } else if view.saveStatus.failure != nil {
      self = .notSaved
    } else {
      self = view.file.dirty ? .unsaved : .saved
    }
  }

  /// The word a header writes after the name of the file.
  public var word: String {
    switch self {
    case .loading: FileStateWords.loading
    case .saved: FileStateWords.saved
    case .unsaved: FileStateWords.unsaved
    case .notSaved: FileStateWords.notSaved
    case .conflict: FileStateWords.conflicted
    }
  }

  /// What a header that says nothing while all is well writes: the word for as long as the text
  /// is not on the disk.
  public var wordWhileOffDisk: String? { self == .saved || self == .loading ? nil : word }

  public var tone: Tone {
    switch self {
    case .loading, .saved: .quiet
    case .unsaved: .pending
    case .notSaved, .conflict: .attention
    }
  }
}

/// A choice a banner offers about its file.
public enum FileNoticeAction: String, CaseIterable, Equatable, Sendable {
  case compareVersions = "compare"
  case keepDraft = "keep-draft"
  case useDisk = "use-disk"
  case saveAgain = "save-again"

  public var title: String {
    switch self {
    case .compareVersions: ClientPolicy.editorConflictCompare
    case .keepDraft: ClientPolicy.editorConflictKeepDraft
    case .useDisk: ClientPolicy.editorConflictUseDisk
    case .saveAgain: ClientPolicy.editorSaveAgain
    }
  }

  /// The ink pill is for an answer that loses no text. Either choice of a conflict drops one.
  public var role: PanePillButtonStyle.Role {
    switch self {
    case .compareVersions: .primary
    case .keepDraft, .useDisk, .saveAgain: .secondary
    }
  }

  /// What the editor pane offers: it shows both versions, and the choice is made there.
  public static let editorPane: Set<Self> = [.compareVersions, .saveAgain]
  /// What a writing pane offers, on the Mac and the phone: its banner holds the choice.
  public static let writingPane: Set<Self> = [.keepDraft, .useDisk, .saveAgain]
}

/// A line of a pane about its file: what is wrong, and what can be done about it there.
public struct FileNotice: Equatable, Sendable, Identifiable {
  public enum Kind: String, Sendable {
    case conflict
    case saveFailed = "save-failed"
  }

  public let kind: Kind
  public let text: String
  public let actions: [FileNoticeAction]

  public var id: Kind { kind }

  /// What a pane says of a conflict: that the draft waits for a choice, or, of an engine that
  /// takes none (`EngineClient.offersConflictChoice`), that it cannot be made there.
  public static func conflictText(canChoose: Bool) -> String {
    let then =
      canChoose ? ClientPolicy.editorConflictWaiting : ClientPolicy.editorConflictNotTaken
    return "\(ClientPolicy.editorConflict) \(then)"
  }
}

extension EditorFileView {
  /// The banners of the pane that shows this file, in their order, with those of the pane's
  /// actions (`offered`) that apply. `canChoose`: the engine takes a choice.
  public func notices(offering offered: Set<FileNoticeAction>, canChoose: Bool) -> [FileNotice] {
    var notices: [FileNotice] = []
    if file.conflicted {
      let choices: [FileNoticeAction] = canChoose ? [.keepDraft, .useDisk] : []
      notices.append(
        FileNotice(
          kind: .conflict, text: FileNotice.conflictText(canChoose: canChoose),
          actions: ([.compareVersions] + choices).filter(offered.contains)))
    }
    if let text = saveStatus.text {
      notices.append(
        FileNotice(
          kind: .saveFailed, text: text,
          actions: [FileNoticeAction.saveAgain].filter(offered.contains)))
    }
    return notices
  }
}
