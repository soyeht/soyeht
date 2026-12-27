#if os(macOS)
  import Foundation
  import Observation
  import SoyehtProtocol

  /// What `soyeht service` reports for one component (`docs/contracts/13-service-seam.md`).
  public struct ServiceState: Decodable, Sendable, Equatable {
    public let component: String
    public let name: String
    public let registered: Bool
    public let running: Bool
    /// Only in the answer to `status --programs`: the definition on disk is exactly what
    /// `install` would write for those programs.
    public let current: Bool?
  }

  public enum ServiceCommandError: Error, Equatable, Sendable {
    case failed(status: Int32, detail: String)
    case timedOut
    case unreadable
    /// The program printed more than the caller allows.
    case tooLarge

    /// What the log keeps of a failed command: its kind only, since what the program printed can
    /// carry a path.
    static func logKind(_ error: any Error) -> String {
      switch error {
      case ServiceCommandError.failed(let status, _): "status:\(status)"
      case ServiceCommandError.timedOut: "timed_out"
      case ServiceCommandError.unreadable: "not_text"
      case ServiceCommandError.tooLarge: "too_large"
      default: "run"
      }
    }
  }

  /// Runs the bundled command line. A seam so tests run no program.
  public protocol ServiceCommandRunning: Sendable {
    func run(_ executable: URL, arguments: [String]) async throws -> Data
  }

  /// The engine and the supervisor that ship inside this app (ADR 0120). The app does not
  /// register them itself: it runs the bundled `soyeht service ...`, the one writer of a service
  /// definition (ADR 0114), with `--programs` set to its own bundle.
  public struct BundledEngineService: Sendable {
    public static let commandName = "soyeht"
    /// How long one `soyeht service` call may take before it is ended.
    public static let commandSeconds = ClientPolicy.serviceCommandSeconds

    let command: URL
    let profile: ProfileValues
    let dataDirectory: URL
    let runner: any ServiceCommandRunning
    let home: URL

    /// Nil when the bundle carries no command line: a development build, which the Dev
    /// installer registers instead.
    public init?(
      bundle: Bundle = .main, profile: ProfileValues = ActiveProfile.values,
      dataDirectory: URL = ActiveProfile.dataDirectory,
      runner: any ServiceCommandRunning = ProcessRunner(),
      home: URL = FileManager.default.homeDirectoryForCurrentUser
    ) {
      guard let command = Self.command(in: bundle) else {
        return nil
      }
      self.init(
        command: command, profile: profile, dataDirectory: dataDirectory, runner: runner,
        home: home)
    }

    init(
      command: URL, profile: ProfileValues, dataDirectory: URL,
      runner: any ServiceCommandRunning,
      home: URL = FileManager.default.homeDirectoryForCurrentUser
    ) {
      self.command = command
      self.profile = profile
      self.dataDirectory = dataDirectory
      self.runner = runner
      self.home = home
    }

    /// The command line the bundle carries, if it does. Every copy that starts an engine has it.
    static func command(in bundle: Bundle) -> URL? {
      bundle.url(forAuxiliaryExecutable: commandName)
    }

    /// The folder the programs sit in: the one the command line sits in.
    var programs: URL { command.deletingLastPathComponent() }

    /// A registration points at this bundle's path, so a released app registers only from a stable
    /// place (`AppPlacement`): `/Applications` or `~/Applications`. macOS keys the privacy grants
    /// of the programs by path, so a registration made from a disk image (gone when it is
    /// ejected), an App Translocation path (a random read-only copy) or a folder the person
    /// later moves the app out of would leave a second set of rows behind. The Dev profile is not
    /// held to it.
    public var runsFromStablePlace: Bool {
      !AppPlacement.appliesTo(profile) || AppPlacement.isStable(command, home: home)
    }

    /// What every call of the command line for this profile starts with.
    private var profileArguments: [String] {
      ["--profile", profile.name, "--data-dir", dataDirectory.path]
    }

    func arguments(_ action: [String]) -> [String] {
      profileArguments + ["service"] + action
    }

    /// The report `soyeht diagnostics` prints (ADR 0118, contract 14 section 4), as it printed
    /// it: the app adds no fact and no redaction rule, and the report needs no engine.
    public func diagnosticsReport() async throws -> String {
      let output = try await runner.run(command, arguments: profileArguments + ["diagnostics"])
      guard let text = String(data: output, encoding: .utf8) else {
        throw ServiceCommandError.unreadable
      }
      return text
    }

    /// Asks the command line to uninstall once the process `window` has ended (ADR 0118): it
    /// starts a program of its own that waits for that, removes the services, the data when
    /// asked, and moves this app to the Trash. It returns when that program has started.
    public func uninstall(
      after window: Int32, deletingData: Bool, deletingProjects: Bool = false
    ) async throws {
      var data = deletingData ? ["--delete-data", "--yes"] : []
      if deletingData && deletingProjects { data.append("--delete-projects") }
      _ = try await runner.run(
        command,
        arguments: profileArguments + ["uninstall"] + data
          + ["--remove-app", "--detach", "--after", String(window)])
    }

    /// The project folders Soyeht made, when something is in them: what an uninstall keeps unless
    /// the person asks for them too. It changes nothing.
    public func projectFolders() async throws -> ProjectFolders? {
      let report = try await runner.run(
        command, arguments: profileArguments + ["uninstall", "--list-projects"])
      return try JSONDecoder().decode(ProjectFoldersReport.self, from: report).projects
    }

    /// What `soyeht crash-reports ACTION` printed (ADR 0127, contract 16).
    func crashReports(_ action: [String]) async throws -> Data {
      try await runner.run(command, arguments: profileArguments + ["crash-reports"] + action)
    }

    private func services(_ action: [String]) async throws -> [ServiceState] {
      let output = try await runner.run(command, arguments: arguments(action))
      do {
        return try JSONDecoder().decode(Report.self, from: output).services
      } catch {
        throw ServiceCommandError.unreadable
      }
    }

    private struct Report: Decodable { let services: [ServiceState] }

    /// The services as registered, each with whether its definition names this bundle's programs.
    public func status() async throws -> [ServiceState] {
      try await services(["status", "--programs", programs.path])
    }

    /// Writes the definitions for this bundle's path, registers and starts them. Running it
    /// again is the repair after the app moved: a program that runs is left running, and one
    /// that is loaded but idle is loaded again with the new path (contract 13, section 3).
    @discardableResult
    public func install() async throws -> [ServiceState] {
      try await services(["install", "--programs", programs.path])
    }
  }

  /// Runs a program and returns what it printed; a non-zero status carries what it said. A
  /// program that runs past `seconds` is ended, and so is one that prints more than
  /// `maxOutputBytes` (the diagnostics report is bounded, contract 14 section 4).
  public struct ProcessRunner: ServiceCommandRunning {
    let seconds: Double
    let maxOutputBytes: Int?

    public init(seconds: Double = BundledEngineService.commandSeconds, maxOutputBytes: Int? = nil) {
      self.seconds = seconds
      self.maxOutputBytes = maxOutputBytes
    }

    public func run(_ executable: URL, arguments: [String]) async throws -> Data {
      let (seconds, limit) = (seconds, maxOutputBytes)
      return try await withCheckedThrowingContinuation { continuation in
        DispatchQueue.global(qos: .userInitiated).async {
          continuation.resume(
            with: Result { try Self.runBlocking(executable, arguments, seconds, limit) })
        }
      }
    }

    private final class Captured: @unchecked Sendable {
      var data = Data()
      var exceeded = false
    }

    /// Reads `pipe` to its end. What passes `limit` is dropped and ends `process`.
    private static func drain(_ pipe: Pipe, into sink: Captured, limit: Int?, process: Process) {
      let handle = pipe.fileHandleForReading
      while true {
        let chunk = handle.availableData
        if chunk.isEmpty { return }
        if let limit, sink.data.count + chunk.count > limit {
          if !sink.exceeded {
            sink.exceeded = true
            process.terminate()
          }
          continue
        }
        sink.data.append(chunk)
      }
    }

    private static func runBlocking(
      _ executable: URL, _ arguments: [String], _ seconds: Double, _ limit: Int?
    ) throws -> Data {
      let process = Process()
      process.executableURL = executable
      process.arguments = arguments
      let output = Pipe()
      let errors = Pipe()
      process.standardOutput = output
      process.standardError = errors
      let finished = DispatchSemaphore(value: 0)
      process.terminationHandler = { _ in finished.signal() }
      try process.run()
      let printed = Captured()
      let said = Captured()
      let group = DispatchGroup()
      for (pipe, sink, cap) in [(output, printed, limit), (errors, said, nil)] {
        DispatchQueue.global().async(group: group) {
          drain(pipe, into: sink, limit: cap, process: process)
        }
      }
      let timedOut = finished.wait(timeout: .now() + seconds) == .timedOut
      if timedOut { process.terminate() }
      group.wait()
      if timedOut { throw ServiceCommandError.timedOut }
      if printed.exceeded { throw ServiceCommandError.tooLarge }
      guard process.terminationStatus == 0 else {
        let detail = String(decoding: said.data, as: UTF8.self)
          .trimmingCharacters(in: .whitespacesAndNewlines)
        throw ServiceCommandError.failed(status: process.terminationStatus, detail: detail)
      }
      return printed.data
    }
  }

  /// Whether the engine is set up to start at login, and the one question the app asks to do it.
  /// Registering a background program is the person's choice (contract 13, section 3): the app
  /// asks once, and the setup list keeps the button for a person who said no.
  @MainActor @Observable
  public final class EngineServiceSetup {
    public enum Phase: Equatable, Sendable {
      /// This copy carries no programs (a development build).
      case unavailable
      case checking
      /// Registered, and the definitions point at this bundle.
      case ready
      /// Not registered: ask the person.
      case offered
      case working
      /// The app runs outside Applications: it must move there before it registers anything.
      case moveFirst
      case failed(String)
    }

    public static let declinedKey = "soyeht.engineService.declined"
    /// The engine's note (`soyeht_protocol::data_directory::DATA_IS_NEWER`, contract 07).
    static let newerDataFileName = "data-is-newer"
    static let newerDataMessage =
      "This Soyeht is older than the data on this computer. "
      + "Install the latest version to open it. Your data was not changed."

    public private(set) var phase: Phase
    /// The person said no to the question. Observed, so the answer takes the question away.
    private var declined: Bool
    /// The engine left `data-is-newer` in the data directory because this app is older than it.
    private var dataIsNewer = false
    @ObservationIgnored private let service: BundledEngineService?
    @ObservationIgnored private let preferences: any ClientPreferenceStore
    @ObservationIgnored private let dataDirectory: URL?
    @ObservationIgnored private var clearedStaleNewerData = false

    public convenience init() {
      self.init(
        service: BundledEngineService(), preferences: UserDefaultsClientPreferenceStore(),
        dataDirectory: ActiveProfile.dataDirectory)
    }

    public init(
      service: BundledEngineService?, preferences: any ClientPreferenceStore,
      dataDirectory: URL? = nil
    ) {
      self.service = service
      self.preferences = preferences
      self.dataDirectory = dataDirectory ?? service?.dataDirectory
      declined = preferences.bool(forKey: Self.declinedKey)
      phase = service == nil ? .unavailable : .checking
    }

    /// Whether the app should put its question to the person now.
    public var shouldAsk: Bool { phase == .offered && !declined && !dataIsNewer }

    /// The question on screen: asked only while no engine answers.
    public func question(engineConnected: Bool) -> QuestionPresentation? {
      shouldAsk && !engineConnected ? .loginStart : nil
    }

    /// The person answered it.
    public func answer(_ answer: QuestionPresentation.Answer) async {
      guard shouldAsk else { return }
      if answer == .confirm { await enable() } else { decline() }
    }

    /// Why this computer's engine did not answer when it refused newer data; `nil` otherwise.
    public func newerDataNotice(for engine: EngineInView) -> String? {
      engine == .thisComputerDown && dataIsNewer ? Self.newerDataMessage : nil
    }

    /// Whether the setup list should offer to start Soyeht. The caller shows it only while the
    /// engine is not reachable, so `.ready` counts: services that are registered and right but
    /// not answering (stopped by the person, crashed, or not loaded again by the system) get the
    /// explicit button. Nothing starts them at launch, so a stop is respected.
    public var offersStart: Bool {
      guard !dataIsNewer else { return false }
      return switch phase {
      case .offered, .ready, .failed, .moveFirst: true
      case .unavailable, .checking, .working: false
      }
    }

    /// Watches for `data-is-newer` while this computer's engine does not answer, ending as soon
    /// as it connects. Removes a leftover file once at start before the first look.
    public func watchDataIsNewer(connected: Bool) async {
      await watchDataIsNewer(connected: connected) {
        do {
          try await Task.sleep(for: .seconds(1))
          return true
        } catch {
          return false
        }
      }
    }

    func watchDataIsNewer(connected: Bool, waitNext: @MainActor () async -> Bool) async {
      guard
        let file = dataDirectory?.appending(
          path: Self.newerDataFileName, directoryHint: .notDirectory)
      else { return }
      if !clearedStaleNewerData {
        clearedStaleNewerData = true
        await Self.removeStaleNewerData(at: file)
      }
      if connected {
        dataIsNewer = false
        return
      }
      while !Task.isCancelled {
        let exists = await Self.newerDataExists(at: file)
        if Task.isCancelled { break }
        dataIsNewer = exists
        if !(await waitNext()) { break }
      }
    }

    private static func removeStaleNewerData(at file: URL) async {
      await Task.detached(priority: .utility) {
        do {
          try FileManager.default.removeItem(at: file)
        } catch CocoaError.fileNoSuchFile {
          // No leftover note from an earlier, older app.
        } catch {
          clientLogger.notice("mac.newer_data_clear_failed")
        }
      }.value
    }

    private static func newerDataExists(at file: URL) async -> Bool {
      await Task.detached(priority: .utility) {
        FileManager.default.fileExists(atPath: file.path)
      }.value
    }

    /// At launch: when the services are registered for another path than this bundle's, write them
    /// again for this one, which repairs the registration of an app that was moved. A
    /// registration that is right is left alone, so a person who stopped the services with
    /// `soyeht service stop` does not find them started at the next launch, and the system does
    /// not announce a background item every time. When nothing is registered, offer.
    public func refresh() async {
      guard let service else { return }
      guard service.runsFromStablePlace else {
        phase = .moveFirst
        return
      }
      phase = .checking
      do {
        let states = try await service.status()
        let registered = states.filter(\.registered)
        if registered.isEmpty {
          phase = .offered
        } else {
          // A service that is missing from a registration the person made (a deleted file, an
          // install that stopped half way) is as stale as one that names another path.
          let stale = registered.count < states.count || registered.contains { $0.current != true }
          if stale { try await service.install() }
          phase = .ready
        }
      } catch {
        phase = .failed(Self.describe(error))
      }
    }

    /// The person agreed: register and start the services.
    public func enable() async {
      guard let service, service.runsFromStablePlace else { return }
      declined = false
      preferences.set(false, forKey: Self.declinedKey)
      phase = .working
      do {
        try await service.install()
        phase = .ready
      } catch {
        phase = .failed(Self.describe(error))
      }
    }

    public func decline() {
      declined = true
      preferences.set(true, forKey: Self.declinedKey)
    }

    static func describe(_ error: any Error) -> String {
      switch error {
      case ServiceCommandError.failed(_, let detail) where !detail.isEmpty: detail
      case ServiceCommandError.timedOut: "Starting Soyeht took too long."
      default: "Soyeht could not set up its background services."
      }
    }
  }
#endif
