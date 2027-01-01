#if os(macOS)
  import AppKit
  import SwiftUI

  extension View {
    /// Draws `content` over this view while `overlay` is the one that is up, on a scrim that closes
    /// it.
    public func windowOverlay<Content: View>(
      _ overlay: WindowOverlay, in menu: PaneMenuAvailability,
      @ViewBuilder content: @escaping () -> Content
    ) -> some View {
      self.overlay {
        if menu.overlay == overlay {
          ZStack {
            Color.clear.floatingScrim().contentShape(Rectangle())
              .onTapGesture { menu.close(overlay) }
            content()
          }
          .marked(as: overlay, in: menu)
        }
      }
    }

    /// Draws this view, the form of a new pane, as the overlay it is among the panes.
    public func newPaneOverlay(in menu: PaneMenuAvailability) -> some View {
      marked(as: .newPane, in: menu)
    }

    /// Puts an empty view under and over an overlay's content, so that what is in the overlay and
    /// what is behind it can be told apart whatever drew them (`OverlayKeyboardView`).
    private func marked(as overlay: WindowOverlay, in menu: PaneMenuAvailability) -> some View {
      background {
        OverlayEdge(menu: menu, overlay: overlay, isTop: false).frame(width: 0, height: 0)
      }
      .overlay { OverlayEdge(menu: menu, overlay: overlay, isTop: true).frame(width: 0, height: 0) }
    }

    /// Gives the window the one place that moves its keyboard to an overlay and back.
    public func overlaysTakeTheKeyboard(_ menu: PaneMenuAvailability) -> some View {
      background { OverlayKeyboardReader(menu: menu).frame(width: 0, height: 0) }
    }

    /// A Command key of an overlay's content. SwiftUI's own `keyboardShortcut` cannot serve there:
    /// one place answers for the whole window, and of two buttons with one key it presses the one
    /// behind. `disabled` holds the key only when it is applied after this; before, it holds the
    /// view alone, and the action says why it does nothing.
    public func overlayShortcut(
      _ shortcut: EditorShortcut, action: @escaping () -> Void
    ) -> some View {
      background {
        OverlayKeyReader(matches: { event, _ in shortcut.matches(event) }, action: action)
          .frame(width: 0, height: 0)
      }
    }

    /// Return, while nothing in the overlay has the keyboard: a field answers its own.
    public func overlayReturn(action: @escaping () -> Void) -> some View {
      background {
        OverlayKeyReader(
          matches: { event, window in
            let flags = event.modifierFlags.intersection([.command, .control, .option, .shift])
            return OverlayKeyboardView.isReturn(event) && flags.isEmpty
              && window?.firstResponder is OverlayKeyboardView
          }, action: action
        )
        .frame(width: 0, height: 0)
      }
    }
  }

  extension NSEvent {
    /// Whether this event is an auto-repeated Return or Enter key press.
    @MainActor public var isRepeatedReturn: Bool {
      type == .keyDown && isARepeat && OverlayKeyboardView.isReturn(self)
    }

    /// Whether the application's current event is the repeat of a key that is held down.
    @MainActor public static var currentIsRepeatedKey: Bool {
      NSApp.currentEvent.map { $0.type == .keyDown && $0.isARepeat } ?? false
    }

    /// Whether the application's current event is an auto-repeated Return or Enter key press.
    @MainActor public static var currentIsRepeatedReturn: Bool {
      NSApp.currentEvent?.isRepeatedReturn == true
    }
  }

  extension NSWindow {
    /// Whether a key of this window may reach a pane of it. A window without overlays has no rule.
    var panesTakeKeys: Bool {
      OverlayKeyboardView.rules.object(forKey: self)?.panesTakeKeys ?? true
    }

    /// Nobody types: the window itself has the keyboard, or it is held for a pane that is closing or
    /// for a field a pane asked for (`fieldComing`). Only a selection may end such a hold.
    var keyboardIsFree: Bool {
      firstResponder === self || firstResponder is OverlayKeyboardView && panesTakeKeys
    }
  }

  extension NSView {
    /// Whether this view of a pane may answer a Command key it is offered: its window is the one that
    /// is typed in, and nothing is over the panes. Being the window's first responder does not say
    /// so: it stays one under a sheet.
    public var mayAnswerCommandKeys: Bool {
      window?.isKeyWindow == true && window?.panesTakeKeys == true
    }
  }

  private struct OverlayKeyboardReader: NSViewRepresentable {
    let menu: PaneMenuAvailability

    func makeNSView(context: Context) -> OverlayKeyboardView { OverlayKeyboardView(rule: menu) }

    func updateNSView(_ view: OverlayKeyboardView, context: Context) {}
  }

  private struct OverlayKeyReader: NSViewRepresentable {
    let matches: @MainActor (NSEvent, NSWindow?) -> Bool
    let action: () -> Void

    func makeNSView(context: Context) -> OverlayKeyView { OverlayKeyView() }

    func updateNSView(_ view: OverlayKeyView, context: Context) {
      view.answer = { [weak view, enabled = context.environment.isEnabled] event in
        guard enabled, matches(event, view?.window) else { return false }
        action()
        return true
      }
    }
  }

  /// Where AppKit, and `OverlayKeyboardView` for the content of an overlay, offers the key.
  @MainActor private final class OverlayKeyView: NSView {
    var answer: ((NSEvent) -> Bool)?

    override func performKeyEquivalent(with event: NSEvent) -> Bool { answer?(event) == true }
  }

  /// AppKit keeps the views SwiftUI makes in the order they are drawn, so what is between the two
  /// edges is the overlay's. A hosting view around the content would tell it apart too, but a field
  /// in one can lose SwiftUI's `onKeyPress`.
  struct OverlayEdge: NSViewRepresentable {
    let menu: PaneMenuAvailability
    let overlay: WindowOverlay
    let isTop: Bool

    func makeNSView(context: Context) -> NSView {
      let view = OverlayEdgeView()
      if isTop { view.left = { [weak menu] in menu?.keyboard?.overlayLeft(overlay) } }
      menu.overlayEdges.setObject(view, forKey: Self.key(overlay, isTop: isTop))
      return view
    }

    func updateNSView(_ view: NSView, context: Context) {}

    static func key(_ overlay: WindowOverlay, isTop: Bool) -> NSString {
      "\(overlay.rawValue) \(isTop)" as NSString
    }
  }

  private final class OverlayEdgeView: NSView {
    var left: (() -> Void)?

    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    override func viewDidMoveToWindow() {
      super.viewDidMoveToWindow()
      if window == nil { left?() }
    }
  }

  /// Holds the window's keyboard while an overlay is up (ADR 0225). Whatever a pane is made of (a
  /// terminal, a text view, a web view, a SwiftUI field), its keys, its paste and the system's
  /// dictation go to the window's first responder, so that is what is kept out of the panes: it is
  /// in the overlay, or it is this view, which takes keys and does nothing with them. An overlay
  /// needs no field of its own for that. A key with Command or Control is also offered to every
  /// view of the window, the panes' buttons among them, so those go to the overlay and the menu bar
  /// only.
  ///
  /// The keys for a field a pane asked for wait here too, and those before a sheet stop here. With none
  /// of the three it watches nothing: typing costs nothing more.
  @MainActor final class OverlayKeyboardView: NSView, OverlayKeyboard {
    /// What had the keyboard. The editor AppKit lends to a text field serves every field in turn,
    /// so it is the field that is kept, with the selection that taking the keyboard back resets.
    private struct Holder {
      weak var responder: NSResponder?
      let selection: NSRange?

      /// Not a button, a list or the window: those have it when nobody types.
      @MainActor var takesText: Bool {
        responder is NSTextField || responder is any NSTextInputClient
      }
    }

    /// The rule of each window that has overlays, for a view or a monitor that only knows its window.
    static let rules = NSMapTable<NSWindow, PaneMenuAvailability>.weakToWeakObjects()

    private let rule: PaneMenuAvailability
    private var holders: [WindowOverlay: Holder] = [:]
    /// What got the keyboard back from an overlay whose content is still in the window.
    private var givenBack: (from: WindowOverlay, to: Holder)?
    /// The pane chosen in an overlay whose content is still in the window.
    private var chosen: (from: WindowOverlay, pane: String)?
    /// The keys pressed before the field of an overlay that starts in one had the keyboard.
    private var typedAhead: [NSEvent] = []
    /// What had the keyboard when a pane asked for a field of its own, until the field has it.
    private var awaiting: Holder?
    /// Ends that wait: the field may never be drawn.
    private var fieldLimit: Task<Void, Never>?
    /// What had the keyboard in a pane that is closing.
    private var closing: Holder?
    /// How often the first responder has changed while this view watched it.
    private(set) var moves = 0
    /// The menus of panes that are open, and `moves` when the last of them opened.
    private var paneMenus = 0
    private var movesBeforeMenu = 0
    private var watch: NSKeyValueObservation?
    /// Sees every key of the application, so there is one only while something waits or is up.
    private(set) var monitor: Any?

    init(rule: PaneMenuAvailability) {
      self.rule = rule
      super.init(frame: .zero)
    }

    required init?(coder: NSCoder) { nil }

    /// Only for the key loop (Tab). `makeFirstResponder`, which holds the keyboard, does not ask.
    override var acceptsFirstResponder: Bool {
      rule.keyboardOverlay != nil || awaiting != nil || closing != nil
    }

    override func viewWillMove(toWindow newWindow: NSWindow?) {
      super.viewWillMove(toWindow: newWindow)
      if let window, Self.rules.object(forKey: window) === rule {
        Self.rules.removeObject(forKey: window)
      }
    }

    override func viewDidMoveToWindow() {
      super.viewDidMoveToWindow()
      if let window {
        Self.rules.setObject(rule, forKey: window)
        rule.keyboard = self
        if let overlay = rule.keyboardOverlay { overlayOpened(overlay) }
      } else {
        stopAwaiting()
        stopWatching()
        if rule.keyboard === self { rule.keyboard = nil }
      }
    }

    func overlayOpened(_ overlay: WindowOverlay) {
      // The form of a new pane can come up under an overlay, which keeps the keyboard.
      guard let window, rule.keyboardOverlay == overlay else { return }
      let held = window.firstResponder === self ? closing : nil
      holders[overlay] = awaiting ?? held ?? Self.holder(of: window)
      (givenBack, chosen, closing) = (nil, nil, nil)
      stopAwaiting()
      // A popover of a pane has a window of its own, and the keyboard with it.
      if let key = NSApp.keyWindow, key.parent === window { window.makeKey() }
      keepFromPanes()
      // Closed and opened again before the window drew, the overlay never left, and its field does
      // not ask for the keyboard a second time.
      if overlay.startsInField, let field = views(of: overlay).first(where: \.canBecomeKeyView) {
        window.makeFirstResponder(field)
      }
      startWatching(window)
    }

    func overlayClosed(_ overlay: WindowOverlay, returning: Bool, choosing paneId: String?) {
      let last = holders.removeValue(forKey: overlay)
      typedAhead = []
      stopWatchingIfIdle()
      // The form went from under an overlay, which has the keyboard.
      if !overlay.coversWindow, rule.overlay != nil { return }
      // A text that is not the overlay's is where the person took the keyboard to.
      guard let window,
        rule.keyboardOverlay != nil || Self.isFree(window) || isHeld(window, by: overlay)
      else { return }
      (givenBack, chosen) = (nil, nil)
      let back = returning ? last : nil
      if back?.takesText != true || !give(back, in: window, from: overlay) {
        window.makeFirstResponder(nil)
        // What had it is no more, as the find bar of a pane that closed under the overlay.
        let gone = back.map { !Self.isShown($0.responder, in: window) } == true
        let pane = paneId ?? (gone ? rule.selectedPaneId : nil)
        chosen = pane.map { (from: overlay, pane: $0) }
        if !give(toPane: pane, in: window), give(back, in: window, from: overlay) { chosen = nil }
      }
      keyboardMoved(byClick: false)
    }

    /// Whether nobody types in `window`. It has the keyboard itself, or a button got it: with the
    /// system's keyboard navigation on, one does when the field that had it goes.
    private static func isFree(_ window: NSWindow) -> Bool {
      !(window.firstResponder is any NSTextInputClient)
    }

    /// The view of a pane that is drawn takes the keyboard by its own rule (`PaneKeyboard`), and one
    /// that comes later does when it is drawn.
    private func give(toPane paneId: String?, in window: NSWindow) -> Bool {
      guard let paneId else { return false }
      let views = Self.views(in: window).lazy.compactMap { $0 as? any PaneKeyboardView }
      return views.first { $0.keyboard.state.paneId == paneId }?.keyboard.chosen() == true
    }

    func fieldComing() {
      guard let window, rule.keyboardOverlay == nil else { return }
      (givenBack, chosen) = (nil, nil)
      stopAwaiting()
      awaiting = Self.holder(of: window)
      fieldLimit = rule.whenLate { [weak self] in self?.fieldIsLate() }
      window.makeFirstResponder(self)
      startWatching(window)
    }

    /// What asked for the field has the keyboard again. The keys that waited are for nobody.
    private func fieldIsLate() {
      seeField()
      guard let awaiting, let window else { return }
      clientLogger.error("mac.field_never_came")
      stopAwaiting()
      stopWatchingIfIdle()
      if !give(awaiting, in: window) { window.makeFirstResponder(nil) }
    }

    /// What has the keyboard now is the field, which gets the keys that waited, or it is where the
    /// keyboard went instead, and they are not for that.
    private func seeField() {
      guard awaiting != nil, let window, window.firstResponder !== self else { return }
      let keys = typedAhead
      stopAwaiting()
      stopWatchingIfIdle()
      guard (window.firstResponder as? NSTextView)?.isFieldEditor == true else { return }
      for key in keys { send(key, in: window) }
    }

    private func stopAwaiting() {
      fieldLimit?.cancel()
      (awaiting, fieldLimit) = (nil, nil)
      typedAhead = []
    }

    /// As the application hands a key on: a command to the menu bar first.
    private func send(_ key: NSEvent, in window: NSWindow) {
      let command = !key.modifierFlags.isDisjoint(with: [.command, .control])
      if command, NSApp.mainMenu?.performKeyEquivalent(with: key) == true { return }
      window.sendEvent(key)
    }

    func sheetAsked() {
      if rule.asksForSheet, let window { startWatching(window) } else { stopWatchingIfIdle() }
    }

    func paneCloses() {
      guard let window, rule.keyboardOverlay == nil, let holder = Self.holder(of: window),
        holder.takesText
      else { return }
      closing = holder
      window.makeFirstResponder(self)
    }

    func paneStays(selected: Bool) {
      guard let holder = closing else { return }
      closing = nil
      guard let window, window.firstResponder === self else { return }
      if !selected || !give(holder, in: window) { window.makeFirstResponder(nil) }
    }

    func paneGone() {
      closing = nil
      // The pane selected now has taken the keyboard, if its view does.
      guard let window, window.firstResponder === self, rule.keyboardOverlay == nil, awaiting == nil
      else { return }
      window.makeFirstResponder(nil)
    }

    func paneMenuOpened() {
      paneMenus += 1
      movesBeforeMenu = moves
    }

    func paneMenuClosed() {
      paneMenus = max(0, paneMenus - 1)
      keyboardMoved(byClick: false)
    }

    /// The content of a closed overlay is out of the window. A field of it that was asking for the
    /// keyboard as it closed got it after the pane did, and left it with nobody or a button.
    func overlayLeft(_ overlay: WindowOverlay) {
      let holder = givenBack?.from == overlay ? givenBack?.to : nil
      let pane = chosen?.from == overlay ? chosen?.pane : nil
      guard holder != nil || pane != nil else { return }
      (givenBack, chosen) = (nil, nil)
      // After the removal SwiftUI and AppKit are in the middle of.
      DispatchQueue.main.async { [self] in
        guard let window, rule.keyboardOverlay == nil, Self.isFree(window) else { return }
        if let holder, give(holder, in: window) { return }
        _ = give(toPane: pane, in: window)
      }
    }

    private func give(_ holder: Holder?, in window: NSWindow, from overlay: WindowOverlay) -> Bool {
      guard let holder, give(holder, in: window) else { return false }
      givenBack = (overlay, holder)
      return true
    }

    private func give(_ holder: Holder, in window: NSWindow) -> Bool {
      guard let responder = holder.responder, Self.isShown(responder, in: window),
        window.makeFirstResponder(responder)
      else { return false }
      if let selection = holder.selection {
        (responder as? NSTextField)?.currentEditor()?.selectedRange = selection
      }
      return true
    }

    private func startWatching(_ window: NSWindow) {
      guard watch == nil else { return }
      watch = window.observe(\.firstResponder) { [weak self] _, _ in
        MainActor.assumeIsolated {
          guard let self else { return }
          let click = NSApp.currentEvent?.type == .leftMouseDown
          if click, self.awaiting != nil { self.typedAhead = [] }
          self.moves += 1
          let move = self.moves
          // After the change AppKit is in the middle of.
          DispatchQueue.main.async { [weak self] in
            self?.keyboardMoved(byClick: click, move: move)
          }
        }
      }
      monitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [weak self] event in
        guard let self else { return event }
        return filter(event)
      }
    }

    private func stopWatchingIfIdle() {
      if rule.overlay == nil, !rule.newPaneForm, awaiting == nil, !rule.asksForSheet {
        stopWatching()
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

    private static func isShown(_ responder: NSResponder?, in window: NSWindow) -> Bool {
      guard let view = responder as? NSView else { return false }
      return view.window === window && !view.isHiddenOrHasHiddenAncestor
    }

    /// The first responder changed. A click in a pane beside the form of a new one takes the
    /// keyboard there; nothing else takes it from an overlay. What takes no text (a workspace tab)
    /// has no use for it, and Escape would no longer close the form.
    ///
    /// `move` is the change this tells of, and 0 when there was none. The system can tell of one much
    /// later. The menu of a pane, which leaves the first responder where it is, gives its keys back to
    /// the form only for a change since it opened.
    func keyboardMoved(byClick click: Bool, move: Int = 0) {
      seeField()
      guard awaiting == nil else { return }
      guard let window, rule.overlay == nil, rule.newPaneForm else { return keepFromPanes() }
      if isHeld(window, by: .newPane) {
        if paneMenus == 0 || move > movesBeforeMenu { rule.formGivesKeyboard(false) }
      } else if click, window.firstResponder is any NSTextInputClient {
        rule.formGivesKeyboard(true)
      }
      keepFromPanes()
    }

    private func keepFromPanes() {
      guard let overlay = rule.keyboardOverlay, let window else { return }
      if !isHeld(window, by: overlay) { window.makeFirstResponder(self) }
      // The text of a pane may refuse to give the keyboard up, and these keys are not for it.
      guard !typedAhead.isEmpty, isHeld(window, by: overlay),
        window.firstResponder is any NSTextInputClient
      else { return }
      let keys = typedAhead
      typedAhead = []
      // One of them may close the overlay; the rest are not the pane's.
      for key in keys where rule.keyboardOverlay == overlay { send(key, in: window) }
    }

    /// The views of `overlay`, in the order they are drawn; none until it is.
    private func views(of overlay: WindowOverlay) -> [NSView] {
      func edge(isTop: Bool) -> NSView? {
        rule.overlayEdges.object(forKey: OverlayEdge.key(overlay, isTop: isTop))
      }
      guard let window, let bottom = edge(isTop: false), let top = edge(isTop: true),
        top.window === window
      else { return [] }
      return Self.views(in: window).drop { $0 !== bottom }.dropFirst().prefix { $0 !== top }
    }

    /// Every view of `window`, in the order they are drawn.
    private static func views(in window: NSWindow) -> some Sequence<NSView> {
      sequence(state: [window.contentView].compactMap(\.self)) { left in
        let view = left.popLast()
        left += view?.subviews.reversed() ?? []
        return view
      }
    }

    /// Whether the first responder is this view or in `overlay`.
    private func isHeld(_ window: NSWindow, by overlay: WindowOverlay) -> Bool {
      let responder = window.firstResponder
      return responder === self || views(of: overlay).contains { $0 === responder }
    }

    private func answers(_ overlay: WindowOverlay, _ event: NSEvent) -> Bool {
      views(of: overlay).contains {
        ($0 as? OverlayKeyView)?.performKeyEquivalent(with: event) == true
      }
    }

    /// A key that reached the window with an overlay up: nil once it is dealt with here. A sheet
    /// over the overlay has a window, and keys, of its own. Until one that was asked for has them, a key
    /// is for nobody: a Return typed for what is behind must not answer it either. Command-Q is the
    /// application's.
    func filter(_ event: NSEvent) -> NSEvent? {
      guard let window, event.window === window, window.attachedSheet == nil else { return event }
      let flags = event.modifierFlags.intersection([.command, .control, .option, .shift])
      if rule.asksForSheet {
        return event.charactersIgnoringModifiers == "q" && flags == .command ? event : nil
      }
      seeField()
      if let awaiting { return wait(event, for: awaiting, in: window) }
      guard let overlay = rule.keyboardOverlay else { return event }
      keepFromPanes()
      guard isHeld(window, by: overlay) else { return nil }
      let responder = window.firstResponder
      if window.composesText { return event }
      if Self.closes(event, flags, for: overlay) {
        if rule.canClose(overlay) { rule.close(overlay) }
        return nil
      }
      guard !flags.isDisjoint(with: [.command, .control]) else { return event }
      if answers(overlay, event) { return nil }
      if NSApp.mainMenu?.performKeyEquivalent(with: event) == true { return nil }
      responder?.keyDown(with: event)
      return nil
    }

    /// A key before the field a pane asked for has the keyboard. Escape gives the field up: what asked
    /// for it has the keyboard again, and the key.
    private func wait(_ event: NSEvent, for holder: Holder, in window: NSWindow) -> NSEvent? {
      guard event.keyCode == 53 else {
        typedAhead.append(event)
        return nil
      }
      stopAwaiting()
      stopWatchingIfIdle()
      return give(holder, in: window) ? event : nil
    }

    /// Escape (when the overlay does not read plain keys), and Command-W.
    private static func closes(
      _ event: NSEvent, _ flags: NSEvent.ModifierFlags, for overlay: WindowOverlay
    ) -> Bool {
      !overlay.readsPlainKeys && event.keyCode == 53 && flags.isEmpty
        || event.charactersIgnoringModifiers == "w" && flags == .command
    }

    /// Return, and the Enter of the number pad.
    static func isReturn(_ event: NSEvent) -> Bool { [36, 76].contains(event.keyCode) }

    /// Nothing in the overlay has the keyboard. Tab gives it to the overlay's first field, and
    /// Return is the overlay's (`overlayReturn`). A field that is about to have it gets the rest.
    override func keyDown(with event: NSEvent) {
      guard let overlay = rule.keyboardOverlay else {
        // For nobody while the pane closes. Once it is gone, neither is this view.
        guard let window else { return }
        if let pane = closing?.responder, Self.isShown(pane, in: window) { return }
        closing = nil
        window.makeFirstResponder(nil)
        return
      }
      if event.keyCode == 48 {
        window?.makeFirstResponder(views(of: overlay).first(where: \.canBecomeKeyView) ?? self)
      } else if overlay.startsInField {
        typedAhead.append(event)
      } else if Self.isReturn(event) {
        _ = answers(overlay, event)
      }
    }
  }
#endif
