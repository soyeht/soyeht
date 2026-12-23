import SoyehtProtocol

extension DeviceKind {
  /// What this device says it is when it pairs.
  @MainActor public static var thisDevice: DeviceKind { DeviceKind(DictationPlatform.current) }

  /// A Mac is a computer, an iPad a tablet and an iPhone a phone.
  init(_ platform: DictationPlatform) {
    switch platform {
    case .mac: self = .computer
    case .iPad: self = .tablet
    case .iPhone: self = .phone
    }
  }
}
