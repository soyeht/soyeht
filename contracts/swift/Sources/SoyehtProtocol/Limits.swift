// Generated from contracts/protocol.json. Do not edit.
public enum ProtocolLimits {
    public static let jsonBytes = 1048576
    public static let terminalPayloadBytes = 65536
    public static let attachmentPayloadBytes = 262144
    public static let terminalHeaderBytes = 16
    public static let attachmentHeaderBytes = 16
    public static let connectionQueueBytes = 8388608
    public static let ptyRetentionBytes = 8388608
    public static let segmentBytes = 524288
    public static let paneRetentionBytes = 33554432
    public static let tailBytes = 2097152
    /// The most sizes the engine keeps for the output of one terminal pane, and a replay carries (ADR 0224): each one makes the client lay out again all it has drawn so far. Older output has the oldest size kept.
    public static let terminalSizes = 3
    public static let eventCount = 10000
    public static let eventDays = 7
    public static let deviceConnections = 8
    /// The characters of a pairing code, and of an engine's public key, in a pairing link: 32 bytes as URL-safe base64 without padding.
    public static let pairingCodeChars = 43
    /// How long a pairing code stays valid, and the longest a device waits for the person to allow access.
    public static let pairingWindowSeconds = 600
    /// The longest name (in UTF-8 bytes) a device gives itself when it pairs. The engine shows it to the person who allows access.
    public static let deviceNameBytes = 128
    public static let promptBytes = 65536
    public static let promptQueueCount = 64
    public static let agentMessagesPerWindow = 6
    public static let agentMessageWindowSec = 60
    public static let agentMessageBytes = 60000
    /// The most messages one terminal pane has open, from every sender together. `agent.message` beyond it is `pane_busy` with the count.
    public static let terminalMessagesPending = 50
    /// The most of those messages that one sender has. The next is `pane_busy` too, so one sender cannot fill the queue for the others.
    public static let terminalMessagesPerSender = 10
    /// How many characters of a message to a terminal pane a client is shown (`preview`).
    public static let terminalMessagePreviewChars = 160
    /// How long a message to a terminal pane waits before its sender is told once that it still does, in seconds.
    public static let terminalEscalateSec = 60
    /// How long a message waits for a terminal pane before the engine gives up on it (`expired`), in seconds. A message that ended is kept as long again.
    public static let terminalMessageTtlSec = 86400
    /// The longest name (in characters) the engine puts in the header of a message between agents, and the longest it compares when a message names its recipient. A longer name is cut.
    public static let agentNameChars = 40
    public static let transcriptPageMessages = 200
    public static let transcriptPageBytes = 524288
    public static let transcriptMessageBytes = 262144
    public static let acpMessageBytes = 1048576
    public static let permissionTimeoutSec = 1800
    public static let permissionPreviewPathChars = 4096
    public static let permissionPreviewChanges = 8
    public static let permissionPreviewBytes = 65536
    public static let permissionPreviewLines = 400
    public static let permissionCommandBytes = 65536
    public static let cancelTimeoutSec = 10
    public static let probeTimeoutSec = 10
    public static let noSignalSec = 90
    public static let harnessSwitchTimeoutSec = 90
    public static let folderListTimeoutSec = 10
    public static let usageRefreshMinIntervalSec = 30
    public static let usageAutoRefreshIntervalSec = 300
    public static let usageStaleAfterSec = 900
    public static let usageMaxBackoffSec = 1800
    public static let usageActivityDays = 7
    public static let editorViewportLines = 2000
    public static let editorEditBytes = 262144
    /// The longest path a client links as a file reference in text (`path:line`). It bounds the clients' detector; the engine does not enforce it, and `file.open` takes the path the schema allows.
    public static let editorPathBytes = 4096
    public static let diagnosticMessageChars = 4096
    /// The longest name (in characters) of a symbol of a file: the `maxLength` of `FileSymbol.name`. The engine cuts a longer one, with a `…` as its last character.
    public static let fileSymbolNameChars = 512
    public static let editorSearchResults = 500
    public static let editorHistoryVersions = 200
    public static let editorHistoryBytes = 52428800
    public static let editorAutosaveMs = 500
    public static let projectTreeEntries = 5000
    public static let projectTreeWatches = 256
    public static let agentCommands = 256
    public static let skillBytes = 262144
    public static let skillEntries = 256
    public static let webPanesPerWorkspace = 10
    public static let webSnapshotBytes = 204800
    public static let webScreenshotBytes = 2097152
    public static let webEvaluateBytes = 65536
    public static let webConsoleEntries = 500
    public static let webNetworkEntries = 300
    public static let webWaitTimeoutMs = 60000
    public static let localServerEntries = 50
    public static let webPickedElements = 20
    public static let webOuterHtmlBytes = 2048
    public static let webFieldBytes = 4096
    public static let webTextBytes = 16384
    public static let webLabelBytes = 2048
    public static let webTitleBytes = 1024
    public static let webPartBytes = 512
    public static let webTokenBytes = 256
    public static let webExtentMax = 16384
    public static let webPickCropWidth = 640
    public static let webReadScreens = 12
    public static let webReadScreensDefault = 4
    public static let webReadTextBytes = 65536
    public static let webReadLinks = 100
    public static let webReadBytes = 524288
    public static let webAgentImageBytes = 262144
    public static let webProjectFileBytes = 16777216
    public static let webProjectPageConnections = 32
    public static let promptAttachments = 20
    public static let promptAttachmentBytes = 10485760
    public static let promptAttachmentTotalBytes = 20971520
    public static let promptAttachmentInlineBytes = 196608
    public static let promptAttachmentThumbnailBytes = 6144
    public static let webCommandWaiters = 64
    public static let portScanBytes = 1048576
    public static let writingSectionEntries = 500
    public static let writingSlides = 500
    public static let writingScenes = 1000
    public static let writingElements = 10000
    public static let writingBeatCards = 500
    public static let writingSceneLinks = 1000
    public static let writingVariantsPerLine = 12
    public static let writingVariantBytes = 16384
    public static let writingSuggestionBytes = 65536
    public static let writingSidecarBytes = 1048576
    public static let writingTitleBytes = 512
    public static let writingPathBytes = 4096
    public static let writingImageBytes = 2097152
    public static let harnessContinuationBytes = 15999
    public static let harnessContinuationMessages = 6
    public static let modelRefusals = 256
    public static let modelRefusalReasonBytes = 4096
    public static let experimentExportPanes = 64
    public static let experimentExportRows = 100000
    public static let experimentExportBytes = 67108864
    /// The most strokes one `ink.recognize` request carries.
    public static let inkStrokes = 64
    /// The most points one stroke of an `ink.recognize` request carries.
    public static let inkStrokePoints = 2000
    /// The most points all the strokes of one `ink.recognize` request carry together.
    public static let inkTotalPoints = 8000
    /// The most candidates an `ink.recognize` request may ask for and the engine answers with.
    public static let inkCandidates = 10
    /// How many candidates an `ink.recognize` request without `maxCandidates` gets.
    public static let inkCandidatesDefault = 5
    /// The most language tags one `ink.recognize` request names.
    public static let inkLanguages = 8
    /// The longest language tag (in UTF-8 bytes) of an `ink.recognize` request; the length a BCP 47 tag may have.
    public static let inkLanguageBytes = 35
    /// The largest absolute value of a stroke coordinate in an `ink.recognize` request, in the client's own units (the engine scales the writing, so the unit is the client's choice).
    public static let inkCoordinate = 1000000
    /// The longest a stroke point's time since the first point of the writing may be in an `ink.recognize` request, in milliseconds.
    public static let inkDurationMs = 3600000
    /// The longest text (in UTF-8 bytes) of one candidate the engine answers `ink.recognize` with; a longer one is cut at a character.
    public static let inkCandidateBytes = 2048
    /// The longest the engine takes to answer one `ink.recognize` request, the wait behind other recognitions included; one that outlives it is answered with `internal_error`.
    public static let inkDeadlineSec = 10
    /// The longest the engine waits for the system to take or let go of the wake lock before it answers `settings.set` of `power.keepAwake` with an error; a client waits this long, and the margin of `x-clientPolicy`, for the answer.
    public static let powerLockWaitSec = 30
    /// The most avatars the library holds. `avatar.create` beyond it is `invalid_params`.
    public static let avatarCount = 200
    /// The longest avatar name (in characters); the `maxLength` of `Avatar.name`.
    public static let avatarNameChars = 80
    /// The largest source picture (a PNG) `avatar.create` takes; a larger one is `attachment_limit_exceeded`.
    public static let avatarPictureBytes = 10485760
    /// The largest width or height, in pixels, the PNG header of a source picture may declare.
    public static let avatarPictureDimension = 4096
    /// The longest persona text (in characters) of a binding; the `maxLength` of `AvatarBinding.persona`. Never written to a log.
    public static let avatarPersonaChars = 16000
    /// The longest speech provider identifier (in characters) of an `AvatarVoice` or `AvatarHearing`.
    public static let avatarProviderIdChars = 64
    /// The longest voice identifier (in characters) of an `AvatarVoice`.
    public static let avatarVoiceIdChars = 128
    /// The longest language tag (in characters) of an `AvatarHearing`; the length a BCP 47 tag may have.
    public static let avatarLanguageChars = 35
    /// The longest model or effort name (in characters) of a binding.
    public static let avatarSettingChars = 128
    /// The longest image provider or image model catalogue id (in characters) of an avatar.
    public static let avatarCatalogueIdChars = 128
    /// The longest `Avatar.kind` (in characters).
    public static let avatarKindChars = 32
    /// The longest stage name (in characters) of an `avatar.build.progress` or `avatar.models.progress` event, and the longest `id` of an `AvatarModel`; the engine drops a step with a longer one.
    public static let avatarBuildStageChars = 32
    /// The longest failure kind (in characters) of a build or an install, and the longest `reason` of an `AvatarModel`: a stable word, never a message.
    public static let avatarFailureKindChars = 64
    /// The longest name, summary, license name or key address (in characters) of an `AvatarImageProvider`.
    public static let avatarImageTextChars = 1024
    /// The longest provider address (in characters) of `avatar.provider.key.set`, `avatar.provider.key.clear` and an `AvatarImageProvider`.
    public static let avatarImageEndpointChars = 2048
    /// The longest image provider key (in characters) `avatar.provider.key.set` takes; a longer one is `invalid_params`. A real key is a hundred characters or so.
    public static let avatarImageKeyChars = 1000
    /// The longest project name (in characters) of `project.folder.create`.
    public static let projectNameChars = 128
    /// The longest folder name (in characters) `project.folder.create` makes from a project name: the name is cut there. A number that tells two folders of one name apart follows it.
    public static let projectFolderNameChars = 48
    /// How many times the engine prompts the executor to retry a task blocked as `external_error`, after the delay, before the block becomes `missing_information` for the person.
    public static let taskExternalRetries = 2
    /// How long the engine waits after a task is blocked as `external_error` before it prompts the executor to retry.
    public static let taskExternalRetryDelaySec = 30
    /// How many times the engine sends CI or review feedback to the owning pane of one task; after that it sends no more and the agent checks the checks itself.
    public static let taskFeedbackDeliveries = 3
    /// The longest message (in bytes) of an attention item, which the person reads in the inbox of a workspace; the store refuses a longer one.
    public static let attentionMessageBytes = 1024
    /// The number of open panes a workspace holds at or above which `agent.pane.open` is refused: a chief fills a workspace no further. A person's `pane.create` has no such limit.
    public static let chiefOpenPanesCeiling = 16
    /// All the artifacts of one move together (in bytes).
    public static let moveBytes = 100663296
    /// The git artifact of a move: the commits origin does not have, and the carried work (in bytes).
    public static let moveGitBytes = 67108864
    /// The harness's own session files in a move (in bytes). Over it, the move continues with the package.
    public static let moveNativeBytes = 25165824
    /// The transcript artifact of a move: messages, queue and draft (in bytes). The oldest messages are left out first.
    public static let moveTranscriptBytes = 8388608
    /// One part of a move's artifact (in bytes): it is sent as the attachment of a response and must finish within `requestTimeoutMs`.
    public static let movePartBytes = 1048576
    /// The parts of one artifact of a move.
    public static let moveParts = 96
    /// An untracked file over this size (in bytes) stays on the source and is listed.
    public static let moveFileBytes = 8388608
    /// The file names a manifest, a refusal or the sheet lists; the rest is counted.
    public static let moveListedFiles = 200
    /// The longest file name (in bytes) a move lists; a longer one is cut.
    public static let moveListedNameBytes = 256
    /// How long `move.push` may take: the engine answers `push_failed` when it has not finished, and a client waits this long and the engine deadline margin for the answer, so it never gives up on a push that is still running.
    public static let movePushTimeoutSec = 300
    /// The moves an engine has open at once, counting both ends.
    public static let moveActive = 2
    /// How long a `receiving` or `received` move waits for a request before the engine cancels it.
    public static let moveIdleHours = 24
    /// How long an `arrived` move waits to be started before the engine cancels it.
    public static let moveStageDays = 7
    /// How long after the commit a source refuses a forced release, by its own clock.
    public static let moveLeaseSec = 300
    /// How long the references of a move stay in the source's repository.
    public static let moveKeepDays = 30
    /// The most items one `pane.view.read` answers with; the `maximum` of `limit`.
    public static let renderedViewPageItems = 200
    /// The most bytes of items one `pane.view.read` answers with (each item as it is sent); the page stops before an item that would pass it and says `hasMore`. A page holds at least one item.
    public static let renderedViewPageBytes = 524288
    /// The items of a terminal pane's rendered view the engine holds; the oldest are let go first, and `earlier` says so.
    public static let renderedViewWindowItems = 2000
    /// The longest text (in UTF-8 bytes) of one rendered item; a longer one is cut at a character and marked `truncated`.
    public static let renderedViewItemBytes = 65536
    /// The longest line (in bytes) of a harness's record the engine decodes; a longer line is skipped and counted in `ignoredRecords`.
    public static let renderedViewLineBytes = 2097152
    /// The most bytes the engine reads from a harness's record at one time: its newest bytes when the view starts, and each step after it.
    public static let renderedViewReadBytes = 4194304
    /// How often the engine looks for new lines in a record a client is reading, in milliseconds.
    public static let renderedViewPollMs = 500
    /// How often it looks once a record has given nothing new for a few looks, in milliseconds; the first new line takes it back to `renderedViewPollMs`.
    public static let renderedViewIdlePollMs = 2000
    /// How often a conversation a harness keeps in a server is listed for a client that reads a pane which has written nothing since the last listing, in milliseconds. A listing is a process: output of the pane is what brings the next one back to the poll cadence.
    public static let renderedViewServedIdleMs = 10000
    /// How long after its last `pane.view.read` the engine keeps looking for new lines in a pane's record.
    public static let renderedViewWatchSec = 30
    /// With `power.keepAwakeOnlyWhileAgentsWork`, how long after the last sign of an agent at work the engine keeps the computer awake, so that it does not sleep between two turns (contract 27, section 7).
    public static let powerAgentGraceSec = 120
    /// With `power.keepAwakeOnlyWhileAgentsWork`, how long after the question was asked a pane that waits for the person keeps the computer awake, so that it can be answered from another device (contract 27, section 7).
    public static let powerAgentWaitingHoldSec = 1800
    /// The most answers one `permission_request` of the rendered view offers; the ones after it are dropped.
    public static let renderedViewChoices = 8
    /// The most bytes (UTF-8) of the text one answer types into the pane (its `optionId`). An answer with more is dropped whole, never cut, because cut keys would type something else.
    public static let renderedViewChoiceKeysBytes = 16
    /// The most characters of the name of one answer of a `permission_request`; a longer name is cut.
    public static let renderedViewChoiceLabelChars = 80
    /// The most characters of the one line that says what a tool call or a `permission_request` of the rendered view does (a command, a path). A longer line is cut, and a `permission_request` whose line was cut, or is not one plain line, is shown with no answers and `truncated` set: a person never answers a question about a command they were not shown as it runs.
    public static let renderedViewSummaryChars = 200
    /// The most columns, and the most rows, a terminal pane is sized to (`pane.create`, `pane.resize` and `pane.size.claim`).
    public static let paneMaxCells = 1000
    /// The most characters of a device's name that `sizedBy` of a pane carries.
    public static let paneSizedByNameChars = 64
    /// How long the engine keeps a language server that nothing needs (no editor of its language open, no work unfinished) before it stops it, in milliseconds. Three minutes: enough to look at another file and come back without the server indexing the project again, short enough that an abandoned one gives its memory back.
    public static let lspIdleGraceMs = 180000
    /// The longest status sequence (`OSC 7501`) of a terminal's output that the engine reads, its two ends included; a longer one is dropped.
    public static let statusSequenceBytes = 4096
    /// The most reports of a harness the engine holds for one terminal pane; the least recently changed goes first.
    public static let statusReports = 64
    /// The longest `id` of a status report; a report with a longer one is dropped.
    public static let statusIdBytes = 128
    /// The most parts, joined by `/`, of the `id` of a status report.
    public static let statusIdParts = 8
    /// The longest program name (`app`) of a status report, and the longest part of its `id`.
    public static let statusNameBytes = 32
}

public enum ProtocolVersion {
    public static let min: UInt32 = 1
    public static let current: UInt32 = 1
}

public enum FrameKind {
    public static let json: UInt8 = 1
    public static let terminal: UInt8 = 2
    public static let attachment: UInt8 = 3
}
