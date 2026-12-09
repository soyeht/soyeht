import Foundation
import SoyehtProtocol
import Testing

@testable import SoyehtClient

private func id(_ name: String) -> Data {
  Data(name.utf8)
    + Data(repeating: 0, count: ProtocolLimits.attachmentHeaderBytes - name.utf8.count)
}

/// The cases of `contracts/vectors/response-attachments.json`, which `soyeht-client` passes as
/// well: the frames that come before their answer are kept across the answers that do not name
/// them.
@Test func theVectorCasesAreTheRulesOfThisClient() throws {
  let file = try ContractVector.load("response-attachments")
  #expect(file["limits"]["transfers"].int == ClientPolicy.responseAttachmentsTransfers)
  #expect(file["limits"]["bytes"].int == ClientPolicy.responseAttachmentsBytes)
  #expect(file["limits"]["ageMs"].int == ClientPolicy.responseAttachmentsAgeMs)
  let base = ContinuousClock.now
  for item in try #require(file["cases"].array) {
    var held = ResponseAttachmentAssembly()
    for step in try #require(item["steps"].array) {
      let at = base.advanced(by: .milliseconds(step["at"].int ?? 0))
      let count = step["bytes"].int ?? 0
      if let frame = step["frame"].string {
        held.accept(id: id(frame), chunk: Data(count: count), now: at)
      } else if let names = step["names"].string {
        let got: String
        do {
          _ = try held.take(id: id(names), declared: count, now: at)
          got = "ok"
        } catch let missing as ResponseAttachmentAssembly.Missing {
          got = missing.rawValue
        }
        #expect(got == step["expect"].string, "\(item["name"].string ?? "?")")
      }
    }
  }
}

@Test func anAnswerThatNamesAnAttachmentGetsItsBytesAndAFrameThatIsNotOneIsRefused() throws {
  let uuid = UUID()
  let header = withUnsafeBytes(of: uuid.uuid) { Data($0) }
  let reference = AttachmentRef(
    attachmentId: uuid.uuidString.lowercased(), mimeType: "image/png", name: "image.png", bytes: "6"
  )
  var assembly = ResponseAttachmentAssembly()
  try assembly.accept(Frame(kind: 3, header: header, payload: Data([1, 2, 3])))
  try assembly.accept(Frame(kind: 3, header: header, payload: Data([4, 5, 6])))
  #expect(try assembly.commit(reference) == Data([1, 2, 3, 4, 5, 6]))
  #expect(throws: ClientFailure.self) { try assembly.commit(reference) }
  #expect(throws: ClientFailure.self) {
    try assembly.accept(Frame(kind: 3, header: header, payload: Data()))
  }
}
