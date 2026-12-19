#if os(macOS)
  import Foundation
  import ServiceManagement
  import Testing

  @testable import SoyehtClient

  private final class FakeService: PowerHelperService, @unchecked Sendable {
    private let lock = NSLock()
    private var current: PowerHelperStatus
    private let afterRegister: PowerHelperStatus
    private let fails: Bool
    private(set) var registered = 0
    private(set) var opened = 0

    init(
      _ start: PowerHelperStatus, afterRegister: PowerHelperStatus = .requiresApproval,
      fails: Bool = false
    ) {
      current = start
      self.afterRegister = afterRegister
      self.fails = fails
    }

    var status: PowerHelperStatus { lock.withLock { current } }

    func register() throws {
      try lock.withLock {
        registered += 1
        if fails { throw CocoaError(.fileNoSuchFile) }
        current = afterRegister
      }
    }

    func openLoginItemsSettings() { lock.withLock { opened += 1 } }
  }

  @Suite struct PowerHelperRegistrationTests {
    @Test func aHelperThatIsNotRegisteredIsRegisteredAndWaitsForApproval() {
      let service = FakeService(.notRegistered)
      let registration = PowerHelperRegistration(service: service)
      #expect(registration.register() == .requiresApproval)
      #expect(service.registered == 1)
      #expect(registration.needsApproval)
    }

    @Test func aHelperThatIsAlreadyKnownIsNotRegisteredAgain() {
      for known in [PowerHelperStatus.requiresApproval, .enabled, .notFound] {
        let service = FakeService(known)
        #expect(PowerHelperRegistration(service: service).register() == known)
        #expect(service.registered == 0)
      }
    }

    @Test func aRefusedRegistrationLeavesTheStatusTheSystemReports() {
      let service = FakeService(.notRegistered, fails: true)
      #expect(PowerHelperRegistration(service: service).register() == .notRegistered)
      #expect(service.registered == 1)
    }

    @Test func approvedAndMissingHelpersAskNothingOfThePerson() {
      for status in [PowerHelperStatus.enabled, .notFound, .notRegistered] {
        #expect(!PowerHelperRegistration(service: FakeService(status)).needsApproval)
      }
    }

    @Test func settingsOpenOnlyWhenAskedFor() {
      let service = FakeService(.notRegistered)
      let registration = PowerHelperRegistration(service: service)
      registration.register()
      #expect(service.opened == 0, "registering never opens Settings")
      registration.openApprovalSettings()
      #expect(service.opened == 1)
    }

    @Test func theSystemsStatusesMapToTheSeamsStatuses() {
      #expect(SystemPowerHelperService.status(of: .enabled) == .enabled)
      #expect(SystemPowerHelperService.status(of: .requiresApproval) == .requiresApproval)
      #expect(SystemPowerHelperService.status(of: .notFound) == .notFound)
      #expect(SystemPowerHelperService.status(of: .notRegistered) == .notRegistered)
    }
  }
#endif
