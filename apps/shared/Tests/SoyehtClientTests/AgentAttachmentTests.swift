import CoreGraphics
import Foundation
import ImageIO
import SoyehtProtocol
import Testing
import UniformTypeIdentifiers

@testable import SoyehtClient

#if os(macOS)
  import AppKit
#endif

private func picture(width: Int, height: Int, as type: UTType, noise: Bool = false) throws -> Data {
  let context = try #require(
    CGContext(
      data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: 0,
      space: CGColorSpaceCreateDeviceRGB(),
      bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
  context.setFillColor(CGColor(red: 0.2, green: 0.4, blue: 0.6, alpha: 1))
  context.fill(CGRect(x: 0, y: 0, width: width, height: height))
  if noise {
    var generator = SystemRandomNumberGenerator()
    for _ in 0..<(width * height / 50) {
      context.setFillColor(
        CGColor(
          red: .random(in: 0...1, using: &generator), green: .random(in: 0...1, using: &generator),
          blue: .random(in: 0...1, using: &generator), alpha: 1))
      context.fill(
        CGRect(
          x: Int.random(in: 0..<width, using: &generator),
          y: Int.random(in: 0..<height, using: &generator), width: 6, height: 6))
    }
  }
  let image = try #require(context.makeImage())
  let output = NSMutableData()
  let destination = try #require(
    CGImageDestinationCreateWithData(output, type.identifier as CFString, 1, nil))
  CGImageDestinationAddImage(destination, image, nil)
  #expect(CGImageDestinationFinalize(destination))
  return output as Data
}

private func pixelSize(_ data: Data) throws -> Int {
  let source = try #require(CGImageSourceCreateWithData(data as CFData, nil))
  let properties = try #require(
    CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as? [CFString: Any])
  return max(
    properties[kCGImagePropertyPixelWidth] as? Int ?? 0,
    properties[kCGImagePropertyPixelHeight] as? Int ?? 0)
}

private func temporaryFile(_ name: String, contents: Data) throws -> URL {
  let directory = FileManager.default.temporaryDirectory.appendingPathComponent(
    "attachments-\(UUID().uuidString)")
  try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
  let url = directory.appendingPathComponent(name)
  try contents.write(to: url)
  return url.resolvingSymlinksInPath()
}

/// Staging finishes off the main actor.
@MainActor private func waitForAttachments(_ composer: AgentComposerAttachments, count: Int)
  async throws
{
  await settle { composer.items.count >= count }
}

private func draft(bytes: Int, name: String = "file.bin") -> AgentAttachmentDraft {
  AgentAttachmentDraft(
    kind: .file, name: name, mimeType: "application/octet-stream", byteCount: bytes,
    source: .bytes(Data(count: bytes)))
}

@Test func attachmentListEnforcesCountFileAndTotalLimitsWithClearMessages() throws {
  var list = AgentAttachmentList()
  for _ in 0..<ProtocolLimits.promptAttachments {
    try list.add(
      AgentAttachmentDraft(
        kind: .file, name: "linked.pdf", mimeType: "application/pdf", byteCount: 50_000_000,
        source: .hostFile("/tmp/linked.pdf")))
  }
  #expect(throws: AgentAttachmentRejection.tooMany) { try list.add(draft(bytes: 1)) }
  #expect(AgentAttachmentRejection.tooMany.message.contains("20"))

  var sized = AgentAttachmentList()
  let big = draft(bytes: ProtocolLimits.promptAttachmentBytes + 1, name: "big.bin")
  #expect(throws: AgentAttachmentRejection.tooLarge(name: "big.bin")) { try sized.add(big) }
  #expect(
    AgentAttachmentRejection.tooLarge(name: "big.bin").message == "big.bin is larger than 10 MB.")
  try sized.add(draft(bytes: ProtocolLimits.promptAttachmentBytes))
  try sized.add(draft(bytes: ProtocolLimits.promptAttachmentBytes))
  #expect(throws: AgentAttachmentRejection.totalTooLarge) { try sized.add(draft(bytes: 1)) }
  #expect(throws: AgentAttachmentRejection.empty(name: "empty.bin")) {
    try sized.add(draft(bytes: 0, name: "empty.bin"))
  }
  let first = try #require(sized.items.first)
  sized.remove(first.id)
  #expect(sized.items.count == 1)
}

@Test func draftsDescribeUploadsWithFramesAndHostFilesByPath() throws {
  let upload = AgentAttachmentDraft(
    kind: .image, name: "shot.png", mimeType: "image/png", byteCount: 3,
    source: .bytes(Data([1, 2, 3])), thumbnail: Data([9]))
  let (attachment, frame) = upload.wire()
  let reference = try #require(frame?.reference)
  #expect(attachment.attachmentId == upload.id.uuidString.lowercased())
  #expect(reference.attachmentId == attachment.attachmentId)
  #expect(attachment.bytes == "3" && reference.bytes == "3")
  #expect(attachment.thumbnail == Data([9]).base64EncodedString())
  #expect(attachment.path == nil && attachment.data == nil)

  let linked = AgentAttachmentDraft(
    kind: .file, name: "report.pdf", mimeType: "application/pdf", byteCount: 2_048,
    source: .hostFile("/Users/example/report.pdf"))
  let (pathAttachment, noFrame) = linked.wire()
  #expect(noFrame == nil)
  #expect(pathAttachment.path == "/Users/example/report.pdf")
  #expect(pathAttachment.attachmentId == nil && pathAttachment.bytes == "2048")

  let web = AgentWebAttachmentDraft(
    sourcePaneId: "web", package: WebElementPackage(url: "u", title: "t", elements: []),
    images: [
      WebHostAttachment(
        reference: AttachmentRef(
          attachmentId: "00112233-4455-4677-8899-aabbccddeeff", mimeType: "image/png",
          name: "element.png", bytes: "1"), bytes: Data([7]))
    ])
  let (all, frames) = EngineClient.promptAttachments(web: web, drafts: [upload, linked])
  #expect(all.map(\.name) == ["element.png", "shot.png", "report.pdf"])
  #expect(all.first?.kind == .image)
  #expect(frames.count == 2)
}

@Test func filesAreLinkedOnTheEngineMacAndSentAsBytesFromADevice() throws {
  let pdf = try temporaryFile("Report Q3.pdf", contents: Data("%PDF-1.7".utf8))
  let linked = try AgentAttachmentStaging.file(at: pdf, linkHostFiles: true)
  #expect(linked.kind == .file && linked.mimeType == "application/pdf")
  #expect(linked.source == .hostFile(pdf.standardizedFileURL.path))
  #expect(linked.byteCount == 8)

  let sent = try AgentAttachmentStaging.file(at: pdf, linkHostFiles: false)
  #expect(sent.source == .bytes(Data("%PDF-1.7".utf8)))

  let notes = try temporaryFile("notes.md", contents: Data("# Notes".utf8))
  #expect(try AgentAttachmentStaging.file(at: notes, linkHostFiles: true).kind == .text)
  #expect(
    throws: AgentAttachmentRejection.folder(
      name: notes.deletingLastPathComponent().lastPathComponent)
  ) {
    try AgentAttachmentStaging.file(at: notes.deletingLastPathComponent(), linkHostFiles: true)
  }
}

@Test func imageFilesAreAlwaysSentAsPreparedBytesWithAThumbnail() throws {
  let url = try temporaryFile(
    "diagram.png", contents: try picture(width: 400, height: 300, as: .png))
  let image = try AgentAttachmentStaging.file(at: url, linkHostFiles: true)
  #expect(image.kind == .image && image.mimeType == "image/png" && image.name == "diagram.png")
  guard case .bytes(let bytes) = image.source else {
    Issue.record("an image is sent as bytes")
    return
  }
  #expect(bytes == (try Data(contentsOf: url)), "an inline-ready PNG is sent unchanged")
  let thumbnail = try #require(image.thumbnail)
  #expect(thumbnail.count <= ProtocolLimits.promptAttachmentThumbnailBytes)
  #expect(try pixelSize(thumbnail) <= AgentAttachmentStaging.thumbnailPixels)
}

@Test func tiffAndOversizedImagesAreReencodedForTheAgent() throws {
  let tiff = try picture(width: 300, height: 200, as: .tiff)
  let converted = try #require(try AgentAttachmentStaging.prepareImageData(tiff, name: nil))
  #expect(["image/png", "image/jpeg"].contains(converted.mimeType))
  #expect(converted.name.hasPrefix("Pasted image."))
  #expect(converted.name.hasSuffix(converted.mimeType == "image/png" ? ".png" : ".jpeg"))

  let large = try picture(width: 3_000, height: 2_000, as: .png, noise: true)
  let prepared = try #require(try AgentAttachmentStaging.prepareImageData(large, name: "big.png"))
  guard case .bytes(let bytes) = prepared.source else {
    Issue.record("an image is sent as bytes")
    return
  }
  #expect(try pixelSize(bytes) <= AgentAttachmentStaging.maximumImagePixels)
  #expect(bytes.count <= AgentAttachmentStaging.maximumImageBytes)
  #expect(prepared.name.hasPrefix("big."))
  #expect(try AgentAttachmentStaging.prepareImageData(Data("not an image".utf8), name: nil) == nil)
}

@Test func pasteAttachesFilesAndImagesAndLeavesTextToTheTextView() throws {
  let png = try picture(width: 40, height: 30, as: .png)
  let screenshot = AgentPasteboardContent(image: .init(data: png, type: .png))
  #expect(screenshot.offersAttachments)
  let drafts = screenshot.drafts(linkHostFiles: true).compactMap { try? $0.get() }
  #expect(drafts.map(\.mimeType) == ["image/png"])

  let copied = try temporaryFile("copied.pdf", contents: Data("%PDF".utf8))
  let finder = AgentPasteboardContent(
    fileURLs: [copied], image: .init(data: png, type: .tiff), hasText: true)
  #expect(finder.offersAttachments, "Finder copies a name and an icon with the file")
  let files = finder.drafts(linkHostFiles: true).compactMap { try? $0.get() }
  #expect(files.map(\.name) == ["copied.pdf"])

  #expect(!AgentPasteboardContent(hasText: true).offersAttachments)
  #expect(
    !AgentPasteboardContent(image: .init(data: png, type: .png), hasText: true).offersAttachments)
  #expect(AgentPasteboardContent(hasText: true).drafts(linkHostFiles: true).isEmpty)
  let broken = AgentPasteboardContent(image: .init(data: Data([1]), type: .png))
  #expect(broken.drafts(linkHostFiles: true).first.map { (try? $0.get()) == nil } == true)
}

@Test func writingPasteUsesAttachmentRuleWhileDropKeepsImageAndNoticesExtras() throws {
  let png = try picture(width: 20, height: 20, as: .png)
  let cell = AgentPasteboardContent(image: .init(data: png, type: .png), hasText: true)
  #expect(!cell.takesWritingImage(isDrop: false))
  #expect(cell.takesWritingImage(isDrop: true))
  let shot = AgentPasteboardContent(image: .init(data: png, type: .png))
  #expect(shot.takesWritingImage(isDrop: false))
  let one = AgentPasteboardContent(
    fileURLs: [URL(fileURLWithPath: "/tmp/a.png"), URL(fileURLWithPath: "/tmp/b.txt")],
    hasText: true)
  #expect(one.takesWritingImage(isDrop: false))
  #expect(one.extraWritingImagesNotice == nil)
  let two = AgentPasteboardContent(
    fileURLs: [URL(fileURLWithPath: "/tmp/a.png"), URL(fileURLWithPath: "/tmp/b.jpg")])
  #expect(two.extraWritingImagesNotice == "Only the first of 2 images was inserted.")
}

@Test func attachmentChipsDescribeKindSizeAndThumbnail() {
  let sent = PromptAttachment(
    kind: .file, name: "report.pdf", mimeType: "application/pdf", bytes: "2048",
    path: "/tmp/report.pdf", thumbnail: Data([1, 2]).base64EncodedString())
  let chip = AgentAttachmentPresentation(attachment: sent, index: 0)
  #expect(chip.systemImage == "doc.richtext")
  #expect(chip.detail.hasPrefix("PDF · "))
  #expect(chip.thumbnail == Data([1, 2]))
  #expect(AgentAttachmentPresentation.systemImage(kind: .image, mimeType: "image/png") == "photo")
  #expect(AgentAttachmentPresentation.detail(mimeType: "image/svg+xml", bytes: 0) == "SVG")
}

#if os(macOS)
  @MainActor @Test func macPasteboardImagesAndFileURLsBecomeAttachments() throws {
    let pasteboard = NSPasteboard(name: NSPasteboard.Name("soyeht-test-\(UUID().uuidString)"))
    defer { pasteboard.releaseGlobally() }

    let tiff = try picture(width: 64, height: 48, as: .tiff)
    pasteboard.clearContents()
    pasteboard.setData(tiff, forType: .tiff)
    let copiedImage = AgentPasteboardContent(pasteboard: pasteboard)
    #expect(copiedImage.image?.type == .tiff && copiedImage.offersAttachments)
    let converted = try #require(try copiedImage.drafts(linkHostFiles: true).first?.get())
    #expect(converted.kind == .image && converted.mimeType != "image/tiff")

    let png = try picture(width: 64, height: 48, as: .png)
    pasteboard.clearContents()
    pasteboard.setData(png, forType: .png)
    pasteboard.setData(tiff, forType: .tiff)
    #expect(AgentPasteboardContent(pasteboard: pasteboard).image?.type == .png)

    let file = try temporaryFile("from finder.txt", contents: Data("text".utf8))
    pasteboard.clearContents()
    pasteboard.writeObjects([file as NSURL])
    pasteboard.setString("from finder.txt", forType: .string)
    let finder = AgentPasteboardContent(pasteboard: pasteboard)
    #expect(finder.fileURLs.map(\.standardizedFileURL) == [file.standardizedFileURL])
    #expect(finder.offersAttachments)
    let linked = try #require(try finder.drafts(linkHostFiles: true).first?.get())
    #expect(linked.source == .hostFile(file.standardizedFileURL.path) && linked.kind == .text)

    pasteboard.clearContents()
    pasteboard.setString("just words", forType: .string)
    #expect(!AgentPasteboardContent(pasteboard: pasteboard).offersAttachments)
  }

  private final class SpyFieldEditor: NSTextView {
    var textPasteCount = 0
    override var isFieldEditor: Bool {
      get { true }
      set {}
    }
    override func readSelection(from pboard: NSPasteboard) -> Bool {
      textPasteCount += 1
      return true
    }
  }

  @MainActor @Test func composerFieldEditorPastesAttachmentsAndLeavesTextAndOtherFieldsAlone()
    async throws
  {
    let pasteboard = NSPasteboard(name: NSPasteboard.Name("soyeht-test-\(UUID().uuidString)"))
    defer { pasteboard.releaseGlobally() }

    let window = hiddenWindow(width: 400, height: 260)
    defer { window.close() }
    let content = try #require(window.contentView)
    let own = NSTextField(frame: NSRect(x: 20, y: 20, width: 300, height: 30))
    let other = NSTextField(frame: NSRect(x: 20, y: 100, width: 300, height: 30))
    let secret = NSSecureTextField(frame: NSRect(x: 20, y: 180, width: 300, height: 30))
    let place = NSView(frame: own.frame)
    for view in [place, own, other, secret] { content.addSubview(view) }

    let composer = AgentComposerAttachments(linkHostFiles: true)
    // The composer of a hidden pane in the same place, which has no keyboard.
    let behind = NSView(frame: own.frame)
    content.addSubview(behind)
    let hidden = AgentComposerAttachments(linkHostFiles: true)
    AgentComposerPaste.register(behind, isFocused: false, attachments: hidden)
    AgentComposerPaste.register(place, isFocused: true, attachments: composer)
    defer { for view in [behind, place] { AgentComposerPaste.unregister(view) } }

    func withPasteboard<T>(_ body: () throws -> T) rethrows -> T {
      let previous = AgentComposerPaste.pasteboard
      AgentComposerPaste.pasteboard = { pasteboard }
      defer { AgentComposerPaste.pasteboard = previous }
      return try body()
    }

    let pasteItem = NSMenuItem(
      title: "Paste", action: #selector(NSText.paste(_:)), keyEquivalent: "v")
    let png = try picture(width: 24, height: 24, as: .png)
    pasteboard.clearContents()
    pasteboard.setData(png, forType: .png)

    #expect(window.makeFirstResponder(own))
    let editor = try #require(own.currentEditor() as? NSTextView)
    try withPasteboard {
      #expect(editor.validateUserInterfaceItem(pasteItem))
      #expect(editor.validateMenuItem(pasteItem))
      editor.paste(pasteItem)
    }
    try await waitForAttachments(composer, count: 1)
    #expect(composer.items.map(\.kind) == [.image])
    #expect(editor.string.isEmpty)

    let file = try temporaryFile("pasted.txt", contents: Data("hello".utf8))
    pasteboard.clearContents()
    pasteboard.writeObjects([file as NSURL])
    pasteboard.setString("pasted.txt", forType: .string)
    withPasteboard { editor.paste(pasteItem) }
    try await waitForAttachments(composer, count: 2)
    #expect(composer.items.last?.name == "pasted.txt")
    #expect(editor.string.isEmpty)

    let spy = SpyFieldEditor(frame: own.bounds)
    own.addSubview(spy)
    pasteboard.clearContents()
    pasteboard.setString("plain words", forType: .string)
    withPasteboard { spy.paste(pasteItem) }
    #expect(spy.textPasteCount == 1)
    #expect(composer.items.count == 2)

    pasteboard.clearContents()
    pasteboard.setData(png, forType: .png)
    withPasteboard { spy.paste(pasteItem) }
    try await waitForAttachments(composer, count: 3)
    #expect(spy.textPasteCount == 1)

    for field in [other, secret] {
      #expect(window.makeFirstResponder(field))
      let fieldEditor = try #require(field.currentEditor() as? NSTextView)
      withPasteboard {
        #expect(!AgentComposerPaste.canPasteAttachment(in: fieldEditor))
        #expect(!AgentComposerPaste.paste(in: fieldEditor))
      }
    }
    let plainView = NSTextView(frame: own.frame)
    content.addSubview(plainView)
    withPasteboard {
      #expect(!AgentComposerPaste.canPasteAttachment(in: plainView))
      #expect(!AgentComposerPaste.paste(in: plainView))
    }
    #expect(composer.items.count == 3)
    #expect(hidden.items.isEmpty)
  }

  @MainActor @Test func composerPasteAddsChipsAndTakeEmptiesIt() async throws {
    let composer = AgentComposerAttachments(linkHostFiles: true)
    let png = try picture(width: 20, height: 20, as: .png)
    #expect(composer.paste(AgentPasteboardContent(image: .init(data: png, type: .png))))
    #expect(!composer.paste(AgentPasteboardContent(hasText: true)))
    try await waitForAttachments(composer, count: 1)
    #expect(composer.items.count == 1)
    #expect(composer.take().count == 1)
    #expect(composer.items.isEmpty)
  }

  @Test func fileReferenceURLBecomesItsRealPath() throws {
    let file = try temporaryFile("reference.pdf", contents: Data("%PDF-1.7".utf8))
    let refURL = (file as NSURL).fileReferenceURL()
    let unwrapped = try #require(refURL)
    let staged = try AgentAttachmentStaging.file(at: unwrapped, linkHostFiles: true)
    #expect(staged.name == "reference.pdf")
    #expect(staged.source == .hostFile(file.standardizedFileURL.path))
  }

  @Test func finderAliasResolvesItsTargetOrRefusesFoldersAndBrokenTargets() throws {
    let target = try temporaryFile("real.txt", contents: Data("hello".utf8))
    let dir = target.deletingLastPathComponent()
    let alias = dir.appendingPathComponent("real-alias")
    let bookmark = try target.bookmarkData(
      options: .suitableForBookmarkFile, includingResourceValuesForKeys: nil, relativeTo: nil)
    try URL.writeBookmarkData(bookmark, to: alias)

    let linked = try AgentAttachmentStaging.file(at: alias, linkHostFiles: true)
    #expect(linked.name == "real-alias")
    #expect(linked.source == .hostFile(target.standardizedFileURL.path))
    let remote = try AgentAttachmentStaging.file(at: alias, linkHostFiles: false)
    #expect(remote.source == .bytes(Data("hello".utf8)))

    let folderAlias = dir.appendingPathComponent("folder-alias")
    let folderBookmark = try dir.bookmarkData(
      options: .suitableForBookmarkFile, includingResourceValuesForKeys: nil, relativeTo: nil)
    try URL.writeBookmarkData(folderBookmark, to: folderAlias)
    #expect(throws: AgentAttachmentRejection.folder(name: "folder-alias")) {
      try AgentAttachmentStaging.file(at: folderAlias, linkHostFiles: true)
    }

    try FileManager.default.removeItem(at: target)
    #expect(throws: AgentAttachmentRejection.unreadable(name: "real-alias")) {
      try AgentAttachmentStaging.file(at: alias, linkHostFiles: true)
    }
  }
#endif

@MainActor @Test func droppedFilesAndImagesAttachButPaneDragsAreLeftAlone() async throws {
  let composer = AgentComposerAttachments(linkHostFiles: true)
  let pane = NSItemProvider()
  pane.registerDataRepresentation(
    forTypeIdentifier: PaneDragTransferPolicy.typeIdentifier, visibility: .ownProcess
  ) { completion in
    completion(Data(), nil)
    return nil
  }
  #expect(!composer.attach(providers: [pane]))
  #expect(!composer.attach(providers: [NSItemProvider(object: "dragged words" as NSString)]))

  let file = try temporaryFile("dropped.pdf", contents: Data("%PDF".utf8))
  let png = try picture(width: 20, height: 20, as: .png)
  let image = NSItemProvider(item: png as NSData, typeIdentifier: UTType.png.identifier)
  let dropped = try #require(NSItemProvider(contentsOf: file))
  #expect(composer.attach(providers: [dropped, image]))
  #expect(composer.isPreparing)
  try await waitForAttachments(composer, count: 2)
  #expect(!composer.isPreparing)
  #expect(composer.items.map(\.kind) == [.file, .image])
  #expect(composer.items.contains { $0.source == .hostFile(file.standardizedFileURL.path) })
}

@MainActor @Test func droppedBatchKeepsOrderAndNoticeAboutRefusedItem() async throws {
  let composer = AgentComposerAttachments(linkHostFiles: true)
  let empty = try temporaryFile("empty.txt", contents: Data())
  let good = try temporaryFile("good.txt", contents: Data("ok".utf8))
  let first = try #require(NSItemProvider(contentsOf: empty))
  let second = try #require(NSItemProvider(contentsOf: good))
  #expect(composer.attach(providers: [first, second]))
  await settle { !composer.isPreparing }
  #expect(composer.items.map(\.name) == ["good.txt"])
  #expect(composer.notice == "empty.txt is empty.")
}

@Test func emptyUnreadableAndPipeFilesAreRefusedWhenAdded() throws {
  let empty = try temporaryFile("empty.txt", contents: Data())
  for link in [true, false] {
    #expect(throws: AgentAttachmentRejection.empty(name: "empty.txt")) {
      try AgentAttachmentStaging.file(at: empty, linkHostFiles: link)
    }
  }
  let secret = try temporaryFile("secret.txt", contents: Data("hi".utf8))
  try FileManager.default.setAttributes([.posixPermissions: 0o000], ofItemAtPath: secret.path)
  defer {
    // ignored: cleanup of temporary test file permissions.
    try? FileManager.default.setAttributes([.posixPermissions: 0o644], ofItemAtPath: secret.path)
  }
  if FileHandle(forReadingAtPath: secret.path) == nil {
    for link in [true, false] {
      #expect(throws: AgentAttachmentRejection.unreadable(name: "secret.txt")) {
        try AgentAttachmentStaging.file(at: secret, linkHostFiles: link)
      }
    }
  }
  let pipeDir = FileManager.default.temporaryDirectory.appendingPathComponent(
    "pipe-\(UUID().uuidString)")
  try FileManager.default.createDirectory(at: pipeDir, withIntermediateDirectories: true)
  let pipe = pipeDir.appendingPathComponent("fifo")
  #expect(mkfifo(pipe.path, 0o600) == 0)
  for link in [true, false] {
    #expect(throws: AgentAttachmentRejection.unreadable(name: "fifo")) {
      try AgentAttachmentStaging.file(at: pipe, linkHostFiles: link)
    }
  }
}

@Test func undecodableImagesGoAsOrdinaryFilesAndPixelBombsAreRefused() throws {
  let svg = try temporaryFile(
    "icon.svg", contents: Data("<svg xmlns=\"http://www.w3.org/2000/svg\"/>".utf8))
  let broken = try temporaryFile("broken.png", contents: Data("not a png".utf8))
  for url in [svg, broken] {
    for link in [true, false] {
      let draft = try AgentAttachmentStaging.file(at: url, linkHostFiles: link)
      #expect(draft.kind == .file, "\(url.lastPathComponent) link=\(link)")
    }
  }
  let fromBytes = try AgentAttachmentStaging.bytes(
    Data("not a png".utf8), name: "broken.png", type: .png)
  #expect(fromBytes.kind == .file)

  let noMimeAudio = try AgentAttachmentStaging.bytes(
    Data([1, 2, 3]), name: "clip.audio", type: .audio)
  #expect(noMimeAudio.kind == .file && noMimeAudio.mimeType == "application/octet-stream")
  let oggAudio = try #require(
    UTType(tag: "application/ogg", tagClass: .mimeType, conformingTo: .audio))
  let nonAudioMime = try AgentAttachmentStaging.bytes(
    Data([1, 2, 3]), name: "clip.ogg", type: oggAudio)
  #expect(nonAudioMime.kind == .file && nonAudioMime.mimeType == "application/ogg")
  let sd2Type = try #require(UTType(filenameExtension: "sd2"))
  #expect(sd2Type.conforms(to: .audio) && sd2Type.preferredMIMEType?.hasPrefix("audio/") != true)
  let sd2 = try temporaryFile("clip.sd2", contents: Data([1, 2, 3]))
  for link in [true, false] {
    let staged = try AgentAttachmentStaging.file(at: sd2, linkHostFiles: link)
    #expect(staged.kind == .file, "sd2 link=\(link)")
  }

  // Real 7_072 x 7_072 (> 50M pixels) 8-bit grayscale PNG so ImageIO reads its header.
  let gray = try #require(
    CGContext(
      data: nil, width: 7_072, height: 7_072, bitsPerComponent: 8, bytesPerRow: 0,
      space: CGColorSpaceCreateDeviceGray(), bitmapInfo: CGImageAlphaInfo.none.rawValue))
  let bigImage = try #require(gray.makeImage())
  let encoded = NSMutableData()
  let dest = try #require(
    CGImageDestinationCreateWithData(encoded, UTType.png.identifier as CFString, 1, nil))
  CGImageDestinationAddImage(dest, bigImage, nil)
  #expect(CGImageDestinationFinalize(dest))
  let png = encoded as Data
  let bomb = try temporaryFile("bomb.png", contents: png)
  for link in [true, false] {
    #expect(throws: AgentAttachmentRejection.tooLarge(name: "bomb.png")) {
      try AgentAttachmentStaging.file(at: bomb, linkHostFiles: link)
    }
  }
  #expect(throws: AgentAttachmentRejection.tooLarge(name: "bomb.png")) {
    try AgentAttachmentStaging.bytes(png, name: "bomb.png", type: .png)
  }
}

@Test func symlinkToRegularFileAttachesWhileSymlinkToFolderOrPipeIsRefused() throws {
  let target = try temporaryFile("real.txt", contents: Data("hello".utf8))
  let dir = target.deletingLastPathComponent()
  let link = dir.appendingPathComponent("link.txt")
  try FileManager.default.createSymbolicLink(at: link, withDestinationURL: target)
  let linked = try AgentAttachmentStaging.file(at: link, linkHostFiles: true)
  #expect(linked.name == "link.txt" && linked.source == .hostFile(target.standardizedFileURL.path))
  let remote = try AgentAttachmentStaging.file(at: link, linkHostFiles: false)
  #expect(remote.source == .bytes(Data("hello".utf8)))

  let dirLink = dir.appendingPathComponent("folder-link")
  try FileManager.default.createSymbolicLink(at: dirLink, withDestinationURL: dir)
  #expect(throws: AgentAttachmentRejection.folder(name: "folder-link")) {
    try AgentAttachmentStaging.file(at: dirLink, linkHostFiles: true)
  }
}

@Test func pictureWithWrongExtensionUsesContentType() throws {
  let bmp = try picture(width: 24, height: 24, as: .bmp)
  let fakeBmp = try temporaryFile("actually_bmp.png", contents: bmp)
  let reencoded = try AgentAttachmentStaging.file(at: fakeBmp, linkHostFiles: false)
  #expect(["image/png", "image/jpeg"].contains(reencoded.mimeType))
  guard case .bytes(let reencodedBytes) = reencoded.source else {
    Issue.record("expected image bytes")
    return
  }
  let source = try #require(CGImageSourceCreateWithData(reencodedBytes as CFData, nil))
  #expect((CGImageSourceGetType(source) as String?) != UTType.bmp.identifier)

  let jpeg = try picture(width: 24, height: 24, as: .jpeg)
  let fakeJpeg = try temporaryFile("actually_jpeg.png", contents: jpeg)
  let kept = try AgentAttachmentStaging.file(at: fakeJpeg, linkHostFiles: false)
  #expect(kept.mimeType == "image/jpeg" && kept.name == "actually_jpeg.jpeg")
}

@Test func imageOverByteLimitIsDownscaledOnLocalAndRemote() throws {
  let bmp = try picture(width: 2_200, height: 1_800, as: .bmp)
  #expect(bmp.count > ProtocolLimits.promptAttachmentBytes)
  let url = try temporaryFile("huge.bmp", contents: bmp)
  for link in [true, false] {
    let draft = try AgentAttachmentStaging.file(at: url, linkHostFiles: link)
    #expect(draft.kind == .image)
    guard case .bytes(let bytes) = draft.source else {
      Issue.record("expected downscaled image bytes")
      return
    }
    #expect(bytes.count <= ProtocolLimits.promptAttachmentBytes)
    #expect(draft.thumbnail != nil)
  }
}

@MainActor @Test func overlappingAdditionsPreserveEarlierRefusalNotice() async throws {
  let composer = AgentComposerAttachments(linkHostFiles: false)
  composer.stageBatch { [.failure(.empty(name: "first.txt"))] }
  composer.stageBatch {
    // ignored: short delay lets the first batch finish before the second.
    try? await Task.sleep(for: .milliseconds(30))
    return [.success(draft(bytes: 4, name: "second.bin"))]
  }
  await settle { !composer.isPreparing }
  #expect(composer.items.map(\.name) == ["second.bin"])
  #expect(composer.notice == "first.txt is empty.")

  composer.stageBatch { [.success(draft(bytes: 4, name: "third.bin"))] }
  await settle { !composer.isPreparing }
  #expect(composer.notice == nil)
}

@MainActor @Test func hangingDroppedItemTimesOutAsUnreadable() async throws {
  let composer = AgentComposerAttachments(linkHostFiles: true, loadTimeout: .milliseconds(40))
  let hanging = NSItemProvider()
  hanging.suggestedName = "hanging.png"
  hanging.registerDataRepresentation(forTypeIdentifier: UTType.png.identifier, visibility: .all) {
    _ in nil
  }
  #expect(composer.attach(providers: [hanging]))
  #expect(composer.isPreparing)
  await settle { !composer.isPreparing }
  #expect(composer.items.isEmpty)
  #expect(composer.notice == "hanging.png could not be read.")
}

@MainActor @Test func filePickerFailureIsReportedAndCancelIsSilent() {
  let composer = AgentComposerAttachments(linkHostFiles: true)
  composer.handleImport(.failure(CancellationError()))
  #expect(composer.notice == nil)
  composer.handleImport(
    .failure(NSError(domain: NSCocoaErrorDomain, code: NSUserCancelledError)))
  #expect(composer.notice == nil)
  composer.handleImport(
    .failure(NSError(domain: "test", code: 1, userInfo: [NSLocalizedDescriptionKey: "denied"])))
  #expect(composer.notice?.contains("denied") == true)
}

@MainActor @Test func oversizedPromptAndCombinedAttachmentsThrowOutgoingLimit() async {
  let client = EngineClient(socket: "/tmp/prompt-limit.sock")
  let longText = String(repeating: "a", count: ProtocolLimits.promptBytes + 1)
  await #expect {
    try await client.deliverPrompt("p1", text: longText, attachments: [], web: nil)
  } throws: { error in
    guard case ClientFailure.outgoingLimit(let message) = error else { return false }
    return message == "This message is too long. Shorten it and send it again."
  }
  let webImages = (0..<11).map { index in
    WebHostAttachment(
      reference: AttachmentRef(
        attachmentId: UUID().uuidString.lowercased(), mimeType: "image/png",
        name: "e\(index).png", bytes: "1"), bytes: Data([1]))
  }
  let web = AgentWebAttachmentDraft(
    sourcePaneId: "web", package: WebElementPackage(url: "u", title: "t", elements: []),
    images: webImages)
  let files = (0..<10).map { draft(bytes: 1, name: "f\($0).bin") }
  await #expect {
    try await client.deliverPrompt("p1", text: "hi", attachments: files, web: web)
  } throws: { error in
    guard case ClientFailure.outgoingLimit(let message) = error else { return false }
    return message == ClientFailure.tooManyFiles
  }
}

private func pickedElement(_ index: Int) throws -> (WebPickedElement, WebHostAttachment) {
  let id = UUID().uuidString.lowercased()
  let ref = AttachmentRef(
    attachmentId: id, mimeType: "image/png", name: "e\(index).png", bytes: "1")
  let rect = JsonValue.object([
    "x": .number(0), "y": .number(0), "width": .number(10), "height": .number(10),
  ])
  let element = try JsonValue.object([
    "selector": .string("#e\(index)"), "path": .array([.string("div")]),
    "outerHtml": .string("<div></div>"),
    "styles": .object([
      "color": .string("#000"), "background": .string("#fff"), "font": .string("12px sans"),
      "border": .string("none"), "borderRadius": .string("0"), "display": .string("block"),
      "position": .string("static"), "boxSizing": .string("border-box"),
    ]),
    "accessibility": .object([
      "role": .string("generic"), "name": .string(""), "state": .string(""),
    ]),
    "viewportRect": rect, "pageRect": rect, "image": try .encoded(ref),
  ]).decoded(WebPickedElement.self)
  return (element, WebHostAttachment(reference: ref, bytes: Data([1])))
}

@MainActor private func clientWithAnAgent() throws -> (EngineClient, String) {
  let paneId = "shared-limit-\(UUID().uuidString)"
  let client = EngineClient(socket: "/tmp/shared-limit.sock")
  try client.applyPaneCreated(
    PaneCreatedEvent(
      eventId: "1", at: "2026-11-10T12:00:00Z",
      pane: PaneLayoutFixture.pane(paneId, workspace: "work", mode: .agent)))
  return (client, paneId)
}

@MainActor @Test func webElementsAndComposerFilesShareThePromptAttachmentLimit() throws {
  let (client, paneId) = try clientWithAnAgent()
  defer { client.drafts.discard(paneId) }

  let limit = ProtocolLimits.promptAttachments
  let staged = client.drafts.attachments(for: paneId, linkHostFiles: false)
  staged.add((0..<(limit - 2)).map { .success(draft(bytes: 1, name: "f\($0).bin")) })

  let three = try (0..<3).map(pickedElement)
  let threePkg = WebElementPackage(
    url: "https://example.test/", title: "P", elements: three.map(\.0))
  #expect(throws: WebElementAttachFailure.tooMany) {
    try client.attachWebElements(
      from: "web", package: threePkg, images: three.map(\.1), to: paneId)
  }

  let two = try (0..<2).map(pickedElement)
  let twoPkg = WebElementPackage(
    url: "https://example.test/", title: "P", elements: two.map(\.0))
  try client.attachWebElements(from: "web", package: twoPkg, images: two.map(\.1), to: paneId)

  staged.add([.success(draft(bytes: 1, name: "extra.bin"))])
  #expect(staged.items.count == limit - 2)
  #expect(staged.notice == AgentAttachmentRejection.tooMany.message)
}

@MainActor @Test func webElementsAndComposerFilesShareTheTotalSize() throws {
  let (client, paneId) = try clientWithAnAgent()
  defer { client.drafts.discard(paneId) }
  let picked = try pickedElement(0)
  let package = WebElementPackage(
    url: "https://example.test/", title: "P", elements: [picked.0])
  try client.attachWebElements(from: "web", package: package, images: [picked.1], to: paneId)

  let staged = client.drafts.attachments(for: paneId, linkHostFiles: false)
  let each = ProtocolLimits.promptAttachmentBytes
  let full = ProtocolLimits.promptAttachmentTotalBytes / each
  staged.add((1..<full).map { .success(draft(bytes: each, name: "f\($0).bin")) })
  #expect(staged.notice == nil)
  staged.add([.success(draft(bytes: each, name: "over.bin"))])
  #expect(staged.items.count == full - 1)
  #expect(staged.notice == AgentAttachmentRejection.totalTooLarge.message)

  client.discardWebAttachmentDraft(paneId)
  staged.add([.success(draft(bytes: each, name: "last.bin"))])
  #expect(staged.items.count == full)
  #expect(throws: WebElementAttachFailure.tooLarge) {
    try client.attachWebElements(from: "web", package: package, images: [picked.1], to: paneId)
  }
}
