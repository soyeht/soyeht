import SwiftUI

/// The composer's permission ("rédeas") menu: a shield, the harness's name for the confirmed
/// mode (or a spinner and the requested one while the harness has not confirmed it) and a
/// chevron. A mode that approves everything is drawn in `warning`.
struct AgentPermissionModeMenu: View {
  let modes: AgentPermissionModes
  let enabled: Bool
  let style: AgentConversationStyle
  let select: (String) -> Void

  var body: some View {
    menu
      .disabled(!enabled || modes.pending != nil)
      .accessibilityLabel("Permission mode")
      .accessibilityValue(accessibilityValue)
      .accessibilityHint("Shift-Tab in the message field moves to the next mode")
      .accessibilityIdentifier("agent-permission-mode")
  }

  private var label: some View { Self.label(modes, style: style) }

  /// The chip as drawn, which the composer's row also measures.
  static func label(_ modes: AgentPermissionModes, style: AgentConversationStyle) -> some View {
    let fullAccess = modes.currentMode?.fullAccess == true
    return AgentComposerChip(title: title(modes), emphasized: false, style: style) {
      if modes.pending != nil {
        ProgressView().controlSize(.mini)
      } else {
        AgentComposerShield(fullAccess: fullAccess, style: style)
      }
    }
  }

  #if os(macOS)
    /// The modes in a floating menu: the agent's description as the second line, the current one
    /// checked, and a warning mark on a mode that approves everything (ADR 0191).
    private var menu: some View {
      FloatingMenuPopover {
        label
      } choices: { dismiss in
        Self.choices(modes, warning: style.warning, select: select, dismiss: dismiss)
      }
    }

    /// The rows of the menu, headed by `heading` where the composer's "more" lists the rows of
    /// several selectors.
    static func choices(
      _ modes: AgentPermissionModes, heading: String? = nil, warning: Color,
      select: @escaping (String) -> Void, dismiss: @escaping () -> Void
    ) -> [FloatingMenuChoice] {
      modes.modes.enumerated().map { index, mode in
        FloatingMenuChoice(
          mode.name, detail: mode.detail,
          systemImage: mode.fullAccess ? "exclamationmark.shield" : "shield",
          imageColor: mode.fullAccess ? warning : nil, selected: mode.id == modes.current,
          enabled: modes.pending == nil, heading: index == 0 ? heading : nil
        ) {
          if mode.id != modes.current { select(mode.id) }
          dismiss()
        }
      }
    }
  #else
    private var menu: some View {
      Menu {
        AgentPermissionModeItems(modes: modes, warning: style.warning, select: select)
      } label: {
        label
      }
      .composerMenuStyle()
    }
  #endif

  /// The mode the chip names: the requested one until the harness confirms it.
  static func title(_ modes: AgentPermissionModes) -> String {
    (modes.pendingMode ?? modes.currentMode)?.name ?? modes.pending ?? modes.current ?? "Mode"
  }

  private var accessibilityValue: String {
    modes.pending == nil ? Self.title(modes) : "Applying \(Self.title(modes))"
  }
}

/// Menu items that choose a permission mode before a pane exists: the
/// harness's preferred mode (`nil`) or one of the modes it announced.
public struct PermissionModeChoices: View {
  let modes: AgentPermissionModes?
  @Binding var selection: String?
  let preferred: String?

  public init(
    modes: AgentPermissionModes?, selection: Binding<String?>, preferred: String?
  ) {
    self.modes = modes
    _selection = selection
    self.preferred = preferred
  }

  public var body: some View {
    Button(Self.defaultTitle(modes: modes, preferred: preferred)) { selection = nil }
    ForEach(modes?.modes ?? []) { mode in
      Button {
        selection = mode.id
      } label: {
        PermissionModeItem(
          mode: mode, current: mode.id == Self.effectiveSelection(selection, preferred: preferred))
      }
      .help(mode.detail ?? "")
    }
  }

  static func effectiveSelection(_ selection: String?, preferred: String?) -> String? {
    selection ?? preferred
  }

  static func defaultTitle(modes: AgentPermissionModes?, preferred: String?) -> String {
    if let preferred { return "Default (\(modes?.mode(preferred)?.name ?? preferred))" }
    return "Agent default"
  }

  /// The chosen mode's name, else the preferred mode's, else "Agent default".
  public static func title(
    modes: AgentPermissionModes?, selection: String?, preferred: String?
  ) -> String {
    let chosen = effectiveSelection(selection, preferred: preferred)
    return modes?.mode(chosen)?.name ?? chosen ?? "Agent default"
  }
}

/// The items of the permission menu, in the composer and in the header of an agent pane.
public struct AgentPermissionModeItems: View {
  let modes: AgentPermissionModes
  let warning: Color?
  let select: (String) -> Void

  /// `warning` is the color of the modes that approve everything, the same as the chip's.
  public init(
    modes: AgentPermissionModes, warning: Color? = nil, select: @escaping (String) -> Void
  ) {
    self.modes = modes
    self.warning = warning
    self.select = select
  }

  public var body: some View {
    ForEach(modes.modes) { mode in
      Button {
        select(mode.id)
      } label: {
        PermissionModeItem(mode: mode, current: mode.id == modes.current, warning: warning)
      }
      .help(mode.detail ?? "")
      .disabled(!modes.canSelect(mode.id))
    }
  }
}

/// One menu item: the harness's name for the mode and a warning mark on modes that approve
/// everything. The description is the item's tooltip, never a subtitle: AppKit raised an
/// exception building a title-and-subtitle item while SwiftUI refreshed the open menu.
private struct PermissionModeItem: View {
  let mode: AgentPermissionMode
  let current: Bool
  var warning: Color?

  var body: some View {
    if current {
      Label(mode.name, systemImage: "checkmark")
    } else if mode.fullAccess {
      Label(mode.name, systemImage: "exclamationmark.shield")
        .foregroundStyle(warning ?? .primary)
    } else {
      Text(mode.name)
    }
  }
}
