import AppKit
import Foundation
import Observation
import SoyehtClient
import SoyehtProtocol
import WebKit

/// What of a web pane decides its session, and whether it is on screen: a change to any of these
/// needs `MacWebHost.reconcile`.
struct WebPaneKey: Hashable {
  let paneId: String
  let incognito: Bool
  let url: String?
  let generation: UInt32
  let needsSession: Bool

  init(_ pane: Pane, needsSession: Bool) {
    self.needsSession = needsSession
    paneId = pane.paneId
    incognito = pane.incognito == true
    url = pane.url
    generation = pane.generation
  }
}

/// Owns one session per web pane. Sessions are created and advanced in `reconcile` (and for an
/// agent command in `execute`), never while a view renders: a view only reads `session(for:)`.
@MainActor @Observable final class MacWebHost: WebHostPort {
  @ObservationIgnored private weak var client: EngineClient?
  private var sessions: [String: MacWebSession] = [:]

  func bind(_ client: EngineClient) { self.client = client }

  /// The pane's session, once `reconcile` has made it.
  func session(for pane: Pane) -> MacWebSession? { sessions[pane.paneId] }

  /// Makes the sessions of the web panes on screen (`shownWorkspaceId` under `destination`),
  /// advances the ones it has, and ends those whose pane is gone. Another window may show another
  /// workspace, so a pane that is not on screen here keeps the session it has.
  func reconcile(_ panes: [Pane], shownWorkspaceId: String?, destination: WorkspaceDestination) {
    end(WebSessionLifecycle.ended(sessions: kinds(of: Set(sessions.keys)), panes: panes))
    let needed = WebSessionLifecycle.needed(
      panes: panes, shownWorkspaceId: shownWorkspaceId, destination: destination)
    for pane in panes where needed.contains(pane.paneId) { synchronize(pane) }
  }

  private func kinds(of paneIds: Set<String>) -> [String: Bool] {
    sessions.filter { paneIds.contains($0.key) }.mapValues(\.incognito)
  }

  private func end(_ paneIds: Set<String>) {
    for paneId in paneIds { sessions.removeValue(forKey: paneId)?.stop() }
  }

  /// Makes the session of a pane a view is showing, if `reconcile` has not: a net for a page
  /// that draws a web pane without `WebSessionLifecycle.needed` knowing it. Called when the view
  /// appears or the pane changes, never from a body.
  /// A remote engine's pane gets none: this computer draws no page on that engine's word.
  func ensureSession(for pane: Pane, of client: EngineClient) {
    guard client.drawsWebPanes else { return }
    synchronize(pane)
  }

  @discardableResult
  private func synchronize(_ pane: Pane) -> MacWebSession {
    if let existing = sessions[pane.paneId] {
      existing.advanceMinimumGeneration(pane.generation)
      existing.followProjectPage(isProjectPage: pane.projectPath != nil, address: pane.url)
      existing.loadIfNeeded(pane.url)
      return existing
    }
    let session = MacWebSession(
      paneId: pane.paneId, incognito: pane.incognito == true,
      navigationGeneration: pane.generation, viewport: pane.viewport,
      agentHasDriven: { [weak self] in
        self?.client?.webPanes[pane.paneId]?.agentHasDriven == true
      },
      onNavigated: { [weak self] generation, url, title in
        await self?.reportNavigation(
          paneId: pane.paneId, generation: generation, url: url, title: title)
      },
      onConsoleCounts: { [weak self] warnings, errors in
        await self?.reportConsoleCounts(
          paneId: pane.paneId, warnings: warnings, errors: errors)
      })
    sessions[pane.paneId] = session
    session.followProjectPage(isProjectPage: pane.projectPath != nil, address: pane.url)
    session.loadIfNeeded(pane.url)
    return session
  }

  func resynchronize() {
    for session in sessions.values { session.reportCurrentNavigation() }
  }

  func execute(_ command: WebCommandParams) async throws -> WebHostOutput {
    guard
      let pane = client?.panes.first(where: {
        $0.paneId == command.paneId && $0.mode == .web
      })
    else {
      throw ClientFailure.webHost(.internal_error, "The web pane is unavailable.")
    }
    if WebCommandAccess.isPersons(command) { client?.select(command.paneId) }
    end(WebSessionLifecycle.ended(sessions: kinds(of: [pane.paneId]), panes: [pane]))
    return try await synchronize(pane).execute(command)
  }

  private func reportNavigation(
    paneId: String, generation: UInt64, url: String, title: String
  ) async {
    guard let client else { return }
    do {
      try await client.reportWebNavigation(
        paneId: paneId, navigationGeneration: String(generation), url: url, title: title,
        idempotencyKey: UUID().uuidString)
    } catch {
      return
    }
  }

  private func reportConsoleCounts(paneId: String, warnings: UInt32, errors: UInt32) async {
    guard let client else { return }
    do {
      try await client.reportWebConsoleCounts(
        paneId: paneId, warnings: warnings, errors: errors,
        idempotencyKey: UUID().uuidString)
    } catch {
      return
    }
  }
}

@MainActor @Observable final class MacWebSession: NSObject {
  let paneId: String
  let incognito: Bool
  @ObservationIgnored
  let webView: WKWebView
  @ObservationIgnored
  private let onNavigated: (UInt64, String, String) async -> Void
  // Not observed: no view draws it, and `loadIfNeeded` writes it from `updateNSView`.
  @ObservationIgnored
  var requestedURL: URL?
  /// The address of the page that is shown: `webView.url` is already the next one while it loads.
  @ObservationIgnored
  var committedURL: String?
  /// Whether the pane shows a project file as a page, and the address the engine holds for it
  /// (nil until the engine has served it): the only origin the pane may go to. A project page
  /// with no address yet loads nothing (contract 11, section 5b).
  @ObservationIgnored
  var isProjectPage = false
  @ObservationIgnored
  var projectPageAddress: String?
  var navigationGeneration: UInt64 = 0
  private(set) var viewport: WebViewport?
  private(set) var canGoBack = false
  private(set) var canGoForward = false
  private(set) var zoomPercent: UInt32 = 100
  var loadFailure: WebLoadFailure?
  var notice: String?
  @ObservationIgnored private var observations: [NSKeyValueObservation] = []
  @ObservationIgnored private var lastReported: WebNavigationReport?
  @ObservationIgnored private var navigationThrottle = WebNavigationThrottle()
  @ObservationIgnored private var navigationReportTask: Task<Void, Never>?
  @ObservationIgnored var openPanel: NSOpenPanel?
  @ObservationIgnored private var stopped = false
  @ObservationIgnored let structuredActions: WebStructuredActions
  @ObservationIgnored let pageObservation: WebPageObservation
  @ObservationIgnored private var inputMonitor: Any?
  @ObservationIgnored private var menuObserver: (any NSObjectProtocol)?
  @ObservationIgnored private var visibility = WebPageVisibility<ObjectIdentifier>()
  /// Whether any window currently draws the page where the person sees it.
  var onScreen: Bool { visibility.isOnScreen }
  let elementPicker: WebElementPicker
  @ObservationIgnored let reader: WebPageReader
  private var control = WebControlHandoff()
  @ObservationIgnored private let turns = WebPaneTurns()
  @ObservationIgnored private let agentHasDriven: () -> Bool

  init(
    paneId: String, incognito: Bool, navigationGeneration: UInt32,
    viewport: WebViewport?, agentHasDriven: @escaping () -> Bool,
    onNavigated: @escaping (UInt64, String, String) async -> Void,
    onConsoleCounts: @escaping (UInt32, UInt32) async -> Void
  ) {
    self.paneId = paneId
    self.incognito = incognito
    self.navigationGeneration = UInt64(navigationGeneration)
    self.viewport = viewport
    self.agentHasDriven = agentHasDriven
    self.onNavigated = onNavigated
    let configuration = WKWebViewConfiguration()
    configuration.websiteDataStore = incognito ? .nonPersistent() : .default()
    configuration.applicationNameForUserAgent = SafariIdentity.applicationName
    let observation = WebPageObservation(onCountsChanged: onConsoleCounts)
    let size = WebSessionLifecycle.unmountedSize(for: viewport)
    let view = WKWebView(
      frame: CGRect(x: 0, y: 0, width: size.width, height: size.height),
      configuration: configuration)
    webView = view
    structuredActions = WebStructuredActions(webView: view)
    pageObservation = observation
    elementPicker = WebElementPicker(webView: view)
    reader = WebPageReader(webView: view)
    super.init()
    inputMonitor = NSEvent.addLocalMonitorForEvents(matching: WebPagePersonInput.watched) {
      [weak self, weak view] event in
      self?.observeHumanInput(event, in: view)
      return event
    }
    menuObserver = NotificationCenter.default.addObserver(
      forName: NSMenu.didSendActionNotification, object: nil, queue: .main
    ) { [weak self] notification in
      let action = (notification.userInfo?["MenuItem"] as? NSMenuItem)?.action
      MainActor.assumeIsolated { self?.observeMenu(action) }
    }
    pageObservation.bind(view)
    webView.navigationDelegate = self
    webView.uiDelegate = self
    webView.allowsMagnification = true
    webView.isInspectable = true
    observeWebView()
  }

  var humanHasControl: Bool { control.humanHasControl }

  var agentCommandRunning: Bool { control.agentCommandRunning }

  func noteHumanInput() {
    if agentHasDriven() { control.noteAgentDriving() }
    control.noteHumanInput()
    if control.humanHasControl { turns.personTookOver() }
  }

  func handBack() { control.handBack() }

  func setSurfaceVisible(_ isVisible: Bool, id: ObjectIdentifier) {
    guard visibility.setVisible(isVisible, for: id) else { return }
    // A file panel goes with the page that asked for it, after the view update that says so.
    if let openPanel { Task { openPanel.cancel(nil) } }
    WebPagePersonInput.releaseKeyboard(of: webView)
  }

  func consoleEntries() -> [WebConsoleEntry] { pageObservation.consoleEntries() }

  func networkEntries() -> [WebNetworkEntry] { pageObservation.networkEntries() }

  func setZoomPercent(_ percent: UInt32) {
    let bounded = min(200, max(50, percent))
    webView.pageZoom = Double(bounded) / 100
    zoomPercent = bounded
    if let viewport {
      self.viewport = WebViewport(
        width: viewport.width, height: viewport.height, preset: viewport.preset,
        zoomPercent: bounded)
    }
  }

  func dismissLoadFailure() { loadFailure = nil }

  func dismissNotice() { notice = nil }

  /// The person's Reload over a page that did not open or that stopped.
  func reloadFailed() {
    noteHumanInput()
    reload(ignoringCache: false)
  }

  /// Opens `request`: what the pane said about the page before goes with it.
  func open(_ request: URLRequest) {
    loadFailure = nil
    notice = nil
    requestedURL = request.url
    webView.load(request)
  }

  private func open(_ url: URL, cachePolicy: URLRequest.CachePolicy = .useProtocolCachePolicy) {
    open(URLRequest(url: url, cachePolicy: cachePolicy))
  }

  /// Loads the page again. One that failed is not what the web view holds, so it is asked for by
  /// its address.
  private func reload(ignoringCache: Bool) {
    let failed = loadFailure?.url ?? (webView.url == nil ? requestedURL?.absoluteString : nil)
    if let failed, allowsNavigation(to: failed, isMainFrame: true), let url = allowedURL(failed) {
      open(
        url, cachePolicy: ignoringCache ? .reloadIgnoringLocalCacheData : .useProtocolCachePolicy)
    } else if ignoringCache {
      webView.reloadFromOrigin()
    } else {
      webView.reload()
    }
  }

  func find(_ query: String, backwards: Bool) async -> Bool {
    let bounded = String(query.prefix(4_096))
    guard !bounded.isEmpty else { return false }
    let configuration = WKFindConfiguration()
    configuration.backwards = backwards
    configuration.wraps = true
    return await withCheckedContinuation { continuation in
      webView.find(bounded, configuration: configuration) { result in
        continuation.resume(returning: result.matchFound)
      }
    }
  }

  func humanScreenshot(fullPage: Bool) async throws -> Data {
    let stillOpen = { [weak self] in
      try Task.checkCancellation()
      guard let self, !self.stopped else { throw CancellationError() }
    }
    try stillOpen()
    let bytes: Data
    if fullPage {
      let deadline = WebPageReader.deadline(forTimeoutMs: UInt32(ProtocolLimits.webWaitTimeoutMs))
      bytes = try await turns.run(if: true, agent: false, deadline: deadline) {
        try await WebScreenshotCapture.captureFullPage(
          reader: self.reader, deadline: deadline, between: stillOpen
        ).attachment.bytes
      }
    } else {
      bytes = try await WebScreenshotCapture.capture(webView: webView).bytes
    }
    try stillOpen()
    return bytes
  }

  func loadIfNeeded(_ rawURL: String?) {
    guard webView.url == nil, requestedURL == nil, let rawURL,
      allowsNavigation(to: rawURL, isMainFrame: true), let url = allowedURL(rawURL)
    else { return }
    // The first page of the session: there is nothing to clear, and a view update calls this.
    requestedURL = url
    webView.load(URLRequest(url: url))
  }

  /// Records whether the pane shows a project file as a page and its address (nil while the
  /// engine has none). When the engine served the page again at another port and token, the
  /// session still shows the old one, and it goes to the new one: the only navigation of such a
  /// pane that no page, link or command asked for.
  func followProjectPage(isProjectPage: Bool, address: String?) {
    self.isProjectPage = isProjectPage
    projectPageAddress = address
    guard isProjectPage, let address, let url = allowedURL(address),
      let showing = (requestedURL ?? webView.url)?.absoluteString,
      !ProjectPageOrigin.sameOrigin(page: showing, target: address)
    else { return }
    open(url)
  }

  func advanceMinimumGeneration(_ generation: UInt32) {
    navigationGeneration = max(navigationGeneration, UInt64(generation))
  }

  func execute(_ command: WebCommandParams) async throws -> WebHostOutput {
    guard command.paneId == paneId else {
      throw ClientFailure.webHost(.internal_error, "The web pane identity changed.")
    }
    guard let access = accessMode(command.args),
      access == "human" || (incognito && access == "incognito")
        || (!incognito && ["probe", "granted"].contains(access))
    else {
      throw ClientFailure.webHost(.internal_error, "The web command access is invalid.")
    }
    let agentCommand = WebCommandAccess.isAgents(command)
    if agentCommand && !control.beginAgentCommand() {
      throw ClientFailure.webHost(
        .human_took_over, "A person has control of this web pane. Wait for hand-back.")
    }
    defer {
      if agentCommand { control.finishAgentCommand() }
    }
    // The site first: the cookies of another one are not what the person is asked about.
    let expectedSite = WebCommandAccess.site(command)
    let deadline = ContinuousClock.now + .milliseconds(Int64(command.timeoutMs))
    try await waitForExpectedSite(expectedSite, agentCommand: agentCommand, deadline: deadline)
    if access == "probe", await cookiesPresent(for: targetHost(command.args)) {
      try requireControl(agentCommand: agentCommand)
      return WebHostOutput(result: WebCommandResult(paneId: paneId, cookiesPresent: true))
    }
    try requireControl(agentCommand: agentCommand)
    var output = try await turns.run(
      if: WebPaneTurns.needsTurn(command), agent: agentCommand, deadline: deadline
    ) {
      try await self.perform(
        command, agentCommand: agentCommand, expectedSite: expectedSite, deadline: deadline)
    }
    if access == "probe" { output.result.cookiesPresent = false }
    return output
  }

  private func perform(
    _ command: WebCommandParams, agentCommand: Bool, expectedSite: String?,
    deadline: ContinuousClock.Instant
  ) async throws -> WebHostOutput {
    try requireMayContinue(expectedSite, agentCommand: agentCommand)
    if !WebNavigationPolicy.allowsCommandDuringFailure(command.command) { try requireOpened() }
    switch command.command {
    case .navigate:
      try navigate(command.args)
      return output(.object(["accepted": .bool(true)]))
    case .resize:
      let resized = try resize(command.args)
      return output(viewportValue(resized))
    case .snapshot:
      var value = try await structuredActions.snapshot(generation: navigationGeneration)
      try requireExpectedSite(expectedSite)
      guard boolean(command.args, "screenshot") == true else { return output(value) }
      let attachment = try await WebScreenshotCapture.capture(webView: webView)
      try requireExpectedSite(expectedSite)
      value = setting(value, "screenshot", to: try encoded(attachment.reference))
      return output(value, attachments: [attachment])
    case .screenshot:
      guard boolean(command.args, "fullPage") == true else {
        let attachment = try await WebScreenshotCapture.capture(webView: webView)
        try requireExpectedSite(expectedSite)
        return output(
          .object(["image": try encoded(attachment.reference)]), attachments: [attachment])
      }
      let remaining = WebCommandAccess.remainingMilliseconds(until: deadline)
      let full = try await WebScreenshotCapture.captureFullPage(
        reader: reader, deadline: WebPageReader.deadline(forTimeoutMs: remaining),
        between: { try self.requireMayContinue(expectedSite, agentCommand: agentCommand) })
      try requireExpectedSite(expectedSite)
      return output(
        .object([
          "image": try encoded(full.attachment.reference), "endOfPage": .bool(full.endOfPage),
        ]), attachments: [full.attachment])
    case .read:
      return try await read(
        command, agentCommand: agentCommand, expectedSite: expectedSite, deadline: deadline)
    case .click, .type, .press, .hover, .select, .scroll:
      try await structuredActions.perform(
        command.command, args: command.args, generation: navigationGeneration)
      return output(.object(["completed": .bool(true)]))
    case .evaluate:
      let value = try await structuredActions.evaluate(command.args)
      try requireExpectedSite(expectedSite)
      return output(.object(["value": .string(value)]))
    case .wait:
      let remaining = WebCommandAccess.remainingMilliseconds(until: deadline)
      let matched = try await pageObservation.wait(
        args: command.args, timeoutMs: remaining,
        between: { try self.requireMayContinue(expectedSite, agentCommand: agentCommand) })
      try requireMayContinue(expectedSite, agentCommand: agentCommand)
      return output(.object(["matched": .bool(matched)]))
    case .console:
      return output(try pageObservation.consolePage(since: value(command.args, "since")))
    case .network:
      return output(try pageObservation.networkPage(since: value(command.args, "since")))
    default:
      throw ClientFailure.webHost(.internal_error, "The web command is not implemented.")
    }
  }

  private func requireOpened() throws {
    if loadFailure != nil {
      throw ClientFailure.webHost(
        .internal_error, "The page did not open; navigate or reload before using it.")
    }
  }

  /// The address on its way, from the request on and through its redirects.
  private var loadingURL: String? { webView.isLoading ? webView.url?.absoluteString : nil }

  /// Waits for `expectedSite` to commit while the page is navigating to it, up to `deadline`.
  /// Any other mismatch is refused at once.
  private func waitForExpectedSite(
    _ expectedSite: String?, agentCommand: Bool, deadline: ContinuousClock.Instant
  ) async throws {
    while true {
      try requireControl(agentCommand: agentCommand)
      switch WebCommandAccess.siteCheck(
        page: committedURL, loading: loadingURL, site: expectedSite)
      {
      case .ready: return
      case .mismatch:
        try requireOpened()
        throw ClientFailure.webHost(.stale_reference, WebCommandAccess.siteChangedMessage)
      case .arriving:
        guard ContinuousClock.now < deadline else {
          throw ClientFailure.webHost(.internal_error, "The page did not finish loading in time.")
        }
        try await Task.sleep(for: .milliseconds(25))
      }
    }
  }

  /// A person's input or a site change ends an agent command at its next step.
  private func requireMayContinue(_ expectedSite: String?, agentCommand: Bool) throws {
    try requireControl(agentCommand: agentCommand)
    try requireExpectedSite(expectedSite)
  }

  private func requireExpectedSite(_ expectedSite: String?) throws {
    guard
      WebCommandAccess.siteCheck(page: committedURL, loading: loadingURL, site: expectedSite)
        == .ready
    else {
      throw ClientFailure.webHost(.stale_reference, WebCommandAccess.siteChangedMessage)
    }
  }

  /// A person's input in the pane ends an agent command at its next step.
  private func requireControl(agentCommand: Bool) throws {
    if !control.allowsCommandStep(agentCommand: agentCommand) {
      throw ClientFailure.webHost(
        .human_took_over, "A person has control of this web pane. Wait for hand-back.")
    }
  }

  private func read(
    _ command: WebCommandParams, agentCommand: Bool, expectedSite: String?,
    deadline: ContinuousClock.Instant
  ) async throws -> WebHostOutput {
    let screens =
      unsigned(command.args, "screens").map(Int.init) ?? ProtocolLimits.webReadScreensDefault
    let generation = navigationGeneration
    let title = webView.title ?? ""
    let url = webView.url?.absoluteString ?? ""
    let remaining = WebCommandAccess.remainingMilliseconds(until: deadline)
    let capture = try await reader.read(
      screens: screens, collectsContent: true,
      deadline: WebPageReader.deadline(forTimeoutMs: remaining),
      between: { try self.requireMayContinue(expectedSite, agentCommand: agentCommand) })
    try requireExpectedSite(expectedSite)
    let attachment = try WebScreenshotCapture.attachment(for: capture.image)
    let value = try WebReadAssembly.value(
      text: capture.text, links: capture.links, screens: capture.screens,
      endOfPage: capture.endOfPage, truncated: capture.truncated,
      generation: generation, title: title, url: url, image: attachment.reference)
    return output(value, attachments: [attachment])
  }

  private func output(
    _ value: JsonValue, attachments: [WebHostAttachment] = []
  ) -> WebHostOutput {
    WebHostOutput(result: WebCommandResult(paneId: paneId, value: value), attachments: attachments)
  }

  private func encoded<T: Encodable>(_ value: T) throws -> JsonValue {
    try JSONDecoder().decode(JsonValue.self, from: JSONEncoder().encode(value))
  }

  private func setting(_ value: JsonValue, _ key: String, to replacement: JsonValue) -> JsonValue {
    guard case .object(var fields) = value else { return value }
    fields[key] = replacement
    return .object(fields)
  }

  func stop() {
    stopped = true
    turns.cancelAll()
    navigationReportTask?.cancel()
    navigationReportTask = nil
    openPanel?.cancel(nil)
    for observation in observations { observation.invalidate() }
    observations.removeAll()
    if let inputMonitor { NSEvent.removeMonitor(inputMonitor) }
    inputMonitor = nil
    if let menuObserver { NotificationCenter.default.removeObserver(menuObserver) }
    menuObserver = nil
    elementPicker.navigationStarted()
    webView.stopLoading()
    webView.navigationDelegate = nil
    webView.uiDelegate = nil
    pageObservation.stop()
  }

  private func observeWebView() {
    observations = [
      webView.observe(\.canGoBack, options: [.initial, .new]) { [weak self] view, _ in
        MainActor.assumeIsolated { self?.canGoBack = view.canGoBack }
      },
      webView.observe(\.canGoForward, options: [.initial, .new]) { [weak self] view, _ in
        MainActor.assumeIsolated { self?.canGoForward = view.canGoForward }
      },
      webView.observe(\.url, options: [.new]) { [weak self] view, _ in
        MainActor.assumeIsolated {
          if !view.isLoading { self?.committedURL = view.url?.absoluteString }
          self?.reportNavigationIfChanged()
        }
      },
      webView.observe(\.title, options: [.new]) { [weak self] _, _ in
        MainActor.assumeIsolated { self?.reportNavigationIfChanged() }
      },
    ]
  }

  func reportCurrentNavigation() {
    navigationReportTask?.cancel()
    navigationReportTask = nil
    navigationThrottle.markSent(at: .now)
    sendCurrentNavigation()
  }

  private func sendCurrentNavigation() {
    guard let url = webView.url else { return }
    requestedURL = url
    guard let report = WebNavigationReport(url: url.absoluteString, title: webView.title ?? "")
    else { return }
    lastReported = report
    let generation = navigationGeneration
    Task { await onNavigated(generation, report.url, report.title) }
  }

  /// A page that changes its own address or title. While a page loads, `url` is only the address
  /// asked for: `didFinish` reports where it went.
  private func reportNavigationIfChanged() {
    guard hasPendingNavigationChange() else { return }
    switch navigationThrottle.recordChange(at: .now) {
    case .sendNow:
      sendCurrentNavigation()
    case .schedule(let delay):
      navigationReportTask?.cancel()
      navigationReportTask = Task { [weak self] in
        do { try await Task.sleep(for: delay) } catch { return }
        guard let self, self.navigationThrottle.flush(at: .now) else { return }
        self.navigationReportTask = nil
        if self.hasPendingNavigationChange() { self.sendCurrentNavigation() }
      }
    case .alreadyScheduled:
      break
    }
  }

  private func hasPendingNavigationChange() -> Bool {
    guard !webView.isLoading, let url = webView.url?.absoluteString,
      WebNavigationPolicy.allowedWebURL(url) != nil,
      let report = WebNavigationReport(url: url, title: webView.title ?? "")
    else { return false }
    return report != lastReported
  }

  /// Whether a project page may load `target`; true for any other pane, whose scheme policy is
  /// `allowedURL`.
  private func allowsNavigation(to target: String, isMainFrame: Bool) -> Bool {
    ProjectPageNavigation.allows(
      isProjectPage: isProjectPage, pageAddress: projectPageAddress, target: target,
      isMainFrame: isMainFrame, hasTargetFrame: true)
  }

  private func navigate(_ args: JsonValue) throws {
    if isProjectPage, let rawURL = value(args, "url") {
      guard allowsNavigation(to: rawURL, isMainFrame: true),
        let url = allowedURL(rawURL),
        allowsNavigation(to: url.absoluteString, isMainFrame: true)
      else {
        throw ClientFailure.webHost(
          .navigation_refused, "A page of a project file stays on its own address.")
      }
      open(url)
      return
    }
    if let rawURL = value(args, "url"), let url = allowedURL(rawURL) {
      open(url)
      return
    }
    guard let rawAction = value(args, "action"),
      let action = WebNavigationAction(rawValue: rawAction)
    else {
      throw ClientFailure.webHost(.navigation_refused, "The navigation target is invalid.")
    }
    switch action {
    case .back where webView.canGoBack:
      loadFailure = nil
      notice = nil
      webView.goBack()
    case .forward where webView.canGoForward:
      loadFailure = nil
      notice = nil
      webView.goForward()
    case .reload: reload(ignoringCache: false)
    case .reload_ignoring_cache: reload(ignoringCache: true)
    default:
      throw ClientFailure.webHost(.navigation_refused, "The navigation action is unavailable.")
    }
  }

  private func resize(_ args: JsonValue) throws -> WebViewport {
    let preset = value(args, "preset").flatMap(WebViewportPreset.init(rawValue:)) ?? .responsive
    var size = try viewportSize(args, preset: preset)
    if boolean(args, "rotate") == true { size = (size.1, size.0) }
    let resized = WebViewport(
      width: size.0, height: size.1, preset: preset, zoomPercent: viewport?.zoomPercent ?? 100)
    viewport = resized
    if webView.superview == nil {
      let unmounted = WebSessionLifecycle.unmountedSize(for: resized)
      webView.frame.size = CGSize(width: unmounted.width, height: unmounted.height)
    }
    return resized
  }

  private func viewportSize(_ args: JsonValue, preset: WebViewportPreset) throws -> (UInt32, UInt32)
  {
    let size: (UInt32, UInt32) =
      switch preset {
      case .iphone_se: (375, 667)
      case .iphone15_pro: (393, 852)
      case .ipad: (768, 1_024)
      case .responsive:
        try (
          unsigned(args, "width").requiredViewportValue(),
          unsigned(args, "height").requiredViewportValue()
        )
      }
    guard size.0 <= UInt32(ProtocolLimits.webExtentMax),
      size.1 <= UInt32(ProtocolLimits.webExtentMax)
    else {
      throw ClientFailure.webHost(.internal_error, "The web viewport is invalid.")
    }
    return size
  }

  private func viewportValue(_ viewport: WebViewport) -> JsonValue {
    .object([
      "viewport": .object([
        "width": .integer(Int64(viewport.width)),
        "height": .integer(Int64(viewport.height)),
        "preset": .string(viewport.preset.rawValue),
        "zoomPercent": .integer(Int64(viewport.zoomPercent)),
      ])
    ])
  }

  private func cookiesPresent(for host: String?) async -> Bool {
    guard let host else { return false }
    let cookies = await webView.configuration.websiteDataStore.httpCookieStore.allCookies()
    return cookies.contains { cookie in
      let domain = cookie.domain.lowercased().trimmingCharacters(
        in: CharacterSet(charactersIn: "."))
      let target = host.lowercased()
      return target == domain || target.hasSuffix(".\(domain)")
    }
  }

  private func targetHost(_ args: JsonValue) -> String? {
    if let rawURL = value(args, "url") { return allowedURL(rawURL)?.host }
    return webView.url?.host ?? requestedURL?.host
  }

  private func accessMode(_ args: JsonValue) -> String? {
    guard case .object(let values) = args,
      case .object(let access)? = values["_soyehtAccess"],
      case .string(let mode)? = access["session"]
    else { return nil }
    return mode
  }

  private func value(_ args: JsonValue, _ key: String) -> String? {
    guard case .object(let values) = args, case .string(let value)? = values[key] else {
      return nil
    }
    return value
  }

  private func unsigned(_ args: JsonValue, _ key: String) -> UInt32? {
    guard case .object(let values) = args, case .integer(let value)? = values[key] else {
      return nil
    }
    return UInt32(exactly: value)
  }

  private func boolean(_ args: JsonValue, _ key: String) -> Bool? {
    guard case .object(let values) = args, case .bool(let value)? = values[key] else {
      return nil
    }
    return value
  }

  private func allowedURL(_ raw: String) -> URL? {
    WebNavigationPolicy.allowedWebURL(raw)
  }

  private func observeHumanInput(_ event: NSEvent, in view: WKWebView?) {
    guard let view, WebPagePersonInput.takes(event, page: view, onScreen: onScreen) else { return }
    noteHumanInput()
  }

  private func observeMenu(_ action: Selector?) {
    guard
      WebPagePersonInput.takes(menuAction: action, page: webView, keyWindow: NSApp.keyWindow)
    else { return }
    noteHumanInput()
  }
}

extension UInt32? {
  fileprivate func requiredViewportValue() throws -> UInt32 {
    guard let self, self > 0 else {
      throw ClientFailure.webHost(.internal_error, "The web viewport is invalid.")
    }
    return self
  }
}
