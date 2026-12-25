import Foundation
import SoyehtProtocol

#if os(macOS)
  import ServiceManagement
#endif

/// Where the Mac's power helper stands with the system (ADR 0193, "The helper (macOS)"). The
/// helper is a launchd daemon inside the app bundle that keeps a laptop running with its lid
/// closed; the person approves it once in System Settings, General, Login Items.
public enum PowerHelperStatus: Equatable, Sendable {
  /// The app has not registered it, or the person removed it.
  case notRegistered
  /// Registered, and waiting for the person's approval in System Settings.
  case requiresApproval
  /// Approved: launchd starts it.
  case enabled
  /// This build carries no helper to register (a development build that was not packaged).
  case notFound
}

/// The system's service management for one helper, as a seam: a test registers nothing.
public protocol PowerHelperService: Sendable {
  var status: PowerHelperStatus { get }
  func register() throws
  /// Takes the registration back, which stops the helper. It can block while the system answers.
  func unregister() throws
  /// Opens System Settings at Login Items. Only a person's click calls it.
  func openLoginItemsSettings()
}

#if os(macOS)
  /// `SMAppService.daemon(plistName:)` for the plist `<label>.plist` in the bundle's
  /// `Contents/Library/LaunchDaemons`. The service is made at each call: it holds no state of its own.
  public struct SystemPowerHelperService: PowerHelperService {
    private let plistName: String

    /// `label` is the profile's `powerdLaunchdLabel`.
    public init(label: String) {
      plistName = "\(label).plist"
    }

    public var status: PowerHelperStatus {
      Self.status(of: SMAppService.daemon(plistName: plistName).status)
    }

    public func register() throws {
      try SMAppService.daemon(plistName: plistName).register()
    }

    public func unregister() throws {
      try SMAppService.daemon(plistName: plistName).unregister()
    }

    public func openLoginItemsSettings() {
      SMAppService.openSystemSettingsLoginItems()
    }

    static func status(of system: SMAppService.Status) -> PowerHelperStatus {
      switch system {
      case .enabled: .enabled
      case .requiresApproval: .requiresApproval
      case .notFound: .notFound
      case .notRegistered: .notRegistered
      @unknown default: .notRegistered
      }
    }
  }
#endif

/// Registers the power helper and opens the approval pane. It never opens Settings by itself, and
/// never asks for a password. Every call can take a while (the system answers it), so a caller
/// runs it off the main actor.
public struct PowerHelperRegistration: Sendable {
  private let service: any PowerHelperService

  public init(service: any PowerHelperService) {
    self.service = service
  }

  /// Where the helper stands with the system, without changing it.
  public var status: PowerHelperStatus {
    service.status
  }

  /// Makes sure the helper is registered, and says where it stands. Registering an app's
  /// daemon makes macOS show its own "background item added" notice, which is why it is called
  /// only for a Mac whose engine says it has a lid, after the person's own action, and never at
  /// launch. A registration the system refuses leaves the status as the system reports it.
  @discardableResult
  public func register() -> PowerHelperStatus {
    switch service.status {
    case .notRegistered:
      // The status after the call tells what came of it, so the error is not read separately.
      do { try service.register() } catch { return service.status }
      return service.status
    case let status:
      return status
    }
  }

  /// Takes the registration back for an uninstall (contract 27, section 4). `true` when there is
  /// none to take, or the system says it is gone within `seconds`. It blocks the caller.
  public func unregister(within seconds: Double) -> Bool {
    if service.status == .notRegistered { return true }
    let answered = DispatchSemaphore(value: 0)
    let service = service
    DispatchQueue.global().async {
      defer { answered.signal() }
      // The status read after it says what came of the call, so the error is not read.
      do { try service.unregister() } catch { return }
    }
    guard answered.wait(timeout: .now() + seconds) == .success else { return false }
    return [.notRegistered, .notFound].contains(service.status)
  }

  /// What the app's program does when it was started for the uninstall and nothing else: it takes
  /// the registration back and says the exit status. `nil` when `arguments` do not ask for that,
  /// and the app is to open.
  public static func uninstallExit(
    arguments: [String], within seconds: Double = 20, registration: () -> PowerHelperRegistration
  ) -> Int32? {
    guard arguments.dropFirst().contains(ClientPolicy.uninstallUnregisterHelperFlag) else {
      return nil
    }
    return registration().unregister(within: seconds) ? EXIT_SUCCESS : EXIT_FAILURE
  }

  /// Opens System Settings at Login Items, from the person's click on the note that asks them
  /// to approve.
  public func openApprovalSettings() {
    service.openLoginItemsSettings()
  }
}

#if os(macOS)
  extension PowerHelperRegistration {
    /// The registration of the helper of this build's profile, which the Mac app gives its
    /// replica: it is the only registration that touches the system.
    public static func forTheApp(profile: ProfileValues = ActiveProfile.values)
      -> PowerHelperRegistration
    {
      PowerHelperRegistration(service: SystemPowerHelperService(label: profile.powerdLaunchdLabel))
    }
  }
#endif
