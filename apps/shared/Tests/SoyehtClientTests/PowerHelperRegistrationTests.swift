import Foundation
import Testing

@testable import SoyehtClient

#if os(macOS)
  import ServiceManagement
#endif

@Suite struct PowerHelperRegistrationTests {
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

  #if os(macOS)
    @Test func theSystemsStatusesMapToTheSeamsStatuses() {
      #expect(SystemPowerHelperService.status(of: .enabled) == .enabled)
      #expect(SystemPowerHelperService.status(of: .requiresApproval) == .requiresApproval)
      #expect(SystemPowerHelperService.status(of: .notFound) == .notFound)
      #expect(SystemPowerHelperService.status(of: .notRegistered) == .notRegistered)
    }
  #endif
}
