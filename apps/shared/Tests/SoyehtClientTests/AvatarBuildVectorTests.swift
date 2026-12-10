import Foundation
import SoyehtProtocol
import Testing

@testable import SoyehtClient

/// `contracts/vectors/avatar-build.json`: what each failure kind of a build says, how a step reads
/// and what a pane says in place of a face, which the Windows and Linux app passes too.
private func step(_ value: JsonValue) throws -> AvatarBuildStep {
  AvatarBuildStep(
    stage: try need(value["stage"].string, "stage"), done: try need(value["done"].int, "done"),
    total: try need(value["total"].int, "total"))
}

@Test func everyFailureKindAndEveryStepAndEveryCaptionIsSaidAsInTheSharedVector() throws {
  let vector = try ContractVector.load("avatar-build")
  for entry in ContractVector.cases(vector, "failures") {
    let kind = try need(entry["kind"].string, "kind")
    #expect(AvatarBuildText.failure(kind) == entry["text"].string, "\(kind)")
  }
  let unknown = vector["unknownFailure"]
  #expect(
    AvatarBuildText.failure(try need(unknown["kind"].string, "kind")) == unknown["text"].string)
  for entry in ContractVector.cases(vector, "progress") {
    #expect(AvatarBuildText.progress(try step(entry)) == entry["text"].string)
  }
  for entry in ContractVector.cases(vector, "captions") {
    let build: AvatarBuild? =
      entry["build"] == .null ? nil : try entry["build"].decoded(AvatarBuild.self)
    let heard = entry["step"] == .null ? nil : try step(entry["step"])
    #expect(
      AvatarBuildText.caption(build: build, step: heard) == entry["text"].string,
      "\(entry["name"].string ?? "")")
  }
}

@Test func theSentencesAreOneForEachKindOfTheContractInItsOrder() throws {
  let kinds = AvatarBuildText.failures.map(\.kind)
  #expect(kinds.count == 26)
  #expect(Set(kinds).count == kinds.count)
  #expect(kinds.first == "missing_frame" && kinds.last == "picture_size")
}

@MainActor @Test func aPaneSaysHowTheFaceIsBeingMadeAndWhyItWasNot() throws {
  let replica = AvatarReplica()
  func changed(_ build: String) throws {
    let avatar = """
      {"avatarId": "a1", "name": "Ada", "kind": "uploaded", "sourceHash": "\(String(repeating: "0", count: 64))",
       "createdAt": "2026-12-05T10:00:00Z", "build": \(build)}
      """
    let event = try JSONDecoder().decode(
      JsonValue.self,
      from: Data(
        """
        {"eventId": "2", "at": "2026-12-05T10:00:00Z", "avatarId": "a1", "avatar": \(avatar)}
        """.utf8))
    try replica.apply(event)
  }
  func heard(_ stage: String, _ done: Int, _ total: Int) throws {
    try replica.applyProgress(
      try JSONDecoder().decode(
        JsonValue.self,
        from: Data(
          #"{"avatarId": "a1", "stage": "\#(stage)", "done": \#(done), "total": \#(total)}"#.utf8)))
  }
  try changed(#"{"state": "none"}"#)
  #expect(replica.faceCaption(for: "a1") == "This avatar has no face yet.")
  // A step heard before the engine said the build runs is not kept.
  try heard("generate", 1, 16)
  try changed(#"{"state": "building"}"#)
  #expect(replica.faceCaption(for: "a1") == "Making the face")
  try heard("generate", 3, 16)
  #expect(replica.faceCaption(for: "a1") == "Making the pictures (3 of 16)")
  try changed(#"{"state": "failed", "failure": "no_face"}"#)
  #expect(replica.faceCaption(for: "a1").hasPrefix("No face was found in the photo."))
  try changed(#"{"state": "building"}"#)
  #expect(replica.faceCaption(for: "a1") == "Making the face")
  #expect(
    replica.faceCaption(for: "someone else") == "This avatar has no picture on this device yet")
}
