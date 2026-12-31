import Foundation
import SoyehtProtocol
import SwiftUI

public struct FilePathReference: Equatable, Sendable {
  public let path: String
  public let line: UInt32
  public let column: UInt32?

  public init(path: String, line: UInt32, column: UInt32? = nil) {
    self.path = path
    self.line = line
    self.column = column
  }

  /// The reference a label stands for, read the way the workspace's system writes paths.
  public static func parse(_ value: String, dialect: FilePathDialect) -> FilePathReference? {
    let text = value.trimmingCharacters(in: .whitespacesAndNewlines)
    let range = NSRange(text.startIndex..<text.endIndex, in: text)
    guard let match = FilePathLinks.matcher(for: dialect)?.firstMatch(in: text, range: range),
      match.range == range,
      let parts = FilePathLinks.parts(of: match, in: text, dialect: dialect),
      let line = UInt32(parts.line), line > 0,
      let path = FilePathLinks.path(parts.path, dialect: dialect)
    else { return nil }
    let column: UInt32?
    if let columnText = parts.column {
      guard let value = UInt32(columnText), value > 0 else { return nil }
      column = value - 1
    } else {
      column = nil
    }
    return FilePathReference(path: path, line: line - 1, column: column)
  }
}

/// How the paths of a workspace are written, which is the system the workspace is on. A Mac,
/// iPhone or iPad workspace is `.posix`. `.windows` is what a client connected to a Windows
/// engine reads (the desktop client reads it on Windows): `\` separates like `/`, a drive or a
/// UNC share makes a path absolute, a path may be quoted to hold whitespace, and the MSVC
/// `file(line,column)` is a location. Both, and which system reads by which, are held together by
/// `contracts/vectors/file-paths.json`.
public enum FilePathDialect: Sendable, CaseIterable {
  case posix
  case windows

  /// How a machine of `system` writes its paths; none for a system this build does not know.
  public init?(system: MachineSystem) {
    switch system {
    case .macos, .linux: self = .posix
    case .windows: self = .windows
    case .unknown: return nil
    }
  }
}

public enum FilePathTextSegment: Equatable, Sendable {
  case plain(String)
  case reference(String, FilePathReference)
}

public enum FilePathLinks {
  private static let cjk =
    #"\u3041-\u3096\u3099-\u309A\u309D-\u309F\u30A1-\u30FA\u30FC-\u30FF\u31F0-\u31FF"#
    + #"\u3400-\u4DBF\u4E00-\u9FFF\uF900-\uFAFF\uFF66-\uFF9F\U00020000-\U000323AF"#
  private static let word = #"\p{L}\p{N}\p{M}"#
  private static let name = #"[\#(word)_@+.\-&&[^\u20E3\uFE00-\uFE0F]]+"#
  private static let nonCjkBefore = #"[\#(word)_./\-&&[^\#(cjk)\u20E3\uFE00-\uFE0F]]"#
  private static let anyBefore = #"[\#(word)_./\-&&[^\u20E3\uFE00-\uFE0F]]"#

  static let posixMatcher: NSRegularExpression? = {
    let lead = #"(?:(?<!\#(nonCjkBefore))(?!_|[\#(cjk)])|(?<!\#(anyBefore))(?=_))"#
    let nonCjk = #"\#(lead)(?:\./)?(?:(?:\#(name)/)+\#(name)|\#(name)\.\#(name))"#
    let cjkStart =
      #"(?<!\#(anyBefore))(?:[\#(cjk)]+/(?:\#(name)/)*\#(name)|[\#(cjk)]+\.\#(name))"#
    do {
      return try NSRegularExpression(
        pattern: #"(\#(nonCjk)|\#(cjkStart)):([1-9][0-9]*)(?::([1-9][0-9]*))?(?![A-Za-z0-9_:])"#
      )
    } catch {
      assertionFailure("The posix file pattern does not compile: \(error)")
      return nil
    }
  }()

  /// The windows dialect: a quoted path (groups 1 to 4: quote, path, line, column) or an
  /// unquoted one (groups 5 to 9: path, line, column, and the MSVC line and column).
  static let windowsMatcher: NSRegularExpression? = {
    let separator = #"[\\/]"#
    let root =
      #"(?:[A-Za-z]:\#(separator)|\\\\\#(name)\#(separator)\#(name)\#(separator)|\.\#(separator))"#
    let nonCjkBeforeWin = #"[\#(word)_./\\\-&&[^\#(cjk)\u20E3\uFE00-\uFE0F]]"#
    let anyBeforeWin = #"[\#(word)_./\\\-&&[^\u20E3\uFE00-\uFE0F]]"#
    let lead = #"(?:(?<!\#(nonCjkBeforeWin))(?!_|[\#(cjk)])|(?<!\#(anyBeforeWin))(?=_))"#
    let nonCjk = #"\#(lead)\#(root)?(?:(?:\#(name)\#(separator))+\#(name)|\#(name)\.\#(name))"#
    let cjkStart =
      #"(?<!\#(anyBeforeWin))(?:[\#(cjk)]+\#(separator)(?:\#(name)\#(separator))*\#(name)"#
      + #"|[\#(cjk)]+\.\#(name))"#
    let unquoted =
      #"(\#(nonCjk)|\#(cjkStart))"#
      + #"(?::([1-9][0-9]*)(?::([1-9][0-9]*))?(?![A-Za-z0-9_:])|\(([1-9][0-9]*)(?:,([1-9][0-9]*))?\))"#
    let part = #"[^"'<>|*?:\\/\p{Cc}]+"#
    let quotedRoot =
      #"(?:[A-Za-z]:\#(separator)|\\\\\#(part)\#(separator)\#(part)\#(separator)|\.\#(separator))"#
    let quoted =
      #"(?<!\#(nonCjkBeforeWin))(["'])(?=[^"'\p{Cc}]*?[^\#(word)_@+.\\/:"'\p{Cc}-])"#
      + #"(\#(quotedRoot)?(?:(?:\#(part)\#(separator))+\#(part)|\#(part)\.\#(part))):([1-9][0-9]*)(?::([1-9][0-9]*))?\1"#
    do {
      return try NSRegularExpression(pattern: "\(quoted)|\(unquoted)")
    } catch {
      assertionFailure("The windows file pattern does not compile: \(error)")
      return nil
    }
  }()

  static func matcher(for dialect: FilePathDialect) -> NSRegularExpression? {
    dialect == .windows ? windowsMatcher : posixMatcher
  }

  /// The path, line and column texts of a match.
  static func parts(of match: NSTextCheckingResult, in text: String, dialect: FilePathDialect)
    -> (path: String, line: String, column: String?)?
  {
    func group(_ index: Int) -> String? {
      Range(match.range(at: index), in: text).map { String(text[$0]) }
    }
    switch dialect {
    case .posix:
      guard let path = group(1), let line = group(2) else { return nil }
      return (path, line, group(3))
    case .windows:
      if let path = group(2), let line = group(3) { return (path, line, group(4)) }
      guard let path = group(5), let line = group(6) ?? group(8) else { return nil }
      return (path, line, group(6) != nil ? group(7) : group(9))
    }
  }

  private static func isCharacterBoundary(_ index: String.Index, in text: String) -> Bool {
    index == text.endIndex || text.index(before: text.index(after: index)) == index
  }

  static func matches(in text: String, dialect: FilePathDialect)
    -> [(range: Range<String.Index>, reference: FilePathReference)]
  {
    guard let matcher = matcher(for: dialect) else { return [] }
    let range = NSRange(text.startIndex..<text.endIndex, in: text)
    return Array(
      matcher.matches(in: text, range: range).lazy.compactMap {
        guard let matchedRange = Range($0.range, in: text),
          isCharacterBoundary(matchedRange.lowerBound, in: text),
          isCharacterBoundary(matchedRange.upperBound, in: text),
          let reference = FilePathReference.parse(String(text[matchedRange]), dialect: dialect)
        else { return nil }
        return (matchedRange, reference)
      }.prefix(ClientPolicy.capsFileLinks))
  }

  public static func segments(in text: String, dialect: FilePathDialect)
    -> [FilePathTextSegment]
  {
    let found = matches(in: text, dialect: dialect)
    guard !found.isEmpty else { return [.plain(text)] }
    var result: [FilePathTextSegment] = []
    var cursor = text.startIndex
    for (matchedRange, reference) in found {
      if cursor < matchedRange.lowerBound {
        result.append(.plain(String(text[cursor..<matchedRange.lowerBound])))
      }
      result.append(.reference(String(text[matchedRange]), reference))
      cursor = matchedRange.upperBound
    }
    if cursor < text.endIndex { result.append(.plain(String(text[cursor...]))) }
    return result
  }

  static func valid(_ path: String) -> Bool {
    guard !path.isEmpty, path.utf8.count <= ProtocolLimits.editorPathBytes, !path.hasPrefix("/")
    else {
      return false
    }
    return path.split(separator: "/", omittingEmptySubsequences: false).allSatisfy {
      !$0.isEmpty && $0 != "." && $0 != ".."
    }
  }

  /// Whether `path` is one a reference may hold, written as `path(_:dialect:)` writes it.
  static func holds(_ path: String, dialect: FilePathDialect) -> Bool {
    // A share is kept with `/` and read from a label with `\`.
    let label = path.hasPrefix("//") ? #"\\"# + path.dropFirst(2) : path
    return self.path(label, dialect: dialect) == path
  }

  /// The path a label names, with `/` between components and no leading `./`, or nil when it only
  /// looks like a reference. In the windows dialect a drive (`C:/`) or a share (`//server/share/`)
  /// is kept as written as the root of an absolute path.
  static func path(_ raw: String, dialect: FilePathDialect) -> String? {
    guard dialect == .windows else {
      let path = raw.hasPrefix("./") ? String(raw.dropFirst(2)) : raw
      return valid(path) ? path : nil
    }
    let normal = raw.replacingOccurrences(of: "\\", with: "/")
    var root = ""
    var rest = Substring(normal)
    let letters = Array(raw)
    if letters.count >= 3, letters[0].isASCII, letters[0].isLetter, letters[1] == ":",
      letters[2] == "\\" || letters[2] == "/"
    {
      root = String(normal.prefix(3))
      rest = normal.dropFirst(3)
    } else if raw.hasPrefix("\\\\") {
      let parts = normal.dropFirst(2).split(
        separator: "/", maxSplits: 2, omittingEmptySubsequences: false)
      if parts.count == 3, ![".", ".."].contains(parts[0]), ![".", ".."].contains(parts[1]),
        !parts[0].isEmpty, !parts[1].isEmpty
      {
        root = "//\(parts[0])/\(parts[1])/"
        rest = parts[2]
      }
    }
    var path = String(rest)
    if root.isEmpty, path.hasPrefix("./") { path.removeFirst(2) }
    guard root.utf8.count + path.utf8.count <= ProtocolLimits.editorPathBytes,
      valid(path)
    else { return nil }
    return root + path
  }
}

public struct FilePathOpenAction: Sendable {
  private let handler: (@MainActor @Sendable (String, FilePathReference) -> Void)?
  /// How the engine whose words are shown writes its paths (`EngineClient.filePathDialect`);
  /// none marks no file reference.
  let dialect: FilePathDialect?

  public init(
    dialect: FilePathDialect?,
    _ handler: @escaping @MainActor @Sendable (String, FilePathReference) -> Void
  ) {
    (self.dialect, self.handler) = (dialect, handler)
  }

  fileprivate init() { (dialect, handler) = (nil, nil) }

  fileprivate var enabled: Bool { handler != nil }

  @MainActor public func callAsFunction(workspaceId: String, reference: FilePathReference) {
    handler?(workspaceId, reference)
  }
}

private struct FilePathOpenActionKey: EnvironmentKey {
  static let defaultValue = FilePathOpenAction()
}

extension EnvironmentValues {
  public var filePathOpenAction: FilePathOpenAction {
    get { self[FilePathOpenActionKey.self] }
    set { self[FilePathOpenActionKey.self] = newValue }
  }
}

public struct FilePathText: View {
  private let base: AttributedString
  private let workspaceId: String
  @Environment(\.filePathOpenAction) private var openFile
  @Environment(\.webLinkOpenAction) private var openWeb

  public init(_ text: String, workspaceId: String) {
    self.init(AttributedString(text), workspaceId: workspaceId)
  }

  /// Text that already carries its own styling (a Markdown reply): file references and web
  /// addresses are linked in the stretches that have no link yet.
  public init(_ text: AttributedString, workspaceId: String) {
    base = text
    self.workspaceId = workspaceId
  }

  public var body: some View {
    Text(attributedText)
      .environment(
        \.openURL,
        OpenURLAction { url in
          if let dialect = openFile.dialect,
            let reference = Self.reference(from: url, dialect: dialect)
          {
            openFile(workspaceId: workspaceId, reference: reference)
            return .handled
          }
          guard ["http", "https"].contains(url.scheme?.lowercased()) else { return .discarded }
          openWeb(workspaceId: workspaceId, url: url)
          return .handled
        })
  }

  private var attributedText: AttributedString {
    guard openFile.enabled || openWeb.enabled else { return base }
    return Self.attributedText(base, dialect: openFile.dialect, linkWeb: openWeb.enabled)
  }

  static func attributedText(
    _ base: AttributedString, dialect: FilePathDialect?, linkWeb: Bool
  ) -> AttributedString {
    var result = base
    let text = String(base.characters)
    // An address first: a file named inside it belongs to it.
    if linkWeb {
      for web in WebLinkRouting.links(in: text) {
        link(web.range, in: text, to: web.url, of: &result)
      }
    }
    if let dialect {
      for (range, reference) in FilePathLinks.matches(in: text, dialect: dialect) {
        link(range, in: text, to: url(for: reference), of: &result)
      }
    }
    return result
  }

  /// Links `range` of `source` unless the author already linked those characters.
  private static func link(
    _ range: Range<String.Index>, in source: String, to url: URL?,
    of text: inout AttributedString
  ) {
    let startOffset = source.unicodeScalars.distance(
      from: source.startIndex, to: range.lowerBound)
    let endOffset = source.unicodeScalars.distance(from: source.startIndex, to: range.upperBound)
    let start = text.unicodeScalars.index(text.unicodeScalars.startIndex, offsetBy: startOffset)
    let end = text.unicodeScalars.index(text.unicodeScalars.startIndex, offsetBy: endOffset)
    for run in text[start..<end].runs where run.link == nil {
      text[run.range].link = url
    }
  }

  static func url(for reference: FilePathReference) -> URL? {
    var components = URLComponents()
    components.scheme = "soyeht-file"
    components.host = "open"
    components.queryItems = [
      URLQueryItem(name: "path", value: reference.path),
      URLQueryItem(name: "line", value: String(reference.line)),
      URLQueryItem(name: "column", value: reference.column.map(String.init)),
    ]
    return components.url
  }

  static func reference(from url: URL, dialect: FilePathDialect) -> FilePathReference? {
    guard url.scheme == "soyeht-file", url.host == "open",
      let items = URLComponents(url: url, resolvingAgainstBaseURL: false)?.queryItems
    else { return nil }
    let values = Dictionary(
      items.compactMap { item in item.value.map { (item.name, $0) } },
      uniquingKeysWith: { first, _ in first })
    guard let path = values["path"], FilePathLinks.holds(path, dialect: dialect),
      let lineText = values["line"], let line = UInt32(lineText)
    else { return nil }
    let column = values["column"].flatMap(UInt32.init)
    return FilePathReference(path: path, line: line, column: column)
  }
}
