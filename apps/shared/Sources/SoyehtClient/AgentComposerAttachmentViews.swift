import SoyehtProtocol
import SwiftUI
import UniformTypeIdentifiers

#if os(macOS)
  import AppKit
#elseif os(iOS)
  import PhotosUI
  import UIKit
#endif

/// Sizes the pane interior does not already name. The views are flat, palette-only
/// and thin: the visual redesign replaces them, and the state and the staging stay
/// in `AgentComposerAttachments`.
private enum AttachmentMetrics {
  static let thumbnail: CGFloat = 26
  static let thumbnailRadius: CGFloat = 4
  static let chipNameWidth: CGFloat = 160
}

/// Attachment chips: removable in the composer, read-only in a sent message.
struct AgentAttachmentChips: View {
  let items: [AgentAttachmentPresentation]
  let style: AgentConversationStyle
  var remove: ((String) -> Void)?

  var body: some View {
    ScrollView(.horizontal, showsIndicators: false) {
      HStack(spacing: PaneInteriorMetrics.compactSpacing) {
        ForEach(items) { item in chip(item) }
      }
    }
  }

  private func chip(_ item: AgentAttachmentPresentation) -> some View {
    HStack(spacing: PaneInteriorMetrics.compactSpacing) {
      preview(item)
      VStack(alignment: .leading, spacing: 0) {
        Text(item.name).lineLimit(1).truncationMode(.middle).foregroundStyle(style.ink)
        Text(item.detail).foregroundStyle(style.secondary)
      }.frame(maxWidth: AttachmentMetrics.chipNameWidth, alignment: .leading)
      if let remove {
        Button {
          remove(item.id)
        } label: {
          Image(systemName: "xmark.circle.fill").foregroundStyle(style.muted)
        }.buttonStyle(.plain).accessibilityLabel("Remove \(item.name)")
      }
    }
    .font(style.captionFont)
    .padding(.horizontal, PaneInteriorMetrics.compactSpacing)
    .padding(.vertical, PaneInteriorMetrics.tightSpacing)
    .paneInteriorFill(style.well, radius: PaneInteriorMetrics.wellRadius)
    .accessibilityElement(children: .combine)
  }

  @ViewBuilder private func preview(_ item: AgentAttachmentPresentation) -> some View {
    if let image = item.thumbnail.flatMap(Self.image) {
      image.resizable().scaledToFill()
        .frame(width: AttachmentMetrics.thumbnail, height: AttachmentMetrics.thumbnail)
        .clipShape(RoundedRectangle(cornerRadius: AttachmentMetrics.thumbnailRadius))
    } else {
      Image(systemName: item.systemImage).foregroundStyle(style.secondary)
        .frame(width: AttachmentMetrics.thumbnail, height: AttachmentMetrics.thumbnail)
    }
  }

  private static func image(_ data: Data) -> Image? {
    #if os(macOS)
      NSImage(data: data).map(Image.init(nsImage:))
    #else
      UIImage(data: data).map(Image.init(uiImage:))
    #endif
  }
}

/// The composer's attachments row: chips and the latest refusal.
struct AgentComposerAttachmentRow: View {
  let attachments: AgentComposerAttachments
  let style: AgentConversationStyle

  var body: some View {
    VStack(alignment: .leading, spacing: PaneInteriorMetrics.compactSpacing) {
      if !attachments.items.isEmpty {
        AgentAttachmentChips(
          items: attachments.items.map(AgentAttachmentPresentation.init(draft:)), style: style,
          remove: { id in UUID(uuidString: id).map(attachments.remove) })
      }
      if attachments.isPreparing {
        Text("Adding files…")
          .font(style.captionFont)
          .foregroundStyle(style.secondary)
      }
      if let notice = attachments.notice {
        Label(notice, systemImage: "exclamationmark.triangle").font(style.captionFont)
          .foregroundStyle(style.warning)
      }
    }
  }
}

/// The composer's "+": a file panel on the Mac; on iPhone and iPad a menu with
/// the photo library, Files and, when the pasteboard holds one, a pasted file or image.
struct AgentAttachButton: View {
  let attachments: AgentComposerAttachments
  let style: AgentConversationStyle
  @State private var importing = false
  #if os(iOS)
    @State private var pickingPhotos = false
    @State private var photos: [PhotosPickerItem] = []
  #endif

  var body: some View {
    control
      .fileImporter(
        isPresented: $importing, allowedContentTypes: [.item], allowsMultipleSelection: true
      ) { result in
        attachments.handleImport(result)
      }
  }

  private var icon: some View {
    Image(systemName: "plus")
      .font(.system(size: AgentComposerMetrics.iconSize - 2, weight: .medium))
      .foregroundStyle(style.secondary)
      .frame(width: AgentComposerMetrics.controlHeight, height: AgentComposerMetrics.controlHeight)
      .contentShape(Circle())
      .accessibilityLabel("Attach files")
  }

  #if os(macOS)
    private var control: some View {
      Button {
        importing = true
      } label: {
        icon
      }.buttonStyle(.plain).help("Attach files")
    }
  #else
    private var control: some View {
      Menu {
        Button("Photo Library", systemImage: "photo.on.rectangle") { pickingPhotos = true }
        Button("Files", systemImage: "folder") { importing = true }
        if AgentPasteboardContent.hasAttachableContent(.general) {
          Button("Paste", systemImage: "doc.on.clipboard") {
            attachments.paste(AgentPasteboardContent(pasteboard: .general))
          }
        }
      } label: {
        icon
      }
      .photosPicker(
        isPresented: $pickingPhotos, selection: $photos,
        maxSelectionCount: ProtocolLimits.promptAttachments, matching: .images
      )
      .onChange(of: photos) { _, picked in
        guard !picked.isEmpty else { return }
        photos = []
        let timeout = attachments.loadTimeout
        attachments.stageBatch {
          var results: [AgentAttachmentResult] = []
          for item in picked {
            let data = await AgentComposerAttachments.loadWithin(timeout) { finish, setCancel in
              let task = Task {
                let loaded: Data?
                do {
                  loaded = try await item.loadTransferable(type: Data.self)
                } catch {
                  loaded = nil
                }
                finish(loaded)
              }
              setCancel { task.cancel() }
            }
            guard let data else {
              results.append(.failure(.unreadable(name: "Photo")))
              continue
            }
            results.append(
              await Task.detached(priority: .userInitiated) {
                Result { () throws(AgentAttachmentRejection) in
                  try AgentAttachmentStaging.stageImage(data, name: "Photo")
                }
              }.value)
          }
          return results
        }
      }
    }
  #endif
}

/// Files and images dropped anywhere on the conversation attach to the composer.
struct AgentAttachmentDropTarget: ViewModifier {
  let attachments: AgentComposerAttachments
  let style: AgentConversationStyle
  @State private var targeted = false

  func body(content: Content) -> some View {
    content
      .onDrop(of: AgentComposerAttachments.droppedTypes, isTargeted: $targeted) { providers in
        attachments.attach(providers: providers)
      }
      .overlay {
        if targeted {
          RoundedRectangle(cornerRadius: PaneInteriorMetrics.cardRadius)
            .strokeBorder(style.accent, lineWidth: PaneInteriorMetrics.separatorWidth * 2)
            .allowsHitTesting(false)
        }
      }
  }
}

#if os(macOS)
  /// Paste into the composer's text field. Command-V, Edit > Paste and the context menu all
  /// send `paste:` to its field editor: copied files and images become attachments, and text is
  /// left to AppKit. Other text fields and secret fields pass straight through.
  ///
  /// SwiftUI gives no way to put its own field editor under a `TextField`, and AppKit disables
  /// Paste for an image in a plain field, so the two methods of `NSTextView` are exchanged. They
  /// do more than AppKit's only while the editor types in the focused composer.
  struct AgentComposerPaste: ViewModifier {
    let isFocused: Bool
    let attachments: AgentComposerAttachments

    func body(content: Content) -> some View {
      content.background(PasteTarget(isFocused: isFocused, attachments: attachments))
    }

    @MainActor private struct Entry {
      weak var view: NSView?
      var isFocused: Bool
      var attachments: AgentComposerAttachments
    }

    @MainActor private static var entries: [Entry] = []
    /// Swapped in tests for a named pasteboard so tests never touch the system clipboard.
    @MainActor static var pasteboard: () -> NSPasteboard = { .general }

    private static let installOnce: Void = {
      exchange(#selector(NSText.paste(_:)), #selector(NSTextView.soyehtComposerPaste(_:)))
      exchange(
        #selector(NSTextView.validateUserInterfaceItem(_:)),
        #selector(NSTextView.soyehtComposerValidateUserInterfaceItem(_:)))
    }()

    @MainActor static func install() {
      _ = installOnce
    }

    @MainActor static func register(
      _ view: NSView, isFocused: Bool, attachments: AgentComposerAttachments
    ) {
      install()
      unregister(view)
      entries.append(Entry(view: view, isFocused: isFocused, attachments: attachments))
    }

    @MainActor static func unregister(_ view: NSView) {
      entries.removeAll { $0.view == nil || $0.view === view }
    }

    @MainActor static func paste(in editor: NSTextView) -> Bool {
      guard let attachments = attachments(for: editor) else { return false }
      return attachments.paste(AgentPasteboardContent(pasteboard: pasteboard()))
    }

    @MainActor static func canPasteAttachment(in editor: NSTextView) -> Bool {
      guard attachments(for: editor) != nil else { return false }
      let board = pasteboard()
      if board.canReadObject(forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true]) {
        return true
      }
      let types = board.types ?? []
      return AgentPasteboardContent.imageTypes.contains {
        types.contains(NSPasteboard.PasteboardType($0.identifier))
      }
    }

    @MainActor private static func attachments(for editor: NSTextView) -> AgentComposerAttachments?
    {
      guard editor.isFieldEditor, !(editor.delegate is NSSecureTextField),
        let window = editor.window, window.panesTakeKeys
      else { return nil }
      let typedIn = editor.delegate as? NSView ?? editor.superview ?? editor
      for entry in entries {
        guard entry.isFocused, let host = entry.view, host.window === window,
          !host.isHiddenOrHasHiddenAncestor
        else { continue }
        let frame = typedIn.convert(typedIn.bounds, to: host)
        if host.bounds.contains(CGPoint(x: frame.midX, y: frame.midY)) {
          return entry.attachments
        }
      }
      return nil
    }

    private static func exchange(_ original: Selector, _ replacement: Selector) {
      guard
        let first = class_getInstanceMethod(NSTextView.self, original),
        let second = class_getInstanceMethod(NSTextView.self, replacement)
      else { return }
      method_exchangeImplementations(first, second)
    }

    private struct PasteTarget: NSViewRepresentable {
      let isFocused: Bool
      let attachments: AgentComposerAttachments

      func makeNSView(context: Context) -> TargetView {
        TargetView(isFocused: isFocused, attachments: attachments)
      }

      func updateNSView(_ view: TargetView, context: Context) {
        view.isFocused = isFocused
        view.attachments = attachments
        view.report()
      }

      static func dismantleNSView(_ view: TargetView, coordinator: ()) {
        AgentComposerPaste.unregister(view)
      }

      final class TargetView: NSView {
        var isFocused: Bool
        var attachments: AgentComposerAttachments

        init(isFocused: Bool, attachments: AgentComposerAttachments) {
          self.isFocused = isFocused
          self.attachments = attachments
          super.init(frame: .zero)
        }

        required init?(coder: NSCoder) { nil }

        override func viewDidMoveToWindow() {
          super.viewDidMoveToWindow()
          report()
        }

        func report() {
          if window != nil {
            AgentComposerPaste.register(self, isFocused: isFocused, attachments: attachments)
          } else {
            AgentComposerPaste.unregister(self)
          }
        }
      }
    }
  }

  extension NSTextView {
    @objc fileprivate func soyehtComposerPaste(_ sender: Any?) {
      if AgentComposerPaste.paste(in: self) { return }
      soyehtComposerPaste(sender)
    }

    @objc fileprivate func soyehtComposerValidateUserInterfaceItem(
      _ item: any NSValidatedUserInterfaceItem
    ) -> Bool {
      if item.action == #selector(NSText.paste(_:)),
        isEditable,
        AgentComposerPaste.canPasteAttachment(in: self)
      {
        return true
      }
      return soyehtComposerValidateUserInterfaceItem(item)
    }
  }

  @MainActor final class WindowReference {
    weak var window: NSWindow?

    /// Whether a key of the window `source` is for what this view is in. A local monitor hears the
    /// keys of every window, and those meant for what is over the panes.
    func takesKey(of source: ObjectIdentifier) -> Bool {
      guard let window, ObjectIdentifier(window) == source else { return false }
      return window.panesTakeKeys
    }

    /// Does `work` for a key of the window `source` that is for what this view is in, and says so.
    func take(_ source: ObjectIdentifier, _ work: () -> Void) -> Bool {
      guard takesKey(of: source) else { return false }
      work()
      return true
    }
  }

  /// Reports the window hosting a view, so that its key monitor ignores other windows.
  struct HostWindowReader: NSViewRepresentable {
    let reference: WindowReference

    func makeNSView(context: Context) -> NSView { WindowTrackingView(reference: reference) }
    func updateNSView(_ view: NSView, context: Context) {}

    private final class WindowTrackingView: NSView {
      let reference: WindowReference
      init(reference: WindowReference) {
        self.reference = reference
        super.init(frame: .zero)
      }
      required init?(coder: NSCoder) { nil }
      override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        reference.window = window
      }
    }
  }
#endif
