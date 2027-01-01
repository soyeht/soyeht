import SoyehtClient
import SoyehtProtocol
import SwiftUI

private enum PreferencesNavigationItem: CaseIterable, Identifiable {
  case general
  case appearance
  case harnesses
  case usage
  case links
  case editor
  case skills
  case dictation
  case privacy

  var id: Self { self }

  var title: String {
    switch self {
    case .general: "General"
    case .appearance: "Appearance"
    case .harnesses: "Agents"
    case .usage: "Usage"
    case .editor: "Shortcuts"
    case .links: "Links"
    case .skills: "Skills"
    case .dictation: "Dictation"
    case .privacy: ClientPolicy.privacyTitle
    }
  }

  var icon: String {
    switch self {
    case .general: "gearshape"
    case .appearance: "paintpalette"
    case .harnesses: "cpu"
    case .usage: "gauge.with.dots.needle.50percent"
    case .editor: "keyboard"
    case .links: "link"
    case .skills: "wand.and.stars"
    case .dictation: "mic"
    case .privacy: "hand.raised"
    }
  }
}

struct PreferencesPanel: View {
  @Bindable var client: EngineClient
  let machines: MachineRegistry
  let onClose: () -> Void
  @State private var section: PreferencesNavigationItem
  @State private var compactSection: PreferencesNavigationItem?
  @State private var selectedUsageProvider: UsageProvider?

  init(
    client: EngineClient, machines: MachineRegistry, initialUsageProvider: UsageProvider? = nil,
    onClose: @escaping () -> Void
  ) {
    self.client = client
    self.machines = machines
    self.onClose = onClose
    _section = State(initialValue: initialUsageProvider == nil ? .harnesses : .usage)
    _compactSection = State(initialValue: initialUsageProvider == nil ? nil : .usage)
    _selectedUsageProvider = State(initialValue: initialUsageProvider)
  }

  var body: some View {
    MacSheetSurface(kind: .preferences) { layoutPlan in
      Group {
        if layoutPlan.navigation == .stack {
          compactPreferences
        } else {
          HStack(spacing: 0) {
            PreferencesSidebar(
              engine: machines.engineInView, selection: sidebarSelection, onClose: onClose)
            Rectangle().fill(MacTheme.well).frame(width: 1)
            preferenceDetail(section)
          }
        }
      }
      .foregroundStyle(MacTheme.ink)
      .onAppear {
        client.refreshHarnesses()
        refreshCatalogues()
      }
      .dictationInstallPrompt {
        section = .dictation
        compactSection = .dictation
      }
      .onChange(of: HarnessPickerModel.availabilityKeys(client.harnesses)) { _, _ in
        refreshCatalogues()
      }
    }
    .floatingSurface(.sheet)
  }

  @ViewBuilder private var compactPreferences: some View {
    if let compactSection {
      VStack(spacing: MacTheme.Space.x10) {
        HStack(spacing: MacTheme.Space.x10) {
          Button {
            self.compactSection = nil
          } label: {
            HStack(spacing: MacTheme.Space.x10) {
              Image(systemName: "chevron.left")
                .frame(width: CGFloat(MacSheetLayoutMetrics.standard.compactNavigationIconWidth))
              Text("Preferences")
            }
            .font(MacTheme.ui(MacTheme.TypeScale.caption, weight: .semibold))
            .frame(minHeight: CGFloat(MacSheetLayoutMetrics.standard.compactNavigationRowHeight))
            .contentShape(Rectangle())
          }
          .buttonStyle(.plain)
          .accessibilityIdentifier("preferences-back")
          Spacer()
          Text(compactSection.title)
            .font(MacTheme.ui(MacTheme.TypeScale.caption, weight: .semibold))
          closeButton
        }
        .padding(.horizontal, MacTheme.Space.x8)
        preferenceDetail(compactSection)
      }
    } else {
      ScrollView(.vertical) {
        VStack(alignment: .leading, spacing: MacTheme.Space.x6) {
          HStack {
            Text("Preferences")
              .font(MacTheme.ui(MacTheme.TypeScale.heading, weight: .semibold))
            Spacer()
            closeButton
          }
          .padding(.horizontal, MacTheme.Space.x8)
          ForEach(PreferencesNavigationItem.allCases) { item in
            compactButton(item)
          }
        }
        .padding(MacTheme.Space.x8)
      }
      .background(MacTheme.face, in: RoundedRectangle(cornerRadius: MacTheme.Radius.control))
    }
  }

  /// A page chosen in the sidebar is the one open when the window becomes narrow.
  private var sidebarSelection: Binding<PreferencesNavigationItem> {
    Binding(
      get: { section },
      set: {
        section = $0
        compactSection = $0
      })
  }

  private var closeButton: some View {
    SheetCloseButton(action: onClose).accessibilityIdentifier("preferences-close")
  }

  private func compactButton(_ candidate: PreferencesNavigationItem) -> some View {
    Button {
      section = candidate
      compactSection = candidate
    } label: {
      HStack(spacing: MacTheme.Space.x10) {
        Image(systemName: candidate.icon)
          .frame(width: CGFloat(MacSheetLayoutMetrics.standard.compactNavigationIconWidth))
        Text(candidate.title)
        Spacer()
        Image(systemName: "chevron.right")
      }
      .font(MacTheme.ui(MacTheme.TypeScale.caption, weight: .semibold))
      .foregroundStyle(MacTheme.ink)
      .padding(.horizontal, MacTheme.Space.x12)
      .frame(
        maxWidth: .infinity,
        minHeight: CGFloat(MacSheetLayoutMetrics.standard.compactNavigationRowHeight)
      )
      .contentShape(Rectangle())
    }
    .buttonStyle(.plain)
  }

  @ViewBuilder private func preferenceDetail(_ selected: PreferencesNavigationItem) -> some View {
    switch selected {
    case .general: GeneralPreferencesPanel(client: client, machines: machines)
    case .appearance: ThemePreferencesPanel()
    case .harnesses: PreferencesHarnesses(client: client)
    case .usage:
      UsageSettingsDetail(client: client, selectedProvider: $selectedUsageProvider)
    case .editor: EditorInputPreferencesPanel()
    case .links: WebLinkPreferencesPanel()
    case .skills: SkillsPreferencesPanel(client: client)
    case .dictation: DictationPreferencesPanel()
    case .privacy: PrivacyPreferencesPanel()
    }
  }

  private func refreshCatalogues() {
    client.refreshDefaultPermissionModes()
    for harness in client.harnesses where harness.available {
      client.refreshCatalogue(harness: harness.id)
    }
  }
}

private struct PreferencesSidebar: View {
  let engine: EngineInView
  @Binding var selection: PreferencesNavigationItem
  let onClose: () -> Void

  var body: some View {
    VStack(alignment: .leading, spacing: MacTheme.Space.x4) {
      HStack {
        Text("Preferences")
          .font(MacTheme.ui(MacTheme.TypeScale.body, weight: .semibold))
        Spacer()
        SheetCloseButton(action: onClose).accessibilityIdentifier("preferences-close")
      }
      .padding(.leading, MacTheme.Space.x4)
      .padding(.trailing, MacTheme.Space.x12)
      Color.clear.frame(height: MacTheme.Space.x8)
      ForEach(PreferencesNavigationItem.allCases) { item in
        sidebarButton(item)
      }
      Spacer()
      VStack(alignment: .leading, spacing: MacTheme.Space.x2) {
        Text(ActiveProfile.values.versionLine(version: appVersion))
        Text(engine.statusLine)
      }
      .font(MacTheme.mono(MacTheme.TypeScale.micro, weight: .medium))
      .foregroundStyle(MacTheme.muted)
      .padding(.horizontal, MacTheme.Space.x12)
      .padding(.vertical, MacTheme.Space.x8)
    }
    .padding(.vertical, MacTheme.Space.x12)
    .padding(.horizontal, MacTheme.Space.x8)
    .frame(width: DesignTokens.Preferences.sidebarWidth)
    .frame(maxHeight: .infinity, alignment: .topLeading)
    .background(MacTheme.canvas)
  }

  private func sidebarRow(_ item: PreferencesNavigationItem, selected: Bool) -> some View {
    HStack(spacing: MacTheme.Space.x10) {
      Image(systemName: item.icon)
        .font(.system(size: MacTheme.TypeScale.caption, weight: .semibold))
        .frame(width: 15, height: 15)
        .foregroundStyle(selected ? MacTheme.accent : MacTheme.secondary)
      Text(item.title)
        .font(MacTheme.ui(MacTheme.TypeScale.caption, weight: selected ? .semibold : .medium))
        .foregroundStyle(selected ? MacTheme.ink : MacTheme.secondary)
      Spacer()
    }
    .padding(.horizontal, MacTheme.Space.x12)
    .frame(height: DesignTokens.Menu.rowHeight)
    .background(
      selected ? MacTheme.hover : Color.clear,
      in: RoundedRectangle(cornerRadius: DesignTokens.Menu.rowRadius)
    )
    .accessibilityElement(children: .combine)
    .accessibilityAddTraits(selected ? .isSelected : [])
  }

  private func sidebarButton(_ section: PreferencesNavigationItem) -> some View {
    Button {
      selection = section
    } label: {
      sidebarRow(section, selected: selection == section)
    }
    .buttonStyle(.plain)
  }

  private var appVersion: String {
    Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "Dev"
  }
}

struct PreferenceChip: View {
  let icon: String
  let text: String
  var opensMenu = true

  var body: some View {
    HStack(spacing: MacTheme.Space.x5) {
      Image(systemName: icon).font(.system(size: MacTheme.TypeScale.micro, weight: .semibold))
      Text(text)
        .font(MacTheme.ui(MacTheme.TypeScale.control, weight: .semibold))
        .lineLimit(1)
      if opensMenu {
        Image(systemName: "chevron.down")
          .font(.system(size: DesignTokens.Glyph.chipChevron, weight: .semibold))
          .foregroundStyle(MacTheme.muted)
      }
    }
    .foregroundStyle(MacTheme.secondary)
    .floatingField()
    .accessibilityElement(children: .combine)
  }
}

struct PreferenceToggle: View {
  let isOn: Bool

  var body: some View {
    HStack {
      if isOn { Spacer(minLength: 0) }
      Circle().fill(isOn ? MacTheme.onAccent : MacTheme.secondary)
        .frame(
          width: DesignTokens.Control.toggleKnobSize, height: DesignTokens.Control.toggleKnobSize)
      if !isOn { Spacer(minLength: 0) }
    }
    .padding(MacTheme.Space.x2)
    .frame(width: DesignTokens.Control.toggleWidth, height: DesignTokens.Control.toggleHeight)
    .background(isOn ? MacTheme.accent : MacTheme.canvas, in: Capsule())
    .floatingHairline(in: Capsule(), color: isOn ? MacTheme.accent : nil)
    .accessibilityHidden(true)
  }
}
