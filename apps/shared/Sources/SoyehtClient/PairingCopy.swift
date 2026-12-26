import SoyehtProtocol

/// What the Mac and the paired devices call each other while pairing. A paired device is an
/// iPhone or an iPad, so the Mac names both and a device names itself (`DictationPlatform` is the
/// one place that knows which device this is).
public enum PairingCopy {
  /// The Mac's name for the people it pairs with.
  public static let devices = "iPhone or iPad"
  /// The Mac's button that starts a pairing.
  public static let pairButton = "Pair \(devices)"
  public static let codeExpired = "This code is no longer valid."
  public static let newCode = "New code"
  /// The Mac's heading for the section and the sheet.
  public static let pairedDevicesTitle = "Paired devices"
  public static let noPairedDevice = "No paired device"
  public static let continueTitle = "Continue on \(devices)"
  /// What takes a device's access away: the button of its row, and the one that agrees.
  public static let revoke = "Revoke"
  public static let revokeQuestion = "Revoke this device's access?"
  /// What revoking does, said under the question.
  public static let revokeNote = "Connections will close. Access will require pairing again."
  /// The line under the QR code on the Mac.
  public static var scanInstruction: String {
    "Open \(AppName.display()) on your \(devices) and scan this code.\nBoth devices must be on the same tailnet."
  }

  /// The onboarding line of a device that has no Mac yet: where to find the QR code and what to
  /// do with it. `device` is the name of the device the person holds (`DictationPlatform.title`).
  public static func onboarding(on device: String) -> String {
    "On your computer, open \(AppName.display()) and choose “\(pairButton)”. Then scan the code with this \(device) and confirm access on the computer."
  }

  /// The short code a pairing shows on the new device and on the Mac, for the person to compare
  /// (ADR 0152): the first sixteen hexadecimal digits of the key's fingerprint, in capitals, in
  /// four groups of four. `nil` unless the whole fingerprint is plain ASCII hexadecimal digits and
  /// has at least sixteen: it reads bytes, as the Rust client does, so a combining mark or a
  /// multi-byte character cannot make the two disagree.
  /// `contracts/vectors/pairing-comparison.json` holds the cases; the Rust client passes them too.
  public static func comparisonCode(_ fingerprint: String) -> String? {
    let bytes = Array(fingerprint.utf8)
    guard bytes.count >= comparisonDigits, bytes.allSatisfy(isAsciiHexDigit) else { return nil }
    let capitals = Array(String(decoding: bytes[..<comparisonDigits], as: UTF8.self).uppercased())
    return stride(from: 0, to: comparisonDigits, by: comparisonGroup)
      .map { String(capitals[$0..<($0 + comparisonGroup)]) }
      .joined(separator: " ")
  }
  /// The six digits of a computer that asks the person to type them there (ADR 0164), as a device
  /// shows them: three, a space and three. `nil` when `text` is no code.
  /// `contracts/vectors/pairing-approval.json` holds the cases; the Rust client passes them too.
  public static func approvalCode(_ text: String) -> String? {
    let digits = text.utf8.filter { $0 != 0x20 }
    guard digits.count == 6, digits.allSatisfy({ (0x30...0x39).contains($0) }) else { return nil }
    let shown = String(decoding: digits, as: UTF8.self)
    return "\(shown.prefix(3)) \(shown.suffix(3))"
  }
  private static func isAsciiHexDigit(_ byte: UInt8) -> Bool {
    (0x30...0x39).contains(byte) || (0x41...0x46).contains(byte) || (0x61...0x66).contains(byte)
  }
  private static let comparisonDigits = 16
  private static let comparisonGroup = 4

  /// The device's lines while it pairs with a computer, which is a Mac or a Linux computer: the
  /// code is the thing to look at, not a fingerprint.
  public static let connecting = "Connecting to the computer…"
  public static let reconnecting = "Reconnecting to the computer…"
  public static let waitingForTheComputer = "Compare the code and allow access on that computer."
  public static let notProven =
    "This computer cannot prove who it is. Update Soyeht on it, then pair again."
  public static let notAllowed = "The computer did not allow access."
  /// What the new device says while the person compares the code with the Mac's.
  public static let compareOnDevice =
    "Check that the computer shows this code, then allow it there. If it shows another code or none, tap Cancel."
  /// The Mac's question for a request to pair, wherever it is shown.
  public static func allowQuestion(_ deviceName: String, kind: DeviceKind? = nil) -> String {
    guard let word = kindWord(kind) else { return "Allow \u{201C}\(deviceName)\u{201D}?" }
    return "Allow access for the \(word) \u{201C}\(deviceName)\u{201D}?"
  }
  /// What a device says it is, in the words of the clients; none for a device that says nothing
  /// or a kind this build does not know.
  public static func kindWord(_ kind: DeviceKind?) -> String? {
    switch kind {
    case .phone?: ClientPolicy.deviceKindPhone
    case .tablet?: ClientPolicy.deviceKindTablet
    case .computer?: ClientPolicy.deviceKindComputer
    default: nil
    }
  }
  /// The system symbol of a row of the list of devices; a device that says nothing is a phone,
  /// as every paired device was before devices said what they are.
  public static func symbol(for kind: DeviceKind?) -> String {
    switch kind {
    case .computer?: "laptopcomputer"
    case .tablet?: "ipad"
    default: "iphone"
    }
  }
  /// A line of the list of devices with what the device says it is in front of it, and no
  /// separator when there is nothing after it.
  public static func withKind(_ kind: DeviceKind?, _ note: String?) -> String {
    let note = note?.isEmpty == false ? note : nil
    return [kindWord(kind), note].compactMap { $0 }.joined(separator: " \u{B7} ")
  }
  /// What an allowed device can do, said under the question (a paired device is a full remote
  /// control, contract 06).
  public static let fullControl = ClientPolicy.pairingFullControl
  /// What the Mac says about a request whose key has no code to compare.
  public static let noComparisonCode =
    "This request has no code to compare, so it cannot be checked. Deny it."
  /// What the Mac says about the request it shows: the code is the one the person's own device
  /// shows.
  public static let compareOnMac =
    "Allow only if your \(devices) shows this same code. If it shows another code or none, deny."
}
