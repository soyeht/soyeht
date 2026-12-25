import Foundation
import SoyehtProtocol
import Testing

@testable import SoyehtClient

/// The Mac's form of the file of saved machines, against `contracts/vectors/saved-machines.json`,
/// which the command line reads when it names the machines that still list this computer
/// (contract 13).
@Test func theSavedMachinesAreReadAndWrittenAsTheVectorHoldsThem() throws {
  let vector = try ContractVector.load("saved-machines")
  let folder = URL.temporaryDirectory.appending(path: "sn-saved-\(UUID().uuidString)")
  try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
  defer { try? FileManager.default.removeItem(at: folder) }
  let file = folder.appending(path: ClientPolicy.savedMachinesFile)
  try JSONEncoder().encode(vector["mac"]).write(to: file)
  let store = FileMachineStore(url: file)

  let machines = try store.load()
  let paired = machines.filter { $0.route == .paired }.map { [$0.id, $0.name] }
  let expected = try ContractVector.cases(vector, "paired").map {
    try ContractVector.strings($0, "a paired machine")
  }
  #expect(paired == expected)

  try store.save(machines)
  let written = try JSONDecoder().decode(JsonValue.self, from: Data(contentsOf: file))
  #expect(written == vector["mac"])
}
