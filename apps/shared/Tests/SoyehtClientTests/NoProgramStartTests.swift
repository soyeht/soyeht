import Foundation
import Testing

/// Every way a Swift file starts a program: `Process`, the spawn family, `fork`, `exec*`, `popen`
/// and the C `system` (a call written bare, so `.system(` of a font or a link is not one).
private func startsAProgram(_ text: String) -> Bool {
  let patterns = [
    #"\bProcess\s*\(\)"#, #"\bProcess\s*\.\s*(run|init)\b"#, #"\bNSTask\b"#,
    #"\bposix_spawn"#, #"\bProcess\.init\b"#,
    // A bare call, or one qualified by its module (`Darwin.system(`), not `.system(` of a font.
    #"(?<![.\w])(?<!case )((Darwin|Glibc|Foundation)\.)?(fork|popen|system|execv\w*|execl\w*)\s*\("#,
  ]
  // A line of comment names what it likes: only code starts a program.
  let code = text.split(separator: "\n", omittingEmptySubsequences: false)
    .filter { !$0.trimmingCharacters(in: .whitespaces).hasPrefix("//") }
    .joined(separator: "\n")
  return patterns.contains { code.range(of: $0, options: .regularExpression) != nil }
}

/// The iPhone and iPad build holds no code that starts a program (contract 22, section 3): what
/// the shared client or the phone's own sources start with `Process` sits in a file that exists
/// on macOS alone.
@Test func nothingThatStartsAProgramReachesTheIPhoneAndIPadBuild() throws {
  let root = URL(fileURLWithPath: #filePath)
    .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
    .deletingLastPathComponent().deletingLastPathComponent()
  var starters = 0
  for directory in ["apps/shared/Sources", "apps/ios/Sources"] {
    let files = try #require(
      FileManager.default.enumerator(
        at: root.appendingPathComponent(directory), includingPropertiesForKeys: nil))
    for case let file as URL in files where file.pathExtension == "swift" {
      let text = try String(contentsOf: file, encoding: .utf8)
      guard startsAProgram(text) else { continue }
      starters += 1
      #expect(
        text.hasPrefix("#if os(macOS)"),
        "\(file.lastPathComponent) starts a program on every system")
    }
  }
  #expect(starters >= 2, "the guard found the files that start a program")
}
