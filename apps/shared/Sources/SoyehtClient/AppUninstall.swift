#if os(macOS)
  import AppKit
  import Foundation
  import Observation
  import SoyehtProtocol

  /// The `projects` folder of the data, as `soyeht uninstall --list-projects` reports it.
  public struct ProjectFolders: Decodable, Equatable, Sendable {
    public let path: String
    public let folders: Int
  }

  struct ProjectFoldersReport: Decodable {
    let projects: ProjectFolders?
  }

  /// "Uninstall Soyeht…" (ADR 0118): the question, and what becomes of the answer. The app
  /// removes nothing itself: the bundled command line does, once the app has quit. The words are
  /// those of `x-clientPolicy`, which the app of Windows and Linux says too.
  @MainActor @Observable
  public final class AppUninstall {
    public enum Phase: Equatable, Sendable {
      case idle
      case asking
      case working
      /// The command line refused or did not run: nothing was changed.
      case notStarted
      /// Another copy of this app runs as this process: nothing was changed.
      case otherCopy(Int32)
    }

    public private(set) var phase = Phase.idle
    /// The project folders the person may choose to delete too, once they are known.
    public private(set) var projects: ProjectFolders?
    /// Whether deleting the data takes them, which only the person chooses.
    public private(set) var deletesProjects = false
    @ObservationIgnored private let command: BundledEngineService?
    @ObservationIgnored private let window: Int32
    @ObservationIgnored private let quit: @MainActor () -> Void
    @ObservationIgnored private let otherCopy: @MainActor () -> Int32?
    /// Asked about typed text only the app has, before the command is started.
    @ObservationIgnored private let rule: QuitRule?

    public convenience init(quitting rule: QuitRule) {
      self.init(
        command: BundledEngineService(), window: ProcessInfo.processInfo.processIdentifier,
        quit: { NSApplication.shared.terminateFromRunLoop() }, otherCopy: Self.runningCopy,
        rule: rule)
    }

    public init(
      command: BundledEngineService?, window: Int32, quit: @escaping @MainActor () -> Void,
      otherCopy: @escaping @MainActor () -> Int32? = { nil }, rule: QuitRule? = nil
    ) {
      self.command = command
      self.window = window
      self.quit = quit
      self.otherCopy = otherCopy
      self.rule = rule
    }

    /// The process of another running copy of this app, opened with `open -n` or from another
    /// folder. It would start the programs again, so the uninstall refuses while it runs.
    private static func runningCopy() -> Int32? {
      guard let id = Bundle.main.bundleIdentifier else { return nil }
      return NSRunningApplication.runningApplications(withBundleIdentifier: id)
        .first { !$0.isTerminated && $0 != NSRunningApplication.current }?.processIdentifier
    }

    /// How many terminals and agents are running, which the uninstall ends.
    public static func openSessions(_ panes: [Pane]) -> Int {
      panes.filter {
        ($0.mode == .terminal || $0.mode == .agent) && $0.exitCode == nil && $0.state != .dead
      }.count
    }

    /// A copy with no command line in it, a development build, has nothing to offer.
    public var isAvailable: Bool { command != nil }

    public var isPresented: Bool { phase != .idle }

    public func ask() {
      if isAvailable, phase == .idle {
        (projects, deletesProjects) = (nil, false)
        phase = .asking
      }
    }

    /// Asks the command line for the project folders, which the sheet offers to delete. When it
    /// does not say, nothing is offered and they stay.
    public func listProjects() async {
      guard let command else { return }
      do {
        projects = try await command.projectFolders()
      } catch {
        clientLogger.notice(
          "mac.uninstall_projects_unknown kind=\(ServiceCommandError.logKind(error), privacy: .public)"
        )
      }
    }

    public func toggleProjects() {
      if projects != nil, phase != .working { deletesProjects.toggle() }
    }

    /// Closes the question, which an uninstall under way does not do.
    public func cancel() {
      if phase != .working { phase = .idle }
    }

    /// The sentence over the buttons, if there is one to say.
    public var message: String? {
      switch phase {
      case .idle, .asking: nil
      case .working: ClientPolicy.uninstallWorking
      case .notStarted: ClientPolicy.uninstallNotStarted
      case .otherCopy(let process): "\(ClientPolicy.uninstallOtherWindow) \(String(process))"
      }
    }

    private func blockedByOtherCopy() -> Bool {
      guard let process = otherCopy() else { return false }
      clientLogger.notice("mac.uninstall_other_copy")
      phase = .otherCopy(process)
      return true
    }

    /// The person answered: the command line is started, and the app quits once it has. A deletion
    /// of the data first runs `leaving`, which takes this computer off the paired machines: only
    /// once the uninstall is under way, so a refused one changes nothing.
    public func uninstall(
      deletingData: Bool, leaving: @MainActor () async -> Void = {}
    ) async {
      guard let command, phase != .idle, phase != .working else { return }
      if blockedByOtherCopy() { return }
      phase = .working
      guard await rule?.mayEnd() ?? true else {
        phase = .asking
        return
      }
      if blockedByOtherCopy() {
        rule?.stays()
        return
      }
      do {
        try await command.uninstall(
          after: window, deletingData: deletingData, deletingProjects: deletesProjects)
        if deletingData { await leaving() }
        quit()
      } catch {
        clientLogger.notice(
          "mac.uninstall_failed kind=\(ServiceCommandError.logKind(error), privacy: .public)")
        rule?.stays()
        phase = .notStarted
      }
    }
  }
#endif
