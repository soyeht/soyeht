import Foundation
import SoyehtProtocol
import Testing

@testable import SoyehtClient

/// `contracts/vectors/avatar-face.json`: what the face section of the avatar screen says and
/// offers from what it knows, which the Windows and Linux app passes too.
private func step(_ value: JsonValue) throws -> AvatarBuildStep {
  AvatarBuildStep(
    stage: try need(value["stage"].string, "stage"), done: try need(value["done"].int, "done"),
    total: try need(value["total"].int, "total"))
}

private func facts(_ value: JsonValue) throws -> AvatarFaceFacts {
  var facts = AvatarFaceFacts()
  facts.avatar = value["avatar"].bool ?? false
  facts.busy = value["busy"].bool ?? false
  if value["build"] != .null { facts.build = try value["build"].decoded(AvatarBuild.self) }
  if value["step"] != .null { facts.step = try step(value["step"]) }
  let models = value["models"]
  if models != .null {
    facts.models.known = models["known"].bool ?? false
    facts.models.installed = models["installed"].bool ?? false
    facts.models.installing = models["installing"].bool ?? false
    facts.models.failure = models["failure"].string
    facts.models.bytes = models["bytes"].int ?? 0
    if models["step"] != .null { facts.models.step = try step(models["step"]) }
  }
  let provider = value["provider"]
  if provider["chosen"].bool == true {
    facts.provider = .init(
      needsKey: provider["needsKey"].bool ?? false,
      keyForAddress: provider["keyForAddress"].bool ?? false)
  }
  return facts
}

@Test func theFaceSectionSaysAndOffersWhatTheSharedVectorSays() throws {
  let vector = try ContractVector.load("avatar-face")
  for entry in ContractVector.cases(vector, "cases") {
    let name = entry["name"].string ?? ""
    let state = AvatarFaceState(try facts(entry["facts"]))
    #expect(state.caption == entry["caption"].string, "\(name)")
    #expect(state.action.rawValue == entry["action"].string, "\(name)")
    #expect(state.button == entry["button"].string, "\(name)")
    #expect(state.enabled == (entry["enabled"].bool ?? false), "\(name)")
    let expected =
      entry["progress"] == .null
      ? nil
      : [
        try need(entry["progress"]["done"].int, "done"),
        try need(entry["progress"]["total"].int, "total"),
      ]
    #expect(state.progress.map { [$0.done, $0.total] } == expected, "\(name)")
  }
  for entry in ContractVector.cases(vector, "sizes") {
    #expect(
      AvatarFaceState.size(try need(entry["bytes"].int, "bytes")) == entry["text"].string)
  }
}
