import SoyehtProtocol

#if canImport(UIKit)
  import UIKit
#endif

extension DeviceKind {
  /// What this device says it is when it pairs: a Mac is a computer, an iPad a tablet and an
  /// iPhone a phone.
  public static var thisDevice: DeviceKind {
    #if os(macOS)
      .computer
    #elseif canImport(UIKit)
      UIDevice.current.userInterfaceIdiom == .pad ? .tablet : .phone
    #else
      .phone
    #endif
  }
}
