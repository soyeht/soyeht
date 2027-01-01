import SoyehtProtocol

/// What the documents of a file say around a conflict: what a choice names, and which of two
/// knows more of the disk. The choice itself is made in `EditorPaneLoad.swift`.
extension FileDocument {
  /// The document to choose on when both texts are shown side by side: the revision of the draft
  /// that was read and the disk version of the disk text that was read, whatever arrived since.
  /// nil while either is still being read, when there is nothing to choose between.
  public static func comparing(draft: FileReadResult?, disk: FileReadResult?) -> FileDocument? {
    guard let draft, var shown = disk?.file else { return nil }
    shown.revision = draft.file.revision
    return shown
  }

  /// Whether this document knows less of the disk than `held`, or repeats a conflict `held` has
  /// already settled. The engine only counts the disk version up, and answers a mutation sent
  /// again after a reconnect as it answered it first.
  func predates(_ held: FileDocument) -> Bool {
    revisionPredates(diskRevision, held.diskRevision)
      || (conflicted && !held.conflicted && diskRevision == held.diskRevision)
  }

  /// This document, with what `held` knows of the disk when that is newer.
  func keepingDisk(of held: FileDocument) -> FileDocument {
    guard predates(held) else { return self }
    var file = self
    (file.diskRevision, file.conflicted) = (held.diskRevision, held.conflicted)
    return file
  }
}

extension WritingDocument {
  /// Whether this document has an older text than `held`, or an older look of the same text.
  func predates(_ held: WritingDocument) -> Bool {
    if revisionPredates(file.revision, held.file.revision) { return true }
    return file.revision == held.file.revision
      && revisionPredates(sidecarRevision, held.sidecarRevision)
  }
}

extension FileConflictEvent {
  /// Whether this event is older than `held` or repeats a conflict `held` has already settled.
  /// The engine moves `diskRevision` up when it records a new conflict, so equal revisions only
  /// belong to the conflict `held` already shows.
  func predates(_ held: FileDocument) -> Bool {
    if revisionPredates(draftRevision, held.revision)
      || revisionPredates(diskRevision, held.diskRevision)
    {
      return true
    }
    guard !held.conflicted,
      let draft = UInt64(draftRevision), let heldDraft = UInt64(held.revision),
      let disk = UInt64(diskRevision), let heldDisk = UInt64(held.diskRevision)
    else { return false }
    return draft == heldDraft && disk == heldDisk
  }
}

extension FileChangedOnDiskEvent {
  /// Whether this event knows less of the disk than `held`.
  func predates(_ held: FileDocument) -> Bool {
    revisionPredates(diskRevision, held.diskRevision)
  }
}

private func revisionPredates(_ candidate: String, _ held: String) -> Bool {
  guard let mine = UInt64(candidate), let theirs = UInt64(held) else { return false }
  return mine < theirs
}
