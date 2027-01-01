#if os(macOS)
  import AppKit
  import Foundation
  import SoyehtProtocol
  import SwiftTerm
  import SwiftUI
  import Testing

  @testable import SoyehtClient

  private let paneId = "pane"

  /// A replay as the engine sends it: the stretches of `item` one after the other, with the sizes
  /// they were written at.
  private struct SentReplay {
    var output = Data()
    /// The engine sends no list when it knows no size.
    var sizes: [StreamSize]?

    init(_ item: JsonValue, rows: Int) throws {
      for stretch in item["stretches"].array ?? [] {
        if let cols = stretch["cols"].int {
          sizes =
            (sizes ?? []) + [
              StreamSize(
                fromOffset: String(output.count), cols: UInt32(cols),
                rows: UInt32(stretch["rows"].int ?? rows))
            ]
        }
        if let bytes = stretch["bytes"].array {
          output += Data(bytes.compactMap { $0.int.map(UInt8.init) })
        } else {
          output += Data(try #require(stretch["output"].string).utf8)
        }
      }
    }
  }

  /// A Mac terminal that takes what a client with one subscribed pane receives.
  @MainActor private struct Reader {
    let client = EngineClient()
    let surface = TerminalSurface(
      font: NSFont.monospacedSystemFont(ofSize: 12, weight: .regular))
    var terminal: Terminal { surface.getTerminal() }

    init(cols: Int, rows: Int) throws {
      terminal.resize(cols: cols, rows: rows)
      try client.terminalStreams.install(
        paneId: paneId,
        info: StreamInfo(
          streamId: "stream", paneId: paneId, generation: 1, firstRetainedOffset: "0",
          nextOffset: "0", binaryPaneRef: 1))
      client.claimTerminalOutput(
        paneId: paneId, owner: surface, sizes: { [surface] in surface.history.written($0) },
        sink: { [surface, client] bytes, reset in
          surface.receive(
            bytes, reset: reset, isReplay: client.terminalStreams.isReplaying(paneId))
        })
    }

    func notify(_ name: EventName, _ params: some Encodable) throws {
      try client.receive(
        message: .object([
          "jsonrpc": .string("2.0"), "method": .string(name.rawValue),
          "params": try JsonValue.encoded(params),
        ]))
    }

    func start(_ replay: SentReplay) throws {
      try notify(
        .streamReplayStart,
        StreamReplayStartEvent(
          streamId: "stream", generation: 1, fromOffset: "0",
          toOffset: String(replay.output.count), reset: true, sizes: replay.sizes))
    }

    func send(_ bytes: Data, at offset: Int) throws {
      var header = Data()
      for part in [UInt32(1), 1] { withUnsafeBytes(of: part.bigEndian) { header += $0 } }
      withUnsafeBytes(of: UInt64(offset).bigEndian) { header += $0 }
      try client.receive(.other(Frame(kind: FrameKind.terminal, header: header, payload: bytes)))
    }

    func finish(at offset: Int) throws {
      try notify(
        .streamReplayDone, StreamReplayDoneEvent(streamId: "stream", nextOffset: String(offset)))
      surface.flushOutput()
    }

    /// The view is shown.
    func show() { surface.history.isShown = true }

    func play(_ replay: SentReplay, chunk: Int = ProtocolLimits.terminalPayloadBytes) throws {
      try start(replay)
      for start in stride(from: 0, to: replay.output.count, by: chunk) {
        try send(replay.output[start..<min(replay.output.count, start + chunk)], at: start)
      }
      try finish(at: replay.output.count)
      show()
    }

    func shown(_ rows: Int) -> [String] { (0..<rows).map { text(terminal.getLine(row: $0)) } }

    /// The oldest `rows` lines, the ones above the screen first.
    func oldest(_ rows: Int) -> [String] {
      (0..<rows).map { text(terminal.getScrollInvariantLine(row: $0)) }
    }

    /// What the view shows of `line`: a row of a full-screen program keeps the cells that a
    /// narrower view does not have.
    private func text(_ line: BufferLine?) -> String {
      let text =
        line?.translateToString(
          trimRight: true, endCol: terminal.cols, skipNullCellsFollowingWide: true) ?? "<none>"
      return text.replacingOccurrences(of: "[ \0]+$", with: "", options: .regularExpression)
    }
  }

  @MainActor private func check(chunk: Int = ProtocolLimits.terminalPayloadBytes, times: Int = 1)
    throws
  {
    let vector = try ContractVector.load("terminal-history")
    for item in ContractVector.cases(vector, "replay") {
      let cols = try #require(item["cols"].int)
      let rows = try #require(item["rows"].int)
      let reader = try Reader(cols: cols, rows: rows)
      let replay = try SentReplay(item, rows: rows)
      for _ in 0..<times { try reader.play(replay, chunk: chunk) }
      let expected = (item["screen"].array ?? []).map { $0.string ?? "" }
      #expect(reader.shown(expected.count) == expected, "\(item["name"].string ?? "")")
      let above = (item["history"].array ?? []).map { $0.string ?? "" }
      #expect(reader.oldest(above.count) == above, "\(item["name"].string ?? "")")
      #expect(reader.terminal.cols == cols && reader.terminal.rows == rows)
    }
  }

  @MainActor @Test func aReplayIsDrawnAtTheSizesItWasWrittenAt() throws { try check() }

  @MainActor @Test func aReplayCutInTheMiddleOfItsSequencesIsDrawnTheSame() throws {
    try check(chunk: 3)
  }

  @MainActor @Test func aReplayThatComesTwiceIsDrawnOnce() throws { try check(times: 2) }

  @MainActor @Test func nothingOfAnotherSizeIsShownBeforeItIsWhole() throws {
    let reader = try Reader(cols: 10, rows: 4)
    var replay = SentReplay()
    replay.output = Data("twelve wide!\r\nnow".utf8)
    replay.sizes = [
      StreamSize(fromOffset: "0", cols: 20, rows: 4),
      StreamSize(fromOffset: "14", cols: 10, rows: 4),
    ]
    try reader.start(replay)
    try reader.send(replay.output.prefix(14), at: 0)
    reader.surface.flushOutput()
    #expect(reader.terminal.cols == 10)
    #expect(reader.shown(1) == [""])
    try reader.send(replay.output.suffix(3), at: 14)
    reader.show()
    #expect(reader.shown(1) == [""])
    try reader.finish(at: replay.output.count)
    #expect(reader.shown(3) == ["twelve wid", "e!", "now"])
  }

  /// A tab of a group that is not open is mounted in the window and not seen, as the grid keeps it.
  private struct Tab: View {
    let client: EngineClient
    let isOpen: Bool

    var body: some View {
      MacTerminal(client: client, paneId: paneId, isShown: isOpen).opacity(isOpen ? 1 : 0)
    }
  }

  @MainActor @Test func aTabThatIsNotOpenDrawsItsHistoryWhenItIsOpened() async throws {
    let reader = try Reader(cols: 10, rows: 4)
    let window = NSWindow(
      contentRect: NSRect(x: 0, y: 0, width: 800, height: 400), styleMask: .borderless,
      backing: .buffered, defer: false)
    window.isReleasedWhenClosed = false
    defer { window.close() }
    let host = NSHostingView(rootView: Tab(client: reader.client, isOpen: false))
    window.contentView = host
    host.layoutSubtreeIfNeeded()
    try await waitUntil { reader.client.terminalViewRegistry.identity(for: paneId) != nil }
    let mounted = reader.client.terminalViewRegistry.surface(for: paneId) { reader.surface }.view
    try await waitUntil { mounted.window === window }
    var replay = SentReplay()
    replay.output = Data("old".utf8)
    replay.sizes = [StreamSize(fromOffset: "0", cols: 200, rows: 40)]
    try reader.start(replay)
    try reader.send(replay.output, at: 0)
    try reader.finish(at: replay.output.count)
    let first = { mounted.getTerminal().getLine(row: 0)?.translateToString(trimRight: true) }
    #expect(first() == "")
    host.rootView = Tab(client: reader.client, isOpen: true)
    try await waitUntil { first() == "old" }
  }

  /// Hidden tabs whose programs write after a connection draw one for each frame, so the longest
  /// block of the main thread is one replay.
  @MainActor @Test func hiddenTabsWhoseProgramsWriteDrawOneInEachFrame() throws {
    var frames: [@MainActor () -> Void] = []
    let turns = TerminalHistoryTurns { _, action in frames.append(action) }
    let readers = try (0..<30).map { _ in try Reader(cols: 10, rows: 4) }
    var replay = SentReplay()
    replay.output = Data("old\r\n".utf8)
    replay.sizes = [StreamSize(fromOffset: "0", cols: 20, rows: 4)]
    for reader in readers {
      reader.surface.history.turns = turns
      try reader.start(replay)
      try reader.send(replay.output, at: 0)
      try reader.finish(at: replay.output.count)
    }
    #expect(frames.isEmpty)
    for reader in readers {
      try reader.send(Data("n".utf8), at: replay.output.count)
      try reader.send(Data("ew".utf8), at: replay.output.count + 1)
    }
    for drawn in 0...readers.count {
      #expect(readers.filter { $0.shown(2) == ["old", "new"] }.count == drawn)
      #expect(readers.filter { $0.shown(2) == ["", ""] }.count == readers.count - drawn)
      #expect(frames.count == (drawn < readers.count ? 1 : 0))
      if !frames.isEmpty { frames.removeFirst()() }
    }
  }

  /// A pane that is resized while its history waits, by the person on another device: what its
  /// program writes then waits too, and is drawn at its own size. A size of a process that is gone
  /// is not taken.
  @MainActor @Test func aSizeThatChangesWhileOutputWaitsIsThatOfTheOutputAfterIt() throws {
    let reader = try Reader(cols: 40, rows: 6)
    reader.surface.history.turns = TerminalHistoryTurns { _, _ in }
    var replay = SentReplay()
    replay.output = Data("old\r\n".utf8)
    replay.sizes = [StreamSize(fromOffset: "0", cols: 11, rows: 6)]
    try reader.start(replay)
    try reader.send(replay.output, at: 0)
    try reader.finish(at: 5)
    func resize(to cols: UInt32, generation: UInt32, at offset: Int) throws {
      try reader.notify(
        .streamResized,
        StreamResizedEvent(
          streamId: "stream", generation: generation,
          size: StreamSize(fromOffset: String(offset), cols: cols, rows: 6)))
    }
    // The cursor goes to the last column, whatever it is: the text says the size.
    let line = Data("aaaaaaaaaa\u{1b}[99Gb\r\n".utf8)
    try resize(to: 30, generation: 2, at: 5)
    try reader.send(line, at: 5)
    try resize(to: 10, generation: 1, at: 5 + line.count)
    try reader.send(line, at: 5 + line.count)
    #expect(reader.shown(1) == [""])
    reader.show()
    #expect(reader.shown(3) == ["old", "aaaaaaaaaab", "aaaaaaaaab"])
    // Nothing waits now: live output is drawn at the size of the view.
    try resize(to: 20, generation: 1, at: 5 + 2 * line.count)
    try reader.send(Data(String(repeating: "c", count: 30).utf8), at: 5 + 2 * line.count)
    reader.surface.flushOutput()
    #expect(reader.shown(4).last == String(repeating: "c", count: 30))
  }

  @Test func sizesPastTheEndWaitAndTheOldestGiveWay() throws {
    var position = StreamPosition(streamId: "stream", reference: 1, generation: 1)
    let past = (100..<200).map { StreamSize(fromOffset: String($0), cols: UInt32($0), rows: 24) }
    _ = try position.start(
      StreamReplayStartEvent(
        streamId: "stream", generation: 1, fromOffset: "0", toOffset: "4", reset: true,
        sizes: [StreamSize(fromOffset: "2", cols: 80, rows: 24)] + past))
    #expect(position.sizes.count == StreamPosition.mostSizes)
    position.next = 4
    let oldest = 200 - StreamPosition.mostSizes
    let reached = position.sizeChanges(inLast: 4)
    #expect(reached == [TerminalSizeChange(at: 2, grid: TerminalGrid(cols: oldest, rows: 24))])
    let waiting: [Int] = position.sizes.map { $0.grid.cols }
    #expect(waiting == Array((oldest + 1)..<200))
  }

  /// The size a history is drawn at is not asked of the engine.
  @MainActor @Test func aReplayOfAnotherSizeResizesNoPane() throws {
    let reader = try Reader(cols: 56, rows: 10)
    var asked = 0
    let host = TerminalHost(
      client: reader.client, paneId: paneId, acceptsInput: true,
      resizeTerminal: { _, _, _ in asked += 1 })
    reader.surface.terminalDelegate = host
    var replay = SentReplay()
    replay.output = Data("written wide".utf8)
    replay.sizes = [StreamSize(fromOffset: "0", cols: 119, rows: 40)]
    try reader.play(replay)
    #expect(reader.shown(1) == ["written wide"])
    #expect(asked == 0)
  }

  @MainActor private func recordingReader() throws
    -> (reader: Reader, host: TerminalHost, events: () -> (copied: [String], bells: Int))
  {
    let reader = try Reader(cols: 40, rows: 10)
    var copied: [String] = []
    var bells = 0
    let host = TerminalHost(
      client: reader.client, paneId: paneId, acceptsInput: true,
      ringBell: { bells += 1 }, writeClipboard: { text, _ in copied.append(text) })
    reader.surface.terminalDelegate = host
    return (reader, host, { (copied, bells) })
  }

  /// A history drawn after replay ended suppresses both OSC 52 copies and bells, while live output
  /// afterwards fires both.
  @MainActor @Test func aDrawnHistorySuppressesClipboardAndBellWhileLiveOutputFires() throws {
    let (reader, host, events) = try recordingReader()
    try withExtendedLifetime(host) {
      let payload = Data("\u{1b}]52;c;b2xk\u{07}\u{07}".utf8)
      var replay = SentReplay()
      replay.output = payload
      replay.sizes = [StreamSize(fromOffset: "0", cols: 80, rows: 24)]
      try reader.play(replay)
      #expect(events().copied.isEmpty && events().bells == 0)

      try reader.send(Data("\u{1b}]52;c;bmV3\u{07}\u{07}".utf8), at: payload.count)
      reader.surface.flushOutput()
      #expect(events().copied == ["new"] && events().bells == 1)
    }
  }

  /// A hidden tab whose program writes a bell or copy before its waiting replay is drawn suppresses
  /// only the replay's and fires the live one when its turn runs.
  @MainActor @Test func aHiddenTabFiresLiveBellAndCopyWhenItsTurnDrawsAWaitingReplay() throws {
    let (reader, host, events) = try recordingReader()
    try withExtendedLifetime(host) {
      var frames: [@MainActor () -> Void] = []
      reader.surface.history.turns = TerminalHistoryTurns { _, action in frames.append(action) }
      var replay = SentReplay()
      replay.output = Data("\u{1b}]52;c;b2xk\u{07}\u{07}".utf8)
      replay.sizes = [StreamSize(fromOffset: "0", cols: 80, rows: 24)]
      try reader.start(replay)
      try reader.send(replay.output, at: 0)
      try reader.finish(at: replay.output.count)
      try reader.send(Data("\u{1b}]52;c;bmV3\u{07}\u{07}".utf8), at: replay.output.count)
      #expect(frames.count == 1 && events().copied.isEmpty && events().bells == 0)
      frames.removeFirst()()
      #expect(events().copied == ["new"] && events().bells == 1)
    }
  }

  /// Each size costs a layout of all that is drawn so far, so sizes without end, as a wrong or a
  /// remote engine could send, cost what the most a replay may have cost.
  @Test func sizesWithoutEndCostALayoutForTheMostAReplayMayHave() {
    let view = TerminalGrid(cols: 10, rows: 4)
    var history = TerminalHistory()
    for cols in 20..<120 {
      history.written(.replayed(TerminalGrid(cols: cols, rows: 4)), view: view)
      if cols.isMultiple(of: 2) { _ = history.hold(Data("line\r\n".utf8)) }
    }
    history.written(.replayOver, view: view)
    let stretches = history.takeWhole()
    #expect(stretches.count <= ProtocolLimits.terminalSizes)
    let kept = stretches.reduce(0) { $0 + $1.bytes.count }
    #expect(kept == 50 * 6)
  }

  @Test func aSizeNoPaneHasIsBroughtWithinWhatOneCan() throws {
    var position = StreamPosition(streamId: "stream", reference: 1, generation: 1)
    _ = try position.start(
      StreamReplayStartEvent(
        streamId: "stream", generation: 1, fromOffset: "0", toOffset: "1", reset: true,
        sizes: [StreamSize(fromOffset: "0", cols: .max, rows: 0)]))
    position.next = 1
    let sizes = position.sizeChanges(inLast: 1).map(\.grid)
    #expect(sizes == [TerminalGrid(cols: ProtocolLimits.paneMaxCells, rows: 1)])
  }

  extension SentReplay {
    fileprivate init() {}
  }
#endif
