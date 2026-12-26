import Foundation
import SoyehtClient
import SoyehtProtocol
import SwiftUI

struct WritingSectionView: View {
  @Bindable var client: EngineClient
  let workspaceId: String
  let section: WritingSection
  let onOpen: (String) -> Void
  @State private var list = WritingSectionListState()
  @State private var query = ""
  @State private var showingCreate = false

  var body: some View {
    VStack(alignment: .leading, spacing: MacTheme.Space.x14) {
      header
      controls
      content
    }
    .padding(MacTheme.Space.x18)
    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
    .background(MacTheme.canvas)
    .task(id: refreshKey) { await reload() }
    .appSheet(isPresented: $showingCreate) {
      WritingDocumentCreateSheet(client: client, workspaceId: workspaceId, section: section) {
        showingCreate = false
        onOpen($0)
      }
    }
  }

  private var header: some View {
    HStack {
      VStack(alignment: .leading, spacing: MacTheme.Space.x4) {
        Text(section.title)
          .font(MacTheme.chrome(MacTheme.TypeScale.title, weight: .bold))
        Text(section.subtitle)
          .font(MacTheme.chrome(MacTheme.TypeScale.caption))
          .foregroundStyle(MacTheme.secondary)
      }
      Spacer()
      Button {
        showingCreate = true
      } label: {
        Label("New document", systemImage: "plus")
          .font(MacTheme.chrome(MacTheme.TypeScale.control, weight: .bold))
          .padding(.horizontal, MacTheme.Space.x12)
          .frame(height: 34)
          .neoRaised(radius: MacTheme.Radius.pill, elevation: .pill)
      }
      .accessibilityIdentifier("writing-new-document")
    }
  }

  private var controls: some View {
    HStack(spacing: MacTheme.Space.x8) {
      Image(systemName: "magnifyingglass")
        .font(.system(size: 13, weight: .semibold))
        .foregroundStyle(MacTheme.secondary)
      TextField("Search this section", text: $query)
        .textFieldStyle(.plain)
        .font(MacTheme.chrome(MacTheme.TypeScale.control))
        .keepsHostPathsOut(of: $query, for: client)
    }
    .padding(.horizontal, MacTheme.Space.x12)
    .frame(height: 36)
    .neoWell(radius: MacTheme.Radius.control)
  }

  @ViewBuilder private var content: some View {
    if loading && entries.isEmpty {
      ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity)
    } else if let failure, entries.isEmpty {
      PaneLoadFailure(
        title: "Could not load \(section.title.lowercased())", reason: failure,
        identifier: "writing-section-retry"
      ) {
        Task { await reload() }
      }
      .frame(maxWidth: .infinity, maxHeight: .infinity)
    } else if filteredEntries.isEmpty {
      emptyState
    } else {
      ScrollView {
        LazyVStack(alignment: .leading, spacing: MacTheme.Space.x8) {
          ForEach(filteredEntries, id: \.path) { entry in
            WritingSectionRow(entry: entry) { open(entry) }
          }
          if nextCursor != nil {
            Button("Load more") { Task { await loadMore() } }
              .font(MacTheme.chrome(MacTheme.TypeScale.control, weight: .bold))
              .frame(maxWidth: .infinity)
              .padding(.top, MacTheme.Space.x8)
          }
        }
        .padding(MacTheme.Space.x4)
      }
    }
  }

  private var emptyState: some View {
    VStack(spacing: MacTheme.Space.x12) {
      Image(systemName: section.icon)
        .font(.system(size: 38, weight: .light))
        .foregroundStyle(MacTheme.secondary)
      let copy = WritingDisplayText.emptySection(section, searching: !query.isEmpty)
      Text(copy.heading)
        .font(MacTheme.chrome(MacTheme.TypeScale.heading, weight: .bold))
      if let detail = copy.detail {
        Text(detail)
          .font(MacTheme.chrome(MacTheme.TypeScale.caption))
          .foregroundStyle(MacTheme.secondary)
      }
    }
    .frame(maxWidth: .infinity, maxHeight: .infinity)
  }

  private var entries: [WritingSectionEntry] {
    list.entries(for: workspaceId, section: section)
  }

  private var nextCursor: String? {
    list.nextCursor(for: workspaceId, section: section)
  }

  private var loading: Bool {
    list.isLoading(for: workspaceId, section: section)
  }

  private var failure: String? {
    list.failure(for: workspaceId, section: section)
  }

  private var filteredEntries: [WritingSectionEntry] {
    WritingSectionSearch.filter(entries, query: query)
  }

  private var refreshKey: String {
    "\(workspaceId):\(section.rawValue):\(client.connectionRevision)"
  }

  private func reload() async {
    let request = list.startReload(workspaceId: workspaceId, section: section)
    do {
      let result = try await client.listWritingSection(
        workspaceId: request.workspaceId, section: request.section)
      list.finish(request, with: result)
    } catch is CancellationError {
      list.cancel(request)
    } catch {
      if list.fail(request, reason: error.localizedDescription) {
        client.problem = error.localizedDescription
      }
    }
  }

  private func loadMore() async {
    guard let (request, cursor) = list.startLoadMore(workspaceId: workspaceId, section: section)
    else { return }
    do {
      let result = try await client.listWritingSection(
        workspaceId: request.workspaceId, section: request.section, cursor: cursor)
      list.finish(request, with: result)
    } catch is CancellationError {
      list.cancel(request)
    } catch {
      if list.fail(request, reason: error.localizedDescription) {
        client.problem = error.localizedDescription
      }
    }
  }

  private func open(_ entry: WritingSectionEntry) {
    Task { @MainActor in
      do {
        let result = try await client.openWritingDocument(
          workspaceId: workspaceId, path: entry.path, kind: section.writingKind)
        onOpen(result.pane.paneId)
      } catch { client.problem = error.localizedDescription }
    }
  }
}

private struct WritingSectionRow: View {
  let entry: WritingSectionEntry
  let action: () -> Void

  var body: some View {
    Button(action: action) {
      HStack(spacing: MacTheme.Space.x12) {
        Image(systemName: entry.section.icon)
          .font(.system(size: 17, weight: .medium))
          .foregroundStyle(MacTheme.accent)
          .frame(width: 34, height: 34)
          .neoWell(radius: MacTheme.Radius.compact)
        VStack(alignment: .leading, spacing: MacTheme.Space.x4) {
          Text(entry.title)
            .font(MacTheme.chrome(MacTheme.TypeScale.subheading, weight: .bold))
            .lineLimit(1)
          Text(entry.path)
            .font(MacTheme.mono(MacTheme.TypeScale.small))
            .foregroundStyle(MacTheme.secondary)
            .lineLimit(1)
        }
        Spacer()
        Text(byteCountLabel)
          .font(MacTheme.chrome(MacTheme.TypeScale.small))
          .foregroundStyle(MacTheme.muted)
        Image(systemName: "chevron.right")
          .font(.system(size: 11, weight: .bold))
          .foregroundStyle(MacTheme.secondary)
      }
      .padding(MacTheme.Space.x12)
      .neoRaised(radius: MacTheme.Radius.control, elevation: .taskCard)
    }
    .accessibilityIdentifier("writing-document-\(entry.path)")
  }

  private var byteCountLabel: String {
    guard let bytes = Int64(entry.byteCount), bytes > 0 else { return "0 kB" }
    return bytes.formatted(.byteCount(style: .file))
  }
}

private struct WritingDocumentCreateSheet: View {
  @Bindable var client: EngineClient
  let workspaceId: String
  let section: WritingSection
  let onCreated: (String) -> Void
  @Environment(\.dismiss) private var dismiss
  @State private var draft = WritingDocumentDraft()
  @State private var creating = false
  @State private var failure = SheetFailure()

  var body: some View {
    VStack(alignment: .leading, spacing: MacTheme.Space.x16) {
      Text(WritingDisplayText.newDocumentTitle(section))
        .font(MacTheme.ui(MacTheme.TypeScale.heading, weight: .semibold))
      TextField("Title", text: $draft.title)
        .textFieldStyle(.plain).font(MacTheme.ui(MacTheme.TypeScale.control))
        .floatingField()
        .onSubmit(create)
        .keepsHostPathsOut(of: $draft.title, for: client)
      TextField("Subfolder (optional)", text: $draft.folder)
        .textFieldStyle(.plain).font(MacTheme.mono(MacTheme.TypeScale.control))
        .floatingField()
        .onSubmit(create)
        .keepsHostPathsOut(of: $draft.folder, for: client)
      Text(WritingDisplayText.newDocumentNote(section))
        .font(MacTheme.ui(MacTheme.TypeScale.caption)).foregroundStyle(MacTheme.secondary)
      SheetFailureText(failure, style: MacTheme.agentConversation)
      HStack {
        Button("Cancel") { failure.close { dismiss() } }.buttonStyle(.floatingSecondary)
        Spacer()
        Button("Create") { create() }
          .buttonStyle(.floatingPrimary)
          .keyboardShortcut(.defaultAction)
          .disabled(draft.submission(creating: creating) == nil)
      }
    }
    .padding(MacTheme.Space.x18)
    .macSheetSurface(.writingCreate)
    .closesOnEscape { failure.close { dismiss() } }.onDisappear { failure.close() }
  }

  private func create() {
    guard let submission = draft.submission(creating: creating) else { return }
    creating = true
    failure.run(in: client) {
      do {
        let result = try await client.createWritingDocument(
          workspaceId: workspaceId, section: section, title: submission.title,
          relativeFolder: submission.relativeFolder)
        onCreated(result.pane.paneId)
      } catch {
        // Only a failure gives the button back: after a success the sheet is on its way out.
        creating = false
        throw error
      }
    }
  }
}
