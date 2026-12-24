/// The words of a pane's header for a file's state, which are not yet in the shared texts of the
/// contract (`x-clientPolicy.texts`, where the sentences of a failed save and of a conflict are).
/// The app for Windows and Linux writes the header words as literals of its own
/// (`soyeht-desktop`, `views/editor.rs`); they move into the shared texts in a follow-up.
enum FileStateWords {
  static let loading = "· loading"
  static let saved = "· saved"
  static let unsaved = "· unsaved"
  static let notSaved = "· not saved"
  static let conflicted = "· conflict"
}
