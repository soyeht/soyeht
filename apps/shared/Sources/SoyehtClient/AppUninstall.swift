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
    }

    public private(set) var phase = Phase.idle
    /// The project folders the person may choose to delete too, once they are known.
    public private(set) var projects: ProjectFolders?
    /// Whether deleting the data takes them, which only the person chooses.
    public private(set) var deletesProjects = false
    @ObservationIgnored private let command: BundledEngineService?
    @ObservationIgnored private let window: Int32
    @ObservationIgnored private let quit: @MainActor () -> Void

    public convenience init() {
      self.init(
        command: BundledEngineService(), window: ProcessInfo.processInfo.processIdentifier,
        quit: { NSApplication.shared.terminate(nil) })
    }

    public init(
      command: BundledEngineService?, window: Int32, quit: @escaping @MainActor () -> Void
    ) {
      self.command = command
      self.window = window
      self.quit = quit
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
      }
    }

    /// The person answered: the command line is started, and the app quits once it has.
    public func uninstall(deletingData: Bool) async {
      guard let command, phase == .asking || phase == .notStarted else { return }
      phase = .working
      do {
        try await command.uninstall(
          after: window, deletingData: deletingData, deletingProjects: deletesProjects)
        quit()
      } catch {
        clientLogger.notice(
          "mac.uninstall_failed kind=\(ServiceCommandError.logKind(error), privacy: .public)")
        phase = .notStarted
      }
    }
  }
#endif
