import GameController
import SoyehtClient
import SoyehtProtocol
import SwiftUI

/// The full-size surface for one pane: the writing workspace for writing panes, otherwise
/// the agent conversation, the terminal pane's conversation or its terminal with input
/// (contract 28), or the web pane's "open on Mac" card.
struct PhonePaneDetail: View {
  let client: EngineClient
  let paneId: String
  var onReturnToList: () -> Void = {}

  var body: some View {
    if let pane = client.pane(paneId), pane.mode == .writing {
      PhoneWritingWorkspace(
        client: client, workspaceId: pane.workspaceId, initialPaneId: pane.paneId
      )
      // Each workspace has its own layout and sheets: none is carried into another.
      .id(pane.workspaceId)
    } else {
      PhonePane(client: client, paneId: paneId, onReturnToList: onReturnToList)
    }
  }
}

private struct PhonePane: View {
  let client: EngineClient
  let paneId: String
  let onReturnToList: () -> Void
  @State private var avatarWorkspaceId: String?
  @Environment(\.horizontalSizeClass) private var sizeClass
  private let fontStore = TerminalFontSizeStore.shared
  private let sizeModes = TerminalSizeModeStore.shared
  private let faces = PaneFaceStore.shared
  private let copyNotice = TerminalCopyNotice.shared
  /// The face of this visit: once taken, only the person changes it.
  @State private var latch = PaneFaceLatch()

  private var offersConversation: Bool {
    let view = client.renderedViews.view(of: paneId)
    return PaneFacePolicy.offersConversation(status: view.status, hasItems: !view.items.isEmpty)
  }

  private func face(of pane: Pane) -> PaneFace { latch.face(offeredFace(of: pane)) }

  private func offeredFace(of pane: Pane) -> PaneFace {
    let view = client.renderedViews.view(of: paneId)
    return PaneFacePolicy.face(
      status: view.status, hasItems: !view.items.isEmpty,
      prefersTerminal: faces.prefersTerminal(paneId), runsHarness: pane.terminalHarness != nil)
  }

  /// A wide layout or an attached hardware keyboard means typing is the next thing to do,
  /// so the terminal takes the keyboard; on a bare iPhone a tap still brings it up.
  private var terminalClaimsKeyboard: Bool {
    sizeClass == .regular || GCKeyboard.coalesced != nil
  }

  var body: some View {
    VStack(spacing: 0) {
      if client.connected, let pane = client.pane(paneId) {
        switch pane.mode {
        case .web:
          PhoneWebPane(client: client, pane: pane)
        case .agent:
          PhoneAgentTicker(client: client, pane: pane)
          PhoneAgentEndedNotice(pane: pane)
          if let session = client.avatarPanes.session(for: pane, in: client) {
            PhoneAvatarStage(session: session).id(ObjectIdentifier(session))
            AvatarPaneControls(session: session, style: .standard) {
              avatarWorkspaceId = pane.workspaceId
            }
          }
          AgentConversationView(
            client: client, paneId: paneId,
            harnessControl: { PhoneHarnessMenu(client: client, paneId: paneId) })
        case .terminal:
          PhoneTerminalPane(
            client: client, pane: pane, face: face(of: pane),
            claimsKeyboard: terminalClaimsKeyboard, openTerminal: { latch.choose(.terminal) }
          )
          .onChange(of: offeredFace(of: pane), initial: true) { _, offered in latch.take(offered) }
        case .editor, .writing:
          PhoneComputerOnlyPane()
        }
      } else if client.connected {
        // The panes arrive before the connection is declared up, so this one is not there.
        ContentUnavailableView {
          Label("Pane closed", systemImage: "xmark.rectangle")
        } description: {
          Text("This pane is no longer open on the computer.")
        } actions: {
          Button("Back to panes", action: onReturnToList)
            .buttonStyle(.borderedProminent)
            .accessibilityIdentifier("phone-pane-closed-back")
        }
      } else {
        PhoneUpdatingScreen(description: client.connectionText)
      }
    }.background(PhonePalette.face)
      .overlay(alignment: .bottom) {
        if copyNotice.visible { PhoneCopyNotice() }
      }
      .navigationTitle(client.pane(paneId)?.name ?? "Pane")
      .navigationBarTitleDisplayMode(.inline)
      .onAppear { client.select(paneId) }
      .modifier(PhoneRenderedViewReading(client: client, paneId: paneId))
      .sheet(
        isPresented: Binding(
          get: { avatarWorkspaceId != nil }, set: { if !$0 { avatarWorkspaceId = nil } })
      ) {
        if let avatarWorkspaceId {
          PhoneAvatarSettingsSheet(client: client, workspaceId: avatarWorkspaceId) {
            self.avatarWorkspaceId = nil
          }
        }
      }
      .toolbar {
        if let pane = client.pane(paneId), pane.mode == .terminal {
          let face = face(of: pane)
          // A conversation that lost its binding keeps the way to the terminal.
          if offersConversation || face == .conversation {
            ToolbarItem(placement: .primaryAction) { faceButton(showsTerminal: face == .terminal) }
          }
          if face == .terminal {
            ToolbarItem(placement: .primaryAction) {
              PhoneTerminalMenu(
                client: client, paneId: paneId, fontStore: fontStore, sizeModes: sizeModes,
                claims: true)
            }
          }
        }
      }
  }

  /// One tap between the conversation and the raw terminal, remembered for the pane.
  private func faceButton(showsTerminal: Bool) -> some View {
    Button {
      latch.choose(showsTerminal ? .conversation : .terminal)
      faces.setPrefersTerminal(!showsTerminal, for: paneId)
    } label: {
      Label(
        showsTerminal ? "Show conversation" : "Show terminal",
        systemImage: showsTerminal ? "bubble.left.and.text.bubble.right" : "terminal")
    }
    .accessibilityIdentifier("pane-face")
  }
}

/// A terminal pane on its own screen: the conversation its harness records, or the raw terminal
/// sized to this screen (contract 28). The rules are `PaneFacePolicy` and `PaneSizeClaims`.
struct PhoneTerminalPane: View {
  let client: EngineClient
  let pane: Pane
  let face: PaneFace
  let claimsKeyboard: Bool
  /// Shows the terminal for this visit, when the conversation cannot do what the person wants.
  let openTerminal: () -> Void
  private let fontStore = TerminalFontSizeStore.shared
  private let sizeModes = TerminalSizeModeStore.shared

  private var sizeChoice: TerminalSizeMode { sizeModes.claimMode(for: pane.paneId) }
  private var claimsSize: Bool { sizeChoice == .fitThisScreen }

  var body: some View {
    HStack {
      PhoneTerminalHarnessLabel(pane: pane)
      Text(pane.phrase)
      if let note = TerminalHarnessModel.restartNote(pane: pane) { Text(note) }
      Spacer()
    }.font(.caption).padding(DesignTokens.Space.x12)
      .foregroundStyle(PhonePalette.secondary)
    switch face {
    case .loading:
      ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity)
    case .conversation:
      RenderedConversationView(client: client, paneId: pane.paneId, openTerminal: openTerminal)
    case .terminal:
      terminal
    }
  }

  @ViewBuilder private var terminal: some View {
    if claimsSize, client.paneSizes.busy.contains(pane.paneId), let holder = pane.sizedBy {
      Text("Sized by \(holder.name). This screen follows it.")
        .font(.caption).foregroundStyle(PhonePalette.secondary)
        .padding(.horizontal, PaneInteriorMetrics.phoneInset)
    }
    PhoneTerminal(
      client: client, paneId: pane.paneId, claimsKeyboardFocus: claimsKeyboard,
      fontStore: fontStore, sizeMode: sizeChoice, claimedPane: claimsSize ? pane.paneId : nil
    )
    .id(pane.paneId)
    .modifier(PhonePaneSizeHolding(client: client, paneId: pane.paneId, choice: sizeChoice))
    if let gap = client.gapText(for: pane.paneId) {
      Label(gap, systemImage: "exclamationmark.triangle").font(.caption)
        .foregroundStyle(PhonePalette.warning).padding(DesignTokens.Space.x12)
    }
  }
}

/// Stands for one screen that reads a pane's view or holds its size.
@MainActor private final class PhoneScreenOwner {}

/// Reads a terminal pane's rendered view while its screen is up and the app is not in the
/// background, whichever face it shows: the view is what says which face there is.
struct PhoneRenderedViewReading: ViewModifier {
  let client: EngineClient
  let paneId: String
  @State private var owner = PhoneScreenOwner()
  @Environment(\.scenePhase) private var phase

  private var reads: Bool { client.pane(paneId)?.mode == .terminal && phase != .background }

  func body(content: Content) -> some View {
    content
      .onAppear { apply(reads) }
      .onChange(of: reads) { _, reads in apply(reads) }
      .onDisappear { apply(false) }
  }

  private func apply(_ reads: Bool) {
    if reads {
      client.showRenderedView(paneId, owner: owner)
    } else {
      client.hideRenderedView(paneId, owner: owner)
    }
  }
}

/// Holds the pane's size for this screen while its terminal shows and the app is in front.
private struct PhonePaneSizeHolding: ViewModifier {
  let client: EngineClient
  let paneId: String
  let choice: TerminalSizeMode
  @State private var owner = PhoneScreenOwner()
  @Environment(\.scenePhase) private var phase

  /// This is on screen only with the terminal face.
  private var holds: Bool {
    PaneFacePolicy.holdsSize(face: .terminal, choice: choice, inBackground: phase == .background)
  }

  func body(content: Content) -> some View {
    content
      .onAppear { apply(holds) }
      .onChange(of: holds) { _, holds in apply(holds) }
      .onDisappear { apply(false) }
  }

  private func apply(_ holds: Bool) {
    if holds {
      client.paneSizes.hold(paneId, owner: owner)
    } else {
      client.paneSizes.letGo(paneId, owner: owner)
    }
  }
}

/// The harness a terminal pane runs, before its status line; nothing for a shell.
struct PhoneTerminalHarnessLabel: View {
  let pane: Pane

  var body: some View {
    if let harness = TerminalHarnessBadge(pane: pane) {
      Label(harness.title, systemImage: TerminalHarnessBadge.systemImage)
        .font(.caption.weight(.semibold))
        .foregroundStyle(PhonePalette.ink)
        .lineLimit(1)
        .accessibilityLabel(harness.help)
        .accessibilityIdentifier("pane-harness-\(pane.paneId)")
    }
  }
}

/// The terminal's text size and which screen decides the pane's size.
struct PhoneTerminalMenu: View {
  let client: EngineClient
  let paneId: String
  let fontStore: TerminalFontSizeStore
  let sizeModes: TerminalSizeModeStore
  /// The single-pane screen sizes the pane to itself by claim unless the person asks for the
  /// computer's size; a card of the board follows the computer unless asked to fit.
  var claims = false

  var body: some View {
    let mode = claims ? sizeModes.claimMode(for: paneId) : sizeModes.mode(for: paneId)
    Menu {
      Section("Text size \(Int(fontStore.size)) pt") {
        Button("Larger", systemImage: "plus.magnifyingglass") { fontStore.apply(.larger) }
          .disabled(!fontStore.canGrow)
        Button("Smaller", systemImage: "minus.magnifyingglass") { fontStore.apply(.smaller) }
          .disabled(!fontStore.canShrink)
        Button("Default size", systemImage: "arrow.counterclockwise") {
          fontStore.apply(.reset)
        }
      }
      Section("Pane size") {
        Button(
          "Use the computer's size", systemImage: mode == .followMac ? "checkmark" : "macbook"
        ) { choose(.followMac) }
        Button(
          "Fit to this screen", systemImage: mode == .fitThisScreen ? "checkmark" : "ipad"
        ) { choose(.fitThisScreen) }
      }
    } label: {
      Label("Terminal", systemImage: "textformat.size")
    }
    .accessibilityIdentifier("terminal-menu")
  }

  private func choose(_ mode: TerminalSizeMode) {
    if claims {
      sizeModes.setClaimMode(mode, for: paneId)
    } else {
      sizeModes.choose(mode, for: paneId, client: client)
    }
  }
}

/// The agent pane's "what is happening" line under the navigation title, as in the Mac
/// pane header: the rolling ticker and the status word, `accent` when the agent needs you.
struct PhoneAgentTicker: View {
  let client: EngineClient
  let pane: Pane

  var body: some View {
    let needsYou = AgentHeaderStatus.needsYou(
      state: pane.state, asking: client.agentPanes.isAsking(pane.paneId))
    HStack(spacing: PaneInteriorMetrics.compactSpacing) {
      AgentPaneTickerView(
        client: client, paneId: pane.paneId, font: .caption.weight(.medium),
        timeFont: .caption2.monospaced().weight(.medium), color: PhonePalette.secondary)
      Text(
        AgentPaneStatusPresentation.title(
          state: pane.state, needsAuthentication: pane.agent?.authMethods.isEmpty == false,
          hasSession: pane.agent?.sessionId != nil,
          switching: HarnessSwitchModel.isSwitching(client.agentPanes[pane.paneId]?.harnessSwitch))
      )
      .font(.caption2.weight(.semibold))
      .foregroundStyle(needsYou ? PhonePalette.accent : PhonePalette.secondary)
      .lineLimit(1).fixedSize()
    }
    .padding(.horizontal, PaneInteriorMetrics.phoneInset)
    .padding(.vertical, PaneInteriorMetrics.tightSpacing)
  }
}

/// Why a dead agent pane ended, in the pane itself and not only in the sidebar row.
struct PhoneAgentEndedNotice: View {
  let pane: Pane

  var body: some View {
    if let notice = AgentPaneStatusPresentation.endedNotice(
      state: pane.state, phrase: pane.phrase)
    {
      Label(notice.text, systemImage: notice.systemImage)
        .font(.caption.weight(.semibold))
        .foregroundStyle(PhonePalette.warning)
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, PaneInteriorMetrics.phoneInset)
        .padding(.vertical, PaneInteriorMetrics.tightSpacing)
        .accessibilityIdentifier("agent-ended-\(pane.paneId)")
    }
  }
}

struct PhoneWebPane: View {
  let client: EngineClient
  let pane: Pane

  var body: some View {
    VStack(spacing: 20) {
      Spacer()
      Image(systemName: "macbook.and.iphone")
        .font(.system(size: 42, weight: .light))
        .foregroundStyle(PhonePalette.accent)
      VStack(spacing: 7) {
        Text(pane.title?.isEmpty == false ? pane.title ?? pane.name : pane.name)
          .font(.system(.title3, design: .rounded, weight: .bold))
          .multilineTextAlignment(.center)
        Text(WebPaneCaption.text(for: pane))
          .font(.system(.footnote, design: .monospaced))
          .foregroundStyle(PhonePalette.secondary)
          .multilineTextAlignment(.center)
          .textSelection(.enabled)
      }
      Button {
        openOnMac()
      } label: {
        Label("Open on the computer", systemImage: "macbook")
          .font(.system(.headline, design: .rounded))
          .frame(maxWidth: 260)
      }
      .buttonStyle(.borderedProminent)
      .disabled(pane.url?.isEmpty != false)
      Text(WebPaneCaption.explanation(for: pane))
        .font(.footnote)
        .foregroundStyle(PhonePalette.secondary)
        .multilineTextAlignment(.center)
        .frame(maxWidth: 300)
      Spacer()
    }
    .padding(28)
  }

  private func openOnMac() {
    guard let url = pane.url, !url.isEmpty else { return }
    Task {
      do {
        _ = try await client.navigateWeb(paneId: pane.paneId, url: url)
      } catch {
        client.problem = error.localizedDescription
      }
    }
  }
}

struct PhoneUpdatingScreen: View {
  let description: String

  var body: some View {
    ContentUnavailableView(
      "Updating screen", systemImage: "arrow.trianglehead.2.clockwise",
      description: Text(description))
  }
}

struct PhoneComputerOnlyPane: View {
  var body: some View {
    ContentUnavailableView(
      "Open on the computer", systemImage: "macbook",
      description: Text("This pane is shown on the computer for now."))
  }
}

/// Shown for a moment when a program in the terminal wrote to the clipboard.
struct PhoneCopyNotice: View {
  var body: some View {
    Label(TerminalCopyNotice.text, systemImage: "doc.on.clipboard")
      .font(.caption.weight(.semibold))
      .foregroundStyle(PhonePalette.ink)
      .padding(PaneInteriorMetrics.phoneInset)
      .background(PhonePalette.face, in: Capsule())
      .padding(PaneInteriorMetrics.phoneInset)
      .accessibilityAddTraits(.isStaticText)
      .transition(.opacity)
  }
}
