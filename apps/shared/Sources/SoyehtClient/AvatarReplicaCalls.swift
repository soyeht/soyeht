import Foundation
import SoyehtProtocol

/// What the avatar screens ask of the engine (contract 19 section 2). Each answer is recorded in
/// the replica at once, so the screen's next request names the revision it just got and does not
/// wait for `avatar.changed` to arrive.
extension AvatarReplica {
  /// The `kind` of an avatar made from a picture the person gave. The wire's kind is an open
  /// string with no generated form.
  static let uploadedAvatarKind = "uploaded"

  /// Adds `picture` to the library as a new avatar named `name`, and keeps a small copy of the
  /// face on this device for the picker.
  public func create(
    name: String, picture: AvatarPicture, cache: AvatarPictureCache = AvatarPictureCache(),
    idempotencyKey: String = UUID().uuidString, through client: EngineClient
  ) async throws -> Avatar {
    let reference = AttachmentRef(
      attachmentId: UUID().uuidString.lowercased(), mimeType: "image/png", name: "face.png",
      bytes: String(picture.png.count))
    let params = AvatarCreateParams(
      name: name, kind: Self.uploadedAvatarKind, picture: reference,
      idempotencyKey: idempotencyKey)
    let started = changes.count
    let created = try await client.mutation(
      .avatarCreate, params,
      attachments: [WebHostAttachment(reference: reference, bytes: picture.png)]
    ).decoded(AvatarCreateResult.self).avatar
    record(created, since: started)
    do {
      try cache.keep(picture, for: created.avatarId)
    } catch {
      ClientDiagnostics.reportOnce("avatar_face_not_kept", key: created.avatarId, error: error)
    }
    return created
  }

  public func rename(
    _ avatarId: String, to name: String, through client: EngineClient
  ) async throws -> Avatar {
    let params = AvatarRenameParams(
      avatarId: avatarId, name: name, idempotencyKey: UUID().uuidString)
    let started = changes.count
    let renamed = try await client.mutation(.avatarRename, params)
      .decoded(AvatarRenameResult.self).avatar
    record(renamed, since: started)
    return renamed
  }

  /// Removes the avatar from the library: its picture and its package go with it, here as on the
  /// engine. An avatar an open workspace has is refused (`pane_busy`): the person gives that
  /// workspace another avatar first.
  public func delete(_ avatarId: String, through client: EngineClient) async throws {
    let params = AvatarDeleteParams(avatarId: avatarId, idempotencyKey: UUID().uuidString)
    let result = try await client.mutation(.avatarDelete, params).decoded(AvatarDeleteResult.self)
    guard result.removed else { return }
    remove(avatarId)
    client.avatarPackages.forget(avatarId)
    AvatarPictureCache().forget(avatarId)
  }

  /// Gives `workspaceId` the avatar and its settings, replacing the binding it had. The call names
  /// `baseRevision` (or the revision this client holds), so an older copy cannot overwrite a newer
  /// binding.
  public func assign(
    _ assignment: AvatarAssignment, baseRevision: String? = nil, through client: EngineClient
  ) async throws -> AvatarBinding {
    let revision =
      baseRevision ?? binding(for: assignment.workspaceId)?.revision ?? AvatarAssignment.noRevision
    let params = AvatarAssignParams(
      workspaceId: assignment.workspaceId, avatarId: assignment.avatarId,
      harness: assignment.harness, model: assignment.model, effort: assignment.effort,
      hearing: assignment.hearing, voice: assignment.voice,
      persona: assignment.persona,
      baseRevision: revision,
      idempotencyKey: UUID().uuidString)
    let binding = try await client.mutation(.avatarAssign, params)
      .decoded(AvatarAssignResult.self).binding
    record(binding)
    return binding
  }
}

/// The settings of `avatar.assign`, without the revision and the key the client adds.
public struct AvatarAssignment: Sendable {
  /// The `baseRevision` of a workspace that has no binding.
  static let noRevision = "0"

  public var workspaceId: String
  public var avatarId: String
  public var harness: String
  public var model: String?
  public var effort: String?
  public var hearing: AvatarHearing?
  public var voice: AvatarVoice?
  public var persona: String

  public init(
    workspaceId: String, avatarId: String, harness: String, model: String? = nil,
    effort: String? = nil, hearing: AvatarHearing? = nil, voice: AvatarVoice? = nil,
    persona: String = ""
  ) {
    self.workspaceId = workspaceId
    self.avatarId = avatarId
    self.harness = harness
    self.model = model
    self.effort = effort
    self.hearing = hearing
    self.voice = voice
    self.persona = persona
  }
}
