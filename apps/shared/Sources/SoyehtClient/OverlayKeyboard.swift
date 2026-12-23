#if os(macOS)
  import AppKit
  import SwiftUI

  extension View {
    /// Draws `content` over this view while `overlay` is the one that is up, on a scrim that closes
    /// it. The content has a hosting view of its own, so that what is in the overlay and what is
    /// behind it can be told apart whatever drew them (`OverlayKeyboardView`).
    public func windowOverlay<Content: View>(
      _ overlay: WindowOverlay, in menu: PaneMenuAvailability,
      @ViewBuilder content: @escaping () -> Content
    ) -> some View {
      self.overlay {
        if menu.overlay == overlay {
          OverlaySurface(menu: menu, overlay: overlay) {
            ZStack {
              Color.clear.floatingScrim().contentShape(Rectangle())
                .onTapGesture { menu.close(overlay) }
              content()
            }
          }
        }
      }
    }

    /// Draws this view, the form of a new pane, as the overlay it is among the panes.
    public func newPaneOverlay(in menu: PaneMenuAvailability) -> some View {
      OverlaySurface(menu: menu, overlay: .newPane) { self }
    }

    /// Gives the window the one place that moves its keyboard to an overlay and back.
    public func overlaysTakeTheKeyboard(_ menu: PaneMenuAvailability) -> some View {
      background { OverlayKeyboardReader(menu: menu).frame(width: 0, height: 0) }
    }
  }

  private struct OverlayKeyboardReader: NSViewRepresentable {
    let menu: PaneMenuAvailability

    func makeNSView(context: Context) -> OverlayKeyboardView { OverlayKeyboardView(rule: menu) }

    func updateNSView(_ view: OverlayKeyboardView, context: Context) {}
  }

  /// The hosting view of an overlay's content, in the environment of the place it is written in.
  struct OverlaySurface<Content: View>: NSViewRepresentable {
    let menu: PaneMenuAvailability
    let overlay: WindowOverlay
    @ViewBuilder let content: () -> Content

    private func root(_ context: Context) -> some View {
      content().environment(\.self, context.environment)
    }

    func makeNSView(context: Context) -> NSView {
      let view = NSHostingView(rootView: AnyView(root(context)))
      view.sizingOptions = []
      // An overlay covers the strip of the window's buttons too.
      view.safeAreaRegions = []
      menu.overlayViews.setObject(view, forKey: overlay.rawValue as NSString)
      return view
    }

    func updateNSView(_ view: NSView, context: Context) {
      (view as? NSHostingView<AnyView>)?.rootView = AnyView(root(context))
    }

    func sizeThatFits(_ proposal: ProposedViewSize, nsView: NSView, context: Context) -> CGSize? {
      proposal.replacingUnspecifiedDimensions()
    }
  }

  /// Holds the window's keyboard while an overlay is up (ADR 0224). Whatever a pane is made of (a
  /// terminal, a text view, a web view, a SwiftUI field), its keys, its paste and the system's
  /// dictation go to the window's first responder, so that is what is kept out of the panes: it is
  /// in the overlay, or it is this view, which takes keys and does nothing with them. An overlay
  /// needs no field of its own for that. A key with Command or Control is also offered to every
  /// view of the window, the panes' buttons among them, so those go to the overlay and the menu bar
  /// only.
  ///
  /// With no overlay up it watches nothing: typing costs nothing more.
  @MainActor final class OverlayKeyboardView: NSView, OverlayKeyboard {
    /// What had the keyboard. The editor AppKit lends to a text field serves every field in turn,
    /// so it is the field that is kept, with the selection that taking the keyboard back resets.
    private struct Holder {
      weak var responder: NSResponder?
      let selection: NSRange?
    }

    private let rule: PaneMenuAvailability
    private var holders: [WindowOverlay: Holder] = [:]
    private var watch: NSKeyValueObservation?
    private var monitor: Any?

    init(rule: PaneMenuAvailability) {
      self.rule = rule
      super.init(frame: .zero)
    }

    required init?(coder: NSCoder) { nil }

    override var acceptsFirstResponder: Bool { rule.keyboardOverlay != nil }

    override func viewDidMoveToWindow() {
      super.viewDidMoveToWindow()
      if window != nil {
        rule.keyboard = self
        if let overlay = rule.keyboardOverlay { overlayOpened(overlay) }
      } else {
        stopWatching()
        if rule.keyboard === self { rule.keyboard = nil }
      }
    }

    func overlayOpened(_ overlay: WindowOverlay) {
      // The form of a new pane can come up under an overlay, which keeps the keyboard.
      guard let window, rule.keyboardOverlay == overlay else { return }
      holders[overlay] = Self.holder(of: window)
      // A popover of a pane has a window of its own, and the keyboard with it.
      if let key = NSApp.keyWindow, key.parent === window { window.makeKey() }
      keepFromPanes()
      startWatching(window)
    }

    func overlayClosed(_ overlay: WindowOverlay, returning: Bool) {
      let last = holders.removeValue(forKey: overlay)
      if rule.overlay == nil, !rule.newPaneForm { stopWatching() }
      // The form went from under an overlay, which has the keyboard.
      if !overlay.coversWindow, rule.overlay != nil { return }
      // What is not the overlay's or this view's is where the person took the keyboard to.
      guard let window, rule.keyboardOverlay != nil || isHeld(window, by: overlay) else { return }
      guard returning, let responder = last?.responder, Self.isShown(responder, in: window),
        window.makeFirstResponder(responder)
      else {
        window.makeFirstResponder(nil)
        keepFromPanes()
        return
      }
      if let selection = last?.selection {
        (responder as? NSTextField)?.currentEditor()?.selectedRange = selection
      }
      keepFromPanes()
    }

    private func startWatching(_ window: NSWindow) {
      guard watch == nil else { return }
      watch = window.observe(\.firstResponder) { [weak self] _, _ in
        MainActor.assumeIsolated {
          let click = NSApp.currentEvent?.type == .leftMouseDown
          // After the change AppKit is in the middle of.
          DispatchQueue.main.async { self?.keyboardMoved(byClick: click) }
        }
      }
      monitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [weak self] event in
        guard let self else { return event }
        return filter(event)
      }
    }

    private func stopWatching() {
      watch?.invalidate()
      watch = nil
      if let monitor { NSEvent.removeMonitor(monitor) }
      monitor = nil
    }

    private static func holder(of window: NSWindow) -> Holder? {
      guard let responder = window.firstResponder, responder !== window else { return nil }
      guard let editor = responder as? NSTextView, editor.isFieldEditor,
        let field = editor.delegate as? NSResponder
      else { return Holder(responder: responder, selection: nil) }
      return Holder(responder: field, selection: editor.selectedRange())
    }

    private static func isShown(_ responder: NSResponder, in window: NSWindow) -> Bool {
      guard let view = responder as? NSView else { return false }
      return view.window === window && !view.isHiddenOrHasHiddenAncestor
    }

    /// The first responder changed. A click in a pane beside the form of a new one takes the
    /// keyboard there; nothing else takes it from an overlay.
    func keyboardMoved(byClick click: Bool) {
      guard let window, rule.overlay == nil, rule.newPaneForm else { return keepFromPanes() }
      if isHeld(window, by: .newPane) {
        rule.formGivesKeyboard(false)
      } else if click, window.firstResponder !== window {
        rule.formGivesKeyboard(true)
      }
      keepFromPanes()
    }

    private func keepFromPanes() {
      guard let overlay = rule.keyboardOverlay, let window, !isHeld(window, by: overlay) else {
        return
      }
      window.makeFirstResponder(self)
    }

    private func view(of overlay: WindowOverlay) -> NSView? {
      rule.overlayViews.object(forKey: overlay.rawValue as NSString)
    }

    /// Whether the first responder is this view or in `overlay`.
    private func isHeld(_ window: NSWindow, by overlay: WindowOverlay) -> Bool {
      let drawn = view(of: overlay)
      var current = window.firstResponder
      while let next = current {
        if next === self || next === drawn { return true }
        current = next.nextResponder
      }
      return false
    }

    /// A key that reached the window with an overlay up: nil once it is dealt with here. A sheet
    /// over the overlay has a window, and keys, of its own.
    func filter(_ event: NSEvent) -> NSEvent? {
      guard let overlay = rule.keyboardOverlay, let window, event.window === window,
        window.attachedSheet == nil
      else { return event }
      keepFromPanes()
      guard isHeld(window, by: overlay) else { return nil }
      let responder = window.firstResponder
      // Escape and Return belong to a word an input method is composing.
      if (responder as? any NSTextInputClient)?.hasMarkedText() == true { return event }
      let flags = event.modifierFlags.intersection([.command, .control, .option, .shift])
      if !overlay.readsPlainKeys, Self.closes(event, flags) {
        rule.close(overlay)
        return nil
      }
      guard !flags.isDisjoint(with: [.command, .control]) else { return event }
      if view(of: overlay)?.performKeyEquivalent(with: event) == true { return nil }
      if NSApp.mainMenu?.performKeyEquivalent(with: event) == true { return nil }
      responder?.keyDown(with: event)
      return nil
    }

    /// Escape, and the key that closes what is in front (it closed a tab, or the window, behind).
    private static func closes(_ event: NSEvent, _ flags: NSEvent.ModifierFlags) -> Bool {
      event.keyCode == 53 && flags.isEmpty
        || event.charactersIgnoringModifiers == "w" && flags == .command
    }

    /// Nothing in the overlay has the keyboard. Tab gives it to the overlay's first field.
    override func keyDown(with event: NSEvent) {
      guard event.keyCode == 48, let overlay = rule.keyboardOverlay, let drawn = view(of: overlay)
      else { return }
      window?.selectKeyView(following: drawn)
      keepFromPanes()
    }
  }
#endif
