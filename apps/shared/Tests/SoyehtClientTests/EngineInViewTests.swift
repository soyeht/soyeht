import Testing

@testable import SoyehtClient

@Suite struct EngineInViewRules {
  private func status(_ state: MachineStatus.State) -> MachineStatus {
    MachineStatus(state: state, text: "words of the machine", command: nil)
  }

  @Test func thisComputerWithNoEngineShowsItsOwnSetup() {
    #expect(
      EngineInView.of(machine: nil, connected: false, setupComplete: false) == .thisComputerDown)
    for complete in [false, true] {
      #expect(
        EngineInView.of(machine: nil, connected: true, setupComplete: complete)
          == .answers(needsSetup: !complete))
    }
  }

  @Test func aMachineThatIsNotConnectedShowsOnlyItsOwnState() {
    let states: [MachineStatus.State] = [
      .connecting, .notReachable, .needsPerson, .changed, .sameEngine, .revoked,
    ]
    for state in states {
      let status = status(state)
      // The state decides, whatever the client's own flag says while the line is ending.
      for connected in [false, true] {
        #expect(
          EngineInView.of(
            machine: ("Box", status), connected: connected, setupComplete: false)
            == .machineAway(name: "Box", status: status), "\(state)")
      }
    }
    // A status that still says connected does not make a lost line this computer's engine.
    let status = status(.connected)
    #expect(
      EngineInView.of(machine: ("Box", status), connected: false, setupComplete: true)
        == .machineAway(name: "Box", status: status))
  }

  @Test func aMachineThatAnswersShowsItsChecklistWhileSomethingIsMissingThere() {
    for complete in [false, true] {
      #expect(
        EngineInView.of(
          machine: ("Box", status(.connected)), connected: true, setupComplete: complete)
          == .answers(needsSetup: !complete))
    }
  }
}
