import Foundation
import Security
import SoyehtProtocol

public enum CredentialVault {
  /// The phone's one credential, and the account a computer keeps for each saved machine under
  /// the same service (contract 22, section 5).
  static let phoneAccount = "paired-engine"
  static func machineAccount(_ machineId: String) -> String {
    ProfileValues.pairedMachineAccountPrefix + machineId
  }

  private static func query(_ account: String) -> [String: Any] {
    [
      kSecClass as String: kSecClassGenericPassword,
      // One service for every build (`contracts/profiles.json`, never changed: a different name
      // would hide the credential of every device already paired and force each to pair again).
      kSecAttrService as String: ProfileValues.pairedCredentialService,
      kSecAttrAccount as String: account,
    ]
  }
  public static func load() throws -> DeviceCredential? { try load(account: phoneAccount) }
  public static func save(_ credential: DeviceCredential) throws {
    try save(credential, account: phoneAccount)
  }
  static func load(account: String) throws -> DeviceCredential? {
    guard let data = try KeychainItem.read(query(account), failure: failure) else { return nil }
    let credential = try JSONDecoder().decode(DeviceCredential.self, from: data)
    migrateAccessibility(account)
    return credential
  }
  static func save(_ credential: DeviceCredential, account: String) throws {
    let values: [String: Any] = [
      kSecValueData as String: try JSONEncoder().encode(credential),
      kSecAttrAccessible as String: kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly,
    ]
    let status = KeychainItem.upsert(query(account), values)
    guard status == errSecSuccess else { throw failure(status) }
  }
  /// An item saved before ADR 0177 is readable only while the phone is unlocked; it is made
  /// readable after the first unlock, which is when this runs (the phone is unlocked: the app is in
  /// front). A failure leaves the item as it was and is logged by its status.
  private static func migrateAccessibility(_ account: String) {
    let values = [kSecAttrAccessible as String: kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly]
    let status = SecItemUpdate(query(account) as CFDictionary, values as CFDictionary)
    if status != errSecSuccess {
      clientLogger.error("credential_migration_failed status=\(status)")
    }
  }

  public static func forget() throws { try forget(account: phoneAccount) }
  static func forget(account: String) throws {
    let status = SecItemDelete(query(account) as CFDictionary)
    guard status == errSecSuccess || status == errSecItemNotFound else { throw failure(status) }
  }
  private static func failure(_ status: OSStatus) -> ClientFailure {
    .remote("keychain_unavailable", "Could not access the protected credential (\(status)).")
  }
}
