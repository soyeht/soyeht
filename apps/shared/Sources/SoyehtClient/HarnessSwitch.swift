import Foundation
import SoyehtProtocol

/// A pane's last switch, as the engine's events told it.
public struct AgentHarnessSwitchView: Sendable {
  public enum Phase: Sendable, Equatable {
    case switching
    case restarted
    case failed
  }

  public let fromHarness: String
  public let toHarness: String
  public let phase: Phase
  public let reason: String?
  /// A failed switch left the original agent running.
  public let restored: Bool

  public init(
    fromHarness: String, toHarness: String, phase: Phase, reason: String? = nil,
    restored: Bool = false
  ) {
    self.fromHarness = fromHarness
    self.toHarness = toHarness
    self.phase = phase
    self.reason = reason
    self.restored = restored
  }
}

/// What an agent pane says above its composer about its last switch: that the other agent is
/// starting, or that it could not be. A switch that ended well says nothing here, the handover
/// marker is in the conversation.
public struct HarnessSwitchStatus: Equatable, Sendable {
  public enum Kind: String, Sendable {
    case starting, failed
  }

  public let kind: Kind
  public let title: String
  /// What happens to a message meanwhile, or the engine's reason for the failure.
  public let detail: String?
}

/// The result of asking the engine to restart an agent pane on another harness.
public enum HarnessSwitchOutcome: Sendable, Equatable {
  /// The engine started the new session; the conversation was handed over.
  case switched(toHarness: String)
  /// The chosen harness cannot start, so no request was sent.
  case unavailable
  /// The engine refused or the request failed; the message is ready to show.
  case failed(String)
  /// The switch started and then failed: the pane says so (`HarnessSwitchStatus`), so the
  /// caller shows nothing more.
  case shownInPane
}

/// Shared rules for switching an agent pane's harness, used by the Mac pane
/// header and the iPhone and iPad agent pane.
public enum HarnessSwitchModel {
  public static let title = ClientPolicy.harnessSwitchTitle
  public static let handoverExplanation = ClientPolicy.harnessSwitchHandover

  /// A pane can switch while connected, with no configuration change in flight and
  /// no switch already running.
  public static func canSwitch(
    connected: Bool, agent: AgentSession?, switchState: AgentHarnessSwitchView?
  ) -> Bool {
    guard connected, let agent, agent.operation == nil else { return false }
    return !isSwitching(switchState)
  }

  public static func isSwitching(_ switchState: AgentHarnessSwitchView?) -> Bool {
    switchState?.phase == .switching
  }

  /// The words for the pane (`contracts/vectors/harness-switch.json`, which the Windows and
  /// Linux app passes too).
  public static func status(
    _ switchState: AgentHarnessSwitchView?, harnesses: [HarnessInfo]
  ) -> HarnessSwitchStatus? {
    switch switchState?.phase {
    case .switching:
      let target = control(
        current: switchState?.fromHarness ?? "", switchState: switchState, harnesses: harnesses,
        paneName: nil
      ).title
      return HarnessSwitchStatus(
        kind: .starting,
        title: ClientPolicy.harnessSwitchStarting.replacingOccurrences(
          of: "{agent}", with: target),
        detail: ClientPolicy.harnessSwitchStartingDetail)
    case .failed:
      return HarnessSwitchStatus(
        kind: .failed,
        title: switchState?.restored == true
          ? ClientPolicy.harnessSwitchFailedRestored : ClientPolicy.harnessSwitchFailed,
        detail: switchState?.reason)
    case .restarted, nil:
      return nil
    }
  }

  /// Every harness except the one the pane already runs, laid out the same way as
  /// the new-agent picker.
  public static func layout(
    _ harnesses: [HarnessInfo], current: String?, query: String = ""
  ) -> HarnessPickerLayout {
    HarnessPickerModel.layout(harnesses.filter { $0.id != current }, query: query)
  }

  public static func defaultTarget(
    in harnesses: [HarnessInfo], current: String?, preferredId: String?
  ) -> HarnessInfo? {
    HarnessPickerModel.defaultHarness(
      in: harnesses, excluding: current, preferredId: preferredId)
  }

  /// The chosen model and effort, without one that the catalogue of the harness no longer lists.
  /// A catalogue that is not here says nothing against the choice.
  public static func validatedOptions(
    model: String, effort: String, catalogue: AgentCatalogue?, effortOption: ConfigOption?
  ) -> (model: String?, effort: String?) {
    let offersModel = catalogue?.models.contains { $0.id == model } ?? true
    let offersEffort =
      catalogue == nil || effortOption?.options.contains { $0.value == effort } == true
    return (
      offersModel && !model.isEmpty ? model : nil, offersEffort && !effort.isEmpty ? effort : nil
    )
  }

  public static func actionLabel(for target: HarnessInfo?) -> String {
    guard let target else { return "Choose another agent" }
    return "Restart conversation with \(target.name)"
  }

  /// A harness name without the ACP adapter's suffix ("Claude Agent" → "Claude"), the rule
  /// the engine names agent panes by.
  public static func shortName(_ name: String) -> String {
    let trimmed = name.trimmingCharacters(in: .whitespaces)
    guard trimmed.hasSuffix(adapterSuffix) else { return trimmed }
    let label = trimmed.dropLast(adapterSuffix.count).trimmingCharacters(in: .whitespaces)
    return label.isEmpty ? trimmed : label
  }

  private static let adapterSuffix = " Agent"

  /// The control that opens the switch from an agent pane: the harness the pane runs, named
  /// on a menu button ("Claude ▾"), or the one it is switching to while the switch runs.
  ///
  /// The title is the engine's display name from the harness catalogue (`harness.list`
  /// already applies the engine's naming rule). Before the catalogue loads, the running
  /// harness falls back to the pane's display name, and any other harness to a name read
  /// from its identifier. A raw launch identifier is never shown.
  public static func control(
    current: String, switchState: AgentHarnessSwitchView?, requested: String? = nil,
    harnesses: [HarnessInfo], paneName: String?
  ) -> HarnessSwitchControl {
    let switching = isSwitching(switchState)
    let busy = requested != nil || switching
    let shown = switching ? (switchState?.toHarness ?? current) : (requested ?? current)
    let title: String
    if let entry = harnesses.first(where: { $0.id == shown }) {
      title = shortName(entry.name)
    } else if shown == current,
      let paneName = paneName?.trimmingCharacters(in: .whitespaces), !paneName.isEmpty
    {
      title = paneName
    } else {
      title = readableName(ofHarnessId: shown)
    }
    return HarnessSwitchControl(title: title, busy: busy)
  }

  /// A last-resort name from a launch identifier: "registry.claude-acp" → "Claude".
  static func readableName(ofHarnessId harnessId: String) -> String {
    var name = Substring(harnessId)
    for prefix in ["registry.", "local.", "custom."] where name.hasPrefix(prefix) {
      name = name.dropFirst(prefix.count)
    }
    if name.hasSuffix("-acp") { name = name.dropLast("-acp".count) }
    let words = name.split(whereSeparator: { $0 == "-" || $0 == "_" || $0 == "." })
    guard !words.isEmpty else { return "Agent" }
    return words.map { $0.prefix(1).uppercased() + $0.dropFirst() }.joined(separator: " ")
  }

  /// Runs one switch request and turns its result or error into an outcome. An
  /// unavailable target is refused locally, without contacting the engine.
  @MainActor public static func run(
    target: HarnessInfo,
    _ request: () async throws -> PaneHarnessSwitchResult
  ) async -> HarnessSwitchOutcome {
    guard target.available else { return .unavailable }
    do {
      return .switched(toHarness: try await request().toHarness)
    } catch ClientFailure.remote(let kind, _, _)
      where kind == ErrorKind.harness_switch_failed.rawValue
    {
      return .shownInPane
    } catch {
      return .failed(error.localizedDescription)
    }
  }
}

/// What the harness chip of an agent composer shows, on the Mac, iPhone and iPad: the running
/// harness named on a menu button.
public struct HarnessSwitchControl: Equatable, Sendable {
  public static let accessibilityLabel = "Switch harness"
  public static let accessibilityHint =
    "Restarts this pane on another harness and hands the conversation over"

  /// The running harness's short name, for example "Claude".
  public let title: String
  /// A switch is running; the title names the harness it switches to.
  public let busy: Bool

  public var help: String { "\(Self.accessibilityLabel) (running \(title))" }
}

extension EngineClient {
  /// Starts the pane's conversation over (`PaneResetPolicy`), once the person confirmed it.
  public func startConversationOver(_ paneId: String) {
    perform {
      _ = try await self.mutation(
        .paneSessionReset,
        PaneSessionResetParams(paneId: paneId, idempotencyKey: UUID().uuidString))
      self.refreshAgent(paneId, replacing: true)
    }
  }

  public func canSwitchAgentHarness(_ paneId: String) -> Bool {
    HarnessSwitchModel.canSwitch(
      connected: connected, agent: pane(paneId)?.agent,
      switchState: agentPanes[paneId]?.harnessSwitch)
  }

  public func canSwitchAgentHarness(_ paneId: String, to harnessId: String) -> Bool {
    canSwitchAgentHarness(paneId) && pane(paneId)?.agent?.harness != harnessId
  }

  /// What the pane says about its last switch.
  public func harnessSwitchStatus(_ paneId: String) -> HarnessSwitchStatus? {
    HarnessSwitchModel.status(agentPanes[paneId]?.harnessSwitch, harnesses: harnesses)
  }

  /// Runs an account item the person picked, unless it is asked about first: then nothing is
  /// sent, and the item is returned for the question.
  public func chooseAccountItem(_ item: AgentAccountItem, paneId: String) -> AgentAccountItem? {
    guard item.question == nil else { return item }
    run(item, paneId: paneId)
    return nil
  }

  public func harnessPopoverSubject(_ paneId: String) -> HarnessPopoverSubject {
    HarnessPopoverSubject(
      agent: panes.first { $0.paneId == paneId }?.agent,
      switching: HarnessSwitchModel.isSwitching(agentPanes[paneId]?.harnessSwitch),
      switchesStarted: agentPanes[paneId]?.switchesStarted ?? 0)
  }

  /// The person read why a switch failed.
  public func dismissHarnessSwitchFailure(_ paneId: String) {
    guard agentPanes[paneId]?.harnessSwitch?.phase == .failed else { return }
    agentPanes[paneId]?.harnessSwitch = nil
  }

  /// Restarts the pane on `target` and hands the conversation over. `nil` model or
  /// effort leaves the choice to the harness.
  public func requestAgentHarnessSwitch(
    _ paneId: String, to target: HarnessInfo, model: String? = nil, effort: String? = nil
  ) async -> HarnessSwitchOutcome {
    dismissHarnessSwitchFailure(paneId)
    // Another window changes the agent: the change on screen is its own and goes on.
    var othersRuns = false
    let outcome = await HarnessSwitchModel.run(target: target) {
      do {
        return try await switchAgentHarness(
          paneId, harness: target.id, model: model, effort: effort)
      } catch let failure as ClientFailure {
        if case .remote(ErrorKind.pane_busy.rawValue, _, _) = failure { othersRuns = true }
        throw failure
      }
    }
    if !othersRuns, case .failed(let message) = outcome,
      let current = agentPanes[paneId]?.harnessSwitch, current.phase == .switching
    {
      agentPanes[paneId]?.harnessSwitch = AgentHarnessSwitchView(
        fromHarness: current.fromHarness, toHarness: current.toHarness, phase: .failed,
        reason: message)
      return .shownInPane
    }
    return outcome
  }
}
