import SoyehtClient

extension AvatarVoiceKit {
  /// Gives the avatar panes the app's catalogues: the voices, the voice-activity models and the
  /// end-of-turn models. The app calls it once at launch, beside the dictation engines.
  @MainActor public static func installCatalogues() {
    installed.synthesis = VoiceCatalogue.synthesis
    installed.activity = VoiceModelCatalogue.activity
    installed.endOfTurn = VoiceModelCatalogue.endOfTurn
    // The two small models of the loop (about 17 MB) load now, with no network. The voices
    // (Kokoro is hundreds of megabytes in memory) load when a loop starts or a screen opens.
    installed.models.loadInstalled([.activity, .endOfTurn])
  }
}
