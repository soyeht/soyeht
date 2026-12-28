import Foundation
import SoyehtProtocol
import Testing

@testable import SoyehtClient

@MainActor @Test func aDraftIsKeptPerPaneAndAnEmptyOneIsForgotten() {
  let drafts = AgentPromptDrafts()
  drafts.set("write the tests", for: "a")
  drafts.set("and the docs", for: "b")
  #expect(drafts.text(for: "a") == "write the tests")
  #expect(drafts.text(for: "b") == "and the docs")
  drafts.set("", for: "a")
  #expect(drafts.text(for: "a").isEmpty)
  #expect(drafts.text(for: "b") == "and the docs")
  #expect(drafts.text(for: "never typed").isEmpty)
}

@MainActor @Test func aDraftLeavesWithItsPane() throws {
  let client = EngineClient(socket: "/tmp/prompt-drafts.sock")
  let pane = PaneLayoutFixture.pane("draft-pane", workspace: "work", mode: .agent)
  try client.applyPaneCreated(
    PaneCreatedEvent(eventId: "1", at: "2026-11-02T12:00:00Z", pane: pane))
  AgentPromptDrafts.shared.set("half a thought", for: "draft-pane")

  try client.applyPaneEvent(.paneClosed, .object(["paneId": .string("draft-pane")]))

  #expect(AgentPromptDrafts.shared.text(for: "draft-pane").isEmpty)
}

@MainActor @Test func attachedFilesSurviveARebuiltComposerAndLeaveWithTheirPane() async throws {
  let drafts = AgentPromptDrafts()
  let first = drafts.attachments(for: "a", linkHostFiles: false)
  first.attach(data: Data("notes".utf8), type: .plainText, name: "notes.txt")
  var polls = 0
  while first.items.isEmpty && polls < 1_000 {
    polls += 1
    try await Task.sleep(for: .milliseconds(10))
  }
  #expect(first.items.count == 1)

  // A rotation or a keyboard builds the pane's view again and asks for its attachments again.
  let again = drafts.attachments(for: "a", linkHostFiles: false)
  #expect(again === first)
  #expect(again.items.map(\.name) == ["notes.txt"])
  #expect(drafts.attachments(for: "b", linkHostFiles: false).items.isEmpty)

  // Sending takes them; the next composer starts empty.
  #expect(again.take().count == 1)
  #expect(drafts.attachments(for: "a", linkHostFiles: false).items.isEmpty)

  first.attach(data: Data("more".utf8), type: .plainText, name: "more.txt")
  while first.items.isEmpty && polls < 2_000 {
    polls += 1
    try await Task.sleep(for: .milliseconds(10))
  }
  drafts.discard("a")
  #expect(drafts.attachments(for: "a", linkHostFiles: false) !== first)
}

func makeDraftFolder() throws -> URL {
  let folder = URL.temporaryDirectory.appending(path: "sn-drafts-\(UUID().uuidString)")
  try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
  return folder
}

/// The drafts a run of the app that keeps them in `folder` starts with.
@MainActor private func openDrafts(in folder: URL) -> AgentPromptDrafts {
  let drafts = AgentPromptDrafts()
  drafts.keep(in: folder)
  return drafts
}

/// Runs `body` with a folder of its own and takes the folder away.
@MainActor private func withDraftFolder(
  _ body: @MainActor (_ folder: URL, _ file: URL) async throws -> Void
) async throws {
  let folder = try makeDraftFolder()
  // ignored: temporary test folder cleanup does not affect the test result
  defer { try? FileManager.default.removeItem(at: folder) }
  try await body(folder, folder.appending(path: AgentPromptDrafts.fileName))
}

@MainActor @Test func aKeptDraftComesBackInANewInstanceAfterFlush() async throws {
  try await withDraftFolder { folder, _ in
    let drafts = openDrafts(in: folder)
    drafts.set("pick this up tomorrow", for: "p1")
    drafts.flush()

    let reloaded = openDrafts(in: folder)
    #expect(reloaded.text(for: "p1") == "pick this up tomorrow")
  }
}

@MainActor @Test func aDraftIsWrittenWithoutFlushAfterTyping() async throws {
  try await withDraftFolder { folder, file in
    let drafts = openDrafts(in: folder)
    drafts.set("written on timer", for: "p1")

    try await waitUntil { FileManager.default.fileExists(atPath: file.path) }
    let reloaded = openDrafts(in: folder)
    #expect(reloaded.text(for: "p1") == "written on timer")
  }
}

@MainActor @Test func aTextInMemoryWinsOverTheFile() async throws {
  try await withDraftFolder { folder, file in
    try JSONEncoder().encode(["a": "from file", "b": "also from file"]).write(to: file)

    let drafts = AgentPromptDrafts()
    drafts.set("already typed", for: "a")
    drafts.keep(in: folder)
    #expect(drafts.text(for: "a") == "already typed")
    #expect(drafts.text(for: "b") == "also from file")
  }
}

@MainActor @Test func aDiscardedPaneIsRemovedFromTheFile() async throws {
  try await withDraftFolder { folder, _ in
    let drafts = openDrafts(in: folder)
    drafts.set("gone soon", for: "p1")
    drafts.flush()
    drafts.discard("p1")
    drafts.flush()

    let reloaded = openDrafts(in: folder)
    #expect(reloaded.text(for: "p1").isEmpty)
  }
}

@MainActor @Test func panesMissingInASnapshotLoseTheirDrafts() async throws {
  try await withDraftFolder { folder, _ in
    let drafts = openDrafts(in: folder)
    drafts.set("still here", for: "alive")
    drafts.set("closed earlier", for: "gone")
    drafts.flush()

    drafts.retainOnly(["alive"])
    drafts.flush()

    let reloaded = openDrafts(in: folder)
    #expect(reloaded.text(for: "alive") == "still here")
    #expect(reloaded.text(for: "gone").isEmpty)
  }
}

@MainActor @Test func theDraftFileHasMode0600AndAMissingFolderIsNotCreated() async throws {
  try await withDraftFolder { folder, file in
    let drafts = openDrafts(in: folder)
    drafts.set("private draft", for: "p1")
    drafts.flush()

    let attrs = try FileManager.default.attributesOfItem(atPath: file.path)
    let mode = (attrs[.posixPermissions] as? NSNumber)?.intValue
    #expect(mode.map { $0 & 0o777 } == 0o600)

    let missing = folder.appending(path: "uninstalled")
    let late = openDrafts(in: missing)
    late.set("after uninstall", for: "p1")
    late.flush()
    #expect(!FileManager.default.fileExists(atPath: missing.path))
  }
}

@MainActor @Test func anUnreadableFileIsLeftAloneUntilSomethingNewIsTyped() async throws {
  try await withDraftFolder { folder, file in
    let garbage = Data("not-json".utf8)
    try garbage.write(to: file)

    let drafts = openDrafts(in: folder)
    drafts.retainOnly(["p1"])
    drafts.discard("p2")
    drafts.flush()
    #expect(try Data(contentsOf: file) == garbage)

    drafts.set("fresh start", for: "p1")
    drafts.flush()
    let backup = folder.appending(path: AgentPromptDrafts.unreadableFileName)
    #expect(try Data(contentsOf: backup) == garbage)
    let reloaded = openDrafts(in: folder)
    #expect(reloaded.text(for: "p1") == "fresh start")
  }
}

@MainActor @Test func preservingAnUnreadableFileReplacesAnOlderBackup() async throws {
  try await withDraftFolder { folder, file in
    let backup = folder.appending(path: AgentPromptDrafts.unreadableFileName)
    try Data("older".utf8).write(to: backup)
    let newer = Data("newer-corrupt".utf8)
    try newer.write(to: file)

    let drafts = openDrafts(in: folder)
    drafts.set("kept", for: "p1")
    drafts.flush()
    #expect(try Data(contentsOf: backup) == newer)
    #expect(openDrafts(in: folder).text(for: "p1") == "kept")
  }
}

@MainActor @Test func aFailedRenameLeavesTheUnreadableFileUntouched() async throws {
  try await withDraftFolder { folder, file in
    let garbage = Data("do-not-lose".utf8)
    try garbage.write(to: file)
    // A directory at the backup path makes `rename` fail while the folder stays writable.
    let backup = folder.appending(path: AgentPromptDrafts.unreadableFileName)
    try FileManager.default.createDirectory(at: backup, withIntermediateDirectories: true)

    let drafts = openDrafts(in: folder)
    drafts.set("typed", for: "p1")
    drafts.flush()
    #expect(try Data(contentsOf: file) == garbage)

    try FileManager.default.removeItem(at: backup)
    drafts.flush()
    #expect(try Data(contentsOf: backup) == garbage)
    #expect(openDrafts(in: folder).text(for: "p1") == "typed")
  }
}

@MainActor @Test func aTextOverTheLimitIsNotWritten() async throws {
  try await withDraftFolder { folder, _ in
    let drafts = openDrafts(in: folder)
    let huge = String(repeating: "a", count: ProtocolLimits.promptBytes + 1)
    drafts.set(huge, for: "big")
    drafts.set("small", for: "ok")
    drafts.flush()

    #expect(drafts.text(for: "big") == huge)
    let reloaded = openDrafts(in: folder)
    #expect(reloaded.text(for: "big").isEmpty)
    #expect(reloaded.text(for: "ok") == "small")
  }
}

@MainActor @Test func aSnapshotOfOneMacLeavesTheDraftsAPhoneHasForAnother() {
  let drafts = AgentPromptDrafts()
  drafts.set("for the other Mac", for: "elsewhere")
  let caret = drafts.caret(for: "elsewhere")
  let files = drafts.attachments(for: "elsewhere", linkHostFiles: false)
  drafts.keepFocus(true, for: "elsewhere", selected: true)
  drafts.retainOnly(["here"])
  #expect(drafts.text(for: "elsewhere") == "for the other Mac")
  #expect(drafts.caret(for: "elsewhere") === caret)
  #expect(drafts.attachments(for: "elsewhere", linkHostFiles: false) === files)
  #expect(drafts.hadFocus("elsewhere"))
}

@MainActor @Test func retainOnlyDropsCaretAttachmentsAndFocusOfGonePanes() async throws {
  try await withDraftFolder { folder, _ in
    let drafts = openDrafts(in: folder)
    let aliveCaret = drafts.caret(for: "alive")
    let goneCaret = drafts.caret(for: "gone")
    let aliveFiles = drafts.attachments(for: "alive", linkHostFiles: false)
    let goneFiles = drafts.attachments(for: "gone", linkHostFiles: false)
    drafts.keepFocus(true, for: "alive", selected: true)
    drafts.keepFocus(true, for: "gone", selected: true)

    drafts.retainOnly(["alive"])

    #expect(drafts.caret(for: "alive") === aliveCaret)
    #expect(drafts.caret(for: "gone") !== goneCaret)
    #expect(drafts.attachments(for: "alive", linkHostFiles: false) === aliveFiles)
    #expect(drafts.attachments(for: "gone", linkHostFiles: false) !== goneFiles)
    #expect(drafts.hadFocus("alive") && !drafts.hadFocus("gone"))
  }
}
