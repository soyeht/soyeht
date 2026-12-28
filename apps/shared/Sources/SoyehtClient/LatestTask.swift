import Foundation

/// Runs one asynchronous action at a time: a newer run or `cancel()` cancels the previous one,
/// and a cancelled run neither applies its result nor reports a failure.
@MainActor public final class LatestTask {
  private var current: Task<Void, Never>?
  private var generation: UInt64 = 0

  public init() {}

  public func cancel() {
    generation &+= 1
    current?.cancel()
    current = nil
  }

  public func run<T>(
    _ work: @escaping @MainActor () async throws -> T,
    then apply: @escaping @MainActor (T) throws -> Void,
    onFailure: @escaping @MainActor (Error) -> Void = { _ in }
  ) {
    cancel()
    let token = generation
    current = Task { @MainActor [weak self] in
      defer {
        if self?.generation == token { self?.current = nil }
      }
      do {
        let value = try await work()
        guard let self, self.generation == token, !Task.isCancelled else { return }
        try apply(value)
      } catch is CancellationError {
        return
      } catch {
        guard let self, self.generation == token, !Task.isCancelled else { return }
        onFailure(error)
      }
    }
  }
}
