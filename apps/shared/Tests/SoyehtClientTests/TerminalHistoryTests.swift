#if os(macOS)
  import AppKit
  import Foundation
  import SoyehtProtocol
  import SwiftTerm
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
        output += Data(try #require(stretch["output"].string).utf8)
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
        paneId: paneId, owner: surface, sizes: { [surface] in surface.written(at: $0) },
        sink: { [surface] bytes, reset in surface.receive(bytes, reset: reset) })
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

    /// The surface comes on screen.
    func show() { surface.drawHistory() }

    func play(_ replay: SentReplay, chunk: Int = ProtocolLimits.terminalPayloadBytes) throws {
      try start(replay)
      for start in stride(from: 0, to: replay.output.count, by: chunk) {
        try send(replay.output[start..<min(replay.output.count, start + chunk)], at: start)
      }
      try finish(at: replay.output.count)
      show()
    }

    func shown(_ rows: Int) -> [String] {
      (0..<rows).map { row in
        let text =
          terminal.getLine(row: row)?.translateToString(
            trimRight: true, skipNullCellsFollowingWide: true) ?? "<none>"
        return text.replacingOccurrences(of: "[ \0]+$", with: "", options: .regularExpression)
      }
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
    // The replay is whole, and the surface is in no window: it waits for the tab to be shown.
    try reader.finish(at: replay.output.count)
    #expect(reader.shown(1) == [""])
    let window = NSWindow(
      contentRect: .zero, styleMask: .borderless, backing: .buffered, defer: true)
    window.contentView?.addSubview(reader.surface)
    #expect(reader.shown(3) == ["twelve wid", "e!", "now"])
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
      reader.surface.historyTurns = turns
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

  /// What the sizes of a history cost: a whole tail with the most sizes a replay carries, against
  /// the same tail with none. The figures of ADR 0224 are of a release build, where the budget is;
  /// here the ratio only shows that a size costs one layout, whatever the machine does meanwhile.
  @MainActor @Test func aWholeTailOfTheMostSizesCostsOneLayoutForEach() throws {
    var replay = SentReplay()
    var line = 0
    while replay.output.count < ProtocolLimits.tailBytes {
      let text = String(repeating: "word ", count: 3 + line % 20)
      replay.output += Data(String(format: "%06d \(text)\r\n", line).utf8)
      line += 1
    }
    func time(sizes: Int) throws -> Duration {
      let share = replay.output.count / max(sizes, 1)
      replay.sizes = (0..<sizes).map {
        StreamSize(fromOffset: String($0 * share), cols: [119, 56, 80][$0 % 3], rows: 40)
      }
      let reader = try Reader(cols: 51, rows: 40)
      let spent = try ContinuousClock().measure { try reader.play(replay) }
      #expect(reader.terminal.cols == 51 && reader.terminal.rows == 40)
      return spent
    }
    let (none, most) = (try time(sizes: 0), try time(sizes: ProtocolLimits.terminalSizes))
    print("A whole tail: \(none) with no size, \(most) with \(ProtocolLimits.terminalSizes)")
    #expect(most < none * (2 + 2 * ProtocolLimits.terminalSizes))
  }

  extension SentReplay {
    fileprivate init() {}
  }
#endif
