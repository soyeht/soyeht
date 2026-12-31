import Foundation
import SoyehtClient
import SoyehtProtocol
import SwiftUI

struct EditorHistorySheet: View {
  @Bindable var client: EngineClient
  let file: SoyehtProtocol.FileDocument
  @Environment(\.dismiss) private var dismiss
  @State private var versions: [FileVersion] = []
  @State private var nextCursor: String?
  @State private var selected: FileVersion?
  @State private var preview: FileReadResult?
  @State private var previewVersionId: String?
  @State private var loading = true
  @State private var loadedList = false
  @State private var previewFailed = false
  @State private var problem: String?
  @State private var choosing = false

  var body: some View {
    VStack(spacing: MacTheme.Space.x12) {
      title
      HStack(spacing: MacTheme.Space.x12) {
        versionList
        Divider().overlay(MacTheme.well)
        EditorVersionPreview(
          title: previewTitle, viewport: preview,
          placeholder: selected == nil
            ? "Choose a saved version"
            : previewFailed ? "Could not load version" : "Loading version")
      }
      footer
    }
    .padding(MacTheme.Space.x14).macSheetSurface(.editorHistory).closesOnEscape { dismiss() }
    .task(id: file.fileId) { await loadFirstPage() }
  }

  private var title: some View {
    HStack {
      VStack(alignment: .leading, spacing: MacTheme.Space.x3) {
        Text("Local history")
          .font(MacTheme.ui(MacTheme.TypeScale.title, weight: .bold))
          .foregroundStyle(MacTheme.ink)
        Text(file.path)
          .font(MacTheme.mono(MacTheme.TypeScale.small)).foregroundStyle(MacTheme.secondary)
      }
      Spacer()
      Button("Done", action: { dismiss() }).buttonStyle(.floatingSecondary)
    }
  }

  private var versionList: some View {
    VStack(spacing: MacTheme.Space.x6) {
      if loading {
        ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity)
      } else if versions.isEmpty {
        Text(loadedList ? "No saved versions yet" : "Could not load saved versions")
          .font(MacTheme.ui(MacTheme.TypeScale.caption)).foregroundStyle(MacTheme.secondary)
          .frame(maxWidth: .infinity, maxHeight: .infinity)
      } else {
        ScrollView {
          LazyVStack(spacing: MacTheme.Space.x5) {
            ForEach(versions, id: \.versionId) { version in
              versionRow(version)
            }
            if nextCursor != nil {
              Button("Load older versions") { Task { await loadMore() } }
                .font(MacTheme.ui(MacTheme.TypeScale.small, weight: .bold))
                .buttonStyle(.floatingSecondary)
            }
          }
        }
      }
    }
    .frame(width: 260).padding(MacTheme.Space.x8).paneWell(radius: MacTheme.Radius.control)
  }

  private func versionRow(_ version: FileVersion) -> some View {
    Button {
      Task { await select(version) }
    } label: {
      VStack(alignment: .leading, spacing: MacTheme.Space.x3) {
        HStack {
          Text(version.author.name)
            .font(MacTheme.ui(MacTheme.TypeScale.caption, weight: .bold))
          Spacer()
          // The number orders the versions; it is not the file's revision (ADR 0047).
          Text("v\(identifier: version.revision)").font(MacTheme.mono(MacTheme.TypeScale.micro))
        }
        Text(historyTime(version.createdAt))
          .font(MacTheme.ui(MacTheme.TypeScale.small)).foregroundStyle(MacTheme.secondary)
        Text(byteLabel(version.byteCount))
          .font(MacTheme.mono(MacTheme.TypeScale.micro)).foregroundStyle(MacTheme.muted)
      }
      .foregroundStyle(MacTheme.ink).padding(MacTheme.Space.x8).frame(maxWidth: .infinity)
      .background(
        selected?.versionId == version.versionId ? MacTheme.well : MacTheme.face,
        in: RoundedRectangle(cornerRadius: 8))
    }
    .buttonStyle(.plain)
    .disabled(choosing)
  }

  private var footer: some View {
    HStack {
      if let problem {
        Text(problem).font(MacTheme.ui(MacTheme.TypeScale.small)).foregroundStyle(
          MacTheme.danger)
      }
      Spacer()
      Button("Restore this version") { Task { await restore() } }
        .font(MacTheme.ui(MacTheme.TypeScale.caption, weight: .bold))
        .buttonStyle(.floatingPrimary).disabled(!canRestore)
    }
  }

  private var canRestore: Bool {
    guard !choosing, let selected, let preview else { return false }
    return preview.file.fileId == file.fileId && previewVersionId == selected.versionId
  }

  private var previewTitle: String {
    selected.map { "Version \($0.revision) · \($0.author.name)" } ?? "Select a version"
  }

  private func loadFirstPage() async {
    let fileId = file.fileId
    loading = true
    loadedList = false
    versions = []
    nextCursor = nil
    selected = nil
    preview = nil
    previewVersionId = nil
    previewFailed = false
    problem = nil
    defer { if file.fileId == fileId { loading = false } }
    do {
      let page = try await client.editorHistory(fileId)
      guard file.fileId == fileId else { return }
      loadedList = true
      versions = page.items
      nextCursor = page.nextCursor
      if let first = versions.first { await select(first) }
    } catch is CancellationError {
      return
    } catch {
      guard file.fileId == fileId else { return }
      problem = error.localizedDescription
    }
  }

  private func loadMore() async {
    let fileId = file.fileId
    guard let cursor = nextCursor else { return }
    do {
      let page = try await client.editorHistory(fileId, cursor: cursor)
      guard file.fileId == fileId else { return }
      versions.append(contentsOf: page.items)
      nextCursor = page.nextCursor
    } catch is CancellationError {
      return
    } catch {
      guard file.fileId == fileId else { return }
      problem = error.localizedDescription
    }
  }

  private func select(_ version: FileVersion) async {
    guard !choosing else { return }
    let fileId = file.fileId
    selected = version
    preview = nil
    previewVersionId = nil
    previewFailed = false
    problem = nil
    do {
      let loaded = try await client.previewEditorFile(
        fileId: fileId, source: .history, versionId: version.versionId)
      guard file.fileId == fileId, selected?.versionId == version.versionId else { return }
      preview = loaded
      previewVersionId = version.versionId
    } catch is CancellationError {
      return
    } catch {
      guard file.fileId == fileId, selected?.versionId == version.versionId else { return }
      previewFailed = true
      problem = error.localizedDescription
    }
  }

  private func restore() async {
    guard canRestore, let version = selected else { return }
    let fileId = file.fileId
    choosing = true
    problem = nil
    defer { choosing = false }
    do {
      _ = try await client.revertEditorFile(fileId, versionId: version.versionId)
      guard file.fileId == fileId else { return }
      dismiss()
    } catch is CancellationError {
      return
    } catch {
      guard file.fileId == fileId else { return }
      problem = error.localizedDescription
    }
  }
}

struct EditorConflictSheet: View {
  @Bindable var client: EngineClient
  let file: SoyehtProtocol.FileDocument
  @Environment(\.dismiss) private var dismiss
  @State private var draft: FileReadResult?
  @State private var disk: FileReadResult?
  @State private var loadFailed = false
  @State private var problem: String?
  @State private var choosing = false

  var body: some View {
    VStack(spacing: MacTheme.Space.x12) {
      conflictTitle
      HStack(spacing: MacTheme.Space.x10) {
        EditorVersionPreview(
          title: "Your draft · r\(draft?.file.revision ?? file.revision)", viewport: draft,
          placeholder: loadFailed ? "Could not load preserved draft" : "Loading preserved draft")
        EditorVersionPreview(
          title: "On disk · r\(disk?.file.diskRevision ?? file.diskRevision)", viewport: disk,
          placeholder: loadFailed ? "Could not load disk version" : "Loading disk version")
      }
      conflictFooter
    }
    .padding(MacTheme.Space.x14).macSheetSurface(.editorConflict).closesOnEscape { dismiss() }
    // Either text can change while the sheet is open, and a refused choice is how some are learned.
    .task(id: "\(file.revision):\(file.diskRevision)") { await load() }
  }

  private var conflictTitle: some View {
    HStack(spacing: MacTheme.Space.x8) {
      Image(systemName: "exclamationmark.triangle.fill")
        .font(.system(size: 14, weight: .semibold)).foregroundStyle(MacTheme.danger)
      VStack(alignment: .leading, spacing: MacTheme.Space.x3) {
        Text("Choose how to continue")
          .font(MacTheme.ui(MacTheme.TypeScale.title, weight: .bold))
          .foregroundStyle(MacTheme.ink)
        Text(FileNotice.conflictText(canChoose: client.offersConflictChoice))
          .font(MacTheme.ui(MacTheme.TypeScale.caption)).foregroundStyle(MacTheme.secondary)
      }
      Spacer()
    }
  }

  private var conflictFooter: some View {
    HStack {
      if let problem {
        Text(problem).font(MacTheme.ui(MacTheme.TypeScale.small)).foregroundStyle(
          MacTheme.danger)
      }
      Spacer()
      // An engine that takes no choice is offered none; the line above says why.
      if client.offersConflictChoice {
        choiceButton(ClientPolicy.editorConflictUseDisk, keep: .disk)
        choiceButton(ClientPolicy.editorConflictKeepDraft, keep: .draft)
      }
      // Return presses the unseen button behind this one; Escape closes the sheet. Neither chooses.
      Button("Return to editing") { dismiss() }
        .buttonStyle(.floatingPrimary)
        .background {
          Button("Return to editing") { dismiss() }
            .keyboardShortcut(.defaultAction).opacity(0).accessibilityHidden(true)
        }
    }
  }

  private func choiceButton(_ title: String, keep: FileConflictChoice) -> some View {
    Button(title) { Task { await choose(keep) } }
      .buttonStyle(.floatingSecondary).disabled(shown == nil || choosing)
  }

  private func load() async {
    draft = nil
    disk = nil
    if loadFailed { problem = nil }
    loadFailed = false
    do {
      let loadedDraft = try await client.previewEditorDraft(file.fileId)
      let loadedDisk = try await client.previewEditorFile(fileId: file.fileId, source: .disk)
      draft = loadedDraft
      disk = loadedDisk
    } catch is CancellationError {
      return
    } catch {
      loadFailed = true
      problem = error.localizedDescription
    }
  }

  /// What a choice made now names: the two texts the sheet shows.
  private var shown: SoyehtProtocol.FileDocument? {
    SoyehtProtocol.FileDocument.comparing(draft: draft, disk: disk)
  }

  private func choose(_ keep: FileConflictChoice) async {
    guard let shown else { return }
    choosing = true
    problem = nil
    do {
      try await client.resolveEditorConflict(keeping: keep, of: shown)
      dismiss()
    } catch { problem = error.localizedDescription }
    choosing = false
  }
}

private struct EditorVersionPreview: View {
  let title: String
  let viewport: FileReadResult?
  let placeholder: String

  var body: some View {
    VStack(alignment: .leading, spacing: MacTheme.Space.x6) {
      Text(title)
        .font(MacTheme.ui(MacTheme.TypeScale.caption, weight: .bold))
        .foregroundStyle(MacTheme.ink)
      if let viewport {
        ScrollView([.horizontal, .vertical]) {
          Text(EditorEditing.viewportText(viewport.lines))
            .font(MacTheme.mono(11.5)).foregroundStyle(MacTheme.ink)
            .textSelection(.enabled).frame(maxWidth: .infinity, alignment: .topLeading)
        }
        if viewport.source == .draft || viewport.source == .buffer,
          viewport.toLine < viewport.file.lineCount
        {
          Text(
            "Preview limited to \(identifier: viewport.toLine) of \(viewport.file.lineCount) lines"
          )
          .font(MacTheme.ui(MacTheme.TypeScale.micro)).foregroundStyle(MacTheme.muted)
        }
      } else {
        Text(placeholder)
          .font(MacTheme.ui(MacTheme.TypeScale.caption)).foregroundStyle(MacTheme.secondary)
          .frame(maxWidth: .infinity, maxHeight: .infinity)
      }
    }
    .padding(MacTheme.Space.x10).frame(maxWidth: .infinity, maxHeight: .infinity)
    .paneWell(radius: MacTheme.Radius.control)
  }
}

private func historyTime(_ value: String) -> String {
  String(value.prefix(16)).replacingOccurrences(of: "T", with: " · ")
}

private func byteLabel(_ value: String) -> String {
  guard let bytes = Int64(value) else { return "\(value) bytes" }
  return ByteCountFormatter.string(fromByteCount: bytes, countStyle: .file)
}
