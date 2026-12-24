import SoyehtProtocol

/// The order of what two documents of one file know about the disk. The person's choice between
/// the texts of a conflict is made in `EditorPaneLoad.swift`.
extension FileDocument {
  /// Whether this document knows less of the disk than `held`. The engine only counts the disk
  /// version up, and answers a mutation sent again after a reconnect as it answered it first.
  func predates(_ held: FileDocument) -> Bool {
    guard let mine = UInt64(diskRevision), let theirs = UInt64(held.diskRevision) else {
      return false
    }
    return mine < theirs
  }
}
