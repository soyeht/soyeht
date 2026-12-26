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

  /// Whether this document knows less of the disk than `held`. The engine only counts the disk
  /// version up, and answers a mutation sent again after a reconnect as it answered it first.
  func predates(_ held: FileDocument) -> Bool {
    guard let mine = UInt64(diskRevision), let theirs = UInt64(held.diskRevision) else {
      return false
    }
    return mine < theirs
  }
}
