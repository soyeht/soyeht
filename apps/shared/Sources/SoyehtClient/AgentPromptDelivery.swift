import Foundation
import SoyehtProtocol

extension EngineClient {
  /// Sends the first message of a pane the new-pane sheet has just made. The sheet is gone by the
  /// time the engine answers, so a message the engine does not accept comes back in the new
  /// pane's composer (see `AgentPromptDrafts.submit`) and the failure is shown.
  public func sendFirstPrompt(_ paneId: String, text: String) {
    drafts.sendFirst(text, to: paneId, client: self)
  }

  func sendPromptNow(_ paneId: String, text: String) async throws {
    try await deliverPrompt(paneId, text: text, attachments: [])
    try await loadAgentPane(paneId, replacing: false)
  }

  /// Sends the prompt and returns once the engine has accepted it. Throws when it did not: a
  /// refusal, a timeout, a connection that closed, a prompt over the limit. What follows the
  /// acceptance (reading the transcript again) is not part of it, so a caller that keeps the
  /// prompt until this returns never keeps one the engine has. Returns the engine's id of it.
  @discardableResult
  func deliverPrompt(
    _ paneId: String, text: String, attachments drafts: [AgentAttachmentDraft]
  ) async throws -> String? {
    let text = text.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !text.isEmpty else { return nil }
    let web = agentWebDrafts.removeValue(forKey: paneId)
    do {
      return try await deliverPrompt(paneId, text: text, attachments: drafts, web: web)
    } catch {
      restoreWebAttachmentDraft(web, for: paneId)
      throw error
    }
  }

  @discardableResult
  func deliverPrompt(
    _ paneId: String, text: String, attachments drafts: [AgentAttachmentDraft],
    web: AgentWebAttachmentDraft?
  ) async throws -> String? {
    let text = text.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !text.isEmpty else { return nil }
    let prompt = web.map { $0.markdown + "\n\n## Request\n\n" + text } ?? text
    guard prompt.utf8.count <= ProtocolLimits.promptBytes else {
      throw ClientFailure.outgoingLimit(
        "This message is too long. Shorten it and send it again.")
    }
    let (attachments, frames) = Self.promptAttachments(web: web, drafts: drafts)
    guard attachments.count <= ProtocolLimits.promptAttachments else {
      throw ClientFailure.outgoingLimit(ClientFailure.tooManyFiles)
    }
    let result = try await mutation(
      .panePrompt,
      PanePromptParams(
        paneId: paneId, text: prompt, origin: .human,
        attachments: attachments.isEmpty ? nil : attachments,
        idempotencyKey: UUID().uuidString),
      attachments: frames)
    do {
      return try result.decoded(PanePromptResult.self).promptId
    } catch {
      // The engine has the prompt: an answer that cannot be read must not send it back.
      ClientDiagnostics.reportOnce("prompt_answer_unreadable", key: paneId, error: error)
      return nil
    }
  }

  /// Puts back a web element draft whose prompt was not accepted, without overwriting a newer one.
  func restoreWebAttachmentDraft(_ draft: AgentWebAttachmentDraft?, for paneId: String) {
    guard let draft, agentWebDrafts[paneId] == nil,
      panes.contains(where: { $0.paneId == paneId })
    else { return }
    agentWebDrafts[paneId] = draft
  }
}
