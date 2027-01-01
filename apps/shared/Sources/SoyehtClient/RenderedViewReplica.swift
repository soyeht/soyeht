import Foundation
import Observation
import SoyehtProtocol

/// What a client says about a terminal pane's rendered view while it shows it (contract 28).
public enum RenderedViewStatus: Equatable, Sendable {
  /// Nothing has been read yet.
  case loading
  /// The engine does not know which record is this pane's, and never guesses: there is no view.
  case unbound
  /// The engine knows the session and the harness has not written its record yet.
  case pending
  case live
  /// A folder of the harness, or its record, cannot be read.
  case unreadable
  /// A state a later engine sends.
  case unknown(String)
  /// The engine could not be asked (a connection that ended, an engine that does not know the
  /// method), and there is nothing from before to show.
  case unavailable
}

/// What became of an answer this device gave to a harness's question.
public enum RenderedAnswer: Equatable, Sendable {
  case sending
  case answered
  /// The question was no longer the one the harness held: nothing was typed.
  case over
  /// The engine could not be asked; the person may try again.
  case failed
}

/// What a client holds of the rendered view of one terminal pane: the items, in the order the
/// harness wrote them, and what the engine said about the view itself.
public struct RenderedView: Sendable {
  /// The items oldest first (by `order`), at most `ProtocolLimits.renderedViewWindowItems`. An item
  /// that changed (a tool call that ended) is in its first place with its newest version.
  public internal(set) var items: [RenderedItem] = []
  /// The rows the items draw, oldest first, and the question the harness waits on now.
  var rows: [RenderedRow] = []
  /// The furthest a message of `rows` was written, worked out with them.
  var latestRevision: UInt64 = 0
  var waitingQuestion: RenderedQuestion?
  /// What the engine last said of the view; `nil` until it answered.
  public internal(set) var state: RenderedViewState?
  /// The registry id of the harness whose record is read.
  public internal(set) var harness: String?
  /// There is history before the first item: the record is longer than the window the engine
  /// holds, or this client let the oldest go to stay within the same window.
  public internal(set) var earlier = false
  /// What the engine read of the record and did not understand; above zero a view may say it may
  /// be incomplete.
  public internal(set) var ignoredRecords: UInt32 = 0
  /// The last read failed. The items and the state are those of the last one that did not.
  public internal(set) var readFailed = false
  /// The engine's three words for `pane.view.say`: the harness reports its dialogs, it was seen at
  /// its prompt, and it waits there now.
  public internal(set) var reportsQuestions = false
  public internal(set) var started = false
  public internal(set) var idle = false

  /// Where the view ends now; `nil` for a view with no item of a record that has earlier ones.
  var end: RenderedEnd? {
    if let newest = items.last { return .item(newest.localId) }
    return earlier ? nil : .empty
  }

  /// Whether the view shows, after `end`, the person saying what `text` is typed as. It goes by
  /// the item's id, which a record read again keeps: its `order` it does not. A view that no
  /// longer holds that item cannot tell.
  func says(_ text: String, after end: RenderedEnd) -> Bool {
    var later = items[...]
    if case .item(let localId) = end {
      guard let at = items.lastIndex(where: { $0.localId == localId }) else { return false }
      later = items[(at + 1)...]
    }
    guard let typed = RenderedInput.text(text) else { return false }
    return later.contains {
      $0.kind == .user_message && $0.text.flatMap(RenderedInput.text) == typed
    }
  }

  /// Whether a message that waited for the harness may go now.
  var takesMessage: Bool {
    status == .live && !readFailed && reportsQuestions && started && idle && waitingQuestion == nil
  }

  /// The cursor of the next read: the opaque pair of the `afterSeq` and the `epoch` of the page it
  /// came from. `nil` reads the whole view.
  fileprivate var cursor: Cursor?
  /// The newest `seq` the engine said it holds.
  fileprivate var lastSeq: UInt64 = 0
  /// What each held item's `seq` and `order` are, in step with `items`.
  fileprivate var versions: [Version] = []

  public var mayBeIncomplete: Bool { ignoredRecords > 0 }

  public var status: RenderedViewStatus {
    switch state {
    case nil: readFailed ? .unavailable : .loading
    case .unbound: .unbound
    case .pending: .pending
    case .live: .live
    case .unreadable: .unreadable
    case .unknown(let value): .unknown(value)
    }
  }

  /// Whether a page with no items leaves the view as it is.
  fileprivate func isKept(by page: PaneViewPage, lastSeq: UInt64) -> Bool {
    !readFailed
      && state == page.state
      && harness == page.harness
      && reportsQuestions == (page.reportsQuestions == true)
      && started == (page.started == true)
      && idle == (page.idle == true)
      && ignoredRecords == page.ignoredRecords
      && self.lastSeq == lastSeq
      && earlier == (page.earlier || earlier)
      && cursor == .init(afterSeq: lastSeq, epoch: page.epoch)
  }

  fileprivate struct Cursor: Equatable {
    var afterSeq: UInt64
    var epoch: String
  }

  fileprivate struct Version {
    var localId: String
    var seq: UInt64
    var order: UInt64
  }
}

/// What a page asks the reader to do next.
enum RenderedViewStep: Equatable {
  /// The view is up to date with what the engine held when it answered.
  case done
  /// The page stopped early; the next read goes on from its last item.
  case more
  /// What the client held belongs to another view: it was dropped and the next read starts over.
  case restart
  /// Nobody reads this pane's view any more: the page was dropped.
  case dropped
  /// The page answered a read sent with a cursor the view no longer has (the view was shown again,
  /// or the pane was forgotten, while the read was in flight): the page was dropped, and the next
  /// read goes from the cursor the view has now.
  case stale
}

/// The rendered views of the terminal panes a client shows, and the rules that keep each one in
/// step with the engine: the cursor, the order, the bound, and who is reading. It owns no
/// connection: `EngineClient` asks the engine and hands it the pages and the events.
///
/// A view is kept only while a view of the app shows it. The engine follows a record only while
/// somebody reads it (`ProtocolLimits.renderedViewWatchSec`), so the replica reads while it has an
/// owner, again at least every `ClientPolicy.renderedViewKeepAliveMs`, and lets the view go with
/// the last owner: what the screen does not show costs nothing, however long the session is.
@MainActor @Observable
public final class RenderedViewReplica: ClientReplica {
  /// The views of the panes some view shows.
  public private(set) var views: [String: RenderedView] = [:]
  /// The answers this device gave, by pane and by question.
  private var answers: [String: [String: RenderedAnswer]] = [:]
  /// The message this device sent to each pane, until it is in the pane or given up.
  private var messages: [String: RenderedMessage] = [:]
  /// Why the last tap typed nothing; it goes when the draft changes or a tap is taken.
  private var refusals: [String: RenderedInputBlock] = [:]
  /// The panes whose view changed while their message was on its way.
  private var changedUnderWay: Set<String> = []
  /// Who shows each pane. Two views of one pane (a card rebuilt before the old one is taken down)
  /// never end each other's reading.
  @ObservationIgnored private var owners: [String: Set<ObjectIdentifier>] = [:]
  /// The panes whose view holds what the engine last said of it.
  private var current: Set<String> = []
  /// How many times each pane's view was found behind the engine, and that count when the read in
  /// flight was sent: a change told while a read is on its way is not in its answer.
  @ObservationIgnored private var noticed: [String: UInt64] = [:]
  @ObservationIgnored private var asked: [String: UInt64] = [:]
  @ObservationIgnored private var beats: [String: Task<Void, Never>] = [:]
  /// Not private: a test of the client lengthens it so that no beat runs under a loaded host.
  @ObservationIgnored var beatInterval: Duration

  init(
    beatInterval: Duration = .milliseconds(ClientPolicy.renderedViewKeepAliveMs)
  ) {
    self.beatInterval = beatInterval
  }

  /// What the pane's view holds; empty and `loading` for a pane nobody has shown yet.
  public func view(of paneId: String) -> RenderedView { views[paneId] ?? RenderedView() }

  /// The view is shown and nothing the engine told of it is still unread.
  func isCurrent(_ paneId: String) -> Bool { current.contains(paneId) }

  private func outdate(_ paneId: String) {
    noticed[paneId, default: 0] &+= 1
    current.remove(paneId)
  }

  public func answer(to itemId: String, of paneId: String) -> RenderedAnswer? {
    answers[paneId]?[itemId]
  }

  /// Takes `optionId` as the one answer to the question `itemId`: true only when that question is
  /// waiting, offers the option, and was not answered before (the engine checks all of it again).
  func beginAnswer(_ paneId: String, itemId: String, optionId: String) -> Bool {
    guard let question = view(of: paneId).waitingQuestion, question.itemId == itemId,
      question.options.contains(where: { $0.optionId == optionId })
    else { return false }
    switch answers[paneId]?[itemId] {
    case nil, .failed:
      answers[paneId, default: [:]][itemId] = .sending
      return true
    case .sending, .answered, .over:
      return false
    }
  }

  func finishAnswer(_ paneId: String, itemId: String, _ outcome: RenderedAnswer) {
    guard answers[paneId]?[itemId] != nil else { return }
    answers[paneId]?[itemId] = outcome
  }

  public func message(of paneId: String) -> RenderedMessage? { messages[paneId] }

  func refusal(of paneId: String) -> RenderedInputBlock? { refusals[paneId] }

  func noteRefusal(_ paneId: String, _ block: RenderedInputBlock?) { refusals[paneId] = block }

  /// What `pane.view.say` names of the view the person looks at: its cursor. `nil` before a page.
  func readCursor(of paneId: String) -> (epoch: String, afterSeq: String)? {
    views[paneId]?.cursor.map { ($0.epoch, String($0.afterSeq)) }
  }

  /// Takes `text` as the message on its way from this device: false while another is.
  func beginMessage(_ paneId: String, text: String) -> Bool {
    guard isShown(paneId), messages[paneId]?.state != .sending else { return false }
    refusals.removeValue(forKey: paneId)
    let view = view(of: paneId)
    messages[paneId] = RenderedMessage(
      text: text, state: .sending, epoch: view.cursor?.epoch, after: view.end)
    changedUnderWay.remove(paneId)
    return true
  }

  /// What became of the message on its way: `nil` when nothing is left of it here. A message
  /// waits only for the view it was sent against, while that view is shown. True when it waits and
  /// the view changed under way: the change that says it may go can be that one, so the view is
  /// read again.
  @discardableResult
  func finishMessage(_ paneId: String, _ state: RenderedDelivery?) -> Bool {
    guard let message = messages[paneId], message.state == .sending else { return false }
    var left = state
    if left == .waiting,
      !message.mayWait || !isShown(paneId) || view(of: paneId).cursor?.epoch != message.epoch
    {
      left = .refused(.givenUp)
    }
    if let left {
      messages[paneId]?.state = left
    } else {
      messages.removeValue(forKey: paneId)
    }
    return left == .waiting && changedUnderWay.contains(paneId)
  }

  /// The waiting message, on its way again, once the view says the harness waits for it.
  func takeWaitingMessage(_ paneId: String) -> String? {
    guard let message = messages[paneId], message.state == .waiting, isCurrent(paneId),
      view(of: paneId).takesMessage
    else { return nil }
    messages[paneId]?.state = .sending
    // It is typed now: what the view took in while it waited is not it.
    messages[paneId]?.after = view(of: paneId).end
    changedUnderWay.remove(paneId)
    return message.text
  }

  /// The text of a message that was not said to have arrived and that the view shows the person
  /// said since: it was submitted, at the computer for one. What was said of it goes with it.
  /// Another conversation, which has another `epoch`, may hold the same words said long ago.
  func takeArrivedMessage(_ paneId: String) -> String? {
    guard let message = messages[paneId], message.state.mayHaveArrived, let end = message.after,
      view(of: paneId).cursor?.epoch == message.epoch,
      view(of: paneId).says(message.text, after: end)
    else { return nil }
    messages.removeValue(forKey: paneId)
    return message.text
  }

  /// The person changed the field or gave the message up: it does not wait, and its refusal is old.
  func dropMessage(_ paneId: String) {
    if messages[paneId]?.state != .sending { messages.removeValue(forKey: paneId) }
  }

  /// A message does not go by itself into a session other than the one it was for, or after a
  /// time nothing was heard: one that waits is given up, which is said, and one on its way may no
  /// longer wait.
  func stopWaiting(_ paneId: String) {
    guard let message = messages[paneId] else { return }
    switch message.state {
    case .waiting: messages[paneId]?.state = .refused(.givenUp)
    case .sending: messages[paneId]?.mayWait = false
    case .refused: break
    }
  }

  /// The pane ended or runs another program than the one its view shows: a message that waits
  /// for that program would not reach it.
  func paneChanged(_ pane: Pane) {
    guard let harness = views[pane.paneId]?.harness else { return }
    if pane.state == .dead || pane.terminalHarness?.id != harness { stopWaiting(pane.paneId) }
  }

  /// A pane that is gone takes its message and answers with it.
  func remove(_ paneId: String) {
    forget(paneId)
    answers.removeValue(forKey: paneId)
    messages.removeValue(forKey: paneId)
  }

  /// The panes some view shows now.
  var shownPaneIds: [String] { owners.keys.sorted() }

  func isShown(_ paneId: String) -> Bool { owners[paneId]?.isEmpty == false }

  // MARK: Who reads

  /// A view shows `paneId`. True for the first one, which starts the reading.
  func attach(_ owner: AnyObject, paneId: String) -> Bool {
    let first = owners[paneId]?.isEmpty ?? true
    owners[paneId, default: []].insert(ObjectIdentifier(owner))
    if first {
      views[paneId] = RenderedView()
      outdate(paneId)
    }
    return first
  }

  /// A view stopped showing `paneId`. True for the last one: the view goes, and so does the beat.
  func detach(_ owner: AnyObject, paneId: String) -> Bool {
    guard owners[paneId]?.remove(ObjectIdentifier(owner)) != nil, owners[paneId]?.isEmpty == true
    else { return false }
    forget(paneId)
    return true
  }

  /// A pane that is gone, or a view that nothing shows.
  func forget(_ paneId: String) {
    owners.removeValue(forKey: paneId)
    views.removeValue(forKey: paneId)
    answers[paneId] = answers[paneId]?.filter { $0.value == .sending }
    // What is on its way, was refused or was given up is still to be said when the pane is shown
    // again.
    stopWaiting(paneId)
    refusals.removeValue(forKey: paneId)
    changedUnderWay.remove(paneId)
    beats.removeValue(forKey: paneId)?.cancel()
    current.remove(paneId)
    noticed.removeValue(forKey: paneId)
    asked.removeValue(forKey: paneId)
  }

  // MARK: The beat

  /// Runs `fire` every beat while `paneId` is shown. The engine stops following a record that
  /// nobody has read for `renderedViewWatchSec`, and the events say only when the view changed:
  /// the beat is the read of a view that does not.
  func startBeat(_ paneId: String, fire: @escaping @MainActor () -> Void) {
    beats.removeValue(forKey: paneId)?.cancel()
    guard isShown(paneId) else { return }
    let interval = beatInterval
    beats[paneId] = Task { [weak self] in
      while !Task.isCancelled {
        do { try await Task.sleep(for: interval) } catch { return }
        guard let self, self.isShown(paneId) else { return }
        fire()
      }
    }
  }

  // MARK: What to ask, and what the engine answered

  /// The parameters of the next read of `paneId`'s view, or nil when nobody shows it.
  func nextRead(of paneId: String) -> PaneViewReadParams? {
    guard let view = views[paneId], isShown(paneId) else { return nil }
    asked[paneId] = noticed[paneId]
    return PaneViewReadParams(
      paneId: paneId,
      afterSeq: view.cursor.map { String($0.afterSeq) },
      epoch: view.cursor?.epoch,
      limit: UInt32(ProtocolLimits.renderedViewPageItems))
  }

  /// Takes the engine's page, the answer to `read`. A page of a read sent with a cursor that is
  /// not the view's now is dropped, and a page that does not follow the cursor it was read with
  /// starts the view over instead of being merged into it.
  func apply(_ page: PaneViewPage, answering read: PaneViewReadParams) throws -> RenderedViewStep {
    guard var view = views[page.paneId], isShown(page.paneId) else { return .dropped }
    guard read.afterSeq == view.cursor.map({ String($0.afterSeq) }),
      read.epoch == view.cursor?.epoch
    else { return .stale }
    let incoming = try Self.versions(of: page)
    guard let lastSeq = UInt64(page.lastSeq) else { throw ClientFailure.invalidFrame }
    let previous = page.reset ? nil : view.cursor?.afterSeq
    let foreign = view.cursor.map { $0.epoch != page.epoch } ?? false
    if foreign && !page.reset {
      // Items above an `afterSeq` of another view are not the rest of this one.
      answers[page.paneId] = answers[page.paneId]?.filter { $0.value == .sending }
      stopWaiting(page.paneId)
      view = RenderedView()
      views[page.paneId] = view
      current.remove(page.paneId)
      return .restart
    }
    // The beat reads a view that did not change: nothing is drawn again for it.
    let kept = !page.reset && page.items.isEmpty && view.isKept(by: page, lastSeq: lastSeq)
    // A view numbered again drops settled answers, keeping any answer still on its way.
    if page.reset {
      answers[page.paneId] = answers[page.paneId]?.filter { $0.value == .sending }
      stopWaiting(page.paneId)
      view = RenderedView()
    }
    view.readFailed = false
    view.state = page.state
    view.harness = page.harness
    view.reportsQuestions = page.reportsQuestions == true
    view.started = page.started == true
    view.idle = page.idle == true
    view.ignoredRecords = page.ignoredRecords
    view.lastSeq = lastSeq
    if !kept { Self.merge(page.items, incoming, into: &view) }
    view.earlier = page.earlier || view.earlier
    // The page's last item is the cursor while it says there are more, and `lastSeq` when it does
    // not: `lastSeq` would skip what the page left out.
    var step = RenderedViewStep.done
    if page.hasMore, let last = incoming.last {
      // A page that goes no further than the cursor it was read after would be read again for ever.
      if previous.map({ last.seq > $0 }) ?? true {
        view.cursor = .init(afterSeq: last.seq, epoch: page.epoch)
        step = .more
      }
    } else {
      view.cursor = .init(afterSeq: lastSeq, epoch: page.epoch)
    }
    if !kept { views[page.paneId] = view }
    if step == .done && asked[page.paneId] == noticed[page.paneId] {
      current.insert(page.paneId)
    } else {
      current.remove(page.paneId)
    }
    return step
  }

  /// Takes what the engine said about a view it changed. True when the view has to be read again.
  func noteChange(_ event: PaneViewChangedEvent) -> Bool {
    guard var view = views[event.paneId], isShown(event.paneId) else { return false }
    let changed =
      view.cursor == nil || view.state != event.state || UInt64(event.lastSeq) != view.lastSeq
    if view.state != event.state {
      view.state = event.state
      views[event.paneId] = view
    }
    if changed { outdate(event.paneId) }
    if messages[event.paneId]?.state == .sending { changedUnderWay.insert(event.paneId) }
    // The event of a harness found or back at its prompt says nothing but that the view changed.
    return changed || messages[event.paneId]?.state == .waiting
      || (view.reportsQuestions && !view.started)
  }

  /// The engine refused to read `paneId`'s view (it has none: not a terminal pane, or not a pane).
  /// Asking again would be refused again: the beat ends, and only a new connection or a view shown again reads it.
  func noteRefused(_ paneId: String) {
    noteFailure(of: paneId)
    beats.removeValue(forKey: paneId)?.cancel()
  }

  /// The read of `paneId` failed: what was held stays, marked.
  func noteFailure(of paneId: String) {
    current.remove(paneId)
    guard var view = views[paneId], !view.readFailed else { return }
    view.readFailed = true
    views[paneId] = view
  }

  // MARK: ClientReplica

  /// A disconnect ends the beats; the views stay where they are, and `resume` starts them again.
  func cancelInFlight() {
    for beat in beats.values { beat.cancel() }
    beats.removeAll()
    // What changes while nothing is connected is not told.
    for paneId in views.keys { outdate(paneId) }
    // A message of a view that closed while it was sent is one of these too.
    for paneId in messages.keys { stopWaiting(paneId) }
  }

  /// A paired device forgets what the engine said; the views that are shown start empty and are
  /// read again with the next connection.
  func reset() {
    for paneId in views.keys {
      views[paneId] = RenderedView()
      outdate(paneId)
    }
    // The engine checks every answer, so one still on its way is all that has to be remembered.
    answers = answers.mapValues { $0.filter { $0.value == .sending } }
    // What this device says of its own message is not the engine's.
    for paneId in messages.keys { stopWaiting(paneId) }
    refusals.removeAll()
    changedUnderWay.removeAll()
  }

  // MARK: Merging

  private static func versions(of page: PaneViewPage) throws -> [RenderedView.Version] {
    try page.items.map { item in
      guard let seq = UInt64(item.seq), let order = UInt64(item.order) else {
        throw ClientFailure.invalidFrame
      }
      return RenderedView.Version(localId: item.localId, seq: seq, order: order)
    }
  }

  /// Replaces the items `incoming` names by their `localId` (never with an older version), adds
  /// the others, keeps them by `order`, and lets the oldest go beyond the window.
  private static func merge(
    _ items: [RenderedItem], _ incoming: [RenderedView.Version], into view: inout RenderedView
  ) {
    var places: [String: Int] = [:]
    for (index, version) in view.versions.enumerated() { places[version.localId] = index }
    var held = Array(zip(view.versions, view.items))
    for (version, item) in zip(incoming, items) {
      if let place = places[version.localId] {
        if version.seq >= held[place].0.seq { held[place] = (version, item) }
      } else {
        places[version.localId] = held.count
        held.append((version, item))
      }
    }
    held.sort { $0.0.order < $1.0.order }
    let window = ProtocolLimits.renderedViewWindowItems
    if held.count > window {
      held.removeFirst(held.count - window)
      view.earlier = true
    }
    view.versions = held.map(\.0)
    view.items = held.map(\.1)
    view.drawRows()
  }
}
