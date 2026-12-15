import SoyehtClient
import SwiftUI

/// The needs-you inbox (contract 24): every agent pane of every workspace, with its state and one
/// line. The rules are `NeedsYouPolicy`; this draws the rows and forwards the keys.
struct NeedsYouPicker: View {
  @Bindable var client: EngineClient
  let onOpen: (NeedsYouRow) -> Void
  let onClose: () -> Void
  @State private var query = ""
  @State private var filter = NeedsYouFilter.all
  @State private var chosenPaneId: String?
  @FocusState private var queryFocused: Bool

  private var rows: [NeedsYouRow] {
    NeedsYouPolicy.shown(client.needsYouRows(), filter: filter, query: query)
  }

  /// The chosen row, `step` rows further; the first when the choice is no longer listed.
  private func chosen(in rows: [NeedsYouRow], step: Int = 0) -> NeedsYouRow? {
    let id = NeedsYouPolicy.choice(in: rows.map(\.paneId), from: chosenPaneId, step: step)
    return rows.first { $0.paneId == id }
  }

  var body: some View {
    let rows = rows
    VStack(alignment: .leading, spacing: MacTheme.Space.x10) {
      header
      TextField("Search workspaces, panes and replies", text: $query)
        .textFieldStyle(.plain)
        .font(MacTheme.mono(MacTheme.TypeScale.control))
        .padding(.horizontal, MacTheme.Space.x12)
        .frame(height: DesignTokens.Layout.searchFieldHeight)
        .paneWell(radius: MacTheme.Radius.control)
        .focused($queryFocused)
        // The keys are the field's own: it has the focus, and its parent would not see them.
        .onKeyPress(.upArrow) { move(-1, in: rows) }
        .onKeyPress(.downArrow) { move(1, in: rows) }
        .onKeyPress(.tab) { cycleFilter() }
        .onSubmit { if let row = chosen(in: rows) { onOpen(row) } }
        .accessibilityIdentifier("needs-you-search")
      list(rows)
    }
    .padding(MacTheme.Space.x14)
    .frame(width: DesignTokens.Layout.needsYouPickerWidth)
    .neoRaised(radius: MacTheme.Radius.card, elevation: .panel)
    .task {
      // The overlay is inserted in the same update that shows it: focus the field once it exists.
      await Task.yield()
      queryFocused = true
    }
    .onChange(of: query) { chosenPaneId = nil }
    .onChange(of: filter) { chosenPaneId = nil }
    .onExitCommand(perform: onClose)
    .accessibilityIdentifier("needs-you-picker")
  }

  private var header: some View {
    HStack(spacing: MacTheme.Space.x8) {
      Text("Needs you")
        .font(MacTheme.chrome(MacTheme.TypeScale.subheading, weight: .bold))
      Spacer()
      ForEach(NeedsYouFilter.allCases, id: \.self) { option in
        Button(option.title) { filter = option }
          .font(MacTheme.chrome(MacTheme.TypeScale.caption, weight: .bold))
          .foregroundStyle(filter == option ? MacTheme.ink : MacTheme.secondary)
          .padding(.horizontal, MacTheme.Space.x10)
          .padding(.vertical, MacTheme.Space.x4)
          .paneWell(radius: MacTheme.Radius.pill)
          .opacity(filter == option ? 1 : 0.6)
          .accessibilityIdentifier("needs-you-filter-\(option.rawValue)")
      }
      Text("esc").font(MacTheme.mono(MacTheme.TypeScale.micro, weight: .bold))
        .foregroundStyle(MacTheme.secondary)
    }
  }

  @ViewBuilder private func list(_ rows: [NeedsYouRow]) -> some View {
    if rows.isEmpty {
      Text(query.isEmpty && filter == .all ? "No agents yet" : "No matches")
        .font(MacTheme.chrome(MacTheme.TypeScale.caption))
        .foregroundStyle(MacTheme.secondary)
        .frame(maxWidth: .infinity)
        .padding(.vertical, MacTheme.Space.x18)
    } else {
      ScrollViewReader { proxy in
        ScrollView {
          LazyVStack(spacing: MacTheme.Space.x4) {
            ForEach(rows) { row in
              NeedsYouRowView(row: row, isChosen: row.paneId == chosen(in: rows)?.paneId) {
                onOpen(row)
              }
              .id(row.paneId)
            }
          }
        }
        .frame(maxHeight: DesignTokens.Layout.needsYouListMaximumHeight)
        .onChange(of: chosenPaneId) { _, id in
          if let id { proxy.scrollTo(id) }
        }
      }
    }
  }

  private func move(_ step: Int, in rows: [NeedsYouRow]) -> KeyPress.Result {
    guard let next = chosen(in: rows, step: step) else { return .ignored }
    chosenPaneId = next.paneId
    return .handled
  }

  private func cycleFilter() -> KeyPress.Result {
    let all = NeedsYouFilter.allCases
    filter = all[((all.firstIndex(of: filter) ?? 0) + 1) % all.count]
    return .handled
  }
}

private struct NeedsYouRowView: View {
  let row: NeedsYouRow
  let isChosen: Bool
  let action: () -> Void

  var body: some View {
    Button(action: action) {
      HStack(spacing: MacTheme.Space.x10) {
        Circle().fill(row.state.dot.color)
          .frame(width: MacTheme.Space.x8, height: MacTheme.Space.x8)
        VStack(alignment: .leading, spacing: MacTheme.Space.x2) {
          Text(verbatim: "\(row.workspaceName) \u{b7} \(row.paneName)")
            .font(MacTheme.chrome(MacTheme.TypeScale.caption, weight: .bold))
            .lineLimit(1)
          Text(verbatim: row.summary)
            .font(MacTheme.chrome(MacTheme.TypeScale.small))
            .foregroundStyle(MacTheme.secondary)
            .lineLimit(1)
        }
        Spacer(minLength: MacTheme.Space.x8)
        Text(row.state.label)
          .font(MacTheme.mono(MacTheme.TypeScale.micro, weight: .bold))
          .foregroundStyle(MacTheme.muted)
      }
      .padding(.horizontal, MacTheme.Space.x10)
      .frame(height: DesignTokens.Layout.needsYouRowHeight)
      .frame(maxWidth: .infinity, alignment: .leading)
      .background(
        isChosen ? MacTheme.well : MacTheme.face,
        in: RoundedRectangle(cornerRadius: MacTheme.Radius.control)
      )
      .contentShape(Rectangle())
    }
    .accessibilityLabel("\(row.workspaceName), \(row.paneName), \(row.state.label)")
    .accessibilityValue(row.summary)
  }
}

extension Notification.Name {
  static let showSoyehtNeedsYou = Notification.Name("showSoyehtNeedsYou")
}

/// Shows the picker over the window when the shortcut or the top bar's button asks for it, and
/// hands the chosen row to `onOpen`.
struct NeedsYouHost: ViewModifier {
  @Bindable var client: EngineClient
  let onOpen: (NeedsYouRow) -> Void
  @State private var shown = false

  func body(content: Content) -> some View {
    content
      .onReceive(NotificationCenter.default.publisher(for: .showSoyehtNeedsYou)) { _ in
        shown.toggle()
      }
      .overlay {
        if shown {
          ZStack {
            MacTheme.ink.opacity(0.12).contentShape(Rectangle())
              .onTapGesture { shown = false }
            NeedsYouPicker(
              client: client,
              onOpen: { row in
                shown = false
                onOpen(row)
              },
              onClose: { shown = false })
          }
          .zIndex(60)
        }
      }
  }
}
