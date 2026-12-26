import Foundation
import SoyehtProtocol

/// What the row of a tool call says about the files it touches: each path once, shortened to the
/// workspace folder, so a path the title names is not repeated by the locations under it.
///
/// The adapters name the same file twice: the title carries it (an adapter may leave the leading
/// separator off) and so does the first location. A row that prints both draws the whole path of
/// the machine two times for one edit. The rule is `contracts/vectors/tool-rows.json`, which the
/// desktop client's `tool_row` passes as well. Slash and backslash are one separator on every
/// system, so a path is compared as text, scalar by scalar, and never as a `URL`.
struct ToolRowText: Equatable, Sendable {
  /// The title with the workspace folder taken off each path that starts with it.
  let title: String
  /// The locations that add something to the title, relative to the workspace when inside it.
  let locations: [String]

  /// The row of `tool`. `root` is the folder of the workspace: a path inside it is shown relative
  /// to it, and a path outside it as it is. A location with no line that the title already
  /// names, or that is the workspace folder itself (where a command ran), is left out; one with
  /// a line keeps the line, which the title does not carry, counted from 1.
  init(tool: ToolCall, root: String?) {
    let title = root.map { Self.shortened(tool.title, root: $0) } ?? tool.title
    let titleScalars = Array(Self.slashes(title))
    self.title = title
    locations = tool.locations.compactMap { location in
      let path = Self.relative(location.path, root: root)
      if let line = location.line { return "\(path):\(UInt64(line) + 1)" }
      return path == "." || Self.names(titleScalars, Array(path.unicodeScalars)) ? nil : path
    }
  }

  /// `text` with every backslash written as a slash.
  private static func slashes(_ text: String) -> String.UnicodeScalarView {
    var scalars = String.UnicodeScalarView()
    for scalar in text.unicodeScalars { scalars.append(scalar == "\\" ? "/" : scalar) }
    return scalars
  }

  /// The folder of the workspace written with slashes and no trailing one, or nil when it has no
  /// name (the root of the disk).
  private static func folder(_ root: String) -> String? {
    var scalars = Array(slashes(root))
    while scalars.last == "/" { scalars.removeLast() }
    return scalars.isEmpty ? nil : String(String.UnicodeScalarView(scalars))
  }

  /// `path` relative to `root` when it is inside it (written with `/`), else as it is.
  private static func relative(_ path: String, root: String?) -> String {
    guard let root = root.flatMap(folder) else { return path }
    let prefix = Array(root.unicodeScalars)
    let whole = Array(slashes(path))
    guard whole.starts(with: prefix) else { return path }
    var inside = Array(whole.dropFirst(prefix.count))
    if inside.isEmpty { return "." }
    guard inside.first == "/" else { return path }
    while inside.first == "/" { inside.removeFirst() }
    while inside.last == "/" { inside.removeLast() }
    return inside.isEmpty ? "." : String(String.UnicodeScalarView(inside))
  }

  /// Where a path in a sentence starts or ends.
  private static func isBreak(_ scalar: Unicode.Scalar?) -> Bool {
    guard let scalar else { return true }
    return scalar.properties.isWhitespace || "\"'`()[],;=".unicodeScalars.contains(scalar)
  }

  /// The places `needle` starts in `text`, one after the other, never overlapping.
  private static func starts(of needle: [Unicode.Scalar], in text: [Unicode.Scalar]) -> [Int] {
    guard !needle.isEmpty, text.count >= needle.count else { return [] }
    var found: [Int] = []
    var at = 0
    while at + needle.count <= text.count {
      if text[at..<(at + needle.count)].elementsEqual(needle) {
        found.append(at)
        at += needle.count
      } else {
        at += 1
      }
    }
    return found
  }

  /// Whether `title` holds `path` as a whole word: not a piece of a longer path or name.
  private static func names(_ title: [Unicode.Scalar], _ path: [Unicode.Scalar]) -> Bool {
    starts(of: path, in: title).contains { at in
      isBreak(at > 0 ? title[at - 1] : nil)
        && isBreak(at + path.count < title.count ? title[at + path.count] : nil)
    }
  }

  /// `title` with the folder of the workspace taken off each path that starts with it. An adapter
  /// may write the folder without its leading separator, or with slashes where the folder has
  /// backslashes, and a path that is the folder itself becomes `.`.
  private static func shortened(_ title: String, root: String) -> String {
    guard folder(root) != nil else { return title }
    var whole = Array(root.unicodeScalars)
    while let last = whole.last, last == "/" || last == "\\" { whole.removeLast() }
    var bare = whole
    while let first = bare.first, first == "/" || first == "\\" { bare.removeFirst() }
    var forms: [[Unicode.Scalar]] = []
    // The longer form first: the bare form is a part of it.
    for form in [whole, bare] {
      for written in [form, Array(slashes(String(String.UnicodeScalarView(form))))]
      where !forms.contains(written) {
        forms.append(written)
      }
    }
    return String(String.UnicodeScalarView(forms.reduce(Array(title.unicodeScalars), strip)))
  }

  /// `text` with `folder` taken off each path that starts with it: the folder and its separator
  /// when a path goes on inside it, and the folder alone becomes `.`.
  private static func strip(_ text: [Unicode.Scalar], _ folder: [Unicode.Scalar])
    -> [Unicode.Scalar]
  {
    var out: [Unicode.Scalar] = []
    var done = 0
    for at in starts(of: folder, in: text) {
      let after = at + folder.count
      guard at >= done, isBreak(at > 0 ? text[at - 1] : nil) else { continue }
      let next = after < text.count ? text[after] : nil
      let shown: [Unicode.Scalar]
      let separator: Int
      if next == "/" || next == "\\" {
        // A path inside the folder: the folder and its separator go.
        guard after + 1 < text.count, !isBreak(text[after + 1]) else { continue }
        shown = []
        separator = 1
      } else if isBreak(next) {
        // The folder itself.
        shown = ["."]
        separator = 0
      } else {
        continue
      }
      out.append(contentsOf: text[done..<at])
      out.append(contentsOf: shown)
      done = after + separator
    }
    out.append(contentsOf: text[done...])
    return out
  }
}

extension ToolStatus {
  /// The word at the end of a tool call's row (`contracts/vectors/tool-rows.json`, `statuses`). A
  /// call that was running when its turn was cancelled reads cancelled, never done; a status this
  /// build does not know shows no word.
  var rowWord: String {
    switch self {
    case .pending: "pending"
    case .in_progress: "● running"
    case .completed: "✓ done"
    case .failed: "✕ failed"
    case .cancelled: "■ cancelled"
    case .unknown: ""
    }
  }
}
