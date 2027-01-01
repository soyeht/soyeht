import AppKit
import SoyehtClient
import SoyehtProtocol
import SwiftUI

enum EditorPaletteMode: String, Sendable {
  case commands
  case files
  case everywhere
  case project
  case line

  var title: String {
    switch self {
    case .commands: "Command Palette"
    case .files: "Open File"
    case .everywhere: "Search Everywhere"
    case .project: "Search Project"
    case .line: "Go to Line"
    }
  }

  var placeholder: String {
    switch self {
    case .commands: "Type a command"
    case .files: "Type a file name"
    case .everywhere: "Search files, code, commands, and settings"
    case .project: "Search project contents"
    case .line: "Line number"
    }
  }
}

struct EditorNavigationPalette: View {
  @Bindable var client: EngineClient
  let workspaceId: String?
  @Binding var mode: EditorPaletteMode?
  @State private var query = ""
  @State private var replacement = ""
  @State private var matches: [FileSearchMatch] = []
  @State private var symbols: [FileSymbol] = []
  @State private var status: String?
  @State private var completedSearchKey: String?
  @State private var replacing = false
  @State private var actionTask = LatestTask()
  @State private var replaceTask = LatestTask()
  @State private var selection = EditorPaletteSelection()
  @FocusState private var queryFocused: Bool

  var body: some View {
    VStack(alignment: .leading, spacing: MacTheme.Space.x10) {
      header
      TextField(activeMode.placeholder, text: $query)
        .textFieldStyle(.plain)
        .floatingField(focused: queryFocused)
        .focused($queryFocused)
        .onSubmit { submitPrimary() }
        .onKeyPress(.upArrow) { moveSelection(by: -1) }
        .onKeyPress(.downArrow) { moveSelection(by: 1) }
        .keepsHostPathsOut(of: $query, for: client)
      if activeMode == .project { replacementField }
      resultList
      if let said = status ?? linePreview {
        Text(said).font(MacTheme.ui(MacTheme.TypeScale.small))
          .foregroundStyle(MacTheme.secondary)
      }
    }
    .padding(MacTheme.Space.x14).frame(maxWidth: .infinity).frame(maxHeight: 520)
    .floatingSurface(.sheet)
    .macCover(.editorPalette)
    .onChange(of: resultKeys, initial: true) { _, _ in
      selection.reset(
        commands: filteredCommands.count, symbols: symbols.count, matches: matches.count)
    }
    .task(id: searchKey) { await updateResults() }
    .onDisappear {
      actionTask.cancel()
      replaceTask.cancel()
    }
    .task {
      // The overlay is inserted in the same update that opens the palette. Wait until SwiftUI
      // has installed its field before assigning focus; an onAppear assignment is too early.
      await Task.yield()
      guard mode != nil else { return }
      queryFocused = true
    }
    .accessibilityIdentifier("editor-navigation-palette")
  }

  private var header: some View {
    HStack(spacing: MacTheme.Space.x8) {
      Image(systemName: activeMode == .commands ? "command" : "magnifyingglass")
        .font(.system(size: 13, weight: .semibold)).foregroundStyle(MacTheme.accent)
      Text(activeMode.title)
        .font(MacTheme.ui(MacTheme.TypeScale.body, weight: .semibold)).lineLimit(1)
      Spacer()
      Text("esc").font(MacTheme.mono(MacTheme.TypeScale.micro, weight: .semibold))
        .foregroundStyle(MacTheme.secondary).fixedSize()
    }
  }

  private var replacementField: some View {
    HStack(spacing: MacTheme.Space.x8) {
      TextField("Replace with", text: $replacement)
        .textFieldStyle(.plain).floatingField()
        .onSubmit { replaceAll() }
        .keepsHostPathsOut(of: $replacement, for: client)
      Button("Replace all") { replaceAll() }
        .buttonStyle(.floatingPrimary).disabled(query.isEmpty || replacing).fixedSize()
    }
  }

  @ViewBuilder private var resultList: some View {
    let commands = filteredCommands
    let (symbols, matches) = (symbols, matches)
    let matchStart = commands.count + symbols.count
    ScrollViewReader { proxy in
      ScrollView {
        LazyVStack(spacing: MacTheme.Space.x4) {
          // A row's place among all of them is its id: `scrollTo` finds a row not drawn yet by it.
          ForEach(commands.indices, id: \.self) { index in
            commandRow(commands[index], index: index)
          }
          ForEach(commands.count..<matchStart, id: \.self) { index in
            symbolRow(symbols[index - commands.count], index: index)
          }
          ForEach(matchStart..<(matchStart + matches.count), id: \.self) { index in
            matchRow(matches[index - matchStart], index: index)
          }
          // A line number has no result list to be empty; async modes wait for a finished search.
          if activeMode != .line && commands.isEmpty && symbols.isEmpty && matches.isEmpty
            && !query.isEmpty && (activeMode == .commands || completedSearchKey == searchKey)
          {
            Text("No matches")
              .font(MacTheme.ui(MacTheme.TypeScale.caption))
              .foregroundStyle(MacTheme.secondary).padding(.vertical, MacTheme.Space.x18)
          }
        }
      }
      .frame(minHeight: 80, maxHeight: 350)
      .onChange(of: selection.index) { _, index in
        if let index { proxy.scrollTo(index) }
      }
    }
  }

  private func paletteRow<Content: View>(
    index: Int, action: @escaping () -> Void, @ViewBuilder content: () -> Content
  ) -> some View {
    Button(action: action) {
      content()
        .padding(.horizontal, MacTheme.Space.x10).frame(height: 46)
        .background(
          selection.index == index ? MacTheme.hover : MacTheme.face,
          in: RoundedRectangle(cornerRadius: MacTheme.Radius.control))
    }
  }

  private func commandRow(_ command: EditorCommand, index: Int) -> some View {
    paletteRow(index: index) {
      run(command)
    } content: {
      HStack(spacing: MacTheme.Space.x10) {
        Image(systemName: command.icon).font(.system(size: 13, weight: .medium))
          .frame(width: 20).foregroundStyle(MacTheme.accent)
        VStack(alignment: .leading, spacing: MacTheme.Space.x2) {
          Text(command.title).font(MacTheme.ui(MacTheme.TypeScale.caption, weight: .semibold))
            .lineLimit(1)
          Text(command.hint).font(MacTheme.ui(MacTheme.TypeScale.small))
            .foregroundStyle(MacTheme.secondary).lineLimit(1)
        }
        Spacer()
        if let shortcut = command.shortcut {
          Text(shortcut).font(MacTheme.mono(MacTheme.TypeScale.small))
            .foregroundStyle(MacTheme.muted).fixedSize()
        }
      }
    }
  }

  private func matchRow(_ match: FileSearchMatch, index: Int) -> some View {
    paletteRow(index: index) {
      open(match)
    } content: {
      HStack(spacing: MacTheme.Space.x10) {
        Image(systemName: "doc.text").font(.system(size: 13, weight: .medium))
          .frame(width: 20).foregroundStyle(MacTheme.secondary)
        VStack(alignment: .leading, spacing: MacTheme.Space.x2) {
          Text(match.path).font(MacTheme.mono(MacTheme.TypeScale.caption, weight: .semibold))
            .lineLimit(1).truncationMode(.middle)
          if !match.preview.isEmpty {
            Text(match.preview).font(MacTheme.mono(MacTheme.TypeScale.small))
              .foregroundStyle(MacTheme.secondary).lineLimit(1)
          }
        }
        Spacer()
        let line = UInt64(match.range.start.line) + 1
        let col = UInt64(match.range.start.column) + 1
        Text("\(identifier: line):\(identifier: col)")
          .font(MacTheme.mono(MacTheme.TypeScale.small))
          .foregroundStyle(MacTheme.muted).fixedSize()
      }
    }
  }

  private func symbolRow(_ symbol: FileSymbol, index: Int) -> some View {
    paletteRow(index: index) {
      open(symbol)
    } content: {
      HStack(spacing: MacTheme.Space.x10) {
        Image(systemName: symbolIcon(symbol.kind)).font(.system(size: 13, weight: .medium))
          .frame(width: 20).foregroundStyle(MacTheme.accent)
        VStack(alignment: .leading, spacing: MacTheme.Space.x2) {
          Text(symbol.name).font(MacTheme.mono(MacTheme.TypeScale.caption, weight: .semibold))
            .lineLimit(1)
          Text("Symbol · \(symbol.kind.rawValue)")
            .font(MacTheme.ui(MacTheme.TypeScale.small)).foregroundStyle(MacTheme.secondary)
        }
        Spacer()
        Text("\(identifier: UInt64(symbol.selectionRange.start.line) + 1)")
          .font(MacTheme.mono(MacTheme.TypeScale.small)).foregroundStyle(MacTheme.muted).fixedSize()
      }
    }
  }

  private var activeMode: EditorPaletteMode { mode ?? .commands }
  private var searchKey: String { "\(activeMode.rawValue):\(query)" }

  private var resultKeys: [String] {
    [activeMode.rawValue]
      + filteredCommands.map(\.rawValue)
      + symbols.map {
        "s:\($0.name):\($0.selectionRange.start.line):\($0.selectionRange.start.column)"
      }
      + matches.map { "m:\($0.paletteId)" }
  }

  /// Where Return will go from a Go to Line entry.
  private var linePreview: String? {
    guard activeMode == .line else { return nil }
    let view = client.selectedEditorFile
    return EditorNavigationTarget.preview(
      of: query, lineCount: view?.viewport == nil ? nil : view?.file.lineCount)
  }

  private var filteredCommands: [EditorCommand] {
    guard activeMode == .commands || activeMode == .everywhere else { return [] }
    guard !query.isEmpty else { return EditorCommand.allCases }
    return EditorCommand.allCases.filter { fuzzyContains($0.title + " " + $0.hint, query) }
  }

  /// Lists `found`, and says so when the engine or this list left some out.
  private func show(_ found: [[FileSearchMatch]]) {
    let limit = ProtocolLimits.editorSearchResults
    let all = found.flatMap { $0 }
    matches = Array(all.prefix(limit))
    if all.count > limit || found.contains(where: { $0.count >= limit }) {
      status = "Showing the first \(limit) matches."
    }
  }

  private func updateResults() async {
    let key = searchKey
    matches = []
    symbols = []
    status = nil
    completedSearchKey = nil
    guard let workspaceId, !query.isEmpty else { return }
    do {
      try await Task.sleep(for: .milliseconds(120))
      guard !Task.isCancelled else { return }
      switch activeMode {
      case .files:
        show([try await search(workspaceId, scope: .path)])
      case .project:
        let found = try await search(workspaceId, scope: .content)
        // A replacement made while this search was on its way shows its own result.
        guard completedSearchKey == nil else { return }
        show([found])
      case .everywhere:
        let paths = try await search(workspaceId, scope: .path)
        show([paths, try await search(workspaceId, scope: .content)])
        // File matches stay listed; a symbol failure shows in the status line.
        symbols = try await matchingSymbols()
      case .commands, .line: return
      }
      if !Task.isCancelled { completedSearchKey = key }
    } catch is CancellationError {
      return
    } catch {
      if !Task.isCancelled, completedSearchKey == nil { status = error.localizedDescription }
    }
  }

  private func matchingSymbols() async throws -> [FileSymbol] {
    guard let file = client.selectedEditorFile?.file else { return [] }
    let result = try await client.editorSymbols(fileId: file.fileId, revision: file.revision)
    try Task.checkCancellation()
    return result.items.filter { fuzzyContains($0.name, query) }
  }

  private func search(_ workspaceId: String, scope: FileSearchScope) async throws
    -> [FileSearchMatch]
  {
    let items = try await client.searchEditorFiles(
      workspaceId: workspaceId, scope: scope, query: query
    ).items
    try Task.checkCancellation()
    return items
  }

  private func moveSelection(by step: Int) -> KeyPress.Result {
    guard selection.index != nil else { return .ignored }
    selection.move(by: step)
    return .handled
  }

  private func submitPrimary() {
    if activeMode == .line {
      goToLine()
      return
    }
    switch selection.row {
    case .command(let i) where filteredCommands.indices.contains(i):
      run(filteredCommands[i])
    case .symbol(let i) where symbols.indices.contains(i):
      open(symbols[i])
    case .match(let i) where matches.indices.contains(i):
      open(matches[i])
    default:
      break
    }
  }

  private func run(_ command: EditorCommand) {
    switch command {
    case .openFile: reset(to: .files)
    case .searchProject: reset(to: .project)
    case .searchEverywhere: reset(to: .everywhere)
    case .goToLine: reset(to: .line)
    case .formatDocument: formatDocument()
    case .settings:
      mode = nil
      NotificationCenter.default.post(name: .showSoyehtPreferences, object: nil)
    case .toggleAppBar:
      mode = nil
      NotificationCenter.default.post(name: .toggleSoyehtAppBar, object: nil)
    }
  }

  private func reset(to nextMode: EditorPaletteMode) {
    actionTask.cancel()
    query = ""
    replacement = ""
    matches = []
    symbols = []
    status = nil
    completedSearchKey = nil
    mode = nextMode
    queryFocused = true
  }

  private func performAndClose(_ work: @escaping @MainActor () async throws -> Void) {
    actionTask.run(
      work,
      then: { mode = nil },
      onFailure: { status = $0.localizedDescription })
  }

  private func open(_ match: FileSearchMatch) {
    performAndClose {
      _ = try await client.openEditorFile(
        workspaceId: match.workspaceId, path: match.path, line: match.range.start.line,
        column: match.range.start.column)
    }
  }

  private func open(_ symbol: FileSymbol) {
    guard let file = client.selectedEditorFile?.file else { return }
    let start = symbol.selectionRange.start
    performAndClose {
      try await client.goToEditorLine(file.fileId, line: start.line, column: start.column)
    }
  }

  private func symbolIcon(_ kind: FileSymbolKind) -> String {
    switch kind {
    case .function, .method: "function"
    case .type, .module: "shippingbox"
    case .property, .variable: "textformat"
    }
  }

  private func goToLine() {
    guard let line = EditorNavigationTarget.line(named: query),
      let file = client.selectedEditorFile
    else {
      status = EditorNavigationTarget.noLineNamed
      return
    }
    performAndClose {
      try await client.goToEditorLine(file.file.fileId, line: line)
    }
  }

  private func replaceAll() {
    guard let workspaceId, !query.isEmpty, !replacing else { return }
    let requestedSearch = searchKey
    let targetQuery = query
    let targetReplacement = replacement
    replacing = true
    replaceTask.run(
      {
        defer { replacing = false }
        return try await client.searchEditorFiles(
          workspaceId: workspaceId, query: targetQuery, replacement: targetReplacement)
      },
      then: { result in
        guard searchKey == requestedSearch else { return }
        status = "Replaced \(result.replaced) matches"
        matches = result.items
        completedSearchKey = requestedSearch
      },
      onFailure: { error in
        if searchKey == requestedSearch { status = error.localizedDescription }
      })
  }

  private func formatDocument() {
    guard let file = client.selectedEditorFile?.file else {
      status = "Open an editor file before formatting"
      return
    }
    performAndClose {
      _ = try await client.formatEditorFile(file.fileId)
    }
  }
}

private enum EditorCommand: String, CaseIterable, Identifiable {
  case openFile
  case searchProject
  case searchEverywhere
  case goToLine
  case formatDocument
  case settings
  case toggleAppBar

  var id: String { rawValue }
  var title: String {
    switch self {
    case .openFile: "Open File"
    case .searchProject: "Search Project"
    case .searchEverywhere: "Search Everywhere"
    case .goToLine: "Go to Line"
    case .formatDocument: "Format Document"
    case .settings: "Open Settings"
    case .toggleAppBar: "Toggle App Bar"
    }
  }
  var hint: String {
    switch self {
    case .openFile: "Find a workspace file by name"
    case .searchProject: "Find or replace text across the workspace"
    case .searchEverywhere: "Find files, code, commands, and settings"
    case .goToLine: "Move the visible viewport to a line"
    case .formatDocument: "Format the open file with its language server"
    case .settings: "Open app preferences"
    case .toggleAppBar: "Show or hide workspace navigation"
    }
  }
  var icon: String {
    switch self {
    case .openFile: "doc.text.magnifyingglass"
    case .searchProject, .searchEverywhere: "magnifyingglass"
    case .goToLine: "number"
    case .formatDocument: "text.alignleft"
    case .settings: "gearshape"
    case .toggleAppBar: "sidebar.left"
    }
  }
  var shortcut: String? {
    switch self {
    case .openFile: "⌘P"
    case .searchProject: "⌘⇧F"
    case .searchEverywhere: "⇧⇧"
    case .goToLine: "⌃G"
    case .formatDocument: nil
    case .settings: "⌘,"
    case .toggleAppBar: "⌘⇧B"
    }
  }
}

private func fuzzyContains(_ candidate: String, _ query: String) -> Bool {
  let haystack = candidate.lowercased()
  let needle = query.lowercased()
  var cursor = haystack.startIndex
  for character in needle {
    guard let match = haystack[cursor...].firstIndex(of: character) else { return false }
    cursor = haystack.index(after: match)
  }
  return true
}

extension FileSearchMatch {
  fileprivate var paletteId: String {
    "\(path):\(range.start.line):\(range.start.column)"
  }
}

struct EditorDoubleShiftMonitor: NSViewRepresentable {
  let action: @MainActor () -> Void

  func makeCoordinator() -> Coordinator { Coordinator(action: action) }

  func makeNSView(context: Context) -> NSView {
    context.coordinator.start()
    return NSView(frame: .zero)
  }

  func updateNSView(_ nsView: NSView, context: Context) {}

  static func dismantleNSView(_ nsView: NSView, coordinator: Coordinator) {
    coordinator.stop()
  }

  @MainActor final class Coordinator {
    private let action: @MainActor () -> Void
    private var monitor: Any?
    private var activation: (any NSObjectProtocol)?
    private var detector = DoubleShiftDetector()

    init(action: @escaping @MainActor () -> Void) { self.action = action }

    func start() {
      guard monitor == nil else { return }
      monitor = NSEvent.addLocalMonitorForEvents(matching: DoubleShiftDetector.events) {
        [weak self] event in
        if let self, detector.receive(event) { action() }
        return event
      }
      activation = NotificationCenter.default.addObserver(
        forName: NSApplication.didBecomeActiveNotification, object: nil, queue: .main
      ) { [weak self] _ in
        MainActor.assumeIsolated {
          self?.detector.applicationActivated(holding: NSEvent.modifierFlags)
        }
      }
    }

    func stop() {
      if let monitor { NSEvent.removeMonitor(monitor) }
      if let activation { NotificationCenter.default.removeObserver(activation) }
      (monitor, activation) = (nil, nil)
    }
  }
}
