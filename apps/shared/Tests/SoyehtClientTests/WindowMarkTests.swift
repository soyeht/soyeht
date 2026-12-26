#if os(macOS)
  import Foundation
  import Testing
  @testable import SoyehtClient

  /// The command line reads the mark the app holds: the file, its name and the lock are the
  /// contract's on both sides. `--list-windows` changes nothing on the machine.
  @MainActor @Test func theCommandLineSeesAWindowMarkedByTheMacApp() throws {
    guard let fixture = EngineFixture() else { return }
    defer { try? FileManager.default.removeItem(at: fixture.directory) }
    func openWindows() throws -> [Int] {
      let process = Process()
      let output = Pipe()
      process.executableURL = fixture.binaries.appendingPathComponent("soyeht")
      process.arguments = [
        "--profile", "dev", "--data-dir", fixture.directory.path, "uninstall", "--list-windows",
      ]
      process.environment = try fixtureProcessEnvironment(data: fixture.directory)
      process.standardOutput = output
      try process.run()
      let answer = output.fileHandleForReading.readDataToEndOfFile()
      process.waitUntilExit()
      #expect(process.terminationStatus == 0)
      let report = try JSONSerialization.jsonObject(with: answer) as? [String: Any]
      return try #require(report?["windows"] as? [Int])
    }

    #expect(try openWindows() == [])
    var mark: WindowMark? = try WindowMark(dataDirectory: fixture.directory, process: 4_242)
    withExtendedLifetime(mark) {
      #expect((try? openWindows()) == [4_242])
    }
    mark = nil
    #expect(try openWindows() == [])
  }
#endif
