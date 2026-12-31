import Foundation
import SoyehtProtocol
import Testing

@testable import SoyehtClient

/// The words of a move: the cases of `contracts/vectors/move.json` that the Windows and Linux app
/// passes too, and the sentences of the progress and the record.
@Suite("The words of a move")
struct MoveWordsTests {
  @Test("every refusal of the vector reads as its sentence")
  func refusals() throws {
    let cases = try ContractVector.load("move")["refusals"].array ?? []
    #expect(cases.count >= 25)
    for found in cases {
      let fills = found["fills"]
      let reason = MoveRefusal(rawValue: found["reason"].string ?? "")
      let subject = ["name", "folder", "operation"].compactMap { fills[$0].string }.first
      let finding = MoveFinding(reason: try #require(reason), subject: subject)
      let names = MoveWords.Names(
        machine: fills["machine"].string ?? "", source: fills["source"].string ?? "",
        harness: fills["harness"].string ?? "")
      var text = MoveWords.refusal(finding, names)
      if found["reason"].string == "too_large" {
        // The vector writes the sizes as the person reads them; the engine sends bytes.
        text = MoveWords.fill(
          ClientPolicy.moveRefusalTooLarge,
          [("size", fills["size"].string ?? ""), ("limit", fills["limit"].string ?? "")])
        // Bytes are said in the unit the person reads, in their own number format.
        let said = MoveWords.refusal(
          MoveFinding(reason: .too_large, size: "104857600", limit: "100663296"), names)
        #expect(said.hasPrefix("This move is ") && said.contains(" MB"), "\(said)")
      }
      #expect(text == found["text"].string, "\(found["key"].string ?? "")")
    }
  }

  @Test("every warning of the vector reads as its sentence")
  func warnings() throws {
    let cases = try ContractVector.load("move")["warnings"].array ?? []
    #expect(cases.count >= 5)
    for found in cases {
      let warning = MoveWarning(
        kind: try #require(MoveWarningKind(rawValue: found["kind"].string ?? "")),
        subject: found["subject"].string)
      let names = MoveWords.Names(machine: found["here"].string ?? ClientPolicy.moveThisComputer)
      #expect(MoveWords.warning(warning, names) == found["text"].string)
    }
  }

  @Test("a reason this build does not know says the general sentence")
  func unknownReason() {
    let finding = MoveFinding(reason: MoveRefusal(rawValue: "from_the_future") ?? .unknown("x"))
    #expect(MoveWords.refusal(finding, MoveWords.Names()) == ClientPolicy.moveRefusalOther)
  }

  @Test("sending counts in the unit of the total")
  func sending() {
    #expect(MoveWords.sending(done: 0, total: 40_000_000).hasPrefix("Sending 0 of "))
    let text = MoveWords.sending(done: 12_000_000, total: 40_000_000)
    #expect(text.hasPrefix("Sending ") && text.contains(" of "), "\(text)")
    // Once the work is all sent, both numbers are the same.
    let all = MoveWords.sending(done: 40_000_000, total: 40_000_000)
    let parts = all.dropFirst("Sending ".count).components(separatedBy: " of ")
    #expect(parts.count == 2 && parts[1].hasPrefix(parts[0]), "\(all)")
  }

  @Test("a phase has its words")
  func phases() {
    #expect(MoveWords.phase(.packing, machine: "Linux box") == ClientPolicy.moveProgressPacking)
    #expect(MoveWords.phase(.cloning, machine: "Linux box") == "Cloning the project on Linux box")
    #expect(MoveWords.phase(.unpacking, machine: "Linux box") == "Setting it up on Linux box")
  }

  @Test("the record and the arrival say where and when")
  func records() {
    #expect(MoveWords.record(machine: "Linux box", time: "5m ago") == "Moved to Linux box, 5m ago")
    #expect(
      MoveWords.arrived(machine: "Mac Studio", time: "just now")
        == "Moved here from Mac Studio, just now")
    #expect(MoveWords.arrived(machine: "Mac Studio", time: nil) == "Moved here from Mac Studio")
    #expect(MoveWords.unfinished(machine: "Linux box") == "A move to Linux box didn't finish.")
    #expect(MoveWords.record(machine: "Linux box", time: nil).contains("Linux box"))
  }

  @Test("a time is said in the largest unit that fits")
  func times() {
    #expect(MoveWords.ago(at: 100, now: 130) == ClientPolicy.moveAgoNow)
    #expect(MoveWords.ago(at: 500, now: 100) == ClientPolicy.moveAgoNow)
    #expect(MoveWords.ago(at: 0, now: 300) == "5m ago")
    #expect(MoveWords.ago(at: 0, now: 7_200).hasSuffix(" ago"))
  }

  @Test("what goes and what stays are counted and named")
  func facts() {
    let summary = MoveSummary(
      branch: "feat/x", head: "abc", repoKey: "host/a/b", changedFiles: 3, newFiles: 1,
      leftBehind: MoveLeftBehind(
        ignored: 2, large: MoveFileList(names: ["big.bin"], count: 1),
        secret: MoveFileList(names: [".env"], count: 1)),
      estimatedBytes: "2048", harness: "claude", turnRunning: false, nativeLikely: true)
    let goes = MoveWords.whatGoes(summary)
    #expect(goes.count == 2)
    #expect(goes[0].hasPrefix("3 changed files, 1 new files, "), "\(goes[0])")
    #expect(goes[1] == ClientPolicy.moveMemoryNative)
    let stays = MoveWords.staysBehind(summary)
    #expect(stays.count == 3)
    #expect(stays[0] == "2 ignored files stay here")
    #expect(stays[1].contains("big.bin") && stays[2].contains(".env"))
  }

  @Test("staysBehind reports unlisted large and secret-looking files")
  func staysBehindOverflow() {
    let summary = MoveSummary(
      branch: "feat/x", head: "abc", repoKey: "host/a/b", changedFiles: 1, newFiles: 0,
      leftBehind: MoveLeftBehind(
        ignored: 0, large: MoveFileList(names: ["big.bin"], count: 13),
        secret: MoveFileList(names: [".env"], count: 2)),
      estimatedBytes: "10", harness: "h", turnRunning: false, nativeLikely: true)
    let stays = MoveWords.staysBehind(summary)
    #expect(stays.contains("and 12 more large files"), "\(stays)")
    #expect(stays.contains("and 1 more secret-looking file"), "\(stays)")
  }

  /// The `sourceNamed` section of `contracts/vectors/move.json`, which the Windows and Linux app
  /// passes too.
  @Test("the sheet names the source and the end it waits for as the vector says")
  func sourceNamed() throws {
    let vector = try ContractVector.load("move")["sourceNamed"]
    let machine = try #require(vector["machine"].string)
    func moving(_ found: JsonValue) -> MoveSheet {
      var sheet = MoveSheet(
        paneId: "p", source: found["source"].string ?? ClientPolicy.moveThisComputer, harness: "",
        computers: [(engineId: "e1", name: machine)], chosen: 0, moveId: "m1")
      if let phase = found["phase"].string.flatMap(MovePhase.init(rawValue:)) {
        sheet.apply(.report(index: 0, .phase(phase)))
      }
      return sheet
    }
    for found in ContractVector.cases(vector, "silent") {
      var sheet = moving(found)
      let end = found["end"].string == "source" ? MoveEnd.source : .target
      sheet.apply(.report(index: 0, .unreachable(end)))
      #expect(sheet.silent == found["text"].string && sheet.waiting == nil)
    }
    for found in ContractVector.cases(vector, "waiting") {
      var sheet = moving(found)
      sheet.apply(.report(index: 0, .waiting(.source)))
      #expect(sheet.waiting == found["text"].string && sheet.silent == nil)
    }
    let pauses: [String: MovePause] = [
      "nowhere": .nowhere, "cancelling_here": .cancellingHere(committed: false),
      "committing": .committing,
    ]
    for found in ContractVector.cases(vector, "pauses") {
      var sheet = moving(found)
      let pause = try #require(pauses[found["at"].string ?? ""])
      sheet.apply(.ended(index: 0, .paused(pause)))
      let page = try #require(sheet.paused(MoveEnds(), now: Date()))
      let text = try #require(found["text"].string)
      #expect(page.lines == [text])
    }
  }
}
