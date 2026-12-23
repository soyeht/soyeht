import SoyehtProtocol
import Testing

@testable import SoyehtClient

/// The cases of `contracts/vectors/engine-in-view.json`, which the desktop client passes as well.
@Suite struct EngineInViewRules {
  /// The state the vectors call `name`.
  private func state(_ name: String) throws -> MachineStatus.State {
    let states: [String: MachineStatus.State] = [
      "connecting": .connecting, "connected": .connected, "notReachable": .notReachable,
      "needsPerson": .needsPerson, "changed": .changed, "sameEngine": .sameEngine,
      "revoked": .revoked,
    ]
    return try #require(states[name], "the vectors name a state this test does not know")
  }

  @Test func everySharedCaseSpeaksOfTheComputerInView() throws {
    let cases = ContractVector.cases(try ContractVector.load("engine-in-view"), "cases")
    #expect(cases.count >= 13)
    for item in cases {
      let machine = try item["machine"].string.map {
        (
          name: "Box",
          status: MachineStatus(state: try state($0), text: "words of the machine", command: nil)
        )
      }
      let shown = EngineInView.of(
        machine: machine, connected: try #require(item["connected"].bool),
        setupComplete: try #require(item["setupComplete"].bool))
      let expected = item["expected"]
      let wanted: EngineInView
      switch expected["shows"].string {
      case "thisComputerDown": wanted = .thisComputerDown
      case "machineAway":
        let machine = try #require(machine)
        wanted = .machineAway(name: machine.name, status: machine.status)
      default: wanted = .answers(needsSetup: try #require(expected["needsSetup"].bool))
      }
      #expect(shown == wanted, "\(item["name"].string ?? "")")
    }
  }
}
