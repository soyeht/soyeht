#if os(macOS)
  import Foundation
  import SoyehtProtocol
  import Testing
  @testable import SoyehtClient

  private func preparePhoneFixture() throws -> (bins: URL, data: URL, output: FileHandle) {
    let root = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
      .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
      .deletingLastPathComponent()
    let bins =
      ProcessInfo.processInfo.environment["SOYEHT_TEST_BIN_DIR"].map { URL(fileURLWithPath: $0) }
      ?? root.appendingPathComponent("engine/target/debug")
    // The engine refuses to start an agent without `soyeht-mcp` next to it, and the pane then
    // waits for a session that never opens. Name the missing program before the 30 s wait.
    let missing = ["soyeht-engine-test", "soyeht-ptyd", "soyeht", "soyeht-fake-acp", "soyeht-mcp"]
      .filter {
        !FileManager.default.isExecutableFile(atPath: bins.appendingPathComponent($0).path)
      }
    guard missing.isEmpty else {
      throw ClientFailure.remote(
        "test_setup",
        "missing \(missing.joined(separator: ", ")) in \(bins.path); build the whole workspace and the test engine"
      )
    }
    let data = URL(fileURLWithPath: "/tmp/sn-phone-" + UUID().uuidString.prefix(8))
    try FileManager.default.createDirectory(
      at: data, withIntermediateDirectories: true, attributes: [.posixPermissions: 0o700])
    // The test engine counts this client as the signed Mac app, which alone approves a pairing.
    try Data().write(to: data.appendingPathComponent("test-attest-local-ui"))
    try "PROMPT='PHONE_READY> '\nHISTFILE=\nSAVEHIST=0\n".write(
      to: data.appendingPathComponent(".zshrc"), atomically: true, encoding: .utf8)
    let registry: [[String: Any]] = [
      [
        "id": "swift-test",
        "name": "Swift test agent",
        "command": bins.appendingPathComponent("soyeht-fake-acp").path,
        "args": [
          "--state-dir", data.appendingPathComponent("native-agent").path,
          "--load", "supported",
        ],
        "version": "1",
      ]
    ]
    try JSONSerialization.data(withJSONObject: registry).write(
      to: data.appendingPathComponent("harnesses.json"), options: .atomic)
    let log = data.appendingPathComponent("test.log")
    FileManager.default.createFile(atPath: log.path, contents: nil)
    return (bins, data, try FileHandle(forWritingTo: log))
  }

  private func launchPhoneProcess(
    _ name: String, bins: URL, data: URL, output: FileHandle
  ) throws -> Process {
    let process = Process()
    process.executableURL = bins.appendingPathComponent(name)
    process.arguments = ["--data-dir", data.path]
    if name == "soyeht-engine-test" { process.arguments! += ["--listen", "127.0.0.1:0"] }
    process.environment = try fixtureProcessEnvironment(data: data)
    process.standardOutput = output
    process.standardError = output
    try process.run()
    return process
  }

  @MainActor private func cleanPhoneFixture(
    phone: EngineClient?, local: EngineClient, engine: Process?, supervisor: Process,
    bins: URL, data: URL, output: FileHandle
  ) {
    phone?.stop()
    for pane in local.panes {
      let close = Process()
      close.executableURL = bins.appendingPathComponent("soyeht")
      close.arguments = [
        "--profile", "dev", "--data-dir", data.path, "pane", "close", pane.paneId,
      ]
      close.standardOutput = output
      close.standardError = output
      if (try? close.run()) != nil { close.waitUntilExit() }
    }
    local.stop()
    engine?.terminate()
    supervisor.terminate()
    if engine?.isRunning == true { engine?.waitUntilExit() }
    if supervisor.isRunning { supervisor.waitUntilExit() }
    try? output.close()
    try? FileManager.default.removeItem(at: data)
  }

  @MainActor private func pairCredential(_ local: EngineClient) async throws -> DeviceCredential {
    local.beginPairing()
    try await phoneWait { local.pairCode != nil }
    let pairing = PairingSession()
    let uri = try #require(local.pairCode?.uri)
    let pair = Task { try await pairing.pair(uri, deviceName: "Test iPhone") }
    defer {
      pair.cancel()
      pairing.cancel()
    }
    try await phoneWait { local.pairRequests.count == 1 }
    let request = try #require(local.pairRequests.first)
    #expect(request.fingerprint == pairing.fingerprint)
    #expect(local.devices.isEmpty)
    local.decidePairing(request, approve: true)
    let credential = try await pair.value
    try await phoneWait { local.devices.count == 1 && local.pairRequests.isEmpty }
    return try JSONDecoder().decode(
      DeviceCredential.self, from: JSONEncoder().encode(credential))
  }

  @MainActor private func selectedAgentValue(
    _ client: EngineClient, pane: String, option: String
  ) -> String? {
    guard
      let value = client.panes.first(where: { $0.paneId == pane })?.agent?.options
        .first(where: { $0.id == option })?.currentValue,
      case .v0(let selected) = value
    else { return nil }
    return selected
  }

  @MainActor private func exerciseAgentPane(
    local: EngineClient, reader: EngineClient, data: URL
  ) async throws {
    _ = try await local.createAgentPaneNow(
      directory: data, harness: "swift-test", model: nil, effort: nil)
    try await phoneWait(
      "local agent session did not open",
      details: local.panes.first { $0.mode == .agent }?.phrase ?? "no agent pane"
    ) {
      local.panes.contains { $0.mode == .agent && $0.agent?.sessionId != nil }
    }
    let agent = try #require(local.panes.first { $0.mode == .agent }?.paneId)
    try await phoneWait("remote client did not receive the agent pane") {
      reader.panes.contains { $0.paneId == agent }
    }
    reader.select(agent)
    // Neither client has a view, which is what shows a pane: the prompt a client did not send comes
    // with the reload at the end of a turn, which a pane that is not shown skips.
    let viewers = (local: AgentPaneViewer(), reader: AgentPaneViewer())
    local.agentPaneShown(viewers.local, agent, true)
    reader.agentPaneShown(viewers.reader, agent, true)
    reader.setAgentConfig(agent, configId: "model", value: .v0("model-b"))
    try await phoneWait("remote model selection did not converge") {
      [local, reader].allSatisfy {
        selectedAgentValue($0, pane: agent, option: "model") == "model-b"
      }
    }
    reader.setAgentConfig(agent, configId: "effort", value: .v0("high"))
    try await phoneWait("remote effort selection did not converge") {
      [local, reader].allSatisfy { selectedAgentValue($0, pane: agent, option: "effort") == "high" }
    }
    reader.sendPrompt(agent, text: "hello from phone")
    try await phoneWait("two Swift clients did not receive the completed reply") {
      [local, reader].allSatisfy { replica in
        replica.agentPanes[agent]?.messages.contains {
          $0.role == .assistant && $0.complete && $0.text == "Echo: hello from phone"
        } == true
      }
    }
    try await phoneWait("two Swift clients did not converge on the same transcript") {
      let localBytes = try? canonicalTranscript(local.agentPanes[agent]?.messages ?? [])
      let remoteBytes = try? canonicalTranscript(reader.agentPanes[agent]?.messages ?? [])
      return localBytes == remoteBytes
        && local.agentPanes[agent]?.messages.contains {
          $0.role == .user && $0.text == "hello from phone"
        } == true
    }
    #expect(
      try canonicalTranscript(local.agentPanes[agent]?.messages ?? [])
        == canonicalTranscript(reader.agentPanes[agent]?.messages ?? []))
    local.sendPrompt(agent, text: "permission")
    try await phoneWait("permission did not reach both Swift clients") {
      local.agentPanes[agent]?.permission != nil && reader.agentPanes[agent]?.permission != nil
    }
    let permission = try #require(reader.agentPanes[agent]?.permission)
    #expect(local.agentPanes[agent]?.permission?.requestId == permission.requestId)
    reader.answerPermission(permission, optionId: "once")
    try await phoneWait("remote permission answer did not settle") {
      local.agentPanes[agent]?.permission == nil
        && reader.agentPanes[agent]?.permission == nil
        && local.panes.first(where: { $0.paneId == agent })?.state == .idle
    }
    // The phone changes the harness's own mode through the same native
    // configuration request the Mac uses, and both show only confirmed values.
    for (change, expected) in [
      ({ reader.setPermissionMode(agent, to: "allow_all") }, "allow_all"),
      ({ reader.setPermissionMode(agent, to: "ask") }, "ask"),
      ({ reader.cyclePermissionMode(agent) }, "accept_edits"),
    ] {
      change()
      try await phoneWait("phone mode \(expected) did not reach both Swift clients") {
        [local, reader].allSatisfy {
          let modes = $0.permissionModes(paneId: agent)
          return modes?.current == expected && modes?.pending == nil
        }
      }
    }
    #expect(selectedAgentValue(local, pane: agent, option: "mode") == "accept_edits")
  }

  @MainActor private func reconnectAndRevoke(
    local: EngineClient, reader: EngineClient, credential: DeviceCredential, data: URL
  ) async throws {
    reader.stop()
    #expect(reader.panes.isEmpty)
    let paneCount = local.panes.count
    _ = try await local.createTerminalPane(directory: data)
    try await phoneWait("local client did not receive the added pane") {
      local.panes.count == paneCount + 1
    }
    reader.start()
    try await phoneWait(
      "remote snapshot did not include every pane",
      details:
        "connected=\(reader.connected), panes=\(reader.panes.count), expected=\(paneCount + 1), state=\(reader.connectionText)"
    ) {
      reader.connected && reader.panes.count == paneCount + 1
    }
    local.revokeDevice(credential.deviceId)
    try await phoneWait("revocation did not close the remote client") {
      reader.credentialRejected && local.devices.isEmpty
    }
    #expect(!reader.connected)
    #expect(reader.panes.isEmpty)
  }

  /// What a client's terminal sink has been given: the bytes since the last reset, and how many
  /// resets came. A reset is the client telling the screen to start again from a snapshot.
  @MainActor private final class ScreenCapture {
    private(set) var data = Data()
    private(set) var resets = 0
    var text: String { String(decoding: data, as: UTF8.self) }

    func attach(to client: EngineClient) {
      client.terminalOutput = { [self] bytes, reset in
        if reset {
          data.removeAll()
          resets += 1
        }
        data.append(bytes)
      }
    }

    /// Whether the prompt was drawn again after the last `marker`: the command that printed it
    /// has finished and the shell is reading keys one at a time again. Until then the terminal
    /// is still in line mode, where a DEL erases and a bare arrow is not an edit.
    func promptReturned(after markers: String...) -> Bool {
      let ends = markers.compactMap { text.range(of: $0, options: .backwards)?.upperBound }
      guard ends.count == markers.count, let last = ends.max() else { return false }
      return text[last...].contains("PHONE_READY>")
    }

    /// Where each marker first shows, in the order they were given. Nil when one is missing.
    func order(of markers: [String]) -> [String]? {
      let positions = markers.compactMap { marker in
        text.range(of: marker).map {
          (marker, text.distance(from: text.startIndex, to: $0.lowerBound))
        }
      }
      return positions.count == markers.count ? positions.sorted { $0.1 < $1.1 }.map(\.0) : nil
    }
  }

  /// A running supervisor and engine with a Mac client and a terminal pane, and a paired phone
  /// client that has not connected yet. Both clients keep a capture of the pane's screen.
  @MainActor private final class PhoneRig {
    let fixture: (bins: URL, data: URL, output: FileHandle)
    let supervisor: Process
    private(set) var engine: Process?
    let local: EngineClient
    private(set) var phone: EngineClient?
    let macScreen = ScreenCapture()
    let phoneScreen = ScreenCapture()
    private(set) var credential: DeviceCredential?

    private init(fixture: (bins: URL, data: URL, output: FileHandle), supervisor: Process) {
      self.fixture = fixture
      self.supervisor = supervisor
      local = EngineClient(socket: fixture.data.appendingPathComponent("engine.sock").path)
    }

    static func start() async throws -> PhoneRig {
      let fixture = try preparePhoneFixture()
      let supervisor = try launchPhoneProcess(
        "soyeht-ptyd", bins: fixture.bins, data: fixture.data, output: fixture.output)
      let rig = PhoneRig(fixture: fixture, supervisor: supervisor)
      do {
        try await rig.boot()
      } catch {
        rig.cleanup()
        throw error
      }
      return rig
    }

    private func boot() async throws {
      try await phoneWait {
        FileManager.default.fileExists(
          atPath: fixture.data.appendingPathComponent("ptyd.sock").path)
      }
      engine = try launchPhoneProcess(
        "soyeht-engine-test", bins: fixture.bins, data: fixture.data, output: fixture.output)
      local.start()
      try await phoneWait("local client did not connect") { local.connected }
      _ = try await local.createTerminalPane(directory: fixture.data)
      try await phoneWait("local terminal pane has no pid") { local.selectedPane?.pid != nil }
      credential = try await pairCredential(local)
    }

    /// Connects the paired phone and waits for its screen to show the shell's prompt.
    func connectPhone() async throws -> EngineClient {
      let credential = try #require(credential)
      let reader = EngineClient(credential: credential)
      phone = reader
      phoneScreen.attach(to: reader)
      reader.start()
      try await phoneWait("phone did not connect with panes") {
        reader.connected && !reader.panes.isEmpty
      }
      try await phoneWait("phone screen has no prompt") {
        phoneScreen.text.contains("PHONE_READY>")
      }
      return reader
    }

    /// The phone connected and the Mac's own screen showing the pane too.
    func connectBoth() async throws -> EngineClient {
      let reader = try await connectPhone()
      try await attachMacScreen()
      return reader
    }

    var screens: [(String, ScreenCapture)] { [("Mac", macScreen), ("phone", phoneScreen)] }

    /// The Mac's own terminal shows the pane too, like a Mac window with the pane in front.
    func attachMacScreen() async throws {
      macScreen.attach(to: local)
      local.refreshTerminal()
      try await phoneWait("Mac screen has no prompt") { macScreen.text.contains("PHONE_READY>") }
    }

    func cleanup() {
      cleanPhoneFixture(
        phone: phone, local: local, engine: engine, supervisor: supervisor,
        bins: fixture.bins, data: fixture.data, output: fixture.output)
    }
  }

  @MainActor @Test func phonePairsByConsentReadsFreshStateAndLosesRevokedAccess() async throws {
    let rig = try await PhoneRig.start()
    defer { rig.cleanup() }
    let (local, screen) = (rig.local, rig.phoneScreen)
    let reader = try await rig.connectBoth()
    #expect(reader.pairedDevice)
    #expect(reader.selectedPane?.pid == local.selectedPane?.pid)
    local.input(Data("printf 'PHONE_READER_%s\\n' OK\r".utf8))
    try await phoneWait("phone screen has no reader output") {
      screen.text.contains("PHONE_READER_OK")
    }
    // The paired device types through the same pane.input path as the Mac.
    reader.input(Data("printf 'PHONE_WRITER_%s\\n' OK\r".utf8))
    try await phoneWait("phone screen has no writer output") {
      screen.text.contains("PHONE_WRITER_OK")
    }
    // What the phone typed runs in the Mac's pane, so the Mac's own screen shows it too.
    try await phoneWait("Mac screen has no writer output") {
      rig.macScreen.text.contains("PHONE_WRITER_OK")
    }
    try await exerciseAgentPane(local: local, reader: reader, data: rig.fixture.data)
    try await reconnectAndRevoke(
      local: local, reader: reader, credential: try #require(rig.credential),
      data: rig.fixture.data)
  }

  /// Types a line that prints `tag` (the command's own text never holds the tag, only the
  /// output does) from `client`.
  @MainActor private func type(tag: String, from client: EngineClient) {
    client.input(Data("printf 'MIRROR_%s\\n' \(tag)\r".utf8))
  }

  @MainActor private func waitForTags(
    _ tags: [String], on screens: [(String, ScreenCapture)]
  ) async throws {
    for (name, screen) in screens {
      try await phoneWait(
        "\(name) screen is missing output",
        details: "wanted \(tags), has \(screen.text.debugDescription.suffix(200))"
      ) {
        tags.allSatisfy { screen.text.contains("MIRROR_\($0)") }
      }
    }
  }

  /// Runs `body` with the phone and the Mac both connected and showing the pane.
  @MainActor private func withMirroredPhone(
    _ body: (PhoneRig, EngineClient) async throws -> Void
  ) async throws {
    let rig = try await PhoneRig.start()
    defer { rig.cleanup() }
    try await body(rig, try await rig.connectBoth())
  }

  @MainActor @Test func macAndPhoneMirrorEachOtherLiveWhileBothAreSubscribed() async throws {
    try await withMirroredPhone { rig, reader in
      let (local, macScreen, phoneScreen) = (rig.local, rig.macScreen, rig.phoneScreen)
      let both = rig.screens

      // One line at a time, alternating sides: each side's line is on both screens before the next.
      var sequence: [String] = []
      for turn in 0..<6 {
        let tag = "T\(turn)\(turn.isMultiple(of: 2) ? "M" : "P")"
        type(tag: tag, from: turn.isMultiple(of: 2) ? local : reader)
        sequence.append(tag)
        try await waitForTags([tag], on: both)
      }
      // A burst from both sides with no wait between lines: every line arrives on both screens,
      // and the two screens agree on the order the shell ran them in.
      let burst = ["B0M", "B1P", "B2M", "B3P", "B4M", "B5P"]
      for (index, tag) in burst.enumerated() {
        type(tag: tag, from: index.isMultiple(of: 2) ? local : reader)
      }
      try await waitForTags(burst, on: both)
      sequence += burst
      let marked = sequence.map { "MIRROR_\($0)" }
      #expect(macScreen.order(of: marked) != nil)
      #expect(macScreen.order(of: marked) == phoneScreen.order(of: marked))
      // The alternating lines ran in the order they were typed.
      let alternating = Array(marked.prefix(6))
      #expect(macScreen.order(of: alternating) == alternating)
      #expect(phoneScreen.order(of: alternating) == alternating)

      // Keystrokes that are not a whole line wait until the shell reads keys again.
      try await phoneWait("the shell did not come back after the burst") {
        [macScreen, phoneScreen].allSatisfy {
          $0.promptReturned(
            after: "MIRROR_B0M", "MIRROR_B1P", "MIRROR_B2M", "MIRROR_B3P", "MIRROR_B4M",
            "MIRROR_B5P")
        }
      }
      // One line shared by two people: the Mac types the start, the phone sees it, and finishes it.
      local.input(Data("printf 'SHARED_%s\\n' ".utf8))
      try await phoneWait("phone screen did not show what the Mac typed") {
        phoneScreen.text.contains("SHARED_%s")
      }
      reader.input(Data("LINE\r".utf8))
      try await phoneWait("the line the two typed did not run") {
        macScreen.text.contains("SHARED_LINE") && phoneScreen.text.contains("SHARED_LINE")
      }
    }
  }

  @MainActor @Test func reconnectedPhoneGetsTheCurrentScreenAndKeepsTyping() async throws {
    try await withMirroredPhone { rig, reader in
      let (local, macScreen, phoneScreen) = (rig.local, rig.macScreen, rig.phoneScreen)
      type(tag: "BEFORE", from: local)
      try await waitForTags(["BEFORE"], on: rig.screens)

      reader.stop()
      // Disconnecting already tells the screen to start again; the reset counted after it is the
      // one the new connection's snapshot brings.
      let resetsBefore = phoneScreen.resets
      // The phone is away and the Mac keeps working in the same pane.
      type(tag: "AWAY", from: local)
      try await waitForTags(["AWAY"], on: [("Mac", macScreen)])
      let macResets = macScreen.resets

      reader.start()
      try await phoneWait("phone did not connect again") {
        reader.connected && reader.selectedPane?.mode == .terminal
      }
      // The screen starts again from a snapshot that holds what happened before and while away.
      try await phoneWait(
        "phone screen was not rebuilt after the reconnect",
        details:
          "resets=\(phoneScreen.resets), screen=\(phoneScreen.text.debugDescription.suffix(200))"
      ) {
        phoneScreen.resets > resetsBefore && phoneScreen.text.contains("MIRROR_AWAY")
      }
      #expect(
        phoneScreen.order(of: ["MIRROR_BEFORE", "MIRROR_AWAY"]) == ["MIRROR_BEFORE", "MIRROR_AWAY"])
      #expect(phoneScreen.text.contains("PHONE_READY>"))
      // The Mac's screen did not restart: only the phone's connection did.
      #expect(macScreen.resets == macResets)

      type(tag: "AFTER", from: reader)
      try await waitForTags(["AFTER"], on: rig.screens)
      type(tag: "BACK", from: local)
      try await waitForTags(["BACK"], on: rig.screens)
      #expect(
        phoneScreen.order(of: ["MIRROR_BEFORE", "MIRROR_AWAY", "MIRROR_AFTER", "MIRROR_BACK"])
          == ["MIRROR_BEFORE", "MIRROR_AWAY", "MIRROR_AFTER", "MIRROR_BACK"])
    }
  }

  /// The bytes a phone sends for a key of the row above its keyboard, or for the keys its
  /// software or hardware keyboard sends (Return is a carriage return, Backspace is DEL).
  @MainActor private func press(_ id: String, on client: EngineClient) throws {
    let key = try #require(PhoneTerminalKey.all.first { $0.id == id })
    client.input(Data(try #require(key.sentBytes(applicationCursor: false))))
  }

  @MainActor @Test func phoneKeysEditAndInterruptTheShellLikeTheMacKeyboard() async throws {
    let rig = try await PhoneRig.start()
    defer { rig.cleanup() }
    let screen = rig.phoneScreen
    let reader = try await rig.connectPhone()
    let (backspace, enter) = (Data([0x7f]), Data("\r".utf8))

    // Left arrow edits inside the line: "AC" with B typed before the C.
    reader.input(Data("printf 'KEY_%s\\n' AC".utf8))
    try press("left", on: reader)
    reader.input(Data("B".utf8))
    reader.input(enter)
    // The keys that are not a whole line go in only while the shell reads keys one at a time,
    // that is after the prompt came back from the command before.
    try await phoneWait("Left arrow did not edit the line", details: screen.text.debugDescription) {
      screen.promptReturned(after: "KEY_ABC\r\n")
    }
    // Up arrow recalls that line, Backspace deletes its last character, Return runs it.
    try press("up", on: reader)
    reader.input(backspace)
    reader.input(enter)
    try await phoneWait("Up arrow and Backspace did not edit the recalled line") {
      screen.promptReturned(after: "KEY_AB\r\n")
    }
    // Control-C (what the Ctrl key then C sends) stops a running command and returns the prompt.
    reader.input(Data("printf 'KEY_%s\\n' RUNNING; sleep 30\r".utf8))
    try await phoneWait("the long command did not start") {
      screen.text.contains("KEY_RUNNING\r\n")
    }
    reader.input(Data([0x03]))
    try await phoneWait("Control-C did not return the prompt") {
      screen.promptReturned(after: "KEY_RUNNING\r\n")
    }
    reader.input(Data("printf 'KEY_%s\\n' DONE\r".utf8))
    try await phoneWait("the shell did not take input after Control-C") {
      screen.text.contains("KEY_DONE\r\n")
    }
  }

  @MainActor private func phoneWait(
    _ message: String = "condition did not become true", details: @autoclosure () -> String = "",
    _ condition: () -> Bool
  ) async throws {
    for _ in 0..<300 {
      if condition() { return }
      try await Task.sleep(for: .milliseconds(100))
    }
    let detail = details()
    throw ClientFailure.remote("test_timeout", detail.isEmpty ? message : "\(message): \(detail)")
  }

  private func canonicalTranscript(_ messages: [TranscriptMessage]) throws -> Data {
    let encoder = JSONEncoder()
    encoder.outputFormatting = [.sortedKeys]
    return try encoder.encode(messages)
  }

  @Test func pairingLinkRejectsExternalTargetsAndDuplicateFields() throws {
    let prefix = "soyeht-next://pair?engineId=11111111-1111-4111-8111-111111111111&address="
    let code = String(repeating: "a", count: 43)
    let key = "&engineKey=0EqyMnQrtKs6E2i9RhXk5tAiSrcaAWuvhSCjMsl3hzc"
    #expect(
      try PairingLink(prefix + "100.64.0.1:8291&code=" + code + key).address.host == "100.64.0.1")
    #expect(
      try PairingLink(prefix + "[fd7a:115c:a1e0::1]:8291&code=" + code + key).address.port == 8291)
    for address in [
      "example.com:8291", "192.168.1.2:8291", "0.0.0.0:8291", "100.64.0.1:8291/extra",
      "user@100.64.0.1:8291",
    ] {
      #expect(throws: ClientFailure.self) {
        try PairingLink(prefix + address + "&code=" + code + key)
      }
    }
    #expect(throws: ClientFailure.self) {
      try PairingLink(prefix + "100.64.0.1:8291&code=" + code + "&code=" + code + key)
    }
    // The engine's key is part of the link: without it, with a wrong length or twice, it is refused.
    let address = prefix + "100.64.0.1:8291&code=" + code
    #expect(throws: ClientFailure.self) { try PairingLink(address) }
    #expect(throws: ClientFailure.self) { try PairingLink(address + "&engineKey=AAAA") }
    #expect(throws: ClientFailure.self) { try PairingLink(address + key + key) }
  }
#endif
