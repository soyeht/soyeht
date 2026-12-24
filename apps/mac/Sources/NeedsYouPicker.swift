import SoyehtClient
import SwiftUI

/// The needs-you inbox (contract 24): every agent pane of every workspace, and every terminal whose
/// harness tells its state, with that state and one line. The rules are `NeedsYouPolicy`; this draws
/// the rows and forwards the keys.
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
        .floatingField(focused: queryFocused)
        .focused($queryFocused)
        // The keys are the field's own: it has the focus, and its parent would not see them.
        .onKeyPress(.upArrow) { move(-1, in: rows) }
        .onKeyPress(.downArrow) { move(1, in: rows) }
        .onKeyPress(.tab) { cycleFilter() }
        .onSubmit { if let row = chosen(in: rows) { onOpen(row) } }
        .accessibilityIdentifier("needs-you-search")
        .keepsHostPathsOut(of: $query, for: client)
      list(rows)
    }
    .padding(MacTheme.Space.x14)
    .frame(maxWidth: .infinity)
    .floatingSurface(.sheet)
    .macCover(.needsYou)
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
        .font(MacTheme.ui(MacTheme.TypeScale.body, weight: .semibold)).lineLimit(1)
      Spacer()
      ForEach(NeedsYouFilter.allCases, id: \.self) { option in
        Button(option.title) { filter = option }
          .buttonStyle(.plain)
          .font(MacTheme.ui(MacTheme.TypeScale.caption, weight: .semibold))
          .foregroundStyle(filter == option ? MacTheme.ink : MacTheme.secondary)
          .padding(.horizontal, MacTheme.Space.x10)
          .padding(.vertical, MacTheme.Space.x4)
          .background(
            filter == option ? MacTheme.hover : .clear,
            in: RoundedRectangle(cornerRadius: DesignTokens.Menu.rowRadius)
          )
          .accessibilityIdentifier("needs-you-filter-\(option.rawValue)")
      }
      Text("esc").font(MacTheme.mono(MacTheme.TypeScale.micro, weight: .semibold))
        .foregroundStyle(MacTheme.secondary)
    }
  }

  @ViewBuilder private func list(_ rows: [NeedsYouRow]) -> some View {
    if rows.isEmpty {
      Text(query.isEmpty && filter == .all ? "No agents yet" : "No matches")
        .font(MacTheme.ui(MacTheme.TypeScale.caption))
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

/// A row of the needs-you picker (contract 24): the state dot, `workspace · pane` over what the
/// agent said, and the state's word. Choosing it opens the pane, which is all it does: a request is
/// answered in the pane, and a terminal's in the terminal (section 1.1). The row the keyboard is on
/// has the `hover` fill and a check at its trailing edge, never a fill of its own; every row keeps
/// the room for the check so the states line up (ADR 0191, as `FloatingMenuRow` and the Windows and
/// Linux app draw it).
struct NeedsYouRowView: View {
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
            .font(MacTheme.ui(MacTheme.TypeScale.caption, weight: .semibold))
            .lineLimit(1)
          Text(verbatim: row.summary)
            .font(MacTheme.ui(MacTheme.TypeScale.small))
            .foregroundStyle(MacTheme.secondary)
            .lineLimit(1)
        }
        Spacer(minLength: MacTheme.Space.x8)
        Text(row.state.label)
          .font(MacTheme.mono(MacTheme.TypeScale.micro, weight: .semibold))
          .foregroundStyle(MacTheme.muted).fixedSize()
        check
      }
      .padding(.horizontal, MacTheme.Space.x10)
      .frame(height: DesignTokens.Layout.needsYouRowHeight)
      .frame(maxWidth: .infinity, alignment: .leading)
      .background(
        isChosen ? MacTheme.hover : Color.clear,
        in: RoundedRectangle(cornerRadius: DesignTokens.Menu.rowRadius, style: .continuous)
      )
      .contentShape(Rectangle())
    }
    .buttonStyle(.plain)
    .accessibilityLabel("\(row.workspaceName), \(row.paneName), \(row.state.label)")
    .accessibilityValue(row.summary)
    .accessibilityAddTraits(isChosen ? .isSelected : [])
  }

  @ViewBuilder private var check: some View {
    let size = DesignTokens.Menu.checkSize
    if isChosen {
      Image(systemName: "checkmark")
        .font(.system(size: DesignTokens.Menu.checkGlyphSize, weight: .semibold))
        .foregroundStyle(MacTheme.accent)
        .frame(width: size, height: size)
    } else {
      Color.clear.frame(width: size, height: size)
    }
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
  @State private var owner = UUID()
  @Environment(PaneMenuAvailability.self) private var menu

  func body(content: Content) -> some View {
    content
      .onAppear { menu.reportNeedsYou(shown: shown, by: owner) }
      .onChange(of: shown) { _, shown in menu.reportNeedsYou(shown: shown, by: owner) }
      .onDisappear { menu.reportNeedsYou(shown: false, by: owner) }
      .onReceive(NotificationCenter.default.publisher(for: .showSoyehtNeedsYou)) { _ in
        shown.toggle()
      }
      .overlay {
        if shown {
          ZStack {
            Color.clear.floatingScrim().contentShape(Rectangle())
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
