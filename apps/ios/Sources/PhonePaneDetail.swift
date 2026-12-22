import GameController
import SoyehtClient
import SoyehtProtocol
import SwiftUI

/// The full-size surface for one pane: the writing workspace for writing panes, otherwise
/// the agent conversation, the terminal with input, or the web pane's "open on Mac" card.
struct PhonePaneDetail: View {
  let client: EngineClient
  let paneId: String

  var body: some View {
    if let pane = client.pane(paneId), pane.mode == .writing {
      PhoneWritingWorkspace(
        client: client, workspaceId: pane.workspaceId, initialPaneId: pane.paneId)
    } else {
      PhonePane(client: client, paneId: paneId)
    }
  }
}

private struct PhonePane: View {
  let client: EngineClient
  let paneId: String
  @State private var avatarWorkspaceId: String?
  @Environment(\.horizontalSizeClass) private var sizeClass
  private let fontStore = TerminalFontSizeStore.shared
  private let sizeModes = TerminalSizeModeStore.shared
  private let copyNotice = TerminalCopyNotice.shared

  /// A wide layout or an attached hardware keyboard means typing is the next thing to do,
  /// so the terminal takes the keyboard; on a bare iPhone a tap still brings it up.
  private var terminalClaimsKeyboard: Bool {
    sizeClass == .regular || GCKeyboard.coalesced != nil
  }

  var body: some View {
    VStack(spacing: 0) {
      if client.connected, let pane = client.pane(paneId) {
        if pane.mode == .web {
          PhoneWebPane(client: client, pane: pane)
        } else if pane.mode == .agent {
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
        } else {
          HStack {
            PhoneTerminalHarnessLabel(pane: pane)
            Text(pane.phrase)
            if let note = TerminalHarnessModel.restartNote(pane: pane) { Text(note) }
            Spacer()
          }.font(.caption).padding(12).foregroundStyle(PhonePalette.secondary)
          PhoneTerminal(
            client: client, claimsKeyboardFocus: terminalClaimsKeyboard, fontStore: fontStore,
            sizeMode: sizeModes.mode(for: paneId))
          if let gap = client.gapText(for: paneId) {
            Label(gap, systemImage: "exclamationmark.triangle").font(.caption).foregroundStyle(
              PhonePalette.warning
            ).padding(12)
          }
        }
      } else {
        ContentUnavailableView(
          "Updating screen", systemImage: "arrow.trianglehead.2.clockwise",
          description: Text(client.connectionText))
      }
    }.background(PhonePalette.face)
      .overlay(alignment: .bottom) {
        if copyNotice.visible { PhoneCopyNotice() }
      }
      .navigationTitle(client.pane(paneId)?.name ?? "Pane")
      .navigationBarTitleDisplayMode(.inline)
      .onAppear { client.select(paneId) }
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
        if client.pane(paneId)?.mode == .terminal {
          ToolbarItem(placement: .primaryAction) {
            PhoneTerminalMenu(
              client: client, paneId: paneId, fontStore: fontStore, sizeModes: sizeModes)
          }
        }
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

  var body: some View {
    let mode = sizeModes.mode(for: paneId)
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
          "Use the Mac's size", systemImage: mode == .followMac ? "checkmark" : "macbook"
        ) { sizeModes.choose(.followMac, for: paneId, client: client) }
        Button(
          "Fit to this screen", systemImage: mode == .fitThisScreen ? "checkmark" : "ipad"
        ) { sizeModes.choose(.fitThisScreen, for: paneId, client: client) }
      }
    } label: {
      Label("Terminal", systemImage: "textformat.size")
    }
    .accessibilityIdentifier("terminal-menu")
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
          hasSession: pane.agent?.sessionId != nil)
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
        Label("Open on the Mac", systemImage: "macbook")
          .font(.system(.headline, design: .rounded))
          .frame(maxWidth: 260)
      }
      .buttonStyle(.borderedProminent)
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
    guard let url = pane.url else { return }
    Task {
      do {
        _ = try await client.navigateWeb(paneId: pane.paneId, url: url)
      } catch {
        client.problem = error.localizedDescription
      }
    }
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
