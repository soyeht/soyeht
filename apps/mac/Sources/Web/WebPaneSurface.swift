import AppKit
import SoyehtClient
import SoyehtProtocol
import SwiftUI
import UniformTypeIdentifiers
import WebKit

struct WebPaneSurface: View {
  @Bindable var client: EngineClient
  let host: MacWebHost
  let pane: Pane
  let isVisible: Bool
  @State private var address: String
  /// The person changed the line and has not sent it: the page's own moves leave it alone.
  @State private var addressEdited = false

  init(client: EngineClient, host: MacWebHost, pane: Pane, isVisible: Bool) {
    self.client = client
    self.host = host
    self.pane = pane
    self.isVisible = isVisible
    _address = State(initialValue: pane.url ?? "")
  }

  var body: some View {
    // The host makes the session when the panes change; until then there is nothing to show.
    // A pane that is on screen without one asks for it here, outside the body.
    Group {
      if !client.drawsWebPanes {
        Text(ClientPolicy.machineNoWebPane)
          .font(MacTheme.ui(MacTheme.TypeScale.caption))
          .foregroundStyle(MacTheme.secondary)
          .multilineTextAlignment(.center)
          .padding(MacTheme.Space.x16)
          .frame(maxWidth: .infinity, maxHeight: .infinity)
      } else if let session = host.session(for: pane) {
        content(session)
      } else {
        Color.clear
      }
    }
    .task(id: WebPaneKey(pane, needsSession: true)) {
      host.ensureSession(for: pane, of: client)
    }
  }

  private func content(_ session: MacWebSession) -> some View {
    VStack(spacing: MacTheme.Space.x8) {
      WebNavigationBar(
        client: client, address: $address, addressEdited: $addressEdited, pane: pane,
        session: session, isVisible: isVisible, navigate: navigate, resize: resize,
        togglePicker: session.elementPicker.toggle, reportProblem: { client.problem = $0 })
      ZStack(alignment: .bottom) {
        viewportBody(session, viewport: session.viewport ?? pane.viewport)
        if let failure = session.loadFailure {
          WebLoadFailureView(
            failure: failure,
            canDismiss: session.webView.url != nil
              && session.webView.url?.absoluteString != failure.url,
            reload: session.reloadFailed, dismiss: session.dismissLoadFailure)
        }
        if let notice = session.notice {
          WebNoticeBanner(message: notice, dismiss: session.dismissNotice)
        }
        WebPickTray(
          client: client, pane: pane, picker: session.elementPicker,
          attach: attachSelection)
      }
      .overlay(alignment: .topTrailing) {
        WebControlBadgeView(
          session: session, view: client.webPanes[pane.paneId], url: pane.url)
      }
      WebStatusBar(
        pane: pane, viewport: session.viewport ?? pane.viewport,
        view: client.webPanes[pane.paneId], session: session,
        servers: client.localServers)
    }
    .onChange(of: pane.url) { _, value in if !addressEdited { address = value ?? "" } }
    .onChange(of: session.loadFailure) { _, failure in
      if failure != nil, !addressEdited { address = pane.url ?? "" }
    }
    .onChange(of: session.notice) { _, notice in
      if notice != nil, !addressEdited { address = pane.url ?? "" }
    }
    .onDisappear { session.elementPicker.navigationStarted() }
  }

  @ViewBuilder private func viewportBody(_ session: MacWebSession, viewport: WebViewport?)
    -> some View
  {
    let pageVisible = isVisible && session.loadFailure == nil
    if let viewport, viewport.preset != .responsive {
      ScrollView([.horizontal, .vertical]) {
        HostedWebView(session: session, url: pane.url, isVisible: pageVisible)
          .frame(width: CGFloat(viewport.width), height: CGFloat(viewport.height))
      }
      .background(MacTheme.face)
      .clipShape(RoundedRectangle(cornerRadius: MacTheme.Radius.control, style: .continuous))
    } else {
      HostedWebView(session: session, url: pane.url, isVisible: pageVisible)
        .clipShape(RoundedRectangle(cornerRadius: MacTheme.Radius.control, style: .continuous))
    }
  }

  private func navigate(url: String?, action: WebNavigationAction?) {
    addressEdited = false
    host.session(for: pane)?.noteHumanInput()
    Task {
      do {
        _ = try await client.navigateWeb(paneId: pane.paneId, url: url, action: action)
      } catch {
        if !addressEdited { address = pane.url ?? "" }
        client.problem = error.localizedDescription
      }
    }
  }

  private func resize(_ preset: WebViewportPreset, rotate: Bool) {
    host.session(for: pane)?.noteHumanInput()
    Task {
      do {
        let bounds = host.session(for: pane)?.webView.bounds ?? .zero
        let width = preset == .responsive ? UInt32(max(1, bounds.width.rounded())) : nil
        let height = preset == .responsive ? UInt32(max(1, bounds.height.rounded())) : nil
        _ = try await client.resizeWeb(
          paneId: pane.paneId, preset: preset == .responsive ? nil : preset, width: width,
          height: height, rotate: rotate)
      } catch { client.problem = error.localizedDescription }
    }
  }

  private func attachSelection(to agentPaneId: String) {
    guard let picker = host.session(for: pane)?.elementPicker,
      let selection = picker.selection
    else { return }
    do {
      try client.attachWebElements(
        from: pane.paneId, package: selection.package, images: selection.images,
        to: agentPaneId)
      picker.finishSelection()
    } catch {
      client.problem = error.localizedDescription
    }
  }
}

private struct WebControlBadgeView: View {
  let session: MacWebSession
  let view: WebPaneView?
  let url: String?

  var body: some View {
    switch badge {
    case .yourTurn:
      Button(action: session.handBack) {
        Label("Your turn · Hand control back", systemImage: "hand.raised.fill")
          .font(MacTheme.ui(MacTheme.TypeScale.small, weight: .bold))
          .foregroundStyle(MacTheme.ink)
          .padding(.horizontal, MacTheme.Space.x10)
          .frame(height: 28)
          .paneCard(radius: MacTheme.Radius.pill)
      }
      .buttonStyle(.plain)
      .padding(MacTheme.Space.x12)
    case .agentDriving(let words):
      Label(words, systemImage: "cursorarrow.motionlines")
        .font(MacTheme.ui(MacTheme.TypeScale.small, weight: .bold))
        .foregroundStyle(MacTheme.accent)
        .padding(.horizontal, MacTheme.Space.x10)
        .frame(height: 28)
        .paneCard(radius: MacTheme.Radius.pill)
        .padding(MacTheme.Space.x12)
    case .nothing:
      EmptyView()
    }
  }

  private var badge: WebControlBadge {
    WebControlBadge(
      personHasControl: session.humanHasControl,
      agentActive: session.agentCommandRunning || view?.agentDriving == true,
      domain: view?.drivingDomain, address: url)
  }
}

private struct WebNavigationBar: View {
  let client: EngineClient
  @Binding var address: String
  @Binding var addressEdited: Bool
  let pane: Pane
  let session: MacWebSession
  let isVisible: Bool
  let navigate: (String?, WebNavigationAction?) -> Void
  let resize: (WebViewportPreset, Bool) -> Void
  let togglePicker: () -> Void
  let reportProblem: (String) -> Void
  @State private var findPresented = false
  @State private var inspectorPresented = false
  @State private var findText = ""
  @State private var findMatched: Bool?
  @State private var addressRowWidth: CGFloat = 0
  @State private var addressWidth: CGFloat = 0
  @State private var serverLabelWidth: CGFloat = 0
  @State private var screenshotTask = LatestTask()
  @FocusState private var addressFocused: Bool

  var body: some View {
    HStack(spacing: MacTheme.Space.x8) {
      navigationButton("chevron.left", "Back", enabled: session.canGoBack) {
        navigate(nil, .back)
      }
      navigationButton("chevron.right", "Forward", enabled: session.canGoForward) {
        navigate(nil, .forward)
      }
      navigationButton("arrow.clockwise", "Reload") {
        navigate(nil, NSEvent.modifierFlags.contains(.shift) ? .reload_ignoring_cache : .reload)
      }
      addressField
      viewportMenu
      zoomMenu
      findButton
      pickButton
      inspectorButton
      screenshotMenu
      navigationButton("arrow.up.right.square", "Open in system browser") { openExternally() }
    }
    .padding(.horizontal, MacTheme.Space.x10)
    .frame(height: PaneLayoutContentMetrics.webNavigationHeight)
    .paneCard(radius: MacTheme.Radius.pill)
    .onChange(of: isVisible) { _, visible in
      if !visible { screenshotTask.cancel() }
    }
    .onDisappear { screenshotTask.cancel() }
  }

  private var zoomMenu: some View {
    Menu {
      Button("Zoom out") { setZoom(session.zoomPercent.saturatingSubtract(10)) }
      Button("Actual size") { setZoom(100) }
      Button("Zoom in") { setZoom(min(200, session.zoomPercent + 10)) }
    } label: {
      Text("\(session.zoomPercent)%")
        .font(MacTheme.mono(MacTheme.TypeScale.micro))
        .foregroundStyle(MacTheme.ink)
    }
    .menuStyle(.borderlessButton).menuIndicator(.hidden).fixedSize().help("Zoom")
  }

  private var findButton: some View {
    navigationButton("magnifyingglass", "Find in page") { findPresented.toggle() }
      .popover(isPresented: $findPresented) {
        VStack(alignment: .leading, spacing: MacTheme.Space.x8) {
          Text("Find in page")
            .font(MacTheme.ui(MacTheme.TypeScale.caption, weight: .bold))
          TextField("Text", text: $findText)
            .font(MacTheme.ui(MacTheme.TypeScale.caption))
            .textFieldStyle(.plain).padding(.horizontal, MacTheme.Space.x8)
            .frame(width: 220, height: 26).paneWell(radius: MacTheme.Radius.compact)
            .onSubmit { find(backwards: false) }
            .keepsHostPathsOut(of: $findText, for: client)
          HStack {
            Button("Previous") { find(backwards: true) }
            Button("Next") { find(backwards: false) }
            Spacer()
            if let findMatched {
              Text(findMatched ? "Match found" : "No match")
                .font(MacTheme.ui(MacTheme.TypeScale.micro))
                .foregroundStyle(findMatched ? MacTheme.success : MacTheme.muted)
            }
          }.buttonStyle(.plain)
        }.padding(MacTheme.Space.x12)
      }
  }

  private var inspectorButton: some View {
    navigationButton("wrench.and.screwdriver", "Web Inspector") {
      session.webView.isInspectable = true
      inspectorPresented.toggle()
    }
    .popover(isPresented: $inspectorPresented) {
      VStack(alignment: .leading, spacing: MacTheme.Space.x8) {
        Text("Web Inspector")
          .font(MacTheme.ui(MacTheme.TypeScale.caption, weight: .bold))
        Text("This pane is inspectable. Choose it from Safari’s Develop menu.")
          .font(MacTheme.ui(MacTheme.TypeScale.small)).foregroundStyle(MacTheme.secondary)
          .frame(width: 240, alignment: .leading)
        Button("Open Safari") { openSafari() }
          .font(MacTheme.ui(MacTheme.TypeScale.small, weight: .semibold))
          .buttonStyle(.plain).foregroundStyle(MacTheme.accent)
      }.padding(MacTheme.Space.x12)
    }
  }

  private var screenshotMenu: some View {
    Menu {
      Button("Copy viewport") { screenshot(fullPage: false, destination: .clipboard) }
      Button("Copy full page") { screenshot(fullPage: true, destination: .clipboard) }
      Divider()
      Button("Save viewport…") { screenshot(fullPage: false, destination: .file) }
      Button("Save full page…") { screenshot(fullPage: true, destination: .file) }
    } label: {
      Image(systemName: "camera").frame(width: 12, height: 12).foregroundStyle(MacTheme.ink)
    }
    .menuStyle(.borderlessButton).menuIndicator(.hidden).fixedSize()
    .help("Screenshot").accessibilityLabel("Screenshot")
  }

  private func find(backwards: Bool) {
    session.noteHumanInput()
    Task { findMatched = await session.find(findText, backwards: backwards) }
  }

  private func screenshot(fullPage: Bool, destination: ScreenshotDestination) {
    session.noteHumanInput()
    screenshotTask.run(
      { try await session.humanScreenshot(fullPage: fullPage) },
      then: { data in
        switch destination {
        case .clipboard:
          NSPasteboard.general.clearContents()
          guard NSPasteboard.general.setData(data, forType: .png) else {
            throw CocoaError(.fileWriteUnknown)
          }
        case .file:
          try saveScreenshot(data)
        }
      },
      onFailure: { reportProblem($0.localizedDescription) })
  }

  private func saveScreenshot(_ data: Data) throws {
    let panel = NSSavePanel()
    panel.allowedContentTypes = [.png]
    panel.nameFieldStringValue = "screenshot.png"
    guard panel.runModalLettingQuit() == .OK, let url = panel.url else { return }
    try data.write(to: url, options: .atomic)
  }

  private func openSafari() {
    guard let url = NSWorkspace.shared.urlForApplication(withBundleIdentifier: "com.apple.Safari")
    else {
      reportProblem("Safari is unavailable.")
      return
    }
    Task {
      do {
        _ = try await NSWorkspace.shared.openApplication(at: url, configuration: .init())
      } catch {
        reportProblem(error.localizedDescription)
      }
    }
  }

  private var pickButton: some View {
    Button {
      session.noteHumanInput()
      togglePicker()
    } label: {
      HStack(spacing: MacTheme.Space.x6) {
        Image(systemName: "cursorarrow.click.2").frame(width: 11, height: 11)
        Text("Pick element").font(MacTheme.ui(MacTheme.TypeScale.micro))
      }
      .foregroundStyle(session.elementPicker.isActive ? MacTheme.accent : MacTheme.ink)
      .padding(.horizontal, MacTheme.Space.x8).frame(height: 20)
      .background(
        session.elementPicker.isActive ? MacTheme.well : MacTheme.face,
        in: Capsule())
    }
    .buttonStyle(.plain).help("Pick an element for an agent request")
  }

  private var viewportMenu: some View {
    Menu {
      viewportButton("Responsive", .responsive)
      viewportButton("iPhone SE", .iphone_se)
      viewportButton("iPhone 15 Pro", .iphone15_pro)
      viewportButton("iPad", .ipad)
      Divider()
      Button("Rotate") { resize(session.viewport?.preset ?? .responsive, true) }
    } label: {
      Image(systemName: "rectangle.on.rectangle")
        .frame(width: 12, height: 12)
        .foregroundStyle(MacTheme.ink)
    }
    .menuStyle(.borderlessButton)
    .menuIndicator(.hidden)
    .fixedSize()
    .help("Viewport")
    .accessibilityLabel("Viewport")
  }

  private func viewportButton(_ label: String, _ preset: WebViewportPreset) -> some View {
    Button(label) { resize(preset, false) }
  }

  private var addressField: some View {
    HStack(spacing: MacTheme.Space.x6) {
      Image(systemName: secure ? "lock.fill" : "exclamationmark.triangle.fill")
        .foregroundStyle(secure ? MacTheme.muted : MacTheme.warning)
      HStack(spacing: MacTheme.Space.x6) {
        let editedAddress = Binding(
          get: { address },
          set: {
            if $0 != address { addressEdited = true }
            address = $0
          })
        TextField("Address", text: editedAddress)
          .textFieldStyle(.plain)
          .font(MacTheme.mono(MacTheme.TypeScale.small))
          .lineLimit(1).truncationMode(.tail)
          .focused($addressFocused)
          .simultaneousGesture(TapGesture().onEnded { session.noteHumanInput() })
          .onSubmit { navigate(address, nil) }
          .onChange(of: addressFocused) { _, focused in
            if !focused, addressEdited {
              addressEdited = false
              address = pane.url ?? ""
            }
          }
          .keepsHostPathsOut(of: editedAddress, for: client)
        if let label = serverLabel, showsServerLabel {
          serverLabelText(label).foregroundStyle(MacTheme.muted)
        }
      }
      .onGeometryChange(for: CGFloat.self, of: \.size.width) { addressRowWidth = $0 }
      .background {
        // Both texts at their whole widths, for `WebAddressFieldPlan`.
        ZStack {
          Text(address).font(MacTheme.mono(MacTheme.TypeScale.small)).fixedSize()
            .onGeometryChange(for: CGFloat.self, of: \.size.width) { addressWidth = $0 }
          serverLabelText(serverLabel ?? "")
            .onGeometryChange(for: CGFloat.self, of: \.size.width) { serverLabelWidth = $0 }
        }.hidden()
      }
    }
    .padding(.horizontal, MacTheme.Space.x10)
    .frame(height: 20)
    .paneWell(radius: MacTheme.Radius.pill)
  }

  private var showsServerLabel: Bool {
    WebAddressFieldPlan.showsServerLabel(
      fieldWidth: addressRowWidth, addressWidth: addressWidth, labelWidth: serverLabelWidth,
      spacing: MacTheme.Space.x6)
  }

  private func serverLabelText(_ label: String) -> some View {
    Text(label).font(MacTheme.ui(MacTheme.TypeScale.micro)).lineLimit(1).fixedSize()
  }

  private var secure: Bool { URL(string: pane.url ?? "")?.scheme == "https" }

  private var serverLabel: String? {
    guard let host = URL(string: pane.url ?? "")?.host,
      ["localhost", "127.0.0.1", "::1"].contains(host)
    else { return nil }
    return pane.title?.isEmpty == false ? pane.title : "Local server"
  }

  private func openExternally() {
    guard let raw = pane.url, let url = URL(string: raw), ["http", "https"].contains(url.scheme)
    else { return }
    NSWorkspace.shared.open(url)
  }

  private func navigationButton(
    _ icon: String, _ label: String, enabled: Bool = true, action: @escaping () -> Void
  ) -> some View {
    Button {
      session.noteHumanInput()
      action()
    } label: {
      Image(systemName: icon)
        .frame(width: 12, height: 12)
        .foregroundStyle(enabled ? MacTheme.ink : MacTheme.muted)
    }
    .buttonStyle(.plain)
    .disabled(!enabled)
    .help(label)
    .accessibilityLabel(label)
  }

  private func setZoom(_ percent: UInt32) {
    session.noteHumanInput()
    session.setZoomPercent(percent)
  }
}

private enum ScreenshotDestination { case clipboard, file }

extension UInt32 {
  fileprivate func saturatingSubtract(_ value: UInt32) -> UInt32 { self > value ? self - value : 0 }
}

private struct WebPickTray: View {
  @Bindable var client: EngineClient
  let pane: Pane
  let picker: WebElementPicker
  let attach: (String) -> Void

  private var agents: [Pane] {
    client.panes(in: pane.workspaceId).filter { $0.mode == .agent }
  }

  private var preferred: Pane? {
    client.preferredAgentPane(in: pane.workspaceId) ?? agents.first
  }

  var body: some View {
    if picker.isActive || picker.selection != nil {
      HStack(spacing: MacTheme.Space.x10) {
        Image(systemName: "cursorarrow.click.2").foregroundStyle(MacTheme.accent)
        Text(message).font(MacTheme.ui(MacTheme.TypeScale.small, weight: .semibold))
        Spacer()
        if picker.selection != nil, let preferred {
          Button {
            attach(preferred.paneId)
          } label: {
            Label("Attach to \(preferred.name)", systemImage: "paperclip")
              .font(MacTheme.ui(MacTheme.TypeScale.small, weight: .semibold))
          }.buttonStyle(.plain)
          Menu {
            ForEach(agents, id: \.paneId) { agent in
              Button(agent.name) { attach(agent.paneId) }
            }
          } label: {
            Image(systemName: "chevron.down")
          }.menuStyle(.borderlessButton).fixedSize()
        }
        Button("Clear") { picker.navigationStarted() }
          .font(MacTheme.ui(MacTheme.TypeScale.small)).buttonStyle(.plain)
      }
      .padding(.horizontal, MacTheme.Space.x12).frame(height: 34)
      .paneCard(radius: MacTheme.Radius.pill)
      .padding(MacTheme.Space.x12)
    }
  }

  private var message: String {
    if !agents.isEmpty, !picker.elements.isEmpty {
      return "\(picker.elements.count) selected · Shift-click to add"
    }
    if agents.isEmpty { return "Open an agent pane to attach this selection" }
    return "Click an element · Shift-click to select up to 20"
  }
}

private struct WebStatusBar: View {
  let pane: Pane
  let viewport: WebViewport?
  let view: WebPaneView?
  let session: MacWebSession
  let servers: [LocalServer]
  @State private var observationsPresented = false

  var body: some View {
    HStack(spacing: MacTheme.Space.x14) {
      if let server {
        Text("Local server · port \(identifier: server.port) · pid \(identifier: server.pid)")
          .font(MacTheme.mono(MacTheme.TypeScale.micro))
          .layoutPriority(-1)
      }
      if let viewport {
        Text("\(identifier: viewport.width) × \(identifier: viewport.height)")
          .font(MacTheme.mono(MacTheme.TypeScale.micro))
      }
      Spacer(minLength: 0)
      Button {
        observationsPresented.toggle()
      } label: {
        HStack(spacing: MacTheme.Space.x6) {
          Image(systemName: "terminal").foregroundStyle(MacTheme.warning)
          Text("console: \(view?.warnings ?? 0) warnings · \(view?.errors ?? 0) errors")
            .font(MacTheme.ui(MacTheme.TypeScale.micro))
        }
      }
      .buttonStyle(.plain)
      // In a narrow pane the server's name gives way first: the counts say that something is wrong.
      .layoutPriority(1)
      .help("Console and network activity")
      .popover(isPresented: $observationsPresented) {
        WebObservationPanel(session: session).overlayScrollersWithin()
      }
      Text(sessionLabel)
        .font(MacTheme.ui(MacTheme.TypeScale.micro))
    }
    .lineLimit(1)
    .foregroundStyle(MacTheme.muted)
    .padding(.horizontal, MacTheme.Space.x12)
    .frame(height: PaneLayoutContentMetrics.webStatusHeight)
    .background(MacTheme.canvas)
    .clipShape(RoundedRectangle(cornerRadius: MacTheme.Space.x8, style: .continuous))
  }

  private var server: LocalServer? {
    guard let url = URL(string: pane.url ?? ""), let port = url.port else { return nil }
    return servers.first { $0.port == port }
  }

  private var sessionLabel: String {
    switch pane.webSession {
    case .anonymous, nil: "session: signed out"
    case .permission_required: "session: permission required"
    case .granted: "session: this Mac profile"
    case .incognito: "session: incognito"
    }
  }
}

private enum WebObservationSection: String, CaseIterable, Identifiable {
  case console = "Console"
  case network = "Network"
  var id: Self { self }
}

private struct WebObservationPanel: View {
  let session: MacWebSession
  @State private var section = WebObservationSection.console

  var body: some View {
    VStack(alignment: .leading, spacing: MacTheme.Space.x10) {
      Picker("Activity", selection: $section) {
        ForEach(WebObservationSection.allCases) { Text($0.rawValue).tag($0) }
      }
      .pickerStyle(.segmented)
      .labelsHidden()
      TimelineView(.periodic(from: .now, by: 1)) { _ in
        ScrollView {
          LazyVStack(alignment: .leading, spacing: MacTheme.Space.x8) {
            if section == .console { consoleRows } else { networkRows }
          }
        }
      }
    }
    .padding(MacTheme.Space.x12)
    .frame(width: 480, height: 320)
    .background(MacTheme.canvas)
  }

  @ViewBuilder private var consoleRows: some View {
    let entries = session.consoleEntries().reversed()
    if entries.isEmpty {
      empty("No console messages")
    } else {
      ForEach(Array(entries), id: \.sequence) { entry in
        VStack(alignment: .leading, spacing: MacTheme.Space.x4) {
          HStack {
            Text(entry.level.rawValue.uppercased())
              .font(MacTheme.mono(MacTheme.TypeScale.micro, weight: .bold))
              .foregroundStyle(consoleColor(entry.level))
            Spacer()
            Text(entry.at).font(MacTheme.mono(MacTheme.TypeScale.micro))
          }
          Text(entry.text)
            .font(MacTheme.mono(MacTheme.TypeScale.small))
            .foregroundStyle(MacTheme.ink)
            .textSelection(.enabled)
          Text(entry.source)
            .font(MacTheme.mono(MacTheme.TypeScale.micro))
            .foregroundStyle(MacTheme.muted)
            .lineLimit(1)
        }
        .padding(MacTheme.Space.x8)
        .paneWell(radius: MacTheme.Radius.compact)
      }
    }
  }

  @ViewBuilder private var networkRows: some View {
    let entries = session.networkEntries().reversed()
    if entries.isEmpty {
      empty("No network requests")
    } else {
      ForEach(Array(entries), id: \.sequence) { entry in
        VStack(alignment: .leading, spacing: MacTheme.Space.x4) {
          HStack(spacing: MacTheme.Space.x8) {
            Text(entry.method).font(MacTheme.mono(MacTheme.TypeScale.micro, weight: .bold))
            Text(String(entry.status)).font(MacTheme.mono(MacTheme.TypeScale.micro))
            Text("\(entry.durationMs) ms").font(MacTheme.mono(MacTheme.TypeScale.micro))
            Spacer()
            Text("\(entry.bytes) bytes").font(MacTheme.mono(MacTheme.TypeScale.micro))
          }
          Text(entry.url)
            .font(MacTheme.mono(MacTheme.TypeScale.small))
            .foregroundStyle(MacTheme.ink)
            .lineLimit(2)
            .textSelection(.enabled)
        }
        .padding(MacTheme.Space.x8)
        .paneWell(radius: MacTheme.Radius.compact)
      }
    }
  }

  private func empty(_ title: String) -> some View {
    Text(title)
      .font(MacTheme.ui(MacTheme.TypeScale.small))
      .foregroundStyle(MacTheme.muted)
      .frame(maxWidth: .infinity, minHeight: 220)
  }

  private func consoleColor(_ level: WebConsoleLevel) -> Color {
    switch level {
    case .debug, .info: MacTheme.secondary
    case .warning: MacTheme.warning
    case .error: MacTheme.danger
    }
  }
}

private struct HostedWebView: NSViewRepresentable {
  final class Coordinator {
    weak var session: MacWebSession?
  }

  let session: MacWebSession
  let url: String?
  let isVisible: Bool

  func makeCoordinator() -> Coordinator { Coordinator() }

  func makeNSView(context: Context) -> WKWebView {
    context.coordinator.session = session
    return session.webView
  }

  func updateNSView(_ webView: WKWebView, context: Context) {
    let id = ObjectIdentifier(context.coordinator)
    if context.coordinator.session !== session {
      context.coordinator.session?.setSurfaceVisible(false, id: id)
      context.coordinator.session = session
    }
    session.setSurfaceVisible(isVisible, id: id)
    session.loadIfNeeded(url)
  }

  static func dismantleNSView(_ webView: WKWebView, coordinator: Coordinator) {
    coordinator.session?.setSurfaceVisible(false, id: ObjectIdentifier(coordinator))
  }
}
