import CryptoKit
import Foundation
import Network
import SoyehtProtocol

public struct PairingLink: Sendable {
  public let engineId: String
  public let address: URL
  let code: String
  /// The engine's Ed25519 public key, 32 bytes, which the link carries so the device pins it.
  let engineKey: Data
  /// What a QR code carries in place of the link (ADR 0153): not a URL, so the system camera hands
  /// it to no app that has claimed the link's scheme. The scanner in the app reads both.
  static let qrPrefix = "SOYEHT-PAIR 1 "
  /// The last characters of a canonical code: 32 bytes in base64url leave the two low bits of the
  /// last character zero. An engine from before `codeId` writes no other.
  private static let canonicalCodeEndings = Set("AEIMQUYcgkosw048")
  /// What the device names the window by instead of its code (`soyeht_protocol::device_auth`), when
  /// the engine that wrote the link takes it. A value means the code is never sent. It is read from
  /// the link and not from anything the dialed server says, so that a server that is not the Mac
  /// cannot ask for the code.
  var codeId: String? {
    guard let last = code.last, !Self.canonicalCodeEndings.contains(last) else { return nil }
    return Self.codeId(of: code)
  }
  static func codeId(of code: String) -> String {
    Data(SHA256.hash(data: Data("soyeht-pair-window-v1".utf8) + Data(code.utf8)))
      .base64EncodedString()
  }
  public init(_ text: String) throws {
    // Whitespace around the text is not part of it: the same rule as `PairingLink::parse` in Rust.
    let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
    let text =
      trimmed.hasPrefix(Self.qrPrefix)
      ? "soyeht-next://pair?" + trimmed.dropFirst(Self.qrPrefix.count) : trimmed
    // A Mac that has not been updated writes the three fields of the old link: say what to do.
    if let old = URLComponents(string: text), old.scheme == "soyeht-next", old.host == "pair",
      Set((old.queryItems ?? []).map(\.name)) == Set(["engineId", "address", "code"])
    {
      throw ClientFailure.remote(
        ErrorKind.protocol_version_unsupported.rawValue,
        "Update Soyeht on the computer, then pair with its new QR code.")
    }
    guard let parts = URLComponents(string: text), parts.scheme == "soyeht-next",
      parts.host == "pair", parts.path.isEmpty, parts.fragment == nil,
      let items = parts.queryItems, items.count == 4,
      Set(items.map(\.name)) == Set(["engineId", "address", "code", "engineKey"]),
      let engine = items.first(where: { $0.name == "engineId" })?.value,
      UUID(uuidString: engine) != nil,
      let code = items.first(where: { $0.name == "code" })?.value,
      code.utf8.count == ProtocolLimits.pairingCodeChars,
      code.allSatisfy({ $0.isASCII && ($0.isLetter || $0.isNumber || $0 == "-" || $0 == "_") }),
      let keyText = items.first(where: { $0.name == "engineKey" })?.value,
      let engineKey = Self.keyBytes(keyText),
      let address = items.first(where: { $0.name == "address" })?.value,
      let endpoint = URLComponents(string: "ws://" + address),
      endpoint.user == nil, endpoint.password == nil, endpoint.path.isEmpty,
      endpoint.query == nil, endpoint.fragment == nil,
      let port = endpoint.port, (1...65535).contains(port), let host = endpoint.host,
      Self.permittedHost(host), let url = endpoint.url
    else {
      throw ClientFailure.remote(
        "invalid_pairing_code", "This QR is not a valid \(AppName.display()) pairing.")
    }
    self.engineId = engine
    self.code = code
    self.engineKey = engineKey
    self.address = url
  }
  /// The 32 bytes of a key written as URL-safe base64 without padding (43 characters).
  static func keyBytes(_ text: String) -> Data? {
    guard text.utf8.count == ProtocolLimits.pairingCodeChars,
      text.allSatisfy({ $0.isASCII && ($0.isLetter || $0.isNumber || $0 == "-" || $0 == "_") })
    else { return nil }
    let standard = text.replacingOccurrences(of: "-", with: "+").replacingOccurrences(
      of: "_", with: "/")
    guard let bytes = Data(base64Encoded: standard + "="), bytes.count == 32 else { return nil }
    // A key of small order would sign for anyone: it is no key (the engine and the Android core refuse it too).
    guard !Self.smallOrderPoints.contains(bytes), Self.isCanonical(bytes) else { return nil }
    return bytes
  }
  /// Whether the `y` of an encoded point (its low 255 bits) is below p = 2^255 - 19. A larger one is a
  /// second way to write a point, and the only way to write some of small order (`nonCanonicalWeakEngineKeys`).
  /// A point's being on the curve is not checked here: that needs a decompression (the vector marks
  /// such cases `rustOnly`).
  private static func isCanonical(_ bytes: Data) -> Bool {
    let end = bytes.endIndex - 1
    let top = bytes[end] & 0x7f
    let middle = bytes[(bytes.startIndex + 1)..<end].allSatisfy { $0 == 0xff }
    return !(top == 0x7f && middle && bytes[bytes.startIndex] >= 0xed)
  }
  /// The canonical encodings of the eight points of small order of Curve25519
  /// (`contracts/vectors/pairing-link.json` lists them as `weakEngineKeys`).
  private static let smallOrderPoints: Set<Data> = Set(
    [
      "0100000000000000000000000000000000000000000000000000000000000000",
      "ecffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff7f",
      "0000000000000000000000000000000000000000000000000000000000000000",
      "0000000000000000000000000000000000000000000000000000000000000080",
      "c7176a703d4dd84fba3c0b760d10670f2a2053fa2c39ccc64ec7fd7792ac037a",
      "c7176a703d4dd84fba3c0b760d10670f2a2053fa2c39ccc64ec7fd7792ac03fa",
      "26e8958fc2b227b045c3f489f2ef98f0d5dfac05d3c63339b13802886d53fc05",
      "26e8958fc2b227b045c3f489f2ef98f0d5dfac05d3c63339b13802886d53fc85",
    ].map { hex in
      Data(
        stride(from: 0, to: hex.count, by: 2).map { offset in
          let start = hex.index(hex.startIndex, offsetBy: offset)
          return UInt8(hex[start..<hex.index(start, offsetBy: 2)], radix: 16) ?? 0
        })
    })
  static func permittedHost(_ source: String) -> Bool {
    let host = source.trimmingCharacters(in: CharacterSet(charactersIn: "[]"))
    if let ip = IPv4Address(host), Array(ip.rawValue)[0] == 127 { return true }
    return IPv6Address(host) == IPv6Address("::1") || PairedRouteEnd.isTailnet(host)
  }
}

public struct DeviceCredential: Codable, Sendable {
  public let engineId: String
  public let deviceId: String
  public let address: URL
  let token: String
  private let key: Data
  /// The engine's public key from the pairing link. A credential saved before devices checked the
  /// engine has none, and is refused with the instruction to pair again.
  let engineKey: Data?

  init(
    engineId: String, deviceId: String, address: URL, token: String, key: Data, engineKey: Data
  ) {
    self.engineId = engineId
    self.deviceId = deviceId
    self.address = address
    self.token = token
    self.key = key
    self.engineKey = engineKey
  }
  /// What the device signs in `hello`.
  static func helloBytes(nonce: Data, clientNonce: Data, engineId: String, token: String) -> Data {
    Data("soyeht-hello-v2".utf8) + nonce + clientNonce + Data(engineId.utf8) + Data(token.utf8)
  }
  /// The `hello` for this connection, and what the engine's `welcome` has to prove. The device
  /// signs both nonces; the engine signs them back with the key the pairing link named, so a
  /// server that does not hold that key is refused (ADR 0132).
  func hello(challenge: AuthChallengeEvent) throws -> (HelloParams, EngineVerification) {
    guard challenge.engineId == engineId, let nonce = Data(base64Encoded: challenge.nonce),
      nonce.count == 32
    else {
      throw ClientFailure.remote(
        ErrorKind.engine_identity_changed.rawValue, EngineVerification.anotherEngineText)
    }
    guard let engineKey else {
      throw ClientFailure.remote(
        ClientFailure.pairAgain,
        "This device cannot check that it is talking to your computer. Pair again.")
    }
    var clientNonce = Data(count: 32)
    for index in clientNonce.indices { clientNonce[index] = UInt8.random(in: 0...255) }
    let key = try Curve25519.Signing.PrivateKey(rawRepresentation: key)
    let bytes = Self.helloBytes(
      nonce: nonce, clientNonce: clientNonce, engineId: engineId, token: token)
    let params = HelloParams.iphone(
      deviceToken: token, proof: try key.signature(for: bytes).base64EncodedString(),
      clientNonce: clientNonce.base64EncodedString())
    let verification = EngineVerification(
      engineKey: engineKey,
      signed: EngineVerification.helloBytes(
        nonce: nonce, clientNonce: clientNonce, engineId: engineId, deviceId: deviceId))
    return (params, verification)
  }
}

/// The check of the engine's answer to a `hello`: its `welcome` must carry a signature, by the key
/// the pairing link named, of this connection's two nonces and the two identities.
struct EngineVerification: Sendable {
  let engineKey: Data
  let signed: Data

  static func helloBytes(nonce: Data, clientNonce: Data, engineId: String, deviceId: String)
    -> Data
  {
    Data("soyeht-engine-v1".utf8) + nonce + clientNonce + Data(engineId.utf8) + Data([0])
      + Data(deviceId.utf8)
  }

  func check(_ welcome: Welcome) throws {
    try Self.verify(
      welcome.engineProof, signed: signed, engineKey: engineKey,
      missing: "This computer cannot prove who it is. Update Soyeht on the computer.")
  }

  /// Fails with an explanation when `proof` is absent, or not the engine's signature of `signed`.
  static func verify(_ proof: String?, signed: Data, engineKey: Data, missing: String) throws {
    guard let proof else {
      throw ClientFailure.remote(Self.noProof, missing)
    }
    let verified: Bool
    do {
      verified = try Curve25519.Signing.PublicKey(rawRepresentation: engineKey)
        .isValidSignature(Data(base64Encoded: proof) ?? Data(), for: signed)
    } catch {
      // A key that is not a key verifies nothing: the engine did not prove itself.
      verified = false
    }
    guard verified else {
      throw ClientFailure.remote(Self.notYourMac, Self.notYourMacText)
    }
  }

  /// The kind of a proof that does not verify. Unlike `engine_identity_changed` it does not stop
  /// the reconnecting: a server at a stale or borrowed address must not disable a real phone.
  static let notYourMac = "not_your_mac"
  /// The kind of an engine that sends no proof at all: too old to be checked.
  static let noProof = "engine_sent_no_proof"
  /// What is said of a greeting that names another engine than the paired one. The timer dials
  /// again (`ClientFailure.refusesCredential`), so it says so.
  static let anotherEngineText =
    "Another Soyeht engine answered at the computer's address, not the one this device paired "
    + "with. Trying again. If you set Soyeht up again on that computer, pair again."
  static let notYourMacText =
    "This is not your computer: the server at this address could not prove it holds the key this "
    + "device trusts. Trying again."
}

extension ClientFailure {
  /// Whether a refusal of `hello` means the saved access is no good, so reconnecting is pointless
  /// until the person pairs again. A server that fails to prove itself is not such a refusal.
  /// A greeting that names another engine is another engine answering, which the timer dials
  /// again; only the paired engine's own refusal, or an access that cannot check the engine,
  /// stops the route (contract 22, section 5).
  static func refusesCredential(kind: String) -> Bool {
    [ErrorKind.unauthorized.rawValue, pairAgain].contains(kind)
  }

  /// The kind of an access that has no key to check the engine with: the device cannot be sure
  /// of anything it is told, so the person pairs again.
  static let pairAgain = "pair_again"
}

struct PairingIdentity {
  let key = Curve25519.Signing.PrivateKey()
  var publicKey: String { key.publicKey.rawRepresentation.base64EncodedString() }
  var fingerprint: String {
    SHA256.hash(data: key.publicKey.rawRepresentation).map { String(format: "%02x", $0) }.joined()
  }
  func proof(code: String, challenge: String, name: String) throws -> String {
    guard let challenge = Data(base64Encoded: challenge), challenge.count == 32 else {
      throw ClientFailure.invalidFrame
    }
    let derived = SHA256.hash(data: Data(code.utf8) + key.publicKey.rawRepresentation)
    let mac = HMAC<SHA256>.authenticationCode(
      for: challenge + Data(name.utf8), using: SymmetricKey(data: derived))
    return Data(mac).base64EncodedString()
  }
}
