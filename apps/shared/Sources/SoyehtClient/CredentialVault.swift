import Foundation
import Security

public enum CredentialVault {
  private static var query: [String: Any] {
    [
      kSecClass as String: kSecClassGenericPassword,
      // Kept on purpose, for every build: a different service name would hide the credential of
      // every device already paired and force each one to pair again.
      kSecAttrService as String: "com.soyeht.next.dev.ios.identity",
      kSecAttrAccount as String: "paired-engine",
    ]
  }
  public static func load() throws -> DeviceCredential? {
    guard let data = try KeychainItem.read(query, failure: failure) else { return nil }
    let credential = try JSONDecoder().decode(DeviceCredential.self, from: data)
    migrateAccessibility()
    return credential
  }
  public static func save(_ credential: DeviceCredential) throws {
    let values: [String: Any] = [
      kSecValueData as String: try JSONEncoder().encode(credential),
      kSecAttrAccessible as String: kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly,
    ]
    let status = KeychainItem.upsert(query, values)
    guard status == errSecSuccess else { throw failure(status) }
  }
  /// An item saved before ADR 0177 is readable only while the phone is unlocked; it is made
  /// readable after the first unlock, which is when this runs (the phone is unlocked: the app is in
  /// front). A failure leaves the item as it was and is logged by its status.
  private static func migrateAccessibility() {
    let values = [kSecAttrAccessible as String: kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly]
    let status = SecItemUpdate(query as CFDictionary, values as CFDictionary)
    if status != errSecSuccess {
      clientLogger.error("credential_migration_failed status=\(status)")
    }
  }

  public static func forget() throws {
    let status = SecItemDelete(query as CFDictionary)
    guard status == errSecSuccess || status == errSecItemNotFound else { throw failure(status) }
  }
  private static func failure(_ status: OSStatus) -> ClientFailure {
    .remote("keychain_unavailable", "Could not access the protected credential (\(status)).")
  }
}
