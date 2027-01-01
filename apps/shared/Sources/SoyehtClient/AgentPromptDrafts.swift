import Foundation
import Observation
import SoyehtProtocol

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
  static let fileName = "composer-drafts.json"
  static let unreadableFileName = "composer-drafts.unreadable.json"
  private static let maxPersistedCount = 100
  private static let saveDelay = Duration.milliseconds(500)

  struct SentFiles {
    let files: [AgentAttachmentDraft]
    let web: AgentWebAttachmentDraft?
    var typed: String? = nil
  }

  private struct RestoredPrompt {
    let order: UInt64
    let text: String
    let fileIds: Set<UUID>
  }

  private struct KeptFiles {
    let sent: SentFiles
    let order: UInt64
  }

  private struct ElicitationDraft: Equatable {
    let requestId: String
    var values: [String: String]
  }

  private enum UnreadableFile {
    case none
    /// `keep(in:)` could not read the file; nothing is written until the person types.
    case untouched
    /// The person has typed; move the unreadable file aside before the first write.
    case pendingRename
  }

  private var texts: [String: String] = [:]
  private var elicitations: [String: ElicitationDraft] = [:]
  /// Prompts on their way: the file has them until the engine does, so a quit loses none.
  @ObservationIgnored private var inFlight: [String: [(id: UUID, text: String)]] = [:]
  @ObservationIgnored private var fileURL: URL?
  @ObservationIgnored private var dirty = false
  @ObservationIgnored private var unreadableFile: UnreadableFile = .none
  @ObservationIgnored private var writeFailureLogged = false
  @ObservationIgnored private var lastWritten: [String: String]?
  @ObservationIgnored private var saveTask: Task<Void, Never>?
  /// Not observed: a view asks for the pane's attachments while it is built, and the object
  /// is observable on its own.
  @ObservationIgnored private var staged: [String: AgentComposerAttachments] = [:]
  /// What went with the messages this client sent and that still wait in a pane's queue, by
  /// pane and prompt: the engine gives back their text only.
  @ObservationIgnored private var queued: [String: [String: KeptFiles]] = [:]
  @ObservationIgnored private var nextOrder: UInt64 = 0
  @ObservationIgnored private var restored: [String: [RestoredPrompt]] = [:]
  /// The panes whose composer had the keyboard when its view went away, or when a pane beside it
  /// was selected. The keyboard goes back to the composer that had it.
  @ObservationIgnored private var composersWithFocus: Set<String> = []
  /// Of those, the ones that were left and have not said yet that they lost the keyboard: that comes
  /// a moment later, when the person can be back.
  @ObservationIgnored private var left: Set<String> = []
  @ObservationIgnored private var carets: [String: AgentComposerCaret] = [:]

  /// How long a write that failed, as on a full disk, waits before it is tried again.
  @ObservationIgnored private let retryDelay: Duration

  init(retryDelay: Duration = .seconds(30)) {
    self.retryDelay = retryDelay
  }

  /// Reads kept drafts from `directory` and writes later changes there without creating it.
  public func keep(in directory: URL) {
    let url = directory.appending(path: Self.fileName)
    fileURL = url
    saveTask?.cancel()
    saveTask = nil
    dirty = false
    writeFailureLogged = false
    guard FileManager.default.fileExists(atPath: url.path) else {
      unreadableFile = .none
      lastWritten = [:]
      return
    }
    do {
      let loaded = try JSONDecoder().decode([String: String].self, from: Data(contentsOf: url))
      unreadableFile = .none
      lastWritten = loaded
      for (paneId, text) in loaded where !text.isEmpty && texts[paneId] == nil {
        texts[paneId] = text
      }
    } catch {
      unreadableFile = .untouched
      lastWritten = nil
      ClientDiagnostics.failed("composer_drafts_unreadable", kind: error)
    }
  }

  /// Writes pending draft changes to disk at once.
  public func flush() {
    saveTask?.cancel()
    saveTask = nil
    guard dirty, unreadableFile != .untouched, let url = fileURL else { return }
    let payload = persistedTexts()
    if payload == lastWritten {
      dirty = false
      return
    }
    do {
      let data = try JSONEncoder().encode(payload)
      if unreadableFile == .pendingRename {
        try preserveUnreadableFile(at: url)
        unreadableFile = .none
      }
      try writeOwnerOnly(data, to: url, createDirectory: false)
      dirty = false
      writeFailureLogged = false
      lastWritten = payload
    } catch {
      if !writeFailureLogged {
        writeFailureLogged = true
        ClientDiagnostics.failed("composer_drafts_not_saved", kind: error)
      }
      scheduleSave(after: retryDelay)
    }
  }

  /// Moves an unreadable draft file beside itself so the first write does not destroy it.
  private func preserveUnreadableFile(at url: URL) throws {
    let backup = url.deletingLastPathComponent().appending(path: Self.unreadableFileName)
    if rename(url.path, backup.path) != 0, errno != ENOENT {
      throw POSIXError(POSIXErrorCode(rawValue: errno) ?? .EIO)
    }
  }

  func text(for paneId: String) -> String { texts[paneId] ?? "" }

  func set(_ text: String, for paneId: String) {
    let next = text.isEmpty ? nil : text
    guard texts[paneId] != next else { return }
    texts[paneId] = next
    if unreadableFile == .untouched { unreadableFile = .pendingRename }
    noteChanged()
  }

  /// Gives `removed`, a message taken out of the queue, back to a composer that holds no text,
  /// with the files that went with it.
  func takeBack(_ removed: String, with sent: SentFiles?, for paneId: String, client: EngineClient)
  {
    guard text(for: paneId).trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return }
    restored[paneId] = nil
    set(sent?.typed ?? removed, for: paneId)
    if let sent { restore(sent, to: paneId, client: client) }
  }

  func sentFiles(with promptId: String, in paneId: String) -> SentFiles? {
    queued[paneId]?[promptId]?.sent
  }

  func keep(_ sent: SentFiles, with promptId: String, in paneId: String) {
    guard !sent.files.isEmpty || sent.web != nil else { return }
    nextOrder &+= 1
    queued[paneId, default: [:]][promptId] = KeptFiles(sent: sent, order: nextOrder)
  }

  /// The files of a message that left the queue of `paneId` are let go. When `knownThrough` is
  /// set, messages kept after that point cannot be in this reading yet and keep their files.
  func queueHolds(_ promptIds: [String], in paneId: String, knownThrough: UInt64? = nil) {
    let held = Set(promptIds)
    queued[paneId] = queued[paneId]?.filter { id, kept in
      held.contains(id) || knownThrough.map { kept.order > $0 } ?? false
    }
  }

  func elicitationValues(for paneId: String, requestId: String) -> [String: String] {
    guard let draft = elicitations[paneId], draft.requestId == requestId else { return [:] }
    return draft.values
  }

  func setElicitationValue(
    _ value: String, for paneId: String, requestId: String, key: String
  ) {
    var values =
      elicitations[paneId]?.requestId == requestId ? (elicitations[paneId]?.values ?? [:]) : [:]
    values[key] = value.isEmpty ? nil : value
    let next = values.isEmpty ? nil : ElicitationDraft(requestId: requestId, values: values)
    guard elicitations[paneId] != next else { return }
    elicitations[paneId] = next
  }

  /// Forgets the drafts of panes this computer's engine no longer has. Only where drafts are kept
  /// in a file: the iPhone's drafts are of every Mac it is paired with, not of one snapshot.
  func retainOnly(_ paneIds: Set<String>) {
    guard fileURL != nil else { return }
    var removed = false
    for paneId in texts.keys where !paneIds.contains(paneId) {
      texts.removeValue(forKey: paneId)
      removed = true
    }
    for paneId in inFlight.keys where !paneIds.contains(paneId) {
      inFlight.removeValue(forKey: paneId)
      removed = true
    }
    for paneId in elicitations.keys where !paneIds.contains(paneId) {
      elicitations.removeValue(forKey: paneId)
    }
    staged = staged.filter { paneIds.contains($0.key) }
    queued = queued.filter { paneIds.contains($0.key) }
    restored = restored.filter { paneIds.contains($0.key) }
    carets = carets.filter { paneIds.contains($0.key) }
    composersWithFocus.formIntersection(paneIds)
    left.formIntersection(paneIds)
    if removed { noteChanged() }
  }

  /// The files attached to the pane's next prompt, the same object for as long as the pane lives.
  func attachments(
    for paneId: String, linkHostFiles: Bool, others: (() -> (count: Int, bytes: Int))? = nil
  ) -> AgentComposerAttachments {
    if let kept = staged[paneId] {
      if let others { kept.others = others }
      return kept
    }
    let created = AgentComposerAttachments(linkHostFiles: linkHostFiles)
    if let others { created.others = others }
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
    guard client.connected, !text.isEmpty,
      !HarnessSwitchModel.isSwitching(client.agentPanes[paneId]?.harnessSwitch)
    else { return false }
    let flight = UUID()
    nextOrder &+= 1
    let order = nextOrder
    inFlight[paneId, default: []].append((flight, typed))
    texts[paneId] = nil
    restored[paneId] = nil
    noteChanged()
    beforeSend()
    let sent = (
      prompt: expanding(text),
      with: SentFiles(
        files: attachments(for: paneId, linkHostFiles: client.sharesHostFiles).take(),
        web: client.agentWebDrafts.removeValue(forKey: paneId),
        typed: typed)
    )
    Task {
      do {
        let promptId = try await client.deliverPrompt(
          paneId, text: sent.prompt, attachments: sent.with.files, web: sent.with.web)
        if let promptId, client.panes.contains(where: { $0.paneId == paneId }) {
          keep(sent.with, with: promptId, in: paneId)
        }
      } catch {
        finishFlight(flight, for: paneId)
        restore(order: order, typed: typed, sent.with, to: paneId, client: client)
        client.tell(error)
        return
      }
      finishFlight(flight, for: paneId)
      let knownThrough = nextOrder
      do {
        try await client.loadAgentPane(paneId, replacing: false)
        // A message that did not have to wait is in no queue.
        queueHolds(
          client.agentPanes[paneId]?.queue.map(\.promptId) ?? [], in: paneId,
          knownThrough: knownThrough)
      } catch {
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

  /// Puts a refused prompt back in its composer, in the order it was sent and in front of
  /// whatever was typed since.
  private func restore(
    order: UInt64, typed: String, _ sent: SentFiles, to paneId: String, client: EngineClient
  ) {
    guard client.panes.contains(where: { $0.paneId == paneId }) else { return }
    let since = text(for: paneId)
    var prior = restored[paneId] ?? []
    let tail: String
    if prior.isEmpty {
      tail = since
    } else {
      let prefix = prior.map(\.text).joined(separator: "\n\n")
      if since == prefix {
        tail = ""
      } else if since.hasPrefix(prefix + "\n\n") {
        tail = String(since.dropFirst(prefix.count + 2))
      } else {
        prior = []
        tail = since
      }
    }
    let insertAt = prior.firstIndex { $0.order > order } ?? prior.endIndex
    let beforeFileIds = Set(prior[..<insertAt].flatMap(\.fileIds))
    prior.insert(
      RestoredPrompt(order: order, text: typed, fileIds: Set(sent.files.map(\.id))),
      at: insertAt)
    restored[paneId] = prior
    let combined = prior.map(\.text).joined(separator: "\n\n")
    let blank = tail.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    set(blank ? combined : combined + "\n\n" + tail, for: paneId)
    restore(sent, after: beforeFileIds, to: paneId, client: client)
  }

  private func restore(
    _ sent: SentFiles, after beforeFileIds: Set<UUID> = [], to paneId: String, client: EngineClient
  ) {
    client.restoreWebAttachmentDraft(sent.web, for: paneId)
    attachments(for: paneId, linkHostFiles: client.sharesHostFiles).restore(
      sent.files, after: beforeFileIds)
  }

  func discard(_ paneId: String) {
    let hadText = texts.removeValue(forKey: paneId) != nil
    let hadFlight = inFlight.removeValue(forKey: paneId) != nil
    elicitations.removeValue(forKey: paneId)
    staged[paneId] = nil
    queued[paneId] = nil
    restored[paneId] = nil
    _ = takeFocus(for: paneId)
    carets[paneId] = nil
    if hadText || hadFlight { noteChanged() }
  }

  private func finishFlight(_ flight: UUID, for paneId: String) {
    guard var list = inFlight[paneId] else { return }
    let before = list.count
    list.removeAll { $0.id == flight }
    guard list.count != before else { return }
    inFlight[paneId] = list.isEmpty ? nil : list
    noteChanged()
  }

  private func noteChanged() {
    guard fileURL != nil, unreadableFile != .untouched else { return }
    dirty = true
    scheduleSave(after: Self.saveDelay)
  }

  private func scheduleSave(after delay: Duration) {
    saveTask?.cancel()
    saveTask = Task { [weak self] in
      do { try await Task.sleep(for: delay) } catch { return }
      self?.flush()
    }
  }

  private func persistedTexts() -> [String: String] {
    var merged: [String: String] = [:]
    for paneId in Set(texts.keys).union(inFlight.keys) {
      var parts = (inFlight[paneId] ?? []).map(\.text)
      if let typed = texts[paneId], !typed.isEmpty { parts.append(typed) }
      let combined = parts.joined(separator: "\n\n")
      if !combined.isEmpty, combined.utf8.count <= ProtocolLimits.promptBytes {
        merged[paneId] = combined
      }
    }
    guard merged.count > Self.maxPersistedCount else { return merged }
    let kept = Set(merged.keys.sorted().prefix(Self.maxPersistedCount))
    return merged.filter { kept.contains($0.key) }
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
