#if os(macOS)
  import Darwin
  import Foundation
  import SoyehtProtocol

  /// Marks the Mac app as open on the profile's data, the mark the Linux and Windows window makes
  /// too (contract 13, section 7): the exclusive lock of a file named by the process id, in
  /// `ClientPolicy.windowMarksFolder`, held for as long as this value lives. The system drops it
  /// when the process ends. An uninstall asked from elsewhere refuses while it is held.
  public final class WindowMark {
    /// A look at the open windows holds a file's lock for an instant.
    private static let tries = 100
    private static let pause: useconds_t = 10_000

    private let descriptor: Int32

    public init(dataDirectory: URL = ActiveProfile.dataDirectory, process: Int32 = getpid())
      throws
    {
      let folder = dataDirectory.appending(
        path: ClientPolicy.windowMarksFolder, directoryHint: .isDirectory)
      try FileManager.default.createDirectory(
        at: folder, withIntermediateDirectories: true, attributes: [.posixPermissions: 0o700])
      descriptor = open(
        folder.appending(path: String(process)).path, O_RDWR | O_CREAT | O_NOFOLLOW | O_CLOEXEC,
        0o600)
      guard descriptor >= 0 else { throw Self.failure() }
      for attempt in 1...Self.tries {
        if flock(descriptor, LOCK_EX | LOCK_NB) == 0 { return }
        // A file system with no locks: the mark is the file itself, by the id in its name.
        if errno == ENOTSUP || errno == ENOLCK { return }
        guard errno == EWOULDBLOCK, attempt < Self.tries else { break }
        usleep(Self.pause)
      }
      let error = Self.failure()
      close(descriptor)
      throw error
    }

    deinit { close(descriptor) }

    /// The mark of this run, or none when it cannot be made: the app works without it.
    public static func announce() -> WindowMark? {
      do {
        return try WindowMark()
      } catch {
        let code = (error as NSError).code
        clientLogger.error("window_not_announced code=\(code, privacy: .public)")
        return nil
      }
    }

    private static func failure() -> POSIXError {
      POSIXError(POSIXErrorCode(rawValue: errno) ?? .EIO)
    }
  }
#endif
