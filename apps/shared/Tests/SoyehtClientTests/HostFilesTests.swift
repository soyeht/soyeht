#if os(macOS)
  import AppKit
  import Foundation
  import SoyehtProtocol
  import SwiftUI
  import Testing

  @testable import SoyehtClient

  @MainActor @Observable private final class TypedText {
    var text = ""
    var taken: [URL] = []
    /// Each change of the text a view showing it saw, with the text the change made.
    var seen: [String] = []
  }

  private struct GuardedField: View {
    @Bindable var model: TypedText
    let client: EngineClient
    let sendsBytes: Bool
    let dragged: NSPasteboard
    /// Written over the text by another `onChange` when it holds the path.
    var rewrite: (path: String, suffix: String)?

    var body: some View {
      TextField("", text: $model.text, axis: .vertical)
        // Before the guard, so it writes over the text before the guard reads it.
        .onChange(of: model.text) {
          if let rewrite, model.text.contains(rewrite.path), !model.text.hasSuffix(rewrite.suffix) {
            model.text += rewrite.suffix
          }
        }
        .modifier(
          HostPathGuard(
            text: $model.text, client: client,
            take: sendsBytes ? { model.taken += $0 } : nil, pasteboards: { [dragged] })
        )
        .onChange(of: model.text) { _, new in model.seen.append(new) }
    }
  }

  /// A window that is never shown, holding `view`, and the view's text field.
  @MainActor private func window(of view: some View) async throws -> (NSWindow, NSTextField) {
    let host = NSHostingView(rootView: view)
    let window = NSWindow(
      contentRect: NSRect(x: 0, y: 0, width: 400, height: 100), styleMask: [.titled],
      backing: .buffered, defer: false)
    window.isReleasedWhenClosed = false
    window.contentView = host
    func field(in view: NSView) -> NSTextField? {
      (view as? NSTextField) ?? view.subviews.lazy.compactMap(field(in:)).first
    }
    #expect(await settles(within: 10000) { field(in: host) != nil })
    return (window, try #require(field(in: host)))
  }

  /// Gives `field` the keyboard and returns its editor. AppKit hands these windows one field
  /// editor, so whoever types takes it first and types before it next waits.
  @MainActor private func typing(into field: NSTextField, of window: NSWindow) throws -> NSTextView
  {
    #expect(window.makeFirstResponder(field))
    return try #require(field.currentEditor() as? NSTextView)
  }

  @MainActor @Suite struct HostFileRules {
    private func otherEngines() throws -> [EngineClient] {
      let target = try #require(SSHTarget(parsing: "ana@box"))
      return [
        EngineClient(ssh: target, launcher: ScriptedLauncher([{ ScriptedPipe() }])),
        EngineClient(credential: try savedAccess()),
      ]
    }

    @Test func onlyThisComputersEnginesPathsAreFilesHere() throws {
      let local = EngineClient(socket: "")
      #expect(local.hostFile("/srv/skills")?.path == "/srv/skills")
      #expect(local.hostFile("/srv", isDirectory: true)?.hasDirectoryPath == true)
      for client in try otherEngines() {
        #expect(!client.sharesHostFiles)
        #expect(client.hostFile("/srv/skills") == nil)
      }
    }

    @Test func aFileDroppedOnAnotherMachinesDocumentNeverWritesItsPathThere() throws {
      let files = NSPasteboard.withUniqueName()
      let text = NSPasteboard.withUniqueName()
      defer {
        files.releaseGlobally()
        text.releaseGlobally()
      }
      files.clearContents()
      files.writeObjects([URL(fileURLWithPath: "/Users/ana/secret.txt") as NSURL])
      text.clearContents()
      text.setString("words", forType: .string)
      let local = EngineClient(socket: "")
      #expect(!local.refuseHostFiles(files) && local.problem == nil)
      for client in try otherEngines() {
        #expect(!client.refuseHostFiles(text) && client.problem == nil)
        #expect(client.refuseHostFiles(files) && client.problem != nil)
      }
    }

    private func holding(_ path: String) -> NSPasteboard {
      let files = NSPasteboard.withUniqueName()
      files.clearContents()
      files.writeObjects([URL(fileURLWithPath: path) as NSURL])
      return files
    }

    private func view<View: NSTextView>(_ view: View, of client: EngineClient) -> View {
      view.isRichText = false
      (view as? HostFileTextView)?.documentEngine = client
      return view
    }

    /// Paste, drop and services all read their pasteboard through this one method.
    @Test func aDocumentsTextViewReadsNoPathIntoAnotherMachinesText() throws {
      let path = "/Users/ana/secret.txt"
      let files = holding(path)
      defer { files.releaseGlobally() }
      let remote = try otherEngines()[0]
      // Left to itself AppKit writes the path: the reason for the shared class.
      let plain = view(NSTextView(), of: remote)
      _ = plain.readSelection(from: files)
      #expect(plain.string.contains(path))
      for guarded in [HostFileTextView(), EditorKeyCommandTextView()] {
        let other = view(guarded, of: remote)
        #expect(!other.readSelection(from: files))
        #expect(other.string.isEmpty && remote.problem != nil)
      }
      let here = view(HostFileTextView(), of: EngineClient(socket: ""))
      #expect(here.readSelection(from: files) && here.string.contains(path))
    }

    @Test func onlyAPathPutInAtOnceIsTakenForAFile() {
      let file = URL(fileURLWithPath: "/Users/ana/a.png")
      var reads = 0
      func added(_ new: String, to old: String) -> [URL] {
        HostPathText.files(added: new, to: old) {
          reads += 1
          return [file]
        }
      }
      // Typing, one character at a time, never reads a pasteboard.
      #expect(added("see /", to: "see ") == [] && added("see /U", to: "see /") == [])
      #expect(added("plain words", to: "") == [] && reads == 0)
      #expect(added("see /Users/ana/a.png now", to: "see  now") == [file])
      #expect(added("/Users/ana/a.png", to: "a much longer selection, replaced") == [file])
      #expect(added("/srv/other/b.png", to: "") == [])
      // A path that was already there is not put in by what comes after it.
      #expect(added("/Users/ana/a.png and/or more", to: "/Users/ana/a.png") == [])
      // A file present on both pasteboards is returned once.
      #expect(HostPathText.files(added: "/Users/ana/a.png", to: "") { [file, file] } == [file])
    }

    /// A pane drawn in two windows has one draft and one set of attachments: one of the fields
    /// takes the file, whether the other saw the path or drew the text only after it was gone.
    @Test func aPathPutIntoATextShownByTwoFieldsIsTakenOnce() async throws {
      try await puttingAPathIn(sendsBytes: true, windows: 2)
    }

    /// The other window may be drawn first and take the file before this one knew of the path.
    @Test func aPathTakenByTheOtherWindowLeavesTheFieldItWasPutInto() async throws {
      try await puttingAPathIn(sendsBytes: true, windows: 2, otherFirst: true)
    }

    /// Another `onChange` may write over the text the path came in with.
    @Test func aPathIsTakenOutOfATextAnotherChangeWroteOver() async throws {
      try await puttingAPathIn(sendsBytes: true, rewritten: true)
    }

    @Test func aPathDroppedOrPastedIntoAFieldIsTakenBackOut() async throws {
      for sendsBytes in [false, true] { try await puttingAPathIn(sendsBytes: sendsBytes) }
    }

    private func puttingAPathIn(
      sendsBytes: Bool, windows: Int = 1, rewritten: Bool = false,
      otherFirst: Bool = false
    ) async throws {
      try await LentFieldEditor.take()
      defer { LentFieldEditor.giveBack() }
      let path = "/Users/ana/secret.txt"
      let files = holding(path)
      defer { files.releaseGlobally() }
      let (model, remote) = (TypedText(), try otherEngines()[0])
      var shown = GuardedField(model: model, client: remote, sendsBytes: sendsBytes, dragged: files)
      if rewritten { shown.rewrite = (path, "!") }
      var opened = [try await window(of: shown)]
      while opened.count < windows { opened.append(try await window(of: shown)) }
      defer { for (window, _) in opened { window.close() } }
      func shownNow() -> Testing.Comment {
        let fields = opened.map { (window: NSWindow, field: NSTextField) -> String in
          let editor = field.currentEditor()?.string ?? "none"
          let first = window.firstResponder.map { String(describing: type(of: $0)) } ?? "none"
          return "\(field.stringValue), editor \(editor), keyboard \(first)"
        }
        return Testing.Comment(rawValue: "seen \(model.seen), text \(model.text), fields \(fields)")
      }
      var field = try typing(into: opened[0].1, of: opened[0].0)
      field.insertText("ask", replacementRange: field.selectedRange())
      #expect(
        await settles(within: 10000) {
          model.seen.filter { $0 == "ask" }.count >= windows
            && opened.allSatisfy { $0.1.stringValue == "ask" }
        }, shownNow())
      field = try typing(into: opened[0].1, of: opened[0].0)
      field.moveToEndOfDocument(nil)
      field.insertText(path, replacementRange: field.selectedRange())
      if otherFirst { opened[1].0.contentView?.layoutSubtreeIfNeeded() }
      #expect(
        await settles(within: 10000) {
          !(model.taken.isEmpty && remote.problem == nil) && model.text == "ask"
            && opened.allSatisfy { $0.1.stringValue == "ask" }
        }, shownNow())
      // A view that was not drawn meanwhile never sees the path, but every view sees a text that
      // stays. Its guard is an `onChange` of the same update as the one that records the text, so
      // no guard has the path still to come.
      model.text = "ask again"
      #expect(
        await settles(within: 10000) {
          model.seen.filter { $0 == "ask again" }.count >= windows
            && opened.allSatisfy { $0.1.stringValue == "ask again" }
        }, shownNow())
      #expect(model.text == "ask again")
      if sendsBytes {
        #expect(model.taken.map(\.path) == [path] && remote.problem == nil, "\(model.seen)")
      } else {
        #expect(model.taken.isEmpty && remote.problem != nil)
      }
    }
  }
#endif
