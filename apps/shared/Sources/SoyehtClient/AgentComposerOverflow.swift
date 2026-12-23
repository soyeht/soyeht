import SoyehtProtocol
import SwiftUI

/// Draws the control row's chips out of sight, to read their natural widths for the row plan:
/// a selector behind "more" keeps being measured, so it comes back when the row widens.
struct AgentComposerChipRuler: View {
  let controls: AgentComposerControls
  let harness: HarnessSwitchControl?
  let harnessId: String
  let style: AgentConversationStyle
  @Binding var widths: AgentComposerChipWidths

  var body: some View {
    ZStack(alignment: .leading) {
      if let harness {
        measured(AgentHarnessChipLabel(control: harness, harnessId: harnessId, style: style)) {
          widths.harness = $0
        }
      }
      if let model = controls.model {
        measured(AgentConfigMenuChip.label(model, dropsProvider: true, style: style)) {
          widths.model = $0
        }
      }
      if let effort = controls.effort {
        measured(AgentConfigMenuChip.label(effort, dropsProvider: false, style: style)) {
          widths.effort = $0
        }
      }
      if let modes = controls.permission {
        measured(AgentPermissionModeMenu.label(modes, style: style)) { widths.permission = $0 }
      }
    }
    .hidden()
    .accessibilityHidden(true)
  }

  private func measured(_ chip: some View, _ report: @escaping (Double) -> Void) -> some View {
    chip.fixedSize()
      .onGeometryChange(for: Double.self) {
        Double($0.size.width)
      } action: {
        report($0)
      }
  }
}

extension AgentComposerChipWidths {
  /// The widths of the chips `controls` has now; one not measured yet counts as nothing.
  func only(_ controls: AgentComposerControls) -> AgentComposerChipWidths {
    AgentComposerChipWidths(
      harness: harness, model: controls.model.map { _ in model ?? 0 },
      effort: controls.effort.map { _ in effort ?? 0 },
      permission: controls.permission.map { _ in permission ?? 0 })
  }
}

/// The selectors the row has no room for, behind one control, with the choices their own chips
/// offer. A dropped mode that approves everything keeps its warning on the control.
struct AgentComposerMoreMenu: View {
  let selectors: [AgentComposerSelector]
  let controls: AgentComposerControls
  let style: AgentConversationStyle
  let select: (String, AgentConfigMenu) -> Void
  let selectMode: (String) -> Void

  var body: some View {
    menu
      .disabled(!controls.configurable)
      .accessibilityLabel("More settings")
      .accessibilityValue(selectors.map { "\($0.title) \(current($0))" }.joined(separator: ", "))
      .accessibilityIdentifier("agent-more-settings")
  }

  @ViewBuilder private var label: some View {
    if selectors.contains(where: pending) {
      ProgressView().controlSize(.mini)
        .frame(
          width: AgentComposerMetrics.controlHeight, height: AgentComposerMetrics.controlHeight)
    } else {
      AgentComposerIcon(
        systemImage: "ellipsis", tint: warns ? style.warning : style.secondary)
    }
  }

  private var warns: Bool {
    selectors.contains(.permission) && controls.permission?.currentMode?.fullAccess == true
  }

  private func config(_ selector: AgentComposerSelector) -> AgentConfigMenu? {
    switch selector {
    case .model: controls.model
    case .effort: controls.effort
    case .permission: nil
    }
  }

  private func current(_ selector: AgentComposerSelector) -> String {
    if let menu = config(selector) {
      return selector == .model ? menu.chipLabel : menu.label
    }
    return controls.permission.map { AgentPermissionModeMenu.title($0) } ?? ""
  }

  private func pending(_ selector: AgentComposerSelector) -> Bool {
    if let menu = config(selector) { return menu.pending != nil }
    return controls.permission?.pending != nil
  }

  #if os(macOS)
    /// One floating menu, each choice saying under its name which selector it sets; the models
    /// last, as theirs is the list that can be long.
    private var menu: some View {
      FloatingMenuPopover {
        label
      } choices: { dismiss in
        (selectors.filter { $0 != .model } + selectors.filter { $0 == .model })
          .flatMap { selector -> [FloatingMenuChoice] in
            if let menu = config(selector) {
              return AgentConfigMenuChip.choices(
                menu, under: selector.title, select: { select($0, menu) }, dismiss: dismiss)
            }
            guard let modes = controls.permission else { return [] }
            return AgentPermissionModeMenu.choices(
              modes, under: selector.title, warning: style.warning, select: selectMode,
              dismiss: dismiss)
          }
      }
    }
  #else
    private var menu: some View {
      Menu {
        ForEach(selectors, id: \.self) { selector in
          Menu("\(selector.title): \(current(selector))") {
            if let menu = config(selector) {
              AgentConfigMenuItems(menu: menu, select: { select($0, menu) })
            } else if let modes = controls.permission {
              AgentPermissionModeItems(modes: modes, warning: style.warning, select: selectMode)
            }
          }
          .disabled(pending(selector))
        }
      } label: {
        label
      }
      .composerMenuStyle()
    }
  #endif
}
