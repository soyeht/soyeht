import SoyehtProtocol

/// Where the editor view is asked to land: a caret, or a selection, at lines of the whole file.
public struct EditorNavigationTarget: Sendable {
  public let id: String
  public let fileId: String
  public let position: TextPosition
  /// When set, the landing selects `position..<selectionEnd`, such as a match.
  public let selectionEnd: TextPosition?

  public init(
    id: String, fileId: String, position: TextPosition, selectionEnd: TextPosition? = nil
  ) {
    self.id = id
    self.fileId = fileId
    self.position = position
    self.selectionEnd = selectionEnd
  }
}
