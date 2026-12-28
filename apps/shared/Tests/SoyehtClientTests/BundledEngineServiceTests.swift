#if os(macOS)
  import Foundation
  import Observation
  import SoyehtProtocol
  import os
  import Testing

  @testable import SoyehtClient

  /// Answers each `soyeht service` call from a script and records what was asked.
  private final class ScriptedRunner: ServiceCommandRunning, Sendable {
    private let calls = OSAllocatedUnfairLock<[[String]]>(initialState: [])
    private let registered: Bool
    private let current: Bool
    private let supervisorRegistered: Bool
    private let failure: ServiceCommandError?

    /// `supervisorRegistered` is whether the supervisor is registered when the engine is (a
    /// registration that lost one file has only one of them).
    init(
      registered: Bool, current: Bool = false, supervisorRegistered: Bool = true,
      failure: ServiceCommandError? = nil
    ) {
      self.registered = registered
      self.current = current
      self.supervisorRegistered = supervisorRegistered
      self.failure = failure
    }

    private func state(_ component: String, registered: Bool) -> String {
      #"{"component":"\#(component)","name":"n","registered":\#(registered),"running":false,"current":\#(current)}"#
    }

    var asked: [[String]] { calls.withLock { $0 } }

    func run(_ executable: URL, arguments: [String]) async throws -> Data {
      calls.withLock { $0.append(arguments) }
      if let failure, arguments.contains("install") { throw failure }
      let states = [
        state("ptyd", registered: registered && supervisorRegistered),
        state("engine", registered: registered),
      ]
      return Data(#"{"services":[\#(states.joined(separator: ","))]}"#.utf8)
    }
  }

  final class MemoryPreferences: ClientPreferenceStore {
    var values: [String: Bool] = [:]
    func bool(forKey key: String) -> Bool { values[key] ?? false }
    func storedBool(forKey key: String) -> Bool? { values[key] }
    func set(_ value: Bool, forKey key: String) { values[key] = value }
    func integer(forKey key: String) -> Int? { nil }
    func set(_ value: Int, forKey key: String) {}
  }

  private let bundledCommand = URL(
    fileURLWithPath: "/Applications/Soyeht Next.app/Contents/MacOS/soyeht")
  private let data = URL(fileURLWithPath: "/Users/person/Library/Application Support/Soyeht.next")
  private let home = URL(fileURLWithPath: "/Users/person")

  private func service(_ runner: ScriptedRunner, command: URL = bundledCommand)
    -> BundledEngineService
  {
    BundledEngineService(
      command: command, profile: .prod, dataDirectory: data, runner: runner, home: home)
  }

  /// The setup after the app's first look at the services.
  @MainActor private func launched(_ runner: ScriptedRunner) async -> EngineServiceSetup {
    let setup = EngineServiceSetup(service: service(runner), preferences: MemoryPreferences())
    await setup.refresh()
    return setup
  }

  @Test func theBundledCommandRunsForTheProfileWithTheBundlesOwnPrograms() async throws {
    let runner = ScriptedRunner(registered: false)
    let bundled = service(runner)
    _ = try await bundled.status()
    try await bundled.install()
    let prefix = ["--profile", "prod", "--data-dir", data.path, "service"]
    #expect(
      runner.asked == [
        prefix + ["status", "--programs", "/Applications/Soyeht Next.app/Contents/MacOS"],
        prefix + ["install", "--programs", "/Applications/Soyeht Next.app/Contents/MacOS"],
      ])
  }

  @Test func aReleasedAppRegistersOnlyFromApplications() {
    func stable(_ path: String, profile: ProfileValues = .prod) -> Bool {
      let command = URL(fileURLWithPath: path + "/Contents/MacOS/soyeht")
      return BundledEngineService(
        command: command, profile: profile, dataDirectory: data,
        runner: ScriptedRunner(registered: false),
        home: home
      ).runsFromStablePlace
    }
    #expect(stable("/Applications/Soyeht Next.app"))
    #expect(stable("/Users/person/Applications/Soyeht Next.app"))
    #expect(!stable("/Users/person/Downloads/Soyeht Next.app"))
    #expect(!stable("/Volumes/Soyeht Next/Soyeht Next.app"))
    #expect(!stable("/private/var/folders/x/AppTranslocation/ABC/d/Soyeht Next.app"))
    // The Dev profile runs from where it was built.
    #expect(stable("/Users/person/Downloads/Soyeht Dev.app", profile: .dev))
  }

  @Test func theRunnerReturnsWhatAProgramPrintedAndWhatAFailedOneSaid() async throws {
    let printed = try await ProcessRunner().run(
      URL(fileURLWithPath: "/bin/echo"), arguments: ["services"])
    #expect(String(decoding: printed, as: UTF8.self) == "services\n")
    await #expect(throws: ServiceCommandError.failed(status: 1, detail: "")) {
      try await ProcessRunner().run(URL(fileURLWithPath: "/usr/bin/false"), arguments: [])
    }
  }

  @MainActor @Test func aFreshInstallOffersTheStartAndAsksOnce() async {
    let runner = ScriptedRunner(registered: false)
    let preferences = MemoryPreferences()
    let setup = EngineServiceSetup(service: service(runner), preferences: preferences)
    await setup.refresh()
    #expect(setup.phase == .offered)
    #expect(setup.shouldAsk)
    #expect(runner.asked.count == 1, "nothing is registered before the person agrees")
    setup.decline()
    #expect(!setup.shouldAsk)
    #expect(setup.offersStart, "the setup list keeps the button after a no")
  }

  @MainActor @Test func aStartQuestionLeftUnansweredAtQuitIsAskedAgainAtTheNextLaunch() async {
    let runner = ScriptedRunner(registered: false)
    let preferences = MemoryPreferences()
    let first = EngineServiceSetup(service: service(runner), preferences: preferences)
    await first.refresh()
    #expect(first.question(engineConnected: false) == .loginStart)

    // The app quits under the question: no button was pressed.
    let next = EngineServiceSetup(service: service(runner), preferences: preferences)
    await next.refresh()
    #expect(!preferences.bool(forKey: EngineServiceSetup.declinedKey))
    #expect(next.question(engineConnected: false) == .loginStart)
    #expect(runner.asked.allSatisfy { !$0.contains("install") }, "no answer is not a yes")
  }

  @MainActor @Test func theLoginQuestionIsAskedOnlyWhileNoEngineAnswersAndANoTakesItAway() async {
    let runner = ScriptedRunner(registered: false)
    let preferences = MemoryPreferences()
    let setup = EngineServiceSetup(service: service(runner), preferences: preferences)
    #expect(setup.question(engineConnected: false) == nil, "nothing is asked before the check")
    await setup.refresh()
    #expect(setup.question(engineConnected: false) == .loginStart)
    #expect(setup.question(engineConnected: true) == nil)
    // The sheet shows for as long as there is a question: the answer must be observed.
    let observed = OSAllocatedUnfairLock(initialState: false)
    withObservationTracking {
      _ = setup.question(engineConnected: false)
    } onChange: {
      observed.withLock { $0 = true }
    }
    await setup.answer(.dismiss)
    #expect(observed.withLock { $0 })
    #expect(setup.question(engineConnected: false) == nil)
    #expect(preferences.bool(forKey: EngineServiceSetup.declinedKey))
    await setup.answer(.confirm)
    #expect(runner.asked.count == 1, "an answer after the question is gone does nothing")
    let next = EngineServiceSetup(service: service(runner), preferences: preferences)
    await next.refresh()
    #expect(next.question(engineConnected: false) == nil, "the no is remembered")
  }

  @MainActor @Test func agreeingToTheLoginQuestionRegisters() async {
    let runner = ScriptedRunner(registered: false)
    let setup = await launched(runner)
    await setup.answer(.confirm)
    #expect(setup.phase == .ready)
    #expect(runner.asked.last?.contains("install") == true)
    #expect(setup.question(engineConnected: false) == nil)
  }

  @MainActor @Test func servicesRegisteredForAnotherPathAreWrittenAgainAtLaunch() async {
    let runner = ScriptedRunner(registered: true, current: false)
    let setup = await launched(runner)
    #expect(setup.phase == .ready)
    #expect(runner.asked.last?.contains("install") == true)
    #expect(!setup.shouldAsk)
  }

  @MainActor @Test func aRegistrationThatIsRightIsLeftAloneSoAStoppedEngineStaysStopped() async {
    let runner = ScriptedRunner(registered: true, current: true)
    let setup = await launched(runner)
    #expect(setup.phase == .ready)
    #expect(runner.asked.count == 1, "only the status was asked")
    #expect(runner.asked[0].last == "/Applications/Soyeht Next.app/Contents/MacOS")
  }

  @MainActor @Test func registeredAndRightServicesThatDoNotAnswerGetTheButtonAndNoSilentStart()
    async
  {
    let runner = ScriptedRunner(registered: true, current: true)
    let setup = await launched(runner)
    #expect(setup.phase == .ready)
    #expect(setup.offersStart, "the setup list offers Start Soyeht while the engine is silent")
    #expect(!setup.shouldAsk, "the question is only for a first run")
    #expect(runner.asked.allSatisfy { !$0.contains("install") }, "a stop is respected at launch")
    await setup.enable()
    #expect(runner.asked.last?.contains("install") == true, "the button runs install")
  }

  @MainActor @Test func aRegistrationThatLostOneServiceIsRepairedLikeAStaleOne() async {
    let runner = ScriptedRunner(registered: true, current: true, supervisorRegistered: false)
    let setup = await launched(runner)
    #expect(setup.phase == .ready)
    #expect(runner.asked.last?.contains("install") == true)
    let none = ScriptedRunner(registered: false, supervisorRegistered: false)
    let fresh = await launched(none)
    #expect(fresh.phase == .offered, "nothing registered is a first run, not a repair")
    #expect(none.asked.allSatisfy { !$0.contains("install") })
  }

  @MainActor @Test func agreeingRegistersAndAFailureShowsWhatTheCommandSaid() async {
    let failing = ScriptedRunner(
      registered: false, failure: .failed(status: 1, detail: "A program is missing"))
    let setup = await launched(failing)
    await setup.enable()
    #expect(setup.phase == .failed("A program is missing"))
    #expect(setup.offersStart)
    let working = ScriptedRunner(registered: false)
    let again = EngineServiceSetup(service: service(working), preferences: MemoryPreferences())
    await again.enable()
    #expect(again.phase == .ready)
  }

  @MainActor
  @Test(arguments: [
    "/Volumes/Soyeht Next/Soyeht Next.app", "/Users/person/Downloads/Soyeht Next.app",
  ])
  func aCopyOutsideApplicationsAsksToMoveFirstAndRegistersNothing(app: String) async {
    let runner = ScriptedRunner(registered: false)
    let command = URL(fileURLWithPath: app + "/Contents/MacOS/soyeht")
    let setup = EngineServiceSetup(
      service: service(runner, command: command), preferences: MemoryPreferences())
    await setup.refresh()
    await setup.enable()
    #expect(setup.phase == .moveFirst)
    #expect(runner.asked.isEmpty)
  }

  @MainActor @Test func aBuildWithoutBundledProgramsHasNothingToOffer() async {
    let setup = EngineServiceSetup(service: nil, preferences: MemoryPreferences())
    await setup.refresh()
    #expect(setup.phase == .unavailable)
    #expect(!setup.shouldAsk)
    #expect(!setup.offersStart)
  }

  @MainActor private func withTemporaryDirectory(
    _ body: @MainActor (URL) async throws -> Void
  ) async throws {
    let dir = FileManager.default.temporaryDirectory
      .appending(path: "soyeht-newer-data-\(UUID().uuidString)", directoryHint: .isDirectory)
    try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    defer {
      // Best-effort cleanup of a disposable test directory.
      try? FileManager.default.removeItem(at: dir)
    }
    try await body(dir)
  }

  @MainActor @Test func staleNewerDataFileIsRemovedAtStartAndShownWhileRefused() async throws {
    try await withTemporaryDirectory { dir in
      let marker = dir.appending(path: EngineServiceSetup.newerDataFileName)
      #expect(FileManager.default.createFile(atPath: marker.path, contents: Data()))
      let setup = EngineServiceSetup(
        service: service(ScriptedRunner(registered: true, current: true)),
        preferences: MemoryPreferences(), dataDirectory: dir)
      await setup.refresh()
      var step = 0
      await setup.watchDataIsNewer(connected: false) {
        defer { step += 1 }
        switch step {
        case 0:
          #expect(!FileManager.default.fileExists(atPath: marker.path))
          #expect(setup.newerDataNotice(for: .thisComputerDown) == nil)
          #expect(setup.offersStart)
          #expect(FileManager.default.createFile(atPath: marker.path, contents: Data()))
          return true
        case 1:
          #expect(
            setup.newerDataNotice(for: .thisComputerDown)
              == "This Soyeht is older than the data on this computer. "
              + "Install the latest version to open it. Your data was not changed.")
          #expect(!setup.offersStart)
          #expect(setup.newerDataNotice(for: .answers(needsSetup: true)) == nil)
          let away = MachineStatus(state: .notReachable, text: "offline", command: nil)
          #expect(setup.newerDataNotice(for: .machineAway(name: "Box", status: away)) == nil)
          // Remove the marker to verify recovery once it is gone.
          try? FileManager.default.removeItem(at: marker)
          return true
        default:
          #expect(setup.newerDataNotice(for: .thisComputerDown) == nil)
          #expect(setup.offersStart)
          return false
        }
      }
      #expect(step == 3)
    }
  }

  @MainActor @Test func connectingClearsNewerDataNoticeWithoutWaiting() async throws {
    try await withTemporaryDirectory { dir in
      let marker = dir.appending(path: EngineServiceSetup.newerDataFileName)
      let setup = EngineServiceSetup(
        service: service(ScriptedRunner(registered: true, current: true)),
        preferences: MemoryPreferences(), dataDirectory: dir)
      await setup.refresh()
      var firstPass = 0
      await setup.watchDataIsNewer(connected: false) {
        firstPass += 1
        if firstPass == 1 {
          #expect(FileManager.default.createFile(atPath: marker.path, contents: Data()))
          return true
        }
        return false
      }
      #expect(setup.newerDataNotice(for: .thisComputerDown) != nil)
      #expect(!setup.offersStart)
      var waitedWhileConnected = false
      await setup.watchDataIsNewer(connected: true) {
        waitedWhileConnected = true
        return false
      }
      #expect(!waitedWhileConnected)
      #expect(setup.newerDataNotice(for: .thisComputerDown) == nil)
      #expect(setup.offersStart)
      // A later disconnect does not delete the marker again; it sees it right away.
      await setup.watchDataIsNewer(connected: false) { false }
      #expect(setup.newerDataNotice(for: .thisComputerDown) != nil)
    }
  }
#endif
