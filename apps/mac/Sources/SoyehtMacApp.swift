import AppKit
import Observation
import SoyehtClient
import SoyehtDictation
import SoyehtProtocol
import SwiftUI
import UserNotifications
import os

@MainActor
struct SoyehtMacApp: App {
  @NSApplicationDelegateAdaptor private var quitDelegate: QuitDelegate
  @State private var client: EngineClient
  @State private var machines: MachineRegistry
  @State private var themeStore = SoyehtThemeStore.shared
  @State private var attentionNotifications = AgentAttentionNotifications()
  @State private var editorInputPreferences = EditorInputPreferences()
  @State private var webLinkPreferences = WebLinkPreferences()
  @State private var engineService = EngineServiceSetup()
  private static let quitRule = QuitRule(ask: QuitDelegate.ask)
  @State private var appRelocation = AppRelocation(quitting: SoyehtMacApp.quitRule)
  @State private var updateChecker = UpdateChecker()
  @State private var diagnosticsCopy = DiagnosticsCopy()
  @State private var crashNotice = CrashNotice()
  @State private var appUninstall = AppUninstall(quitting: SoyehtMacApp.quitRule)
  @State private var paneMenu = PaneMenuAvailability()
  private let webHost: MacWebHost
  /// Held while the app runs, so that an uninstall asked from elsewhere waits for it to close.
  private let windowMark = WindowMark.announce()

  init() {
    OverlayScrollers.preferInThisProcess()
    SheetsNeverPreventQuit.install()
    AgentPromptDrafts.shared.keep(in: ActiveProfile.dataDirectory)
    let host = MacWebHost()
    let client = EngineClient(webHost: host)
    host.bind(client)
    // The only registration of the power helper that touches the system. It registers after the
    // person turns keep-awake on at this Mac and the engine says the lid needs it, or when the
    // person clicks the approval button; never at launch.
    client.power.helper = .forTheApp()
    webHost = host
    _client = State(initialValue: client)
    // The machines of this window are created once, here, with the one place the app starts `ssh`.
    let machines = Self.makeMachines(local: client)
    _machines = State(initialValue: machines)
    Self.quitRule.clients = { machines.clients }
    MacTheme.registerFonts()
    FieldEditorSelection.install()
    DictationEngineStore.shared.install(DictationCatalogue.registry)
    AvatarVoiceKit.installCatalogues()
  }

  private static let mainWindow = "main"

  private static func makeMachines(local: EngineClient) -> MachineRegistry {
    MachineRegistry(
      local: local,
      store: FileMachineStore(
        url: ActiveProfile.dataDirectory.appending(path: ClientPolicy.savedMachinesFile)),
      launcher: SSHProcessLauncher(), vault: KeychainMachineVault(), wake: SystemWakeSignals())
  }

  var body: some Scene {
    Window(ActiveProfile.windowTitle, id: Self.mainWindow) {
      #if SOYEHT_PERFORMANCE_METER
        if let options = EditorPerformanceFixture.requestedOptions() {
          Color.clear.onAppear {
            NSApp.mainWindow?.orderOut(nil)
            EditorPerformanceFixture.launch(options)
          }
        } else {
          workspaceContent
        }
      #else
        workspaceContent
      #endif
    }
    .defaultSize(width: 1440, height: 900)
    .windowStyle(.hiddenTitleBar)
    .commands {
      CommandGroup(replacing: .newItem) {}
      CommandGroup(after: .appInfo) {
        if appRelocation.canMove {
          WindowCommandItem(paneMenu, ClientPolicy.appMoveMenu, .showsSheet) {
            Task { await appRelocation.move() }
          }
        }
        if appUninstall.isAvailable {
          UninstallMenuItem(uninstall: appUninstall, menu: paneMenu, window: Self.mainWindow)
        }
      }
      CommandGroup(after: .toolbar) {
        paletteCommand("Command Palette", .commands, .init("p", modifiers: [.command, .shift]))
        paletteCommand("Open File", .files, .init("p", modifiers: .command))
        paletteCommand("Search Project", .project, .init("f", modifiers: [.command, .shift]))
        paletteCommand("Go to Line", .line, .init("g", modifiers: .control))
        Divider()
        WindowCommandItem(
          paneMenu, "Toggle App Bar", .changesWindow, .init("b", modifiers: [.command, .shift])
        ) {
          NotificationCenter.default.post(name: .toggleSoyehtAppBar, object: nil)
        }
        // Zed's project panel key. The visible editor toggles its workspace's panel.
        WindowCommandItem(
          paneMenu, "Toggle Project Panel", .changesWindow, Self.keyboardShortcut(.projectPanel)
        ) {
          NotificationCenter.default.post(name: .toggleSoyehtProjectPanel, object: nil)
        }
        // Cmd+Option+Z: a key equivalent, never text (see `EditorShortcut.softWrap`).
        WindowToggleItem(
          paneMenu, "Soft Wrap", .changesWindow, Self.keyboardShortcut(.softWrap),
          isOn: Binding(
            get: { editorInputPreferences.softWrap },
            set: { editorInputPreferences.setSoftWrap($0) }))
        // It may open Preferences, on the install step of an engine.
        WindowCommandItem(
          paneMenu, "Switch Dictation Engine", .showsOverlay(.preferences),
          .init(DictationShortcut.key, modifiers: DictationShortcut.modifiers),
          action: Self.switchDictationEngine)
        WindowCommandItem(
          paneMenu, "Needs You", .showsOverlay(.needsYou),
          .init(KeyEquivalent(NeedsYouPolicy.shortcutKey), modifiers: [.command, .shift])
        ) {
          NotificationCenter.default.post(name: .showSoyehtNeedsYou, object: nil)
        }
        WindowCommandItem(paneMenu, "Avatar of This Workspace…", .showsSheet) {
          NotificationCenter.default.post(name: .showSoyehtAvatarSettings, object: nil)
        }
        Divider()
        workspaceViewCommand("Agents", destination: .agents, key: "1")
        workspaceViewCommand("Editor", destination: .editor, key: "2")
        workspaceViewCommand("Web", destination: .web, key: "3")
        workspaceViewCommand("Tasks", destination: .tasks, key: "4")
        workspaceViewCommand("Terminal", destination: .terminal, key: "5")
        workspaceViewCommand("iPhone", destination: .phone, key: "6")
        workspaceViewCommand("Texts", destination: .texts, key: "7")
        workspaceViewCommand("Presentations", destination: .presentations, key: "8")
        workspaceViewCommand("Screenplays", destination: .screenplays, key: "9")
      }
      // The app ships no help book and the contracts name no documentation address: the
      // system's item could only say that help is not available.
      CommandGroup(replacing: .help) {}
      PaneCommands(menu: paneMenu)
      CommandGroup(replacing: .appSettings) {
        WindowCommandItem(
          paneMenu, "Preferences…", .showsOverlay(.preferences), .init(",", modifiers: .command)
        ) {
          NotificationCenter.default.post(name: .showSoyehtPreferences, object: nil)
        }
      }
    }
  }

  private var workspaceContent: some View {
    MachineWindow(machines: machines, webHost: webHost)
      .ignoresSafeArea(.container, edges: .top)
      .frame(
        minWidth: MacPaneLayoutMetrics.minimumWindow.width,
        minHeight: MacPaneLayoutMetrics.minimumWindow.height
      )
      .environment(themeStore)
      .environment(attentionNotifications)
      .environment(editorInputPreferences)
      .environment(webLinkPreferences)
      .environment(engineService)
      .environment(appRelocation)
      .environment(updateChecker)
      .environment(diagnosticsCopy)
      .environment(crashNotice)
      .environment(paneMenu)
      .preferredColorScheme(themeStore.activeTheme.palette.isDark ? .dark : .light)
      .task { client.start() }
      .task { machines.start() }
      .task { updateChecker.start() }
      .task { await engineService.refresh() }
      .task(id: client.connected) {
        await engineService.watchDataIsNewer(connected: client.connected)
      }
      .task { await appRelocation.removeLeftovers() }
      .task { await crashNotice.start() }
      .modifier(
        AppQuestions(relocation: appRelocation, engineService: engineService, client: client)
      )
      .modifier(QuitWiring(delegate: quitDelegate, rule: Self.quitRule))
      .uninstallSheet(appUninstall, client: client, machines: machines)
      .questionsNeverHoldQuit()
  }

  /// Cycles the installed engines. With only one installed, the install step of another opens
  /// in Preferences; nothing downloads.
  private static func switchDictationEngine() {
    if DictationEngineStore.shared.cycle() == .needsInstall {
      NotificationCenter.default.post(name: .showSoyehtPreferences, object: nil)
    }
  }

  private static func keyboardShortcut(_ shortcut: EditorShortcut) -> KeyboardShortcut {
    var modifiers: EventModifiers = .command
    if shortcut.shift { modifiers.insert(.shift) }
    if shortcut.option { modifiers.insert(.option) }
    if shortcut.control { modifiers.insert(.control) }
    return KeyboardShortcut(KeyEquivalent(Character(shortcut.key)), modifiers: modifiers)
  }

  private func workspaceViewCommand(
    _ title: String, destination: WorkspaceDestination, key: KeyEquivalent
  ) -> some View {
    WindowCommandItem(
      paneMenu, title, .showsDestination(destination), .init(key, modifiers: .command)
    ) {
      NotificationCenter.default.post(name: .selectSoyehtWorkspaceView, object: destination)
    }
  }

  private func paletteCommand(
    _ title: String, _ mode: EditorPaletteMode, _ shortcut: KeyboardShortcut
  ) -> some View {
    WindowCommandItem(paneMenu, title, .showsOverlay(.editorPalette), shortcut) {
      NotificationCenter.default.post(name: .showSoyehtEditorPalette, object: mode)
    }
  }
}

/// The questions of the app itself: the move of a released app that runs outside Applications
/// (ADR 0120) and, from a stable place, whether the engine starts at login. One sheet asks them,
/// so a question that follows another takes its place.
private struct AppQuestions: ViewModifier {
  let relocation: AppRelocation
  let engineService: EngineServiceSetup
  let client: EngineClient

  func body(content: Content) -> some View {
    let move = relocation.question
    let question = move ?? engineService.question(engineConnected: client.connected)
    content.questionSheet(question) { answer in
      if let move {
        await relocation.answer(answer, to: move)
      } else {
        await engineService.answer(answer)
      }
    }
  }
}

struct AgentAttentionRoute: Equatable, Sendable {
  let workspaceId: String
  let paneId: String
  let requestIdentity: String
}

private final class AgentAttentionNotificationDelegate: NSObject, UNUserNotificationCenterDelegate {
  var onOpen: (@MainActor @Sendable (AgentAttentionRoute) -> Void)?

  func userNotificationCenter(
    _ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse,
    withCompletionHandler completionHandler: @escaping () -> Void
  ) {
    let info = response.notification.request.content.userInfo
    let route: AgentAttentionRoute? = {
      guard let workspaceId = info["workspaceId"] as? String,
        let paneId = info["paneId"] as? String,
        let requestIdentity = info["requestIdentity"] as? String
      else { return nil }
      return AgentAttentionRoute(
        workspaceId: workspaceId, paneId: paneId, requestIdentity: requestIdentity)
    }()
    if let route {
      let onOpen = onOpen
      Task { @MainActor in
        onOpen?(route)
      }
    }
    completionHandler()
  }
}

@MainActor @Observable
final class AgentAttentionNotifications {
  private static let logger = Logger(
    subsystem: "com.soyeht.next", category: "agent-attention-notifications")
  private let center = UNUserNotificationCenter.current()
  private let delegate = AgentAttentionNotificationDelegate()
  private let settings = AgentAttentionNotificationSettings()
  private var cursor = AgentAttentionNotificationCursor()
  private var lastWaitingCount = 0
  var enabled: Bool { settings.enabled }
  private(set) var systemPermission: AgentAttentionNotificationSettings.Permission = .notDetermined
  var blockedBySystem: Bool { settings.isBlockedBySystem(permission: systemPermission) }
  private(set) var pendingRoute: AgentAttentionRoute?

  init() {
    delegate.onOpen = { [weak self] route in self?.pendingRoute = route }
    center.delegate = delegate
    // Nothing is asked here. macOS is asked when the first notification is about to be
    // delivered (`observe`) or when the person turns notifications on (`setEnabled`).
  }

  func clearPendingRoute() { pendingRoute = nil }

  func refreshPermission() async {
    systemPermission = await permission()
  }

  private func requestAuthorization() async -> Bool {
    do {
      return try await center.requestAuthorization(options: [.alert, .badge])
    } catch {
      Self.logger.error("Notification authorization failed")
      return false
    }
  }

  func setEnabled(_ requested: Bool) async {
    settings.setEnabled(requested)
    updateDockBadge()
    if requested {
      let _ = await requestAuthorization()  // ignored: refreshPermission reads the resulting status
    }
    await refreshPermission()
  }

  private func updateDockBadge() {
    NSApp.dockTile.badgeLabel = settings.dockBadgeLabel(waitingCount: lastWaitingCount)
    NSApp.dockTile.display()
  }

  /// What the engine of this computer asks of the person: only it raises this computer's
  /// notifications, whichever engine a window shows (contract 22, section 7).
  func observe(_ local: EngineClient) {
    observe(local.agentAttentionRequests, workspaces: local.workspaces, connected: local.connected)
  }

  func observe(_ requests: [AgentAttentionRequest], workspaces: [Workspace], connected: Bool) {
    lastWaitingCount = requests.count
    updateDockBadge()
    let (newRequests, settled) = cursor.update(in: requests, connected: connected)
    if !settled.isEmpty {
      center.removeDeliveredNotifications(withIdentifiers: settled)
    }
    guard settings.shouldPost(appIsActive: NSApp.isActive), !newRequests.isEmpty else { return }
    var notifications: [UNNotificationRequest] = []
    for request in newRequests {
      let content = UNMutableNotificationContent()
      content.title = AgentAttentionPolicy.notificationTitle
      content.body = AgentAttentionPolicy.notificationBody(
        paneName: request.paneName,
        workspaceName: workspaces.first { $0.workspaceId == request.workspaceId }?.name)
      content.userInfo = [
        "workspaceId": request.workspaceId,
        "paneId": request.paneId,
        "requestIdentity": request.identity,
      ]
      notifications.append(
        UNNotificationRequest(identifier: request.identity, content: content, trigger: nil))
    }
    Task { await deliver(notifications) }
  }

  private func permission() async -> AgentAttentionNotificationSettings.Permission {
    switch await center.notificationSettings().authorizationStatus {
    case .notDetermined: .notDetermined
    case .denied: .denied
    default: .granted
    }
  }

  private func deliver(_ notifications: [UNNotificationRequest]) async {
    let status = await permission()
    systemPermission = status
    switch settings.delivery(appIsActive: NSApp.isActive, permission: status) {
    case .skip: return
    case .askThenPost:
      // A refusal leaves the person's setting on so turning it on in System Settings later works.
      let granted = await requestAuthorization()
      await refreshPermission()
      if !granted { return }
    case .post: break
    }
    for notification in notifications {
      guard cursor.isActive(notification.identifier) else { continue }
      do {
        try await center.add(notification)
        if !cursor.isActive(notification.identifier) {
          center.removeDeliveredNotifications(withIdentifiers: [notification.identifier])
        }
      } catch {
        Self.logger.error("Could not post agent-attention notification")
      }
    }
  }
}

extension Notification.Name {
  static let showSoyehtPreferences = Notification.Name("showSoyehtPreferences")
  /// Opens the avatar screen of the workspace in `object`, or of the selected one when it is nil.
  static let showSoyehtAvatarSettings = Notification.Name("showSoyehtAvatarSettings")
  static let toggleSoyehtAppBar = Notification.Name("toggleSoyehtAppBar")
  static let selectSoyehtWorkspaceView = Notification.Name("selectSoyehtWorkspaceView")
  static let showSoyehtEditorPalette = Notification.Name("showSoyehtEditorPalette")
  static let toggleSoyehtProjectPanel = Notification.Name("toggleSoyehtProjectPanel")
}

@MainActor final class WorkspaceWindowRef {
  weak var window: NSWindow?
}

struct WorkspaceWindowReader: NSViewRepresentable {
  let onWindow: @MainActor (NSWindow?) -> Void

  func makeNSView(context: Context) -> ReaderView {
    let view = ReaderView()
    view.onWindow = onWindow
    return view
  }

  func updateNSView(_ nsView: ReaderView, context: Context) {
    nsView.onWindow = onWindow
    onWindow(nsView.window)
  }

  final class ReaderView: NSView {
    var onWindow: (@MainActor (NSWindow?) -> Void)?
    override func viewDidMoveToWindow() {
      super.viewDidMoveToWindow()
      onWindow?(window)
    }
  }
}
