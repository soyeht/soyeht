import Foundation

#if os(macOS)
  import AppKit
#endif

/// The one rule about paths and files (contract 22, section 7): a path an engine sends is a path
/// on the engine's machine. Only this computer's own engine's paths are opened or chosen in a file
/// dialog here, and only that engine is sent the path of a file of this computer; every other one
/// receives a file as its bytes.
extension EngineClient {
  /// A web view, a file of this computer and a program of this computer belong to the local engine
  /// only: on another engine's word the client does none of them.
  public var sharesHostFiles: Bool { route == .local }

  /// The engine's `path` as a file of this computer, or `nil` when the engine is not its own.
  public func hostFile(_ path: String, isDirectory: Bool = false) -> URL? {
    sharesHostFiles ? URL(fileURLWithPath: path, isDirectory: isDirectory) : nil
  }

  #if os(macOS)
    /// A text view left to itself writes the path of a dropped file into the text. On a document
    /// of another machine that drop is refused, and the person told why.
    public func refuseFileDrop(_ pasteboard: NSPasteboard) -> Bool {
      guard !sharesHostFiles,
        pasteboard.canReadObject(
          forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true])
      else { return false }
      problem = "Only a picture can be dropped into a document of another machine."
      return true
    }
  #endif
}
