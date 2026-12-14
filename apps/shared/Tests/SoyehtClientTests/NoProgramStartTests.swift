import Foundation
import Testing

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
      guard text.contains("Process()") || text.contains("posix_spawn") || text.contains("NSTask")
      else { continue }
      starters += 1
      #expect(
        text.hasPrefix("#if os(macOS)"),
        "\(file.lastPathComponent) starts a program on every system")
    }
  }
  #expect(starters >= 2, "the guard found the files that start a program")
}
