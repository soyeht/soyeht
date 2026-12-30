import AppKit
import SoyehtClient
import SoyehtProtocol
import SwiftUI

struct WorkspaceTab: View {
  let client: EngineClient
  let workspaceId: String
  let name: String
  let path: String
  let selected: Bool
  let keyboardFocusable: Bool
  let focusedWorkspaceId: FocusState<String?>.Binding?
  let action: () -> Void
  let onClose: () -> Void
  var identifierPrefix = "workspace-tab"
  /// The strip's room for one tab when that is less than the tab's widest: the title truncates.
  var maximumWidth = MacPaneLayoutMetrics.workspaceTabMaximumWidth

  static func closeKey(_ workspaceId: String) -> String {
    EngineClient.closeWorkspaceKey(workspaceId)
  }

  /// What the tab shows of its agents. Read here, in the tab, so an agent that starts or stops in
  /// another workspace does not run this body.
  private var attention: WorkspaceAttention { client.agentAttention(in: workspaceId) }

  private var avatar: Avatar? {
    client.avatars.binding(for: workspaceId).flatMap { client.avatars.avatar($0.avatarId) }
  }

  var body: some View {
    let waitingCount = attention.waiting
    let isWorking = attention.working
    return HStack(spacing: MacTheme.Space.x6) {
      Button(action: action) {
        HStack(spacing: MacTheme.Space.x8) {
          if let avatar { WorkspaceTabFace(avatar: avatar) }
          labels
          if waitingCount > 0 {
            AgentAttentionBadge(count: waitingCount)
          } else if isWorking {
            AgentWorkingDot()
          }
        }
      }
      .modifier(
        WorkspaceTabKeyboardFocus(
          workspaceId: workspaceId, enabled: keyboardFocusable,
          focusedWorkspaceId: focusedWorkspaceId)
      )
      .onKeyPress(.return) {
        guard keyboardFocusable else { return .ignored }
        action()
        return .handled
      }
      .help(name)
      .accessibilityLabel(
        waitingCount > 0
          ? "\(name), \(AgentAttentionPolicy.waitingLabel(count: waitingCount))"
          : isWorking ? "\(name), agents working" : name
      )
      .accessibilityAddTraits(selected ? .isSelected : [])
      .accessibilityIdentifier("\(identifierPrefix)-\(workspaceId)")

      Button(action: onClose) {
        Image(systemName: "xmark")
          .font(.system(size: WorkspaceTabBarGlyph.tabClose, weight: .semibold))
          .foregroundStyle(MacTheme.muted)
      }
      .disabled(client.actionsInFlight.contains(Self.closeKey(workspaceId)))
      .focusable(false)
      .help("Close \(name)")
      .accessibilityLabel("Close workspace \(name)")
      .accessibilityIdentifier("\(identifierPrefix)-close-\(workspaceId)")
    }
    .padding(.horizontal, MacTheme.Space.x12)
    .frame(height: MacPaneLayoutMetrics.workspaceTabHeight)
    .frame(maxWidth: maximumWidth)
    .modifier(WorkspaceTabSurface(selected: selected))
    .paletteFocusRing(
      Capsule(),
      focused: keyboardFocusable && focusedWorkspaceId?.wrappedValue == workspaceId)
  }
}

extension WorkspaceTab {
  /// The title, in ink, and the folder's name under it when the workspace has an avatar.
  fileprivate var labels: some View {
    let tab = WorkspaceTabPresentation(
      workspaceName: name, workspacePath: path, avatarName: avatar?.name)
    return VStack(alignment: .leading, spacing: 0) {
      Text(tab.title).font(MacTheme.chrome(MacTheme.TypeScale.caption, weight: .semibold))
        .foregroundStyle(MacTheme.ink).lineLimit(1)
      if let subtitle = tab.subtitle {
        Text(subtitle).font(MacTheme.chrome(MacTheme.TypeScale.micro))
          .foregroundStyle(MacTheme.secondary).lineLimit(1)
      }
    }
  }
}

/// The face of a workspace's avatar in its tab: the picture this Mac kept when the avatar was
/// made, or the avatar's initial on a `face` disc when the avatar was made on another device.
private struct WorkspaceTabFace: View {
  let avatar: Avatar
  @State private var picture: CGImage?

  var body: some View {
    Group {
      if let picture {
        Image(decorative: picture, scale: 1).resizable().scaledToFill()
      } else {
        MacTheme.face.overlay {
          Text(String(avatar.name.prefix(1)).uppercased())
            .font(MacTheme.chrome(MacTheme.TypeScale.small, weight: .bold))
            .foregroundStyle(MacTheme.ink)
        }
      }
    }
    .frame(
      width: MacPaneLayoutMetrics.workspaceTabFace,
      height: MacPaneLayoutMetrics.workspaceTabFace
    )
    .clipShape(Circle())
    // The hairline keeps the disc visible on the window, the selected tab and any other ground.
    .overlay(Circle().stroke(MacTheme.border, lineWidth: 1))
    .accessibilityHidden(true)
    .task(id: avatar.avatarId) { picture = AvatarPictureCache().face(for: avatar.avatarId) }
  }
}

private struct WorkspaceTabKeyboardFocus: ViewModifier {
  let workspaceId: String
  let enabled: Bool
  let focusedWorkspaceId: FocusState<String?>.Binding?

  @ViewBuilder func body(content: Content) -> some View {
    if enabled, let focusedWorkspaceId {
      content
        .focusable(true)
        .focused(focusedWorkspaceId, equals: workspaceId)
    } else {
      content.focusable(false)
    }
  }
}

private struct WorkspaceTabSurface: ViewModifier {
  let selected: Bool

  func body(content: Content) -> some View {
    // Flat: the active tab is a `face` pill on the window, the others have no surface.
    content.background {
      if selected { Capsule().fill(MacTheme.face) }
    }
  }
}
