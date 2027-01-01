import SoyehtClient
import SoyehtProtocol
import SwiftUI

/// What a pane shows under its header: the web page, the agent conversation, or the terminal.
struct PaneCardBody: View {
  @Bindable var client: EngineClient
  let webHost: MacWebHost
  let pane: Pane
  let isVisible: Bool
  let onTasks: () -> Void

  var body: some View {
    if pane.mode == .web {
      WebPaneSurface(client: client, host: webHost, pane: pane, isVisible: isVisible)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    } else if pane.mode == .agent {
      agentBody
    } else {
      terminalBody
    }
  }

  /// The agent's column is the shared one, so the floor of an agent pane and what it draws are
  /// measured against each other in the package's tests. This host supplies what is its own.
  private var agentBody: some View {
    AgentPaneColumn(
      client: client, pane: pane, isVisible: isVisible, style: MacTheme.agentConversation,
      avatar: client.avatarPanes.session(for: pane, in: client),
      openAvatarSettings: {
        NotificationCenter.default.post(name: .showSoyehtAvatarSettings, object: pane.workspaceId)
      },
      conversationMinimumWidth: CGFloat(
        (MacPaneLayoutMetrics.surfaceFloors[.agent]?.width ?? 0)
          - 2 * PaneLayoutContentMetrics.paneCardInset),
      task: { taskRow },
      banner: {
        // A moved session says where it went or came from; the agent that stopped is not news.
        if let card = MoveSheetEntry.record(for: pane.paneId, in: client) {
          MoveRecordCardView(
            card: card,
            text: {
              MoveSheetEntry.record(for: pane.paneId, in: client, now: $0)?.record.text
                ?? card.record.text
            }
          ) {
            NotificationCenter.default.post(name: .answerSoyehtMoveRecord, object: pane.paneId)
          }
        } else if let notice = AgentPaneStatusPresentation.endedNotice(
          state: pane.state, phrase: pane.phrase)
        {
          // The reason an agent ended comes before the arrival, which only says how it began.
          stateBanner(notice, identifier: "agent-ended-\(pane.paneId)")
        } else if let arrival = MoveSheetEntry.arrival(for: pane.paneId, in: client) {
          MoveArrivalCardView(
            arrival: arrival,
            text: {
              MoveSheetEntry.arrival(for: pane.paneId, in: client, now: $0)?.marker
                ?? arrival.marker
            })
        }
      },
      stage: { session in MacAvatarStage(session: session, isVisible: isVisible) },
      harnessControl: {
        if let agent = pane.agent {
          PaneHarnessControl(client: client, pane: pane, agent: agent)
        }
      })
  }

  @ViewBuilder private var taskRow: some View {
    if let task = client.tasks.first(where: { $0.ownerPaneId == pane.paneId }) {
      Button(action: onTasks) {
        HStack(spacing: MacTheme.Space.x8) {
          Image(systemName: "list.bullet.clipboard").foregroundStyle(MacTheme.accent)
          Text(task.taskId).font(MacTheme.mono(MacTheme.TypeScale.small, weight: .bold))
            .foregroundStyle(MacTheme.muted)
          Text(task.title).font(MacTheme.ui(MacTheme.TypeScale.caption, weight: .bold))
            .lineLimit(1)
          Spacer()
          if let branch = task.worktree?.branch {
            Label(branch, systemImage: "arrow.triangle.branch")
              .font(MacTheme.mono(MacTheme.TypeScale.micro, weight: .medium))
              .foregroundStyle(MacTheme.muted)
          }
          Image(systemName: "chevron.right").foregroundStyle(MacTheme.muted)
        }
        .padding(.horizontal, MacTheme.Space.x12)
        .frame(height: PaneLayoutContentMetrics.agentTaskHeight)
        .contentShape(Rectangle())
        .paneCard()
      }
      .buttonStyle(.plain)
    }
  }

  private var terminalBody: some View {
    VStack(spacing: 0) {
      if let notice = TerminalStatePresentation.notice(
        for: pane.state, exitCode: pane.exitCode,
        reason: pane.pid == nil ? pane.phrase : nil)
      {
        stateBanner(notice, identifier: "terminal-state-\(pane.paneId)")
      }
      MacTerminal(client: client, paneId: pane.paneId, isShown: isVisible)
        .modifier(PaneShownReport(client: client, paneId: pane.paneId, isVisible: isVisible))
        .overlay(alignment: .top) {
          if let strip = client.terminalMessageStrip(for: pane) {
            TerminalMessageStripView(client: client, strip: strip)
          }
        }
      if let gap = client.gapText(for: pane.paneId) {
        Label(gap, systemImage: TerminalStatePresentation.recordedGap.systemImage)
          .font(MacTheme.ui(MacTheme.TypeScale.control))
          .foregroundStyle(noticeColor(TerminalStatePresentation.recordedGap))
          .padding(MacTheme.Space.x10)
      }
    }
  }

  /// The line a pane shows under its header when its state needs a word.
  private func stateBanner(_ notice: TerminalNotice, identifier: String) -> some View {
    Label(notice.text, systemImage: notice.systemImage)
      .font(MacTheme.ui(MacTheme.TypeScale.control, weight: .semibold))
      .foregroundStyle(noticeColor(notice))
      .frame(maxWidth: .infinity, alignment: .leading)
      .padding(.horizontal, MacTheme.Space.x10)
      .padding(.vertical, PaneLayoutContentMetrics.terminalStateVerticalInset)
      .background(noticeBackground(notice))
      .accessibilityIdentifier(identifier)
  }

  private func noticeColor(_ notice: TerminalNotice) -> Color {
    switch notice.severity {
    case .neutral: MacTheme.secondary
    case .warning: MacTheme.warning
    }
  }

  private func noticeBackground(_ notice: TerminalNotice) -> Color {
    switch notice.severity {
    case .neutral: MacTheme.face
    case .warning: MacTheme.well
    }
  }
}

/// Flat strip at the top of a terminal pane showing messages from other agents (contract 29, R25).
private struct TerminalMessageStripView: View {
  @Bindable var client: EngineClient
  let strip: TerminalMessageStrip

  private var actionsDisabled: Bool { !client.connected || strip.busy }

  var body: some View {
    HStack(alignment: .center, spacing: MacTheme.Space.x8) {
      VStack(alignment: .leading, spacing: MacTheme.Space.x2) {
        HStack(spacing: MacTheme.Space.x6) {
          Text(verbatim: strip.headline)
            .font(MacTheme.ui(MacTheme.TypeScale.caption, weight: .semibold))
            .foregroundStyle(MacTheme.ink)
            .lineLimit(1).truncationMode(.tail)
          if let more = strip.moreText {
            Text(verbatim: more)
              .font(MacTheme.ui(MacTheme.TypeScale.small, weight: .medium))
              .foregroundStyle(MacTheme.secondary)
              .lineLimit(1).fixedSize()
          }
        }
        Text(verbatim: strip.reasonText)
          .font(MacTheme.ui(MacTheme.TypeScale.small))
          .foregroundStyle(strip.needsYou ? MacTheme.accent : MacTheme.secondary)
          .lineLimit(2)
        if let dismissAll = strip.dismissAllTitle {
          Button(dismissAll) {
            client.dismissAllTerminalMessages(
              paneId: strip.paneId, sourcePaneId: strip.sourcePaneId)
          }
          .buttonStyle(.plain)
          .font(MacTheme.ui(MacTheme.TypeScale.small, weight: .medium))
          .foregroundStyle(MacTheme.secondary)
          .lineLimit(1).truncationMode(.tail)
          .disabled(actionsDisabled)
          .accessibilityLabel(dismissAll)
          .accessibilityIdentifier("terminal-message-dismiss-all-\(strip.paneId)")
        }
        if let failure = strip.failure {
          Text(verbatim: failure)
            .font(MacTheme.ui(MacTheme.TypeScale.small, weight: .medium))
            .foregroundStyle(MacTheme.danger)
            .lineLimit(2)
            .accessibilityIdentifier("terminal-message-failure-\(strip.paneId)")
        }
      }
      .frame(maxWidth: .infinity, alignment: .leading)
      if strip.canPaste || strip.canDismiss {
        HStack(spacing: MacTheme.Space.x6) {
          if strip.canPaste {
            Button("Paste") {
              client.pasteTerminalMessage(paneId: strip.paneId, messageId: strip.messageId)
            }
            .buttonStyle(.panePrimary)
            .disabled(actionsDisabled)
            .accessibilityLabel("Paste message from \(strip.senderName)")
            .accessibilityIdentifier("terminal-message-paste-\(strip.paneId)")
          }
          if strip.canDismiss {
            Button("Dismiss") {
              client.dismissTerminalMessage(paneId: strip.paneId, messageId: strip.messageId)
            }
            .buttonStyle(.paneSecondary)
            .disabled(actionsDisabled)
            .accessibilityLabel("Dismiss message from \(strip.senderName)")
            .accessibilityIdentifier("terminal-message-dismiss-\(strip.paneId)")
          }
        }
        .fixedSize(horizontal: true, vertical: false)
        .layoutPriority(1)
      }
    }
    .padding(.horizontal, MacTheme.Space.x10)
    .padding(.vertical, MacTheme.Space.x6)
    .background(MacTheme.well)
    .paneInteriorSeparator(MacTheme.border)
    .accessibilityElement(children: .contain)
    .accessibilityIdentifier("terminal-message-strip-\(strip.paneId)")
  }
}
