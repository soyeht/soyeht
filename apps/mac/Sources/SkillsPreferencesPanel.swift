import AppKit
import SoyehtClient
import SoyehtProtocol
import SwiftUI

/// Preferences > Skills: the user's Soyeht skills, which every harness loads
/// (ADR 0075). Kept simple: list, open, create and delete.
struct SkillsPreferencesPanel: View {
  @Bindable var client: EngineClient
  @State private var drafting = false
  @State private var failure: String?
  @State private var pendingDelete: Skill?

  private var listing: SkillsListResult? { client.slashSources.skills[""] }

  var body: some View {
    PreferencePage(
      title: "Skills",
      summary:
        "Reusable instructions every agent in Soyeht can load: Claude Code and Codex natively, "
        + "other harnesses through the soyeht MCP server. Ask any agent to \u{201C}create a skill "
        + "that\u{2026}\u{201D}, or add one here."
    ) {
      HStack(spacing: MacTheme.Space.x10) {
        Text(listing?.userDirectory ?? "")
          .font(MacTheme.ui(MacTheme.TypeScale.small)).foregroundStyle(MacTheme.muted)
          .lineLimit(1).truncationMode(.middle).textSelection(.enabled)
        Spacer()
        if client.sharesHostFiles {
          Button("Open Folder") { open(listing?.userDirectory) }
            .buttonStyle(.floatingSecondary).disabled(listing == nil)
        }
        Button("New Skill") { drafting = true }
          .buttonStyle(.floatingSecondary)
      }
      if let failure {
        Text(failure).font(MacTheme.ui(MacTheme.TypeScale.small))
          .foregroundStyle(MacTheme.danger)
      }
      ScrollView {
        VStack(spacing: MacTheme.Space.x8) {
          ForEach(listing?.items ?? [], id: \.path) { skill in row(skill) }
        }
      }
    }
    .task(id: client.connected) {
      guard client.connected || listing == nil else { return }
      await run { try await client.loadSkills(workspaceId: nil) }
    }
    .appSheet(isPresented: $drafting) { SkillDraftSheet(client: client, isPresented: $drafting) }
    .questionSheet(
      pendingDelete.map { .deletingSkill(name: $0.name, about: $0.path) }
    ) { answer in
      if answer == .confirm, let skill = pendingDelete {
        Task { await run { try await client.deleteSkill(skill) } }
      }
      pendingDelete = nil
    }
  }

  private func row(_ skill: Skill) -> some View {
    HStack(alignment: .top, spacing: MacTheme.Space.x12) {
      VStack(alignment: .leading, spacing: MacTheme.Space.x4) {
        Text(skill.name).font(MacTheme.ui(MacTheme.TypeScale.body, weight: .semibold))
        if let problem = skill.problem {
          Text(problem).foregroundStyle(MacTheme.danger)
        } else {
          Text(skill.description ?? "").foregroundStyle(MacTheme.secondary)
        }
        if let tools = skill.allowedTools {
          Text("Pre-approves tools in Claude Code: \(tools)").foregroundStyle(MacTheme.warning)
        }
      }
      .font(MacTheme.ui(MacTheme.TypeScale.control))
      Spacer()
      if client.sharesHostFiles {
        Button("Open") { open((skill.path as NSString).appendingPathComponent("SKILL.md")) }
          .buttonStyle(.floatingGhost)
      }
      Button("Delete") { pendingDelete = skill }.buttonStyle(.floatingDanger)
    }
    .padding(.vertical, MacTheme.Space.x8)
    .preferenceRowSurface()
    .accessibilityIdentifier("skill-\(skill.name)")
  }

  private func run(_ action: () async throws -> Void) async {
    do {
      try await action()
      failure = nil
    } catch {
      failure = error.localizedDescription
    }
  }

  private func open(_ path: String?) {
    guard let path, let file = client.hostFile(path) else { return }
    NSWorkspace.shared.open(file)
  }
}

/// A new skill. A sheet, as the custom agent's editor is, and not a part of the panel: its text of many
/// lines has the undo of its own window, which an overlay's cannot have. The draft goes with it.
private struct SkillDraftSheet: View {
  @Bindable var client: EngineClient
  @Binding var isPresented: Bool
  @State private var name = ""
  @State private var summary = ""
  @State private var instructions = ""
  @State private var submitting = false
  @State private var failure: String?

  var body: some View {
    VStack(alignment: .leading, spacing: MacTheme.Space.x14) {
      PreferenceSheetHeader(
        title: "New skill", summary: "Reusable instructions every agent in Soyeht can load.",
        canCancel: !submitting
      ) { if !submitting { isPresented = false } }
      PreferenceSheetField(client, "Name · required", text: $name, prompt: "lowercase-with-hyphens")
      PreferenceSheetField(
        client, "When to use it · required", text: $summary,
        prompt: "What it does and when an agent should load it")
      PreferenceSheetField(
        client, "Instructions", text: $instructions, prompt: "What the agent should do",
        lines: true, fills: true)
      PreferenceSheetFailure(text: failure)
      HStack {
        Spacer()
        Button("Create", action: create)
          .buttonStyle(.floatingPrimary)
          .keyboardShortcut(.defaultAction)
          .disabled(name.isEmpty || summary.isEmpty || submitting)
      }
    }
    .padding(MacTheme.Space.x24)
    .macSheetSurface(.skillDraft)
    .foregroundStyle(MacTheme.ink)
    .interactiveDismissDisabled(submitting)
    .closesOnEscape { if !submitting { isPresented = false } }
    .accessibilityIdentifier("skill-draft")
  }

  private func create() {
    guard !submitting else { return }
    submitting = true
    failure = nil
    Task {
      do {
        _ = try await client.createSkill(
          name: name, description: summary, instructions: instructions)
        isPresented = false
      } catch { failure = error.localizedDescription }
      submitting = false
    }
  }
}
