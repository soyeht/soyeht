// Generated from contracts/profiles.json. Do not edit.
public struct ProfileValues: Sendable {
    public let name: String
    public let applicationSupportSubpath: String
    public let tcpPort: UInt16
    public let macAppName: String
    public let windowTitle: String
    public let appBundleId: String
    public let engineLaunchdLabel: String
    public let ptydLaunchdLabel: String
    public let powerdLaunchdLabel: String

    public static let dev = ProfileValues(
        name: "dev",
        applicationSupportSubpath: "Soyeht.next/dev",
        tcpPort: 8291,
        macAppName: "Soyeht Dev",
        windowTitle: "Soyeht · Dev",
        appBundleId: "com.soyeht.next.dev.mac",
        engineLaunchdLabel: "com.soyeht.next.dev.engine",
        ptydLaunchdLabel: "com.soyeht.next.dev.ptyd",
        powerdLaunchdLabel: "com.soyeht.next.dev.powerd"
    )
    public static let prod = ProfileValues(
        name: "prod",
        applicationSupportSubpath: "Soyeht.next",
        tcpPort: 8290,
        macAppName: "Soyeht Next",
        windowTitle: "Soyeht",
        appBundleId: "com.soyeht.next.mac",
        engineLaunchdLabel: "com.soyeht.next.engine",
        ptydLaunchdLabel: "com.soyeht.next.ptyd",
        powerdLaunchdLabel: "com.soyeht.next.powerd"
    )

    public static let all = [dev, prod]
    public static let selectionEnvironment = "SOYEHT_PROFILE"
    public static let engineSocketName = "engine.sock"
    public static let ptydSocketName = "ptyd.sock"
    /// The Keychain service of the voice provider keys, one for both profiles.
    public static let voiceKeyService = "com.soyeht.next.voice-provider-keys"
}
