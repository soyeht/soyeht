import Foundation

/// The credential of each paired machine, kept apart under the machine's id (contract 22,
/// section 5). It holds the device key, the token and the engine's public key, so it is kept where
/// only this account reads it.
public protocol MachineVault: Sendable {
  func load(machineId: String) throws -> DeviceCredential?
  func save(_ credential: DeviceCredential, machineId: String) throws
  func forget(machineId: String) throws
}

/// The Keychain, one item for each machine, beside the phone's own.
public struct KeychainMachineVault: MachineVault {
  public init() {}

  public func load(machineId: String) throws -> DeviceCredential? {
    try CredentialVault.load(account: CredentialVault.machineAccount(machineId))
  }

  public func save(_ credential: DeviceCredential, machineId: String) throws {
    try CredentialVault.save(credential, account: CredentialVault.machineAccount(machineId))
  }

  public func forget(machineId: String) throws {
    try CredentialVault.forget(account: CredentialVault.machineAccount(machineId))
  }
}
