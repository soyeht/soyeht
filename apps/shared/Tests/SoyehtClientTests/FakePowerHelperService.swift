import Foundation

@testable import SoyehtClient

/// The system's service management for the power helper, without the system: it registers
/// nothing and opens nothing, and counts what it was asked.
final class FakePowerHelperService: PowerHelperService, @unchecked Sendable {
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
