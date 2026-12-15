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

/// The folder a terminal header shows after its name, in the shell's own words: the home
/// directory is "~".
public enum PaneFolderText {
  public static func display(cwd: String, home: String) -> String {
    let path = cwd.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !home.isEmpty, home != "/" else { return path }
    if path == home { return "~" }
    return path.hasPrefix(home + "/") ? "~" + path.dropFirst(home.count) : path
  }
}
