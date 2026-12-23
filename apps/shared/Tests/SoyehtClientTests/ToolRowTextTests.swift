import Foundation
import SoyehtProtocol
import Testing

@testable import SoyehtClient

/// The cases of `contracts/vectors/tool-rows.json`, which the desktop client passes as well: the
/// title and locations a tool row draws, each path once and relative to the workspace.
@Test func aToolRowDrawsWhatTheSharedVectorSays() throws {
  let cases = ContractVector.cases(try ContractVector.load("tool-rows"), "cases")
  #expect(cases.count > 20)
  for item in cases {
    let name = item["name"].string ?? ""
    let locations = try (item["locations"].array ?? []).map { location in
      ToolLocation(
        path: try #require(location["path"].string),
        line: location["line"].int.map { UInt32($0) })
    }
    let tool = ToolCall(
      toolCallId: "t", title: try #require(item["title"].string), kind: "edit",
      status: .completed, locations: locations)
    let shown = ToolRowText(tool: tool, root: item["root"].string)
    let expected = item["expected"]
    #expect(shown.title == expected["title"].string, "\(name)")
    #expect(
      shown.locations == (try ContractVector.strings(expected["locations"], "locations")),
      "\(name)")
  }
}

/// The `statuses` of `contracts/vectors/tool-rows.json`: the word at the end of a row.
@Test func aToolRowEndsWithTheSharedWordForItsStatus() throws {
  let statuses = ContractVector.cases(try ContractVector.load("tool-rows"), "statuses")
  #expect(statuses.count == 5)
  for item in statuses {
    let wire = try #require(item["status"].string)
    let status = try #require(ToolStatus(rawValue: wire))
    #expect(status.rowWord == item["word"].string)
  }
  #expect(ToolStatus.unknown("later").rowWord.isEmpty)
}
