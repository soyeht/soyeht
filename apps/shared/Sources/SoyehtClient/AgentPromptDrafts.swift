import Foundation
import Observation

/// The text a person has typed in each agent pane's composer and not sent yet, and the files
/// attached to it.
///
/// The composer view is rebuilt when its place changes: an iPad window resized between a narrow
/// and a wide layout, a rotation that regroups the board, a pane opened from the list and left
/// again. The draft lives here instead of in the view, so none of those loses it. Sending
/// clears it once the engine has accepted the prompt, and so does the pane closing. The staged
/// attachments are kept the same way: a draft with a file on it is as much the person's work as
/// the words.
@MainActor @Observable
public final class AgentPromptDrafts {
  public static let shared = AgentPromptDrafts()

  private var texts: [String: String] = [:]
  /// Not observed: a view asks for the pane's attachments while it is built, and the object
  /// is observable on its own.
  @ObservationIgnored private var staged: [String: AgentComposerAttachments] = [:]
  /// The panes whose composer had the keyboard when its view went away, or when a pane beside it
  /// was selected. The keyboard goes back to the composer that had it.
  @ObservationIgnored private var composersWithFocus: Set<String> = []
  /// Of those, the ones that were left and have not said yet that they lost the keyboard: that comes
  /// a moment later, when the person can be back.
  @ObservationIgnored private var left: Set<String> = []
  @ObservationIgnored private var carets: [String: AgentComposerCaret] = [:]

  init() {}

  func text(for paneId: String) -> String { texts[paneId] ?? "" }

  func set(_ text: String, for paneId: String) {
    texts[paneId] = text.isEmpty ? nil : text
  }

  /// The files attached to the pane's next prompt, the same object for as long as the pane lives.
  func attachments(for paneId: String, linkHostFiles: Bool) -> AgentComposerAttachments {
    if let kept = staged[paneId] { return kept }
    let created = AgentComposerAttachments(linkHostFiles: linkHostFiles)
    staged[paneId] = created
    return created
  }

  /// Sends what is typed in the pane's composer with the files attached to it. False, with
  /// nothing changed, when there is no text to send or a switch of agent runs, which the engine
  /// takes no message during. `expanding` turns the typed text into the
  /// prompt the engine receives (a slash command becomes its instruction); `beforeSend` runs once
  /// the composer is empty and the prompt is about to leave.
  ///
  /// The composer empties at once, so the person can write the next thing, but the prompt is only
  /// the engine's once it accepts it. When it does not (a refusal, a timeout, a closed
  /// connection, a prompt over the limit) the text and the files come back exactly as they were
  /// typed, the slash command and not its expansion, and the failure is shown. If the person
  /// has typed since, nothing they wrote is overwritten: the returned text goes first, a blank
  /// line separates it from the newer text, and the returned files go before the newer ones. A
  /// pane closed in the meantime takes its draft with it. A timeout does not say whether the
  /// engine got the prompt; the text comes back and the transcript shows if it did.
  @discardableResult
  func submit(
    _ paneId: String, to client: EngineClient, expanding: (String) -> String,
    beforeSend: () -> Void = {}
  ) -> Bool {
    let typed = text(for: paneId)
    let text = typed.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !text.isEmpty,
      !HarnessSwitchModel.isSwitching(client.agentPanes[paneId]?.harnessSwitch)
    else { return false }
    set("", for: paneId)
    beforeSend()
    let sent = (
      prompt: expanding(text),
      files: attachments(for: paneId, linkHostFiles: client.sharesHostFiles).take()
    )
    Task {
      do {
        try await client.deliverPrompt(paneId, text: sent.prompt, attachments: sent.files)
      } catch {
        restore(typed: typed, files: sent.files, to: paneId, client: client)
        client.tell(error)
        return
      }
      do { try await client.loadAgentPane(paneId, replacing: false) } catch {
        // The prompt was delivered: only the reading of what it brought failed. A modal here
        // takes the Return of the next prompt.
        client.settleUnrequested(error, kind: "prompt_transcript", key: paneId, rereading: paneId)
      }
    }
    return true
  }

  /// Sends the first message of a new agent under the rules of `submit`. The new-pane sheet holds
  /// that message in its form and not in the composer, so it goes through the composer for the
  /// way back: a refused first message is in the new pane's composer, not lost with the sheet.
  func sendFirst(_ text: String, to paneId: String, client: EngineClient) {
    set(text, for: paneId)
    submit(paneId, to: client, expanding: { $0 })
  }

  /// Puts a refused prompt back in its composer, in front of whatever was typed since.
  private func restore(
    typed: String, files: [AgentAttachmentDraft], to paneId: String, client: EngineClient
  ) {
    guard client.panes.contains(where: { $0.paneId == paneId }) else { return }
    let since = text(for: paneId)
    let blank = since.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    set(blank ? typed : typed + "\n\n" + since, for: paneId)
    attachments(for: paneId, linkHostFiles: client.sharesHostFiles).restore(files)
  }

  func discard(_ paneId: String) {
    texts[paneId] = nil
    staged[paneId] = nil
    _ = takeFocus(for: paneId)
    carets[paneId] = nil
  }

  /// The cursor of the pane's composer, the same object for as long as the pane lives.
  func caret(for paneId: String) -> AgentComposerCaret {
    if let kept = carets[paneId] { return kept }
    let created = AgentComposerCaret()
    carets[paneId] = created
    return created
  }

  /// Notes that the pane's composer took the keyboard, or lost it. One that lost it because
  /// another pane was `selected` had it to the end: the text of that pane takes the keyboard
  /// before or after this composer goes away.
  func keepFocus(_ focused: Bool, for paneId: String, selected: Bool) {
    if focused {
      composersWithFocus.insert(paneId)
      left.remove(paneId)
    } else if left.remove(paneId) == nil, selected {
      composersWithFocus.remove(paneId)
    }
  }

  /// What a composer says late, when its pane is not selected any more.
  enum LateFocus { case took, lost }

  /// The composer has the keyboard, or has it no more, which it says a moment after it is so. Notes
  /// it, and returns what it says when the keyboard is for the pane selected now. A composer that
  /// `returned`, and was not clicked, may get the keyboard only after the person has left: it is not
  /// noted as one that had it, and gives it up.
  func focusChanged(
    _ focused: Bool, returned: Bool, for paneId: String, selected: Bool
  ) -> LateFocus? {
    if focused, returned, !selected { return .took }
    keepFocus(focused, for: paneId, selected: selected)
    return focused || selected ? nil : .lost
  }

  /// Another pane is selected: the composer gives the keyboard up, and its field the cursor with it.
  func leave(_ paneId: String) {
    carets[paneId]?.keep(in: text(for: paneId))
    if hadFocus(paneId) { left.insert(paneId) }
  }

  /// Whether the composer had the keyboard when it went away, or when another pane was selected.
  func hadFocus(_ paneId: String) -> Bool { composersWithFocus.contains(paneId) }

  /// The same, and takes the note back.
  func takeFocus(for paneId: String) -> Bool {
    left.remove(paneId)
    return composersWithFocus.remove(paneId) != nil
  }
}
