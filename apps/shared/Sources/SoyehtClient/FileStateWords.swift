/// The words of a file's state that are not yet in the shared texts of the contract
/// (`x-clientPolicy.texts`, where the sentences of a failed save are): the conflict sentence, the
/// words of a pane's header and the button that compares the two versions. The app for Windows and
/// Linux writes the conflict sentence and the header words as literals of its own
/// (`soyeht-desktop`, `views/editor.rs`); they move into the shared texts in a follow-up.
enum FileStateWords {
  static let conflict = "The file changed on disk while this draft was open."
  static let compareVersions = "Compare versions"
  static let loading = "· loading"
  static let saved = "· saved"
  static let unsaved = "· unsaved"
  static let notSaved = "· not saved"
  static let conflicted = "· conflict"
}
