import Foundation
import SoyehtVoice
import Testing

private func counting(_ count: Int) -> String {
  (1...count).map(String.init).joined(separator: "\n")
}

@Test func aParagraphIsDrawnAsOneTextPerGroupOfLines() {
  let blocks = MarkdownReply.parse(counting(30), streaming: true)
  guard case .paragraph(let runs)? = blocks.first else {
    Issue.record("a counted reply is one paragraph")
    return
  }
  let groups = MarkdownReply.lineGroups(of: runs)
  #expect(groups.count == 3, "30 lines in groups of 12")
  // The groups, one under the other, say what the lines say.
  let text = groups.map { $0.map(\.text).joined() }.joined(separator: "\n")
  #expect(text == counting(30))
  #expect(groups.allSatisfy { $0.count == 1 }, "each group is one run of one style")
}

@Test func aGroupKeepsTheStyleOfASpanThatCrossesALineBreak() {
  let runs = [MarkdownRun("one\ntwo "), MarkdownRun("bold\nstill bold", bold: true)]
  let groups = MarkdownReply.lineGroups(of: runs)
  #expect(groups == [[MarkdownRun("one\ntwo "), MarkdownRun("bold\nstill bold", bold: true)]])
  #expect(MarkdownReply.lineGroups(of: []).isEmpty)
}

@Test func theGroupsOfAGrowingParagraphBeforeTheLastOneDoNotChange() {
  var before: [[MarkdownRun]] = []
  for count in 1...80 {
    guard case .paragraph(let runs)? = MarkdownReply.parse(counting(count), streaming: true).first
    else { continue }
    let groups = MarkdownReply.lineGroups(of: runs)
    // Only the group a line is added to is laid out again.
    #expect(Array(groups.dropLast()) == Array(before.prefix(groups.count - 1)))
    before = groups
  }
}

@Test func theGroupsOfCodeSayTheCodeAsItIs() {
  let samples = [
    "", "one", "a\nb", counting(12), counting(13), counting(40),
    "a\n\n\n\nb", "start\n" + String(repeating: "\n", count: 30) + "end", "x\n\n",
  ]
  for code in samples {
    let groups = MarkdownReply.lineGroups(ofCode: code)
    #expect(groups.joined(separator: "\n") == code, "code of \(code.count) characters")
    #expect(groups.dropLast().allSatisfy { !$0.hasSuffix("\n") && !$0.isEmpty })
  }
  #expect(MarkdownReply.lineGroups(ofCode: counting(30)).count == 3)
}

@Test func theGroupsOfGrowingCodeBeforeTheLastOneDoNotChange() {
  var before: [String] = []
  for count in 1...80 {
    let groups = MarkdownReply.lineGroups(ofCode: counting(count))
    #expect(Array(groups.dropLast()) == Array(before.prefix(groups.count - 1)))
    before = groups
  }
}
