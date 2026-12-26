/// The words of a pane's header about its file, which are not yet in the shared texts of the
/// contract (`x-clientPolicy.texts`, where the sentences of a conflict and of a failed save are).
/// The app for Windows and Linux writes them as literals of its own (`soyeht-desktop`,
/// `views/editor.rs`); they move into the shared texts in a follow-up.
enum FileStateWords {
  static let loading = "· loading"
  static let saved = "· saved"
  static let unsaved = "· unsaved"
  static let notSaved = "· not saved"
  static let conflicted = "· conflict"
}
