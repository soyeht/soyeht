import Foundation
import SoyehtProtocol
import Testing

@testable import SoyehtClient

#if os(macOS)
  import ServiceManagement
#endif

@Suite struct PowerHelperRegistrationTests {
  /// How long a stand-in that answers at once may take on a busy machine. A test that passes does
  /// not spend it.
  private static let answer = 60.0

  @Test func aHelperThatIsNotRegisteredIsRegisteredAndWaitsForApproval() {
    let service = FakePowerHelperService(.notRegistered)
    let registration = PowerHelperRegistration(service: service)
    #expect(registration.register() == .requiresApproval)
    #expect(service.registered == 1)
    #expect(registration.status == .requiresApproval)
  }

  @Test func aHelperThatIsAlreadyKnownIsNotRegisteredAgain() {
    for known in [PowerHelperStatus.requiresApproval, .enabled, .notFound] {
      let service = FakePowerHelperService(known)
      #expect(PowerHelperRegistration(service: service).register() == known)
      #expect(service.registered == 0)
    }
  }

  @Test func aRefusedRegistrationLeavesTheStatusTheSystemReports() {
    let service = FakePowerHelperService(.notRegistered, fails: true)
    #expect(PowerHelperRegistration(service: service).register() == .notRegistered)
    #expect(service.registered == 1)
  }

  @Test func theStatusIsReadWithoutChangingIt() {
    for status in [PowerHelperStatus.enabled, .notFound, .notRegistered] {
      let service = FakePowerHelperService(status)
      #expect(PowerHelperRegistration(service: service).status == status)
      #expect(service.registered == 0)
    }
  }

  @Test func settingsOpenOnlyWhenAskedFor() {
    let service = FakePowerHelperService(.notRegistered)
    let registration = PowerHelperRegistration(service: service)
    registration.register()
    #expect(service.opened == 0, "registering never opens Settings")
    registration.openApprovalSettings()
    #expect(service.opened == 1)
  }

  @Test func anUninstallTakesBackWhatWasRegisteredAndNothingElse() {
    let never = FakePowerHelperService(.notRegistered)
    #expect(PowerHelperRegistration(service: never).unregister(within: Self.answer))
    #expect(never.unregistered == 0)
    for status in [PowerHelperStatus.requiresApproval, .enabled] {
      let service = FakePowerHelperService(status)
      #expect(PowerHelperRegistration(service: service).unregister(within: Self.answer))
      #expect(service.unregistered == 1)
      #expect(service.status == .notRegistered)
    }
  }

  @Test func aRegistrationThatStaysOrDoesNotAnswerIsAFailure() {
    let refused = FakePowerHelperService(.enabled, fails: true)
    #expect(!PowerHelperRegistration(service: refused).unregister(within: Self.answer))
    let late = FakePowerHelperService(.enabled)
    late.unregistering.lock()
    #expect(!PowerHelperRegistration(service: late).unregister(within: 0.05))
    late.unregistering.unlock()
  }

  @Test func theProgramTakesTheRegistrationBackOnlyWhenStartedToDoIt() {
    let service = FakePowerHelperService(.enabled)
    let registration = { PowerHelperRegistration(service: service) }
    let flag = ClientPolicy.uninstallUnregisterHelperFlag
    #expect(
      PowerHelperRegistration.uninstallExit(arguments: ["app"], registration: registration) == nil)
    #expect(service.unregistered == 0)
    #expect(
      PowerHelperRegistration.uninstallExit(arguments: ["app", flag], registration: registration)
        == EXIT_SUCCESS)
    #expect(service.unregistered == 1)
  }

  #if os(macOS)
    @Test func theSystemsStatusesMapToTheSeamsStatuses() {
      #expect(SystemPowerHelperService.status(of: .enabled) == .enabled)
      #expect(SystemPowerHelperService.status(of: .requiresApproval) == .requiresApproval)
      #expect(SystemPowerHelperService.status(of: .notFound) == .notFound)
      #expect(SystemPowerHelperService.status(of: .notRegistered) == .notRegistered)
    }
  #endif
}
