import SoyehtProtocol

/// What the editor asks a language server through the engine, and where its answers lead.
extension EngineClient {
  public func editorSymbols(fileId: String, revision: String) async throws -> FileSymbolsResult {
    try await request(
      .fileSymbols, .encoded(FileSymbolsParams(fileId: fileId, revision: revision))
    ).decoded(FileSymbolsResult.self)
  }

  public func editorDefinition(
    fileId: String, revision: String, position: TextPosition
  ) async throws -> FileDefinitionResult {
    try await request(
      .fileDefinition,
      .encoded(FilePositionParams(fileId: fileId, revision: revision, position: position))
    ).decoded(FileDefinitionResult.self)
  }

  public func editorReferences(
    fileId: String, revision: String, position: TextPosition
  ) async throws -> FileReferencesResult {
    try await request(
      .fileReferences,
      .encoded(FilePositionParams(fileId: fileId, revision: revision, position: position))
    ).decoded(FileReferencesResult.self)
  }

  public func languageServerStatus(
    workspaceId: String? = nil, language: EditorLanguage? = nil
  ) async throws -> LspStatusResult {
    try await request(
      .lspStatus, .encoded(LspStatusParams(workspaceId: workspaceId, language: language))
    ).decoded(LspStatusResult.self)
  }

  @discardableResult
  public func openEditorLocation(_ location: FileLocation) async throws -> FileOpenResult {
    try await openEditorFile(
      workspaceId: location.workspaceId, path: location.path, line: location.range.start.line,
      column: location.range.start.column)
  }
}
