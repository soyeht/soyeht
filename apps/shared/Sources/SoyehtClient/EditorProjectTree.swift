import SoyehtProtocol

/// The project panel tree as a value: the folders the engine has listed, which
/// ones are expanded, and the selected entry. It holds no I/O, so the Mac and
/// the iPad share its rules and tests cover them without an engine.
public struct EditorProjectTree: Equatable, Sendable {
  public struct Node: Equatable, Sendable {
    public let name: String
    public let path: String
    public let isDirectory: Bool
    public let ignored: Bool

    /// The folder new entries go into when created from this node: the folder
    /// itself, or the parent of a file.
    public var creationDirectory: String {
      isDirectory ? path : EditorProjectTree.parent(of: path)
    }
  }

  public struct Row: Identifiable, Equatable, Sendable {
    public let node: Node
    public let depth: Int
    public let expanded: Bool
    public var id: String { node.path }
  }

  public enum DisplayRow: Identifiable, Equatable, Sendable {
    case entry(Row)
    case truncated(directory: String, depth: Int)

    public var id: String {
      switch self {
      case .entry(let row): row.id
      case .truncated(let directory, _): "/truncated/\(directory)"
      }
    }
  }

  /// Keys the tree answers the way Zed's project panel does.
  public enum Key: Sendable {
    case up, down, left, right, first, last
  }

  /// The empty path names the workspace root.
  public static let root = ""
  public static let truncatedMessage = "Only the first entries are shown."

  public private(set) var children: [String: [Node]] = [:]
  public private(set) var expanded: Set<String> = [root]
  public private(set) var truncated: Set<String> = []
  public var selection: String?
  public private(set) var showIgnored = false
  /// The expanded folders in the order they were opened, the newest last.
  private var opened: [String] = []
  /// Folders on screen that the engine did not watch at the last request: nothing tells what
  /// changed in them, so they are listed again when it watches them.
  private var unwatched: Set<String> = []

  public init() {}

  /// Visible rows in display order, with a trailing marker after each truncated folder.
  public var displayRows: [DisplayRow] {
    var result: [DisplayRow] = []
    func visit(_ directory: String, depth: Int) {
      for node in children[directory] ?? [] {
        let open = node.isDirectory && expanded.contains(node.path)
        result.append(.entry(Row(node: node, depth: depth, expanded: open)))
        if open { visit(node.path, depth: depth + 1) }
      }
      if truncated.contains(directory) {
        result.append(.truncated(directory: directory, depth: depth))
      }
    }
    visit(Self.root, depth: 0)
    return result
  }

  /// Visible entry rows in display order: each expanded, listed folder's children
  /// follow it, one level deeper.
  public var rows: [Row] {
    displayRows.compactMap {
      if case .entry(let row) = $0 { row } else { nil }
    }
  }

  /// Folders whose listing is on screen.
  var listedDirectories: [String] {
    expanded.filter { children[$0] != nil && isReachable($0) }.sorted()
  }

  /// The folders on screen that the client watches: all of them, or the root and the ones opened
  /// last when there are more than the engine takes.
  public var watchedDirectories: [String] {
    let listed = listedDirectories
    let limit = ProtocolLimits.projectTreeWatches
    guard listed.count > limit else { return listed }
    let shown = Set(listed)
    return ([Self.root] + opened.filter(shown.contains).suffix(limit - 1)).sorted()
  }

  /// Notes that the engine watches `watched`. Returns the folders to list again, and whether this
  /// is the first time that some on screen are left out.
  mutating func settleWatched(_ watched: [String]) -> (stale: [String], leavesOut: Bool) {
    let stale = watched.filter(unwatched.contains)
    let before = unwatched
    unwatched = Set(listedDirectories).subtracting(watched)
    return (stale, before.isEmpty && !unwatched.isEmpty)
  }

  /// Expanded folders on screen that still need a listing; a nested folder
  /// waits until its parent's listing shows it.
  public var directoriesToLoad: [String] {
    expanded.filter { directory in
      children[directory] == nil && isReachable(directory)
        && (directory == Self.root || node(at: directory)?.isDirectory == true)
    }.sorted()
  }

  public func node(at path: String) -> Node? {
    children[Self.parent(of: path)]?.first { $0.path == path }
  }

  /// Whether a listing for `directory` still belongs in the tree.
  func wants(_ directory: String) -> Bool {
    directory == Self.root || (expanded.contains(directory) && isReachable(directory))
  }

  /// Stores one folder listing. Entries that disappeared take their expanded
  /// descendants and the selection with them.
  public mutating func apply(_ listing: ProjectTreeListResult) {
    let nodes = listing.entries.map {
      Node(
        name: $0.name, path: $0.path, isDirectory: $0.kind == .directory, ignored: $0.ignored)
    }
    let kept = Set(nodes.map(\.path))
    let folders = Set(nodes.filter(\.isDirectory).map(\.path))
    for old in children[listing.path] ?? []
    where !kept.contains(old.path) || (old.isDirectory && !folders.contains(old.path)) {
      forget(old.path)
    }
    children[listing.path] = nodes
    if listing.truncated {
      truncated.insert(listing.path)
    } else {
      truncated.remove(listing.path)
    }
  }

  /// Expands a folder and reports whether it still has to be listed.
  @discardableResult
  public mutating func expand(_ directory: String) -> Bool {
    recordExpanded(directory)
    return children[directory] == nil
  }

  /// Closes a folder. Nested folders stay expanded for when it reopens, but
  /// their listings go: nothing watches a hidden folder, so they would be stale.
  public mutating func collapse(_ directory: String) {
    guard directory != Self.root else { return }
    expanded.remove(directory)
    opened.removeAll { $0 == directory }
    let prefix = directory + "/"
    children = children.filter { $0.key != directory && !$0.key.hasPrefix(prefix) }
    truncated = truncated.filter { $0 != directory && !$0.hasPrefix(prefix) }
  }

  @discardableResult
  public mutating func toggle(_ directory: String) -> Bool {
    if expanded.contains(directory), directory != Self.root {
      collapse(directory)
      return false
    }
    return expand(directory)
  }

  /// Switching ignored files forgets every listing; expanded folders reload.
  public mutating func setShowIgnored(_ show: Bool) {
    guard show != showIgnored else { return }
    showIgnored = show
    forgetListings()
  }

  /// Every folder has to be listed again; the ones that are open stay open.
  mutating func forgetListings() {
    children = [:]
    truncated = []
  }

  /// Expands every folder above `path` and selects it, as Zed's
  /// `auto_reveal_entries` does. Returns the folders that need a listing.
  @discardableResult
  public mutating func reveal(_ path: String) -> [String] {
    for directory in Self.ancestors(of: path).reversed() where directory != Self.root {
      recordExpanded(directory)
    }
    selection = path
    return directoriesToLoad
  }

  /// Moves the selection or opens and closes folders. Returns a folder that
  /// must be listed before the move can show its children.
  @discardableResult
  public mutating func handle(_ key: Key) -> String? {
    let rows = rows
    guard !rows.isEmpty else { return nil }
    let index = selection.flatMap { path in rows.firstIndex { $0.node.path == path } }
    switch key {
    case .first: selection = rows.first?.node.path
    case .last: selection = rows.last?.node.path
    case .up:
      selection = rows[max(0, (index ?? rows.count) - 1)].node.path
    case .down:
      selection = rows[index.map { min(rows.count - 1, $0 + 1) } ?? 0].node.path
    case .right:
      guard let index, rows[index].node.isDirectory else { return nil }
      let path = rows[index].node.path
      if !rows[index].expanded { return expand(path) ? path : nil }
      if index + 1 < rows.count, rows[index + 1].depth > rows[index].depth {
        selection = rows[index + 1].node.path
      }
    case .left:
      guard let index else { return nil }
      if rows[index].expanded {
        collapse(rows[index].node.path)
      } else {
        let parent = Self.parent(of: rows[index].node.path)
        if parent != Self.root { selection = parent }
      }
    }
    return nil
  }

  public static func parent(of path: String) -> String {
    guard let slash = path.lastIndex(of: "/") else { return root }
    return String(path[..<slash])
  }

  /// Every folder above `path`, nearest first, ending with the root.
  public static func ancestors(of path: String) -> [String] {
    var folders: [String] = []
    var current = path
    while current != root {
      current = parent(of: current)
      folders.append(current)
    }
    return folders
  }

  public static func join(_ directory: String, _ name: String) -> String {
    directory.isEmpty ? name : "\(directory)/\(name)"
  }

  /// Where `path` goes when it is renamed to `name` as typed, or nil when it already has that name.
  /// Names are compared by their bytes: two forms of one accented letter are two names on a disk.
  public static func renameTarget(for path: String, to name: String) -> String? {
    let target = join(parent(of: path), name)
    return target.utf8.elementsEqual(path.utf8) ? nil : target
  }

  /// Whether the row a name is typed at is shown: `path` itself, or the folder the new entry goes
  /// into.
  public func hasEditRow(path: String, creating: Bool) -> Bool {
    if creating && path == Self.root { return true }
    return displayRows.contains { item in
      guard case .entry(let row) = item, row.node.path == path else { return false }
      return !creating || row.node.isDirectory
    }
  }

  /// The folder new entries go into: the selected folder, or the folder of the
  /// selected file, or the root.
  public var creationDirectory: String {
    guard let selection else { return Self.root }
    if let node = node(at: selection) { return node.creationDirectory }
    return Self.parent(of: selection)
  }

  /// A folder is reachable when it is the root or every folder above it is expanded.
  private func isReachable(_ directory: String) -> Bool {
    var current = directory
    while current != Self.root {
      guard expanded.contains(current) else { return false }
      current = Self.parent(of: current)
    }
    return true
  }

  private mutating func recordExpanded(_ directory: String) {
    expanded.insert(directory)
    guard directory != Self.root else { return }
    opened.removeAll { $0 == directory }
    opened.append(directory)
  }

  private mutating func forget(_ path: String) {
    let prefix = path + "/"
    expanded = expanded.filter { $0 != path && !$0.hasPrefix(prefix) }
    opened.removeAll { $0 == path || $0.hasPrefix(prefix) }
    children = children.filter { $0.key != path && !$0.key.hasPrefix(prefix) }
    truncated = truncated.filter { $0 != path && !$0.hasPrefix(prefix) }
    if let selection, selection == path || selection.hasPrefix(prefix) { self.selection = nil }
  }
}
