import Foundation

/// Carries the bytes of one connection when the connection is not a socket or a WebSocket of the
/// system: the frames of the local endpoint, unchanged (contract 22, section 3).
protocol ByteTransport: AnyObject, Sendable {
  /// Ready to read the first frame; throws why the route could not be made.
  func open() async throws
  /// The next bytes, at least one; throws when the transport has ended.
  func read() async throws -> Data
  func write(_ data: Data) async throws
  /// Ends the transport; a read or an open that waits then ends too.
  func close()
}

/// A program the client started and talks to through its standard input and output. The Mac
/// supplies one that runs `ssh` (`SSHProcessLauncher`); the iPhone and iPad app supplies none, and
/// holds no code that could start a program (contract 22, section 3).
public protocol ProgramPipe: Sendable {
  /// The next bytes of standard output; `nil` when it has ended.
  func read() async throws -> Data?
  func write(_ data: Data) async throws
  /// What the program wrote to standard error so far, at most `capsBridgeStderrBytes` of it: the
  /// rest is read and dropped, so that a program with much to say never stops on a full pipe.
  var standardError: String { get }
  /// Waits for the program to end: its exit status, or `nil` when a signal ended it.
  func finished() async -> Int32?
  /// Ends the program. A read that waits ends too.
  func terminate()
}

public protocol ProgramLauncher: Sendable {
  /// Starts the program with `arguments`; throws when it is missing or cannot start.
  func launch(arguments: [String]) throws -> any ProgramPipe
}
