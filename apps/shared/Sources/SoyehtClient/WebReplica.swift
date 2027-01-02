import Foundation
import SoyehtProtocol

public struct WebPaneView: Sendable {
  public var navigationGeneration: String?
  public var warnings: UInt32
  public var errors: UInt32
  public var agentDriving: Bool
  public var drivingDomain: String?
  /// The engine has said an agent drove this pane since this client started.
  public var agentHasDriven: Bool

  public init(
    navigationGeneration: String? = nil, warnings: UInt32 = 0, errors: UInt32 = 0,
    agentDriving: Bool = false, drivingDomain: String? = nil, agentHasDriven: Bool = false
  ) {
    self.navigationGeneration = navigationGeneration
    self.warnings = warnings
    self.errors = errors
    self.agentDriving = agentDriving
    self.drivingDomain = drivingDomain
    self.agentHasDriven = agentHasDriven
  }
}

/// Who has a web pane, the person or an agent (`contracts/vectors/web-control.json`). A person's
/// input takes the pane only from an agent that used it: in a pane no agent has used there is
/// nothing to hand back.
public struct WebControlHandoff: Sendable {
  public private(set) var humanHasControl = false
  private var activeAgentCommands = 0
  private var agentHasUsedPane = false

  public var agentCommandRunning: Bool { activeAgentCommands > 0 }

  public init() {}

  /// The engine says an agent drives the pane (`web.agent_driving`): a handoff made after the
  /// agent's last command learns of the use here.
  public mutating func noteAgentDriving() {
    agentHasUsedPane = true
  }

  public mutating func noteHumanInput() {
    if agentHasUsedPane { humanHasControl = true }
  }

  public mutating func beginAgentCommand() -> Bool {
    guard !humanHasControl else { return false }
    agentHasUsedPane = true
    activeAgentCommands += 1
    return true
  }

  public mutating func finishAgentCommand() {
    activeAgentCommands = max(0, activeAgentCommands - 1)
  }

  public mutating func handBack() {
    humanHasControl = false
  }

  /// Whether a step of an in-flight command may still run: an agent command stops as soon as the
  /// person has taken control, while the person's own commands continue.
  public func allowsCommandStep(agentCommand: Bool) -> Bool {
    !agentCommand || !humanHasControl
  }
}

/// Serializes commands that move or read a whole web page in one pane, in FIFO order.
/// Commands that only look at the page, or target another pane, do not wait.
@MainActor public final class WebPaneTurns {
  private final class Waiter {
    let id: UInt64
    let agent: Bool
    var continuation: CheckedContinuation<Void, any Error>?
    var timer: Task<Void, Never>?

    init(id: UInt64, agent: Bool, continuation: CheckedContinuation<Void, any Error>) {
      self.id = id
      self.agent = agent
      self.continuation = continuation
    }
  }

  private let sleep: @Sendable (ContinuousClock.Instant) async throws -> Void
  private var busy = false
  private var nextId: UInt64 = 0
  private var waiters: [Waiter] = []

  public init() {
    sleep = { try await Task.sleep(until: $0) }
  }

  init(sleep: @escaping @Sendable (ContinuousClock.Instant) async throws -> Void) {
    self.sleep = sleep
  }

  var waitingCount: Int { waiters.count }

  /// Whether `command` moves or reads the whole page and must wait its turn in the pane.
  public nonisolated static func needsTurn(_ command: WebCommandParams) -> Bool {
    switch command.command {
    case .navigate, .scroll, .read: true
    case .screenshot: command.args["fullPage"] == .bool(true)
    default: false
    }
  }

  public func run<T>(
    if needsTurn: Bool, agent: Bool, deadline: ContinuousClock.Instant,
    _ body: () async throws -> T
  ) async throws -> T {
    guard needsTurn else { return try await body() }
    try await acquire(agent: agent, deadline: deadline)
    defer { release() }
    try Task.checkCancellation()
    return try await body()
  }

  /// Evicts waiting agent commands when the person takes over; the person's own commands stay.
  public func personTookOver() {
    let taken = waiters.filter(\.agent)
    waiters.removeAll(where: \.agent)
    let error = ClientFailure.webHost(
      .human_took_over, "A person has control of this web pane. Wait for hand-back.")
    for waiter in taken { finish(waiter, throwing: error) }
  }

  public func cancelAll() {
    let pending = waiters
    waiters.removeAll()
    for waiter in pending { finish(waiter, throwing: CancellationError()) }
  }

  private func acquire(agent: Bool, deadline: ContinuousClock.Instant) async throws {
    try Task.checkCancellation()
    if !busy {
      busy = true
      return
    }
    let id = nextId
    nextId &+= 1
    try await withTaskCancellationHandler {
      try await withCheckedThrowingContinuation {
        (continuation: CheckedContinuation<Void, any Error>) in
        if Task.isCancelled {
          continuation.resume(throwing: CancellationError())
          return
        }
        let waiter = Waiter(id: id, agent: agent, continuation: continuation)
        waiters.append(waiter)
        waiter.timer = Task { @MainActor [weak self] in
          // ignored: the timer was cancelled when the waiter left the line
          guard (try? await self?.sleep(deadline)) != nil else { return }
          self?.fail(
            id: id,
            error: ClientFailure.webHost(.internal_error, "The web command timed out."))
        }
      }
    } onCancel: {
      Task { @MainActor [weak self] in self?.fail(id: id, error: CancellationError()) }
    }
  }

  private func release() {
    guard !waiters.isEmpty else {
      busy = false
      return
    }
    finish(waiters.removeFirst())
  }

  private func fail(id: UInt64, error: any Error) {
    guard let index = waiters.firstIndex(where: { $0.id == id }) else { return }
    finish(waiters.remove(at: index), throwing: error)
  }

  private func finish(_ waiter: Waiter, throwing error: (any Error)? = nil) {
    waiter.timer?.cancel()
    waiter.timer = nil
    guard let continuation = waiter.continuation else { return }
    waiter.continuation = nil
    if let error {
      continuation.resume(throwing: error)
    } else {
      continuation.resume()
    }
  }
}

/// What a web pane says of who is driving it: `soyeht_client::web_host::Badge`, with the `badges`
/// of `contracts/vectors/web-control.json`.
public enum WebControlBadge: Equatable, Sendable {
  case nothing
  /// The person took the pane from an agent: the hand-back button.
  case yourTurn
  /// An agent drives the pane, in these words.
  case agentDriving(String)

  /// The site named is the one the engine said, else the one of the page's address.
  public init(personHasControl: Bool, agentActive: Bool, domain: String?, address: String?) {
    if personHasControl {
      self = .yourTurn
    } else if agentActive {
      let host = domain ?? address.flatMap(ProjectPageOrigin.host(of:))
      self = .agentDriving(
        ClientPolicy.webAgentDriving.replacingOccurrences(
          of: "{host}", with: host ?? ClientPolicy.webAgentDrivingNoHost))
    } else {
      self = .nothing
    }
  }
}

@MainActor
public protocol WebHostPort: AnyObject {
  func execute(_ command: WebCommandParams) async throws -> WebHostOutput
}

public struct WebHostAttachment: Sendable {
  public let reference: AttachmentRef
  public let bytes: Data

  public init(reference: AttachmentRef, bytes: Data) {
    self.reference = reference
    self.bytes = bytes
  }
}

public struct WebHostOutput: Sendable {
  public var result: WebCommandResult
  public var attachments: [WebHostAttachment]

  public init(result: WebCommandResult, attachments: [WebHostAttachment] = []) {
    self.result = result
    self.attachments = attachments
  }
}

extension EngineClient {
  func applyWebSnapshot(panes: [Pane]) {
    // A snapshot says nothing of a page's console or of an agent's past use of the pane: what was
    // heard of them is kept. Who drives it now is told again.
    let known = webPanes
    webPanes = Dictionary(
      uniqueKeysWithValues: panes.filter { $0.mode == .web }.map {
        var view = known[$0.paneId] ?? WebPaneView()
        (view.agentDriving, view.drivingDomain) = (false, nil)
        return ($0.paneId, view)
      })
  }

  func applyWebEvent(_ eventName: EventName, _ params: JsonValue) throws {
    switch eventName {
    case .serversLocalChanged:
      localServers = try params.decoded(ServersLocalChangedEvent.self).servers
    case .webNavigated:
      let event = try params.decoded(WebNavigatedEvent.self)
      updateWebPane(event.paneId) { $0.navigationGeneration = event.navigationGeneration }
      if var pane = panes.first(where: { $0.paneId == event.paneId }) {
        pane.url = event.url
        pane.title = event.title
        upsertPane(pane)
      }
    case .webConsoleCounts:
      let event = try params.decoded(WebConsoleCountsEvent.self)
      updateWebPane(event.paneId) {
        $0.warnings = event.warnings
        $0.errors = event.errors
      }
    case .webAgentDriving:
      let event = try params.decoded(WebAgentDrivingEvent.self)
      updateWebPane(event.paneId) {
        $0.agentDriving = event.on
        if event.on { $0.agentHasDriven = true }
        $0.drivingDomain = event.on ? event.domain : nil
      }
    default: break
    }
  }

  func upsertWebPane(_ pane: Pane) {
    guard pane.mode == .web else { return }
    if webPanes[pane.paneId] == nil { webPanes[pane.paneId] = WebPaneView() }
  }

  func discardWebPane(_ paneId: String) { webPanes.removeValue(forKey: paneId) }

  private func updateWebPane(_ paneId: String, update: (inout WebPaneView) -> Void) {
    guard panes.contains(where: { $0.paneId == paneId && $0.mode == .web }) else { return }
    var view = webPanes[paneId] ?? WebPaneView()
    update(&view)
    webPanes[paneId] = view
  }

  func loadLocalServers() async throws {
    localServers = try await request(.serversLocalList, .object([:]))
      .decoded(ServersLocalListResult.self).servers
  }

  public func refreshLocalServers() {
    perform { try await self.loadLocalServers() }
  }

  public func openWeb(
    workspaceId: String, url: String, newPane: Bool = false, incognito: Bool = false,
    select showsPane: Bool = true
  ) async throws -> WebOpenResult {
    try refuseOnRemote()
    let asked = shownWorkspaceId
    let result = try await mutation(
      .webOpen,
      WebOpenParams(
        url: url, workspaceId: workspaceId, newPane: newPane, incognito: incognito,
        idempotencyKey: UUID().uuidString))
    let opened = try result.decoded(WebOpenResult.self)
    if showsPane { selectAnswered(opened.paneId, in: workspaceId, askedFrom: asked) }
    return opened
  }

  public func navigateWeb(
    paneId: String, url: String? = nil, action: WebNavigationAction? = nil
  ) async throws -> WebNavigateResult {
    try refuseOnRemote()
    return try await mutation(
      .webNavigate,
      WebNavigateParams(
        paneId: paneId, url: url, action: action, idempotencyKey: UUID().uuidString)
    )
    .decoded(WebNavigateResult.self)
  }

  public func resizeWeb(
    paneId: String, preset: WebViewportPreset? = nil, width: UInt32? = nil,
    height: UInt32? = nil, rotate: Bool = false
  ) async throws -> WebResizeResult {
    try await mutation(
      .webResize,
      WebResizeParams(
        paneId: paneId, preset: preset, width: width, height: height, rotate: rotate,
        idempotencyKey: UUID().uuidString)
    )
    .decoded(WebResizeResult.self)
  }

}
