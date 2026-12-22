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
    /// The text the view was last drawn with.
    var drawn = ""
  }

  private struct GuardedField: View {
    @Bindable var model: TypedText
    let client: EngineClient
    let sendsBytes: Bool
    let dragged: NSPasteboard

    var body: some View {
      TextField("", text: $model.text, axis: .vertical).modifier(
        HostPathGuard(
          text: $model.text, client: client,
          take: sendsBytes ? { model.taken += $0 } : nil, pasteboards: { [dragged] })
      )
      .onChange(of: model.text) { _, new in model.drawn = new }
    }
  }

  /// The field of a view in a window that is never shown, with the keyboard.
  @MainActor private func editor(of view: some View) async throws -> (NSWindow, NSTextView) {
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
    let found = try #require(field(in: host))
    #expect(window.makeFirstResponder(found))
    return (window, try #require(found.currentEditor() as? NSTextView))
  }

  /// One at a time: the field tests each drive the keyboard of their own window.
  @MainActor @Suite(.serialized) struct HostFileRules {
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
    }

    /// A pane drawn in two windows has one draft and one set of attachments: both fields see the
    /// change, and one of them takes the file.
    @Test func aPathPutIntoATextShownByTwoFieldsIsTakenOnce() async throws {
      let path = "/Users/ana/secret.txt"
      let files = holding(path)
      defer { files.releaseGlobally() }
      let (model, remote) = (TypedText(), try otherEngines()[0])
      let shown = GuardedField(model: model, client: remote, sendsBytes: true, dragged: files)
      let (first, field) = try await editor(of: shown)
      let (second, other) = try await editor(of: shown)
      defer {
        first.close()
        second.close()
      }
      #expect(first.makeFirstResponder(field))
      field.insertText(path, replacementRange: field.selectedRange())
      #expect(await settles(within: 10000) { model.text.isEmpty && other.string.isEmpty })
      // Both fields observe the change in the same update; give a late one its turn too.
      try await Task.sleep(for: .milliseconds(200))
      #expect(model.taken.map(\.path) == [path])
    }

    @Test func aPathDroppedOrPastedIntoAFieldIsTakenBackOut() async throws {
      for sendsBytes in [false, true] { try await puttingAPathIn(sendsBytes: sendsBytes) }
    }

    private func puttingAPathIn(sendsBytes: Bool) async throws {
      let path = "/Users/ana/secret.txt"
      let files = holding(path)
      defer { files.releaseGlobally() }
      let (model, remote) = (TypedText(), try otherEngines()[0])
      let (window, field) = try await editor(
        of: GuardedField(model: model, client: remote, sendsBytes: sendsBytes, dragged: files))
      defer { window.close() }
      field.insertText("ask", replacementRange: field.selectedRange())
      #expect(await settles(within: 10000) { model.drawn == "ask" })
      field.insertText(path, replacementRange: field.selectedRange())
      #expect(await settles(within: 10000) { model.text == "ask" && field.string == "ask" })
      if sendsBytes {
        #expect(model.taken.map(\.path) == [path] && remote.problem == nil)
      } else {
        #expect(model.taken.isEmpty && remote.problem != nil)
      }
    }
  }
#endif
