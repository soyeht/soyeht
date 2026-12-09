import Foundation
import SoyehtProtocol

/// The attachments that come before the answers that name them (contract 08, response
/// attachments). The engine queues the frames of an attachment and its answer on one queue and the
/// plain answers on another, which it serves first, so a plain answer can come between the frames
/// and the answer that names them: the frames are kept until their own answer arrives. A plain
/// answer or an error drops nothing. A transfer is dropped when it is handed over, when it is older
/// than `ageMs`, and, with every other one held, when a frame would pass the caps on the transfers
/// or the bytes held. `soyeht-client` passes the same cases (`response-attachments.json`).
struct ResponseAttachmentAssembly {
  /// Why an answer did not get the attachment it names.
  enum Missing: String, Error, Equatable {
    /// No transfer with that id is held: it never came, it was dropped, or it was handed over.
    case nothing = "missing"
    /// The bytes held are not the count the answer declares; the transfer is dropped.
    case incomplete
  }

  private struct Held {
    var id: Data
    var bytes: Data
    var first: ContinuousClock.Instant
  }

  private var held: [Held] = []

  private mutating func expire(_ now: ContinuousClock.Instant) {
    let age = Duration.milliseconds(ClientPolicy.responseAttachmentsAgeMs)
    held.removeAll { $0.first.duration(to: now) > age }
  }

  mutating func accept(
    _ frame: Frame, now: ContinuousClock.Instant = .now
  ) throws {
    guard frame.kind == FrameKind.attachment,
      frame.header.count == ProtocolLimits.attachmentHeaderBytes,
      !frame.payload.isEmpty
    else { throw ClientFailure.invalidFrame }
    accept(id: frame.header, chunk: frame.payload, now: now)
  }

  mutating func accept(id: Data, chunk: Data, now: ContinuousClock.Instant) {
    expire(now)
    let known = held.firstIndex { $0.id == id }
    let transfers = held.count + (known == nil ? 1 : 0)
    let bytes = held.reduce(0) { $0 + $1.bytes.count }
    if transfers > ClientPolicy.responseAttachmentsTransfers
      || bytes + chunk.count > ClientPolicy.responseAttachmentsBytes
    {
      held.removeAll()
      return
    }
    if let known {
      held[known].bytes.append(chunk)
    } else {
      held.append(Held(id: id, bytes: chunk, first: now))
    }
  }

  /// The bytes of the transfer `reference` names, which is handed over: it is held no more.
  mutating func commit(
    _ reference: AttachmentRef, now: ContinuousClock.Instant = .now
  ) throws -> Data {
    guard let uuid = UUID(uuidString: reference.attachmentId),
      uuid.uuidString.lowercased() == reference.attachmentId,
      let count = Int(reference.bytes), String(count) == reference.bytes
    else { throw ClientFailure.invalidFrame }
    do {
      return try take(id: withUnsafeBytes(of: uuid.uuid) { Data($0) }, declared: count, now: now)
    } catch {
      throw ClientFailure.invalidFrame
    }
  }

  mutating func take(id: Data, declared: Int, now: ContinuousClock.Instant) throws -> Data {
    expire(now)
    guard let at = held.firstIndex(where: { $0.id == id }) else { throw Missing.nothing }
    let transfer = held.remove(at: at)
    guard transfer.bytes.count == declared else { throw Missing.incomplete }
    return transfer.bytes
  }

  mutating func reset() { held.removeAll() }
}

/// The attachment a response carries after its JSON, by the method that returns one.
func responseAttachmentReference(
  method: RequestMethod, result: JsonValue
) throws -> AttachmentRef? {
  switch method {
  case .writingAssetRead, .webScreenshot, .webRead:
    return try result["image"].decoded(AttachmentRef.self)
  case .avatarPackageRead:
    return try result["data"].decoded(AttachmentRef.self)
  case .webSnapshot where result["screenshot"] != .null:
    return try result["screenshot"].decoded(AttachmentRef.self)
  default:
    return nil
  }
}
