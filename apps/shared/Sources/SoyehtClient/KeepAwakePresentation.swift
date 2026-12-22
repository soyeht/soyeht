import Foundation
import SoyehtProtocol

/// What the keep-awake switch says and does (contract 27), from the engine's `PowerStatus`, the
/// battery floor, the change the person is waiting for and whether the Mac's helper for a closed
/// lid waits for approval. Every sentence is a text of `ClientPolicy` and every choice a
/// `Setting` constant: a client types neither. The Mac draws it, and the Windows and Linux app
/// follows the same rules.
public struct KeepAwakePresentation: Equatable, Sendable {
  /// What the switch is doing now, which picks its icon and what is said under it.
  public enum Mode: Equatable, Sendable {
    /// Not asked for.
    case off
    /// The system will not sleep for lack of activity (the screen may still turn off).
    case on
    /// Asked for and let go for a reason (the battery): the engine holds again by itself.
    case paused
    /// This computer cannot be kept awake from Soyeht.
    case unsupported
    /// The system refused; the engine tries again within a minute.
    case failed
    /// On, with the lid not covered until the person approves the helper: the engine's state
    /// `needs_approval`, or a held state while the Mac's registration already says it waits.
    case needsApproval
    /// Nothing to ask: not connected, or an engine that does not know the question.
    case unavailable
  }

  /// How the icon is drawn, as a role of the palette the view maps to a colour.
  public enum Tone: Equatable, Sendable {
    case quiet, active, warning
  }

  /// One battery floor the person may choose.
  public struct FloorChoice: Equatable, Sendable {
    public let percent: Int
    public let title: String
    public let isSelected: Bool
  }

  /// What a person who has to approve the helper reads and presses.
  public struct Approval: Equatable, Sendable {
    public let text: String
    public let buttonTitle: String
  }

  public let mode: Mode
  public let tone: Tone
  /// An SF Symbol name.
  public let symbol: String
  public let title: String
  public let help: String
  /// What the button in the window says by itself: on only while the system is held.
  public let isOn: Bool
  /// What the person asked for, which the switch of the popover and of Preferences shows: a
  /// paused or failed request is still on, and turning it off must be possible.
  public let isAsked: Bool
  /// The engine has not answered the change the person asked for.
  public let isPending: Bool
  /// Why the switch is paused, failed or unsupported.
  public let statusLine: String?
  /// "Closing the lid may still put this computer to sleep", while held and the lid is not covered.
  public let lidNote: String?
  /// "On battery, a closed lid drains the charge", while held with the lid covered on a battery.
  public let batteryNote: String?
  public let approval: Approval?
  public let floorTitle: String
  public let floorChoices: [FloorChoice]
  public let canChange: Bool
  public let canChooseFloor: Bool

  /// The floor that means "never on battery": the largest of the contract's choices.
  static var neverOnBatteryPercent: Int? { Setting.powerBatteryFloorPercentChoices.max() }

  public init(
    status: PowerStatus?, floorPercent: Int, pendingKeepAwake: Bool?, helperNeedsApproval: Bool,
    connected: Bool
  ) {
    let mode = Self.mode(status, helperNeedsApproval: helperNeedsApproval, connected: connected)
    self.mode = mode
    self.tone = Self.tone(of: mode)
    self.symbol = Self.symbol(of: mode)
    self.title = ClientPolicy.keepAwakeTitle
    self.help = ClientPolicy.keepAwakeHelp
    self.isOn = mode == .on || mode == .needsApproval
    self.isPending = pendingKeepAwake != nil
    self.isAsked = pendingKeepAwake ?? status?.keepAwake ?? false
    self.statusLine = Self.statusLine(mode, status: status, floorPercent: floorPercent)
    let covered = status?.lidCovered ?? false
    self.lidNote = mode == .on && !covered ? ClientPolicy.keepAwakeLidNote : nil
    self.batteryNote =
      mode == .on && covered && status?.batteryPercent != nil
      ? ClientPolicy.keepAwakeBatteryNote : nil
    self.approval =
      mode == .needsApproval
      ? Approval(
        text: ClientPolicy.keepAwakeNeedsApproval, buttonTitle: ClientPolicy.keepAwakeApprove)
      : nil
    self.floorTitle = ClientPolicy.keepAwakeBatteryFloorTitle
    self.floorChoices = Setting.powerBatteryFloorPercentChoices.map { percent in
      FloorChoice(
        percent: percent,
        title: percent == Self.neverOnBatteryPercent
          ? ClientPolicy.keepAwakeBatteryFloorOnly : "\(percent)%",
        isSelected: percent == floorPercent)
    }
    let usable = mode != .unavailable && mode != .unsupported
    // A wish the computer cannot keep can still be turned off.
    let canTurnOff = mode == .unsupported && status?.keepAwake == true
    self.canChange = (usable || canTurnOff) && pendingKeepAwake == nil
    self.canChooseFloor = usable
  }

  /// The one sentence the window shows under the switch, or its tooltip.
  public var summary: String {
    statusLine ?? approval?.text ?? lidNote ?? help
  }

  private static func mode(
    _ status: PowerStatus?, helperNeedsApproval: Bool, connected: Bool
  ) -> Mode {
    guard connected, let status else { return .unavailable }
    switch status.state {
    case .off: return .off
    case .held:
      return helperNeedsApproval && status.keepAwake && !status.lidCovered ? .needsApproval : .on
    case .paused: return .paused
    case .unsupported: return .unsupported
    case .failed: return .failed
    case .needs_approval: return .needsApproval
    // A state a later engine sends: connected, and the person may still change the switch.
    case .unknown: return .off
    }
  }

  private static func tone(of mode: Mode) -> Tone {
    switch mode {
    case .on: .active
    case .paused, .failed, .needsApproval: .warning
    case .off, .unsupported, .unavailable: .quiet
    }
  }

  private static func symbol(of mode: Mode) -> String {
    switch mode {
    case .on, .needsApproval: "cup.and.saucer.fill"
    case .paused: "pause.circle"
    case .failed: "exclamationmark.triangle"
    case .off, .unsupported, .unavailable: "cup.and.saucer"
    }
  }

  private static func statusLine(_ mode: Mode, status: PowerStatus?, floorPercent: Int) -> String? {
    switch mode {
    case .paused:
      switch status?.pausedReason {
      case .battery_only: ClientPolicy.keepAwakePausedBatteryOnly
      default:
        ClientPolicy.keepAwakePausedFloor.replacingOccurrences(
          of: "{percent}", with: String(floorPercent))
      }
    case .unsupported: ClientPolicy.keepAwakeUnsupported
    case .failed: ClientPolicy.keepAwakeFailed
    case .on, .off, .needsApproval, .unavailable: nil
    }
  }
}
