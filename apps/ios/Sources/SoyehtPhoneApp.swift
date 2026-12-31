import SoyehtClient
import SoyehtDictation
import SwiftUI

@main @MainActor
struct SoyehtPhoneApp: App {
  @UIApplicationDelegateAdaptor(PhoneAppDelegate.self) private var delegate
  @State private var themeStore = SoyehtThemeStore.shared
  @Environment(\.scenePhase) private var phase
  private var model: PhoneModel { delegate.model }

  init() {
    DictationEngineStore.shared.install(DictationCatalogue.registry)
    AvatarVoiceKit.installCatalogues()
  }

  var body: some Scene {
    WindowGroup {
      PhoneHome(model: model)
        .environment(themeStore)
        .opensWebLinks(with: model.client)
        .preferredColorScheme(themeStore.activeTheme.palette.isDark ? .dark : .light)
        .task { model.resume() }
        .onChange(of: phase) { _, phase in
          if phase == .active { model.resume() }
          if phase == .background, !model.watch.hasSessions { model.client?.stop() }
        }
        // Both look at once too: a watch may have connected the phone before it had a window.
        .onChange(of: model.client?.connectionRevision, initial: true) {
          // Asked once the paired Mac is reachable, never at launch.
          guard let client = model.client, client.connected else { return }
          Task { await model.push.connected(client) }
          Task { await PhonePush.removeSettled(open: client.openRequestIds) }
        }
        .onChange(of: model.client?.openRequestIds, initial: true) { _, open in
          guard let open, model.client?.connected == true else { return }
          Task { await PhonePush.removeSettled(open: open) }
        }
        .onOpenURL { model.receive(link: $0.absoluteString) }
    }
    .commands { PhonePaneCommands() }
  }
}
