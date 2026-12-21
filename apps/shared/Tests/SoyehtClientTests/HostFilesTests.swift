#if os(macOS)
  import AppKit
  import Foundation
  import SoyehtProtocol
  import Testing

  @testable import SoyehtClient

  @MainActor @Suite struct HostFileRules {
    private func otherEngines() throws -> [EngineClient] {
      let target = try #require(SSHTarget(parsing: "ana@box"))
      return [
        EngineClient(ssh: target, launcher: ScriptedLauncher([{ ScriptedPipe() }])),
        EngineClient(credential: try savedAccess()),
      ]
    }

    @Test func onlyThisComputersEnginesPathsAreFilesHere() throws {
      let local = EngineClient(socket: "")
      #expect(local.hostFile("/srv/skills")?.path == "/srv/skills")
      #expect(local.hostFile("/srv", isDirectory: true)?.hasDirectoryPath == true)
      for client in try otherEngines() {
        #expect(!client.sharesHostFiles)
        #expect(client.hostFile("/srv/skills") == nil)
      }
    }

    @Test func aFileDroppedOnAnotherMachinesDocumentNeverWritesItsPathThere() throws {
      let files = NSPasteboard.withUniqueName()
      let text = NSPasteboard.withUniqueName()
      defer {
        files.releaseGlobally()
        text.releaseGlobally()
      }
      files.clearContents()
      files.writeObjects([URL(fileURLWithPath: "/Users/ana/secret.txt") as NSURL])
      text.clearContents()
      text.setString("words", forType: .string)
      let local = EngineClient(socket: "")
      #expect(!local.refuseFileDrop(files) && local.problem == nil)
      for client in try otherEngines() {
        #expect(!client.refuseFileDrop(text) && client.problem == nil)
        #expect(client.refuseFileDrop(files) && client.problem != nil)
      }
    }
  }
#endif
