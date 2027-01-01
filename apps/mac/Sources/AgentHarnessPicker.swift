import SoyehtClient
import SoyehtProtocol
import SwiftUI

/// The agent list, model and effort choices shared by the new-agent sheet and the
/// composer's harness switch.
struct AgentHarnessPicker: View {
  @Bindable var client: EngineClient
  @Binding var harness: String
  @Binding var model: String
  @Binding var effort: String
  let catalogue: AgentCatalogue?
  let effortOption: ConfigOption?
  let excludingHarness: String?
  /// The picker's own width, and its height; a popover narrower than the sheet's passes its own
  /// width and no height, so it is as tall as its content.
  var width = DesignTokens.Layout.harnessPickerWidth
  var height: CGFloat? = 510
  @State private var query = ""
  @State private var showingMore = false

  private var layout: HarnessPickerLayout {
    HarnessPickerModel.layout(
      client.harnesses.filter { $0.id != excludingHarness }, query: query)
  }

  /// "More agents" opens on request, while searching, when nothing installed is
  /// left to show, or when the selection lives there.
  private func moreExpanded(_ layout: HarnessPickerLayout) -> Bool {
    HarnessPickerModel.moreExpanded(
      requested: showingMore, query: query, layout: layout, selectedId: harness)
  }

  private var contentState: HarnessPickerContentState {
    HarnessPickerModel.contentState(
      harnesses: client.harnesses.filter { $0.id != excludingHarness }, query: query,
      loading: client.harnessesLoading, failed: client.loadFailure(.harnesses) != nil)
  }

  private var modelContentState: ModelPickerContentState {
    HarnessPickerModel.modelContentState(
      catalogue: catalogue, loading: client.agentCatalogueLoading(harness),
      failed: client.loadFailure(.catalogue(harness: harness)) != nil)
  }

  private var selected: HarnessInfo? { client.harness(id: harness) }
  private var selectedModel: ModelInfo? { catalogue?.models.first { $0.id == model } }
  private var excludedQueryMatch: HarnessInfo? {
    guard !query.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
      let excludingHarness,
      let excluded = client.harness(id: excludingHarness),
      HarnessPickerModel.matches(excluded, query: query)
    else { return nil }
    return excluded
  }

  var body: some View {
    VStack(alignment: .leading, spacing: MacTheme.Space.x12) {
      HStack(spacing: MacTheme.Space.x8) {
        TextField("Search agents", text: $query)
          .textFieldStyle(.plain)
          .font(MacTheme.ui(MacTheme.TypeScale.caption, weight: .semibold))
          .floatingField().keepsHostPathsOut(of: $query, for: client)
        Button {
          client.refreshHarnesses(rescan: true)
        } label: {
          Image(systemName: "arrow.clockwise")
        }
        .help("Rescan installed agents")
        .accessibilityLabel("Rescan installed agents")
      }
      if contentState != .failed {
        HarnessRefreshFailureRow(client: client, surface: .pane)
      }
      if contentState == .loading {
        VStack(spacing: MacTheme.Space.x10) {
          ProgressView()
          Text("Loading agents…")
            .font(MacTheme.ui(MacTheme.TypeScale.caption, weight: .semibold))
            .foregroundStyle(MacTheme.muted)
        }
        .frame(maxWidth: .infinity, minHeight: 220)
        .accessibilityIdentifier("agent-picker-loading")
      } else if contentState == .failed {
        HarnessLoadStateRow(
          state: .failed(BackgroundLoad.harnesses.failureText), surface: .pane,
          detail: client.loadFailure(.harnesses), retry: { client.refreshHarnesses() }
        )
        .frame(maxWidth: .infinity, minHeight: 220, alignment: .top)
      } else if contentState == .emptyCatalogue {
        ContentUnavailableView(
          ClientPolicy.harnessesNoneAvailable, systemImage: "cpu",
          description: Text(ClientPolicy.harnessesNoneAvailableHint)
        )
        .frame(maxWidth: .infinity, minHeight: 220)
      } else if contentState == .noMatches {
        if let excludedQueryMatch {
          ContentUnavailableView(
            "\(excludedQueryMatch.name) is already active", systemImage: "checkmark.circle",
            description: Text("Choose another agent to restart this conversation.")
          )
          .frame(maxWidth: .infinity, minHeight: 220)
        } else {
          ContentUnavailableView.search(text: query)
            .frame(maxWidth: .infinity, minHeight: 220)
        }
      } else {
        let shown = layout
        let expanded = moreExpanded(shown)
        ScrollView {
          LazyVStack(alignment: .leading, spacing: MacTheme.Space.x12) {
            ForEach(shown.sections, id: \.group.rawValue) { section in
              Text(section.group.title).pickerHeading()
              ForEach(section.items, id: \.id) { item in harnessRow(item) }
            }
            if !shown.more.isEmpty {
              let forced = HarnessPickerModel.moreForcedExpanded(
                query: query, layout: shown, selectedId: harness)
              Button {
                showingMore.toggle()
              } label: {
                HStack(spacing: MacTheme.Space.x6) {
                  Text("\(HarnessPickerLayout.moreTitle) · \(shown.more.count)")
                    .pickerHeading()
                  if !forced {
                    Image(systemName: expanded ? "chevron.down" : "chevron.right")
                      .font(.system(size: MacTheme.TypeScale.micro, weight: .semibold))
                      .foregroundStyle(MacTheme.muted)
                  }
                  Spacer()
                }
                .contentShape(Rectangle())
              }
              .buttonStyle(.plain)
              .disabled(forced)
              .accessibilityLabel(HarnessPickerLayout.moreTitle)
              .accessibilityValue(expanded ? "Expanded" : "Collapsed")
              .accessibilityIdentifier("agent-choice-more")
              if expanded {
                ForEach(shown.more, id: \.id) { item in harnessRow(item) }
              }
            }
          }
          .padding(.trailing, MacTheme.Space.x4)
        }
        .modifier(HarnessListHeight(fixed: height != nil))
        if excludingHarness == nil,
          client.harnesses.contains(where: { !$0.available }),
          let issue = client.harnessEnvironmentIssue
        {
          Label(
            HarnessPickerModel.environmentIssueText(issue),
            systemImage: "exclamationmark.triangle"
          )
          .font(MacTheme.ui(MacTheme.TypeScale.small, weight: .semibold))
          .foregroundStyle(MacTheme.warning)
          .fixedSize(horizontal: false, vertical: true)
          .accessibilityIdentifier("agent-environment-issue")
        }
      }
      Divider().overlay(MacTheme.border)
      // In a popover as tall as its content the block keeps its place while the models of a
      // harness load, so nothing moves under the pointer when they arrive.
      VStack(alignment: .leading, spacing: MacTheme.Space.x12) { selectedConfiguration }
        .frame(
          minHeight: height == nil ? DesignTokens.Layout.switchConfigurationHeight : nil,
          alignment: .top)
    }
    .padding(EdgeInsets(top: 14, leading: 14, bottom: 14, trailing: 14))
    .frame(width: width, height: height, alignment: .top)
    .foregroundStyle(MacTheme.ink)
    .background(MacTheme.face)
    .task(id: selected?.available == true ? harness : "") {
      if selected?.available == true, !harness.isEmpty {
        client.refreshCatalogue(harness: harness)
      }
    }
  }

  private func harnessRow(_ item: HarnessInfo) -> some View {
    let status = HarnessPickerModel.shownState(for: item)
    return FloatingMenuRow(
      item.name, detail: HarnessPickerModel.statusLabel(for: item),
      systemImage: HarnessPickerModel.statusSymbol(status), imageColor: statusColor(status),
      selected: item.id == harness, reservesCheck: true
    ) {
      harness = item.id
    }
    .accessibilityLabel("\(item.name), \(HarnessPickerModel.statusLabel(for: item))")
    .accessibilityIdentifier("agent-choice-\(item.id)")
  }

  @ViewBuilder private var selectedConfiguration: some View {
    if let selected, selected.available {
      if let notice = HarnessPickerModel.pickerNotice(for: selected) {
        Text(notice)
          .font(MacTheme.ui(MacTheme.TypeScale.small))
          .foregroundStyle(MacTheme.secondary)
          .fixedSize(horizontal: false, vertical: true)
          .accessibilityIdentifier("agent-setup-reason")
      }
      Text("Model").pickerHeading()
      if modelContentState == .loading {
        HStack(spacing: MacTheme.Space.x8) {
          ProgressView().controlSize(.small)
          Text("Loading models…")
        }
        .font(MacTheme.ui(MacTheme.TypeScale.caption, weight: .semibold))
        .foregroundStyle(MacTheme.muted)
        .floatingField()
        .accessibilityIdentifier("model-picker-loading")
      } else {
        if modelContentState == .failed {
          HarnessLoadStateRow(
            state: .failed(BackgroundLoad.catalogue(harness: harness).failureText),
            surface: .pane, detail: client.loadFailure(.catalogue(harness: harness)),
            retry: { client.refreshCatalogue(harness: harness) })
        }
        Menu {
          Button("Agent default") { model = "" }
          ForEach(catalogue?.models ?? [], id: \.id) { item in
            Button {
              model = item.id
            } label: {
              if item.observedRefusal == nil {
                Text(item.name)
              } else {
                Label(
                  HarnessPickerModel.modelLabel(for: item),
                  systemImage: "exclamationmark.triangle.fill")
              }
            }
          }
        } label: {
          HStack {
            Text(selectedModelLabel)
            Spacer()
            Image(systemName: "chevron.up.chevron.down")
              .font(.system(size: MacTheme.TypeScale.micro)).foregroundStyle(MacTheme.muted)
          }
          .floatingField()
        }
        .menuStyle(.borderlessButton)
        if let reason = HarnessPickerModel.modelRefusalReason(for: selectedModel) {
          Label {
            Text("This agent previously refused this model: \(reason)")
          } icon: {
            Image(systemName: "exclamationmark.triangle.fill")
          }
          .font(MacTheme.ui(MacTheme.TypeScale.small, weight: .semibold))
          .foregroundStyle(MacTheme.warning)
          .fixedSize(horizontal: false, vertical: true)
          .accessibilityIdentifier("model-observed-refusal")
        }
        if modelContentState == .empty {
          Text("This agent provided no model choices.")
            .font(MacTheme.ui(MacTheme.TypeScale.small, weight: .semibold))
            .foregroundStyle(MacTheme.muted)
        } else if modelContentState == .unavailable {
          Text("Models will appear after this agent starts.")
            .font(MacTheme.ui(MacTheme.TypeScale.small, weight: .semibold))
            .foregroundStyle(MacTheme.muted)
        }
      }
      if let choices = effortOption?.options, !choices.isEmpty {
        Text("Effort").pickerHeading()
        HStack(spacing: MacTheme.Space.x2) {
          ForEach(choices, id: \.value) { choice in
            Button(choice.name) { effort = choice.value }
              .buttonStyle(.plain)
              .font(
                MacTheme.ui(
                  MacTheme.TypeScale.control, weight: effort == choice.value ? .semibold : .medium)
              )
              .foregroundStyle(effort == choice.value ? MacTheme.ink : MacTheme.secondary)
              .frame(maxWidth: .infinity).padding(.vertical, MacTheme.Space.x6)
              .background(
                effort == choice.value ? MacTheme.hover : .clear,
                in: RoundedRectangle(cornerRadius: DesignTokens.Menu.rowRadius)
              )
              .accessibilityAddTraits(effort == choice.value ? .isSelected : [])
          }
        }
        .padding(MacTheme.Space.x2)
        .background(
          MacTheme.canvas, in: RoundedRectangle(cornerRadius: DesignTokens.Control.radius)
        )
        .floatingHairline(in: RoundedRectangle(cornerRadius: DesignTokens.Control.radius))
      }
    } else if let selected {
      Label(
        HarnessPickerModel.statusReason(for: selected),
        systemImage: "exclamationmark.circle"
      )
      .font(MacTheme.ui(MacTheme.TypeScale.caption, weight: .semibold))
      .foregroundStyle(MacTheme.muted)
      .accessibilityIdentifier("agent-setup-reason")
    } else {
      Text("Choose an agent to continue.")
        .font(MacTheme.ui(MacTheme.TypeScale.caption))
        .foregroundStyle(MacTheme.secondary)
    }
  }

  private var selectedModelLabel: String {
    selectedModel.map { HarnessPickerModel.modelLabel(for: $0) } ?? "Agent default"
  }

  private func statusColor(_ status: HarnessSetupState) -> Color {
    switch status {
    case .ready: MacTheme.success
    case .not_checked: MacTheme.muted
    case .sign_in, .check_setup, .unknown: MacTheme.warning
    case .not_installed: MacTheme.muted
    }
  }
}

/// The height of the picker's list of agents: `harnessListHeight` when the picker has a fixed
/// height (the sheet), and no more than that, as tall as its rows, in a popover sized to its
/// content.
private struct HarnessListHeight: ViewModifier {
  let fixed: Bool

  func body(content: Content) -> some View {
    if fixed {
      content.frame(height: DesignTokens.Layout.harnessListHeight)
    } else {
      content.frame(maxHeight: DesignTokens.Layout.harnessListHeight)
        .fixedSize(horizontal: false, vertical: true)
    }
  }
}
