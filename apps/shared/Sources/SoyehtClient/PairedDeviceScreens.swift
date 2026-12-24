import SoyehtProtocol

/// A refusal of the saved access, kept as it was said: a later dial may fail for another reason,
/// which is not why the person has to pair again.
public struct CredentialRefusal: Equatable, Sendable {
  /// The engine's `unauthorized`, or this device's own "pair again" (`ClientFailure.pairAgain`).
  let kind: String
  let said: String

  /// What the person reads: the shared text when the engine no longer knows the device, else the
  /// refusal's own words (an access that cannot check the engine says that).
  var words: String {
    kind == ErrorKind.unauthorized.rawValue ? ClientPolicy.deviceRevoked : said
  }
}

/// What a phone or tablet says in place of its computer's panes while it is not connected.
public enum PairedDeviceStatus: Equatable, Sendable {
  /// The client is still connecting, or connecting again; the text says where it stands.
  case waiting(String)
  /// The engine refused this device, and nothing is dialled until the person pairs again: the
  /// screen says so, with the reason, and offers to forget the computer.
  case pairAgain(String)
}

/// What the two surfaces of a paired device show: the home (the iPhone's first screen, the iPad's
/// sidebar) and the pane beside or above it. One rule for both, so a person who has a pane open
/// when the computer removes the device reads the same words and finds the same way out.
public struct PairedDeviceScreens: Equatable, Sendable {
  public enum Detail: Equatable, Sendable {
    case pane(String)
    case choosePane
    case status(PairedDeviceStatus)
  }

  /// What the home says instead of the list of panes; `nil` shows the list.
  public let home: PairedDeviceStatus?
  public let detail: Detail

  /// `refusal` is why the engine refused this device, when it did. A connection that is only lost
  /// keeps the selected pane on screen, which says itself that it is updating.
  init(connected: Bool, connectionText: String, refusal: String?, selection: String?) {
    let selected = selection.map(Detail.pane) ?? .choosePane
    if connected {
      (home, detail) = (nil, selected)
    } else if let refusal {
      let status = PairedDeviceStatus.pairAgain(refusal)
      (home, detail) = (status, .status(status))
    } else {
      (home, detail) = (.waiting(connectionText), selected)
    }
  }
}

extension PairedDeviceScreens {
  /// What the paired device of `client` shows with `selection` as its selected pane.
  @MainActor public init(_ client: EngineClient, selection: String?) {
    self.init(
      connected: client.connected, connectionText: client.connectionText,
      refusal: client.credentialRejection?.words, selection: selection)
  }
}
