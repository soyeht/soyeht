import Foundation
import SoyehtClient

/// Where the Mac app's program starts. An uninstall runs it for the one thing only the app can do,
/// taking the power helper's registration back (contract 27, section 4): then it does that and
/// exits, before anything of the app is made.
@main @MainActor
enum SoyehtMacMain {
  static func main() {
    if let status = PowerHelperRegistration.uninstallExit(
      arguments: CommandLine.arguments, registration: { .forTheApp() })
    {
      exit(status)
    }
    SoyehtMacApp.main()
  }
}
