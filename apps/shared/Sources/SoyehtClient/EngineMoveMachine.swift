import Foundation
import SoyehtProtocol

/// One engine of a move, as the carrier holds it (contract 26, section 10.1): the connection of an
/// `EngineClient` to that engine, with the `move.updated` events it received. The carrier asks it
/// the requests of the `move` family and waits out a connection that drops, so a failure of the
/// connection is `lost` and an engine's refusal keeps the reason it gave.
public final class EngineMoveMachine: MoveMachine {
  private let client: EngineClient
  private let inbox: MoveInbox
  public let capabilities: [String]

  /// The engine `client` is connected to, with what it offered when it greeted this client.
  @MainActor
  public init(client: EngineClient) {
    self.client = client
    inbox = client.moves
    capabilities = Array(client.engineCapabilities)
  }

  /// How long a request waits: the engine's deadline of a push and the margin, which the engine
  /// ends by itself (`push_failed`); the usual request time otherwise.
  static func timeout(of method: RequestMethod) -> Double {
    method == .movePush
      ? engineDeadlineTimeout(ProtocolLimits.movePushTimeoutSec) : defaultRequestTimeout
  }

  public func call(_ method: RequestMethod, _ params: JsonValue) async throws -> JsonValue {
    try await response(method, params, attachments: []).value
  }

  public func upload(_ method: RequestMethod, _ params: JsonValue, bytes: Data) async throws
    -> JsonValue
  {
    let reference: AttachmentRef
    do { reference = try params["data"].decoded(AttachmentRef.self) } catch {
      throw MoveMachineFailure.malformed("the request")
    }
    return try await response(
      method, params, attachments: [WebHostAttachment(reference: reference, bytes: bytes)]
    ).value
  }

  public func download(_ method: RequestMethod, _ params: JsonValue) async throws -> (
    JsonValue, Data
  ) {
    let answer = try await response(method, params, attachments: [])
    guard let attachment = answer.attachment else { throw MoveMachineFailure.invalid("the part") }
    return (answer.value, attachment.bytes)
  }

  public func nextUpdate(moveId: String, within: Duration) async -> MoveUpdatedEvent? {
    await inbox.next(moveId: moveId, within: within)
  }

  public func preparedManifest(moveId: String) -> MoveManifest? { inbox.manifest(moveId: moveId) }

  private func response(
    _ method: RequestMethod, _ params: JsonValue, attachments: [WebHostAttachment]
  ) async throws -> EngineResponse {
    do {
      return try await client.requestResponse(
        method, params, timeoutSeconds: Self.timeout(of: method), attachments: attachments)
    } catch let failure as ClientFailure {
      throw Self.failure(of: failure)
    }
  }

  /// What a failure of the client says to the carrier: the connection, or the engine's refusal.
  static func failure(of failure: ClientFailure) -> MoveMachineFailure {
    switch failure {
    case .disconnected, .timeout, .requestTimeout, .requestLineFull, .route: .lost
    case .moveRemote(let error): .remote(error)
    case .remote(let kind, let message, let retryAfterSec):
      .remote(
        RpcError(
          code: 0, message: message,
          data: ErrorData(
            kind: ErrorKind(rawValue: kind) ?? .internal_error, retryAfterSec: retryAfterSec)))
    default: .malformed("the answer")
    }
  }
}

extension RequestMethod {
  /// The requests of the `move` family: an engine's refusal of one keeps the reason it gave.
  static let moveFamily: Set<RequestMethod> = [
    .moveCheck, .moveTargetCheck, .movePrepare, .movePartGet, .moveReceive, .movePartPut,
    .moveMaterialize, .moveCommit, .moveStart, .moveCancel, .movePush, .moveWorktreeClean,
    .moveStatus,
  ]
}
