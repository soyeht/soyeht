#if os(macOS)
  import Foundation
  import SoyehtProtocol
  import Testing

  @testable import SoyehtClient

  /// "Trust this folder?" is asked once for a folder and the answer is remembered (ADR 0150,
  /// contract 18), with the real engine: both answers survive a new client (the app starting over)
  /// and a new engine (the engine restarting), a folder nobody answered is still asked, and an
  /// answer given in one workspace holds for another workspace over the same folder. The test engine
  /// attests the local client as the signed app, which a program built with `cargo build` cannot.
  @MainActor @Test func aTrustAnswerIsRememberedAcrossTheAppAndTheEngineStartingOver() async throws
  {
    guard let fixture = EngineFixture() else { return }
    fixture.engineProgram = "soyeht-engine-test"
    try Data().write(to: fixture.directory.appendingPathComponent("test-attest-local-ui"))
    let folders = try ["trusted", "restricted", "unanswered"].map { name -> String in
      let folder = fixture.directory.appendingPathComponent("trust-\(name)")
      try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
      return folder.path
    }
    let first = EngineClient(socket: fixture.socketPath)
    let relaunched = EngineClient(socket: fixture.socketPath)
    let another = EngineClient(socket: fixture.socketPath)
    defer { fixture.tearDown(first, relaunched, another) }
    try await fixture.startAndConnect(first)

    var ids: [String] = []
    for (index, path) in folders.enumerated() {
      ids.append(try await first.createWorkspace(path: path, name: "Folder \(index)").workspaceId)
    }
    // A folder nobody answered is asked about, once the engine has said it is undecided.
    try await until { ids.allSatisfy { first.projectTrust.needsDecision($0) } }

    #expect(await first.setProjectTrust(workspaceId: ids[0], to: .trusted))
    #expect(await first.setProjectTrust(workspaceId: ids[1], to: .restricted))
    #expect(first.projectTrust.trust(for: ids[0]) == .trusted)
    #expect(first.projectTrust.trust(for: ids[1]) == .restricted)
    #expect(!first.projectTrust.needsDecision(ids[0]) && !first.projectTrust.needsDecision(ids[1]))
    #expect(first.projectTrust.needsDecision(ids[2]))

    // The app starts over: a new client, with no memory of what was put off or answered.
    first.stop()
    relaunched.start()
    try await until { relaunched.connected && relaunched.workspaces.count == ids.count }
    try await until { ids.allSatisfy { relaunched.projectTrust.trust(for: $0) != nil } }
    expectRemembered(relaunched, ids)

    // The engine starts over, with the same data directory: the client reconnects and is told again.
    fixture.engine?.terminate()
    fixture.engine?.waitUntilExit()
    try await until { !relaunched.connected }
    fixture.engine = try fixture.launch(fixture.engineProgram)
    try await until { relaunched.connected && relaunched.workspaces.count == ids.count }
    try await until { ids.allSatisfy { relaunched.projectTrust.trust(for: $0) != nil } }
    expectRemembered(relaunched, ids)

    // A third client, as a second window or a phone would be, reads the same answers.
    another.start()
    try await until { another.connected && another.workspaces.count == ids.count }
    try await until { ids.allSatisfy { another.projectTrust.trust(for: $0) != nil } }
    expectRemembered(another, ids)

    // Another workspace over a folder that was trusted shares the answer and asks nothing.
    let again = try await another.createWorkspace(path: folders[0], name: "Again")
    try await until { another.projectTrust.trust(for: again.workspaceId) != nil }
    #expect(another.projectTrust.trust(for: again.workspaceId) == .trusted)
    #expect(!another.projectTrust.needsDecision(again.workspaceId))
  }

  /// The three answers as the first client left them: trusted, kept restricted, and never answered,
  /// which is asked about again and is never trusted by what its neighbours said.
  @MainActor private func expectRemembered(_ client: EngineClient, _ ids: [String]) {
    #expect(client.projectTrust.trust(for: ids[0]) == .trusted)
    #expect(client.projectTrust.trust(for: ids[1]) == .restricted)
    #expect(client.projectTrust.trust(for: ids[2]) == .undecided)
    #expect(!client.projectTrust.needsDecision(ids[0]))
    #expect(!client.projectTrust.needsDecision(ids[1]))
    #expect(client.projectTrust.needsDecision(ids[2]))
    #expect(client.projectTrust.promptedWorkspace(selected: ids[0]) == nil)
    #expect(client.projectTrust.promptedWorkspace(selected: ids[1]) == nil)
    #expect(client.projectTrust.promptedWorkspace(selected: ids[2]) == ids[2])
  }
#endif
