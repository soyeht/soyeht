import Foundation

/// What a workspace's tab says: the avatar's name over the folder's name when the workspace has
/// an avatar (the approved redesign), the workspace's own name alone when it has none.
public struct WorkspaceTabPresentation: Equatable, Sendable {
  public let title: String
  /// The folder's name, under the title. Nil when the title is the workspace's own name.
  public let subtitle: String?

  public init(workspaceName: String, workspacePath: String, avatarName: String?) {
    let avatar = avatarName?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
    guard !avatar.isEmpty else {
      title = workspaceName
      subtitle = nil
      return
    }
    title = avatar
    let folder = (workspacePath as NSString).lastPathComponent
    subtitle = folder.isEmpty || folder == "/" ? workspaceName : folder
  }
}

/// The folder a terminal header shows after its name: the user's home is "~" and the rest of a
/// path inside it follows with its own separators. A folder that only starts with home's
/// characters is not inside it. The rule is `cwd` of `contracts/vectors/pane-header.json`.
public enum PaneFolderText {
  public static func display(cwd: String, home: String?) -> String {
    let path = cwd.trimmingCharacters(in: .whitespacesAndNewlines)
    guard let home else { return path }
    let root = String(home.reversed().drop(while: { $0 == "/" || $0 == "\\" }).reversed())
    guard !root.isEmpty, path.hasPrefix(root) else { return path }
    let rest = path.dropFirst(root.count)
    if rest.isEmpty { return "~" }
    return rest.first == "/" || rest.first == "\\" ? "~" + rest : path
  }
}
