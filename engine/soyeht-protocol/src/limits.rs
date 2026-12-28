// Generated from contracts/protocol.json. Do not edit.
pub const MIN_PROTOCOL_VERSION: u32 = 1;
pub const PROTOCOL_VERSION: u32 = 1;
pub const JSON_BYTES: usize = 1048576;
pub const TERMINAL_PAYLOAD_BYTES: usize = 65536;
pub const ATTACHMENT_PAYLOAD_BYTES: usize = 262144;
pub const TERMINAL_HEADER_BYTES: usize = 16;
pub const ATTACHMENT_HEADER_BYTES: usize = 16;
pub const CONNECTION_QUEUE_BYTES: usize = 8388608;
pub const PTY_RETENTION_BYTES: usize = 8388608;
pub const SEGMENT_BYTES: usize = 524288;
pub const PANE_RETENTION_BYTES: usize = 33554432;
pub const TAIL_BYTES: usize = 2097152;
/// The most sizes the engine keeps for the output of one terminal pane, and a replay carries (ADR 0224): each one makes the client lay out again all it has drawn so far. Older output has the oldest size kept.
pub const TERMINAL_SIZES: usize = 3;
pub const EVENT_COUNT: usize = 10000;
pub const EVENT_DAYS: usize = 7;
pub const DEVICE_CONNECTIONS: usize = 8;
/// The characters of a pairing code, and of an engine's public key, in a pairing link: 32 bytes as URL-safe base64 without padding.
pub const PAIRING_CODE_CHARS: usize = 43;
/// How long a pairing code stays valid, and the longest a device waits for the person to allow access.
pub const PAIRING_WINDOW_SECONDS: usize = 600;
/// The longest name (in UTF-8 bytes) a device gives itself when it pairs. The engine shows it to the person who allows access.
pub const DEVICE_NAME_BYTES: usize = 128;
pub const PROMPT_BYTES: usize = 65536;
pub const PROMPT_QUEUE_COUNT: usize = 64;
pub const AGENT_MESSAGES_PER_WINDOW: usize = 6;
pub const AGENT_MESSAGE_WINDOW_SEC: usize = 60;
pub const AGENT_MESSAGE_BYTES: usize = 60000;
/// The most messages one terminal pane has open, from every sender together. `agent.message` beyond it is `pane_busy` with the count.
pub const TERMINAL_MESSAGES_PENDING: usize = 50;
/// The most of those messages that one sender has. The next is `pane_busy` too, so one sender cannot fill the queue for the others.
pub const TERMINAL_MESSAGES_PER_SENDER: usize = 10;
/// How many characters of a message to a terminal pane a client is shown (`preview`).
pub const TERMINAL_MESSAGE_PREVIEW_CHARS: usize = 160;
/// How long a message to a terminal pane waits before its sender is told once that it still does, in seconds.
pub const TERMINAL_ESCALATE_SEC: usize = 60;
/// How long a message waits for a terminal pane before the engine gives up on it (`expired`), in seconds. A message that ended is kept as long again.
pub const TERMINAL_MESSAGE_TTL_SEC: usize = 86400;
/// The longest name (in characters) the engine puts in the header of a message between agents, and the longest it compares when a message names its recipient. A longer name is cut.
pub const AGENT_NAME_CHARS: usize = 40;
pub const TRANSCRIPT_PAGE_MESSAGES: usize = 200;
pub const TRANSCRIPT_PAGE_BYTES: usize = 524288;
pub const TRANSCRIPT_MESSAGE_BYTES: usize = 262144;
pub const ACP_MESSAGE_BYTES: usize = 1048576;
pub const PERMISSION_TIMEOUT_SEC: usize = 1800;
pub const PERMISSION_PREVIEW_PATH_CHARS: usize = 4096;
pub const PERMISSION_PREVIEW_CHANGES: usize = 8;
pub const PERMISSION_PREVIEW_BYTES: usize = 65536;
pub const PERMISSION_PREVIEW_LINES: usize = 400;
pub const PERMISSION_COMMAND_BYTES: usize = 65536;
pub const CANCEL_TIMEOUT_SEC: usize = 10;
pub const PROBE_TIMEOUT_SEC: usize = 10;
pub const NO_SIGNAL_SEC: usize = 90;
pub const HARNESS_SWITCH_TIMEOUT_SEC: usize = 90;
pub const FOLDER_LIST_TIMEOUT_SEC: usize = 10;
pub const USAGE_REFRESH_MIN_INTERVAL_SEC: usize = 30;
pub const USAGE_AUTO_REFRESH_INTERVAL_SEC: usize = 300;
pub const USAGE_STALE_AFTER_SEC: usize = 900;
pub const USAGE_MAX_BACKOFF_SEC: usize = 1800;
pub const USAGE_ACTIVITY_DAYS: usize = 7;
pub const EDITOR_VIEWPORT_LINES: usize = 2000;
pub const EDITOR_EDIT_BYTES: usize = 262144;
/// The longest path a client links as a file reference in text (`path:line`). It bounds the clients' detector; the engine does not enforce it, and `file.open` takes the path the schema allows.
pub const EDITOR_PATH_BYTES: usize = 4096;
pub const DIAGNOSTIC_MESSAGE_CHARS: usize = 4096;
/// The longest name (in characters) of a symbol of a file: the `maxLength` of `FileSymbol.name`. The engine cuts a longer one, with a `…` as its last character.
pub const FILE_SYMBOL_NAME_CHARS: usize = 512;
pub const EDITOR_SEARCH_RESULTS: usize = 500;
pub const EDITOR_HISTORY_VERSIONS: usize = 200;
pub const EDITOR_HISTORY_BYTES: usize = 52428800;
pub const EDITOR_AUTOSAVE_MS: usize = 500;
pub const PROJECT_TREE_ENTRIES: usize = 5000;
pub const PROJECT_TREE_WATCHES: usize = 256;
pub const AGENT_COMMANDS: usize = 256;
pub const SKILL_BYTES: usize = 262144;
pub const SKILL_ENTRIES: usize = 256;
pub const WEB_PANES_PER_WORKSPACE: usize = 10;
pub const WEB_SNAPSHOT_BYTES: usize = 204800;
pub const WEB_SCREENSHOT_BYTES: usize = 2097152;
pub const WEB_EVALUATE_BYTES: usize = 65536;
pub const WEB_CONSOLE_ENTRIES: usize = 500;
pub const WEB_NETWORK_ENTRIES: usize = 300;
pub const WEB_WAIT_TIMEOUT_MS: usize = 60000;
pub const LOCAL_SERVER_ENTRIES: usize = 50;
pub const WEB_PICKED_ELEMENTS: usize = 20;
pub const WEB_OUTER_HTML_BYTES: usize = 2048;
pub const WEB_FIELD_BYTES: usize = 4096;
pub const WEB_TEXT_BYTES: usize = 16384;
pub const WEB_LABEL_BYTES: usize = 2048;
pub const WEB_TITLE_BYTES: usize = 1024;
pub const WEB_PART_BYTES: usize = 512;
pub const WEB_TOKEN_BYTES: usize = 256;
pub const WEB_EXTENT_MAX: usize = 16384;
pub const WEB_PICK_CROP_WIDTH: usize = 640;
pub const WEB_READ_SCREENS: usize = 12;
pub const WEB_READ_SCREENS_DEFAULT: usize = 4;
pub const WEB_READ_TEXT_BYTES: usize = 65536;
pub const WEB_READ_LINKS: usize = 100;
pub const WEB_READ_BYTES: usize = 524288;
pub const WEB_AGENT_IMAGE_BYTES: usize = 262144;
pub const WEB_PROJECT_FILE_BYTES: usize = 16777216;
pub const WEB_PROJECT_PAGE_CONNECTIONS: usize = 32;
pub const PROMPT_ATTACHMENTS: usize = 20;
pub const PROMPT_ATTACHMENT_BYTES: usize = 10485760;
pub const PROMPT_ATTACHMENT_TOTAL_BYTES: usize = 20971520;
pub const PROMPT_ATTACHMENT_INLINE_BYTES: usize = 196608;
pub const PROMPT_ATTACHMENT_THUMBNAIL_BYTES: usize = 6144;
pub const WEB_COMMAND_WAITERS: usize = 64;
pub const PORT_SCAN_BYTES: usize = 1048576;
pub const WRITING_SECTION_ENTRIES: usize = 500;
pub const WRITING_SLIDES: usize = 500;
pub const WRITING_SCENES: usize = 1000;
pub const WRITING_ELEMENTS: usize = 10000;
pub const WRITING_BEAT_CARDS: usize = 500;
pub const WRITING_SCENE_LINKS: usize = 1000;
pub const WRITING_VARIANTS_PER_LINE: usize = 12;
pub const WRITING_VARIANT_BYTES: usize = 16384;
pub const WRITING_SUGGESTION_BYTES: usize = 65536;
pub const WRITING_SIDECAR_BYTES: usize = 1048576;
pub const WRITING_TITLE_BYTES: usize = 512;
pub const WRITING_PATH_BYTES: usize = 4096;
pub const WRITING_IMAGE_BYTES: usize = 2097152;
pub const HARNESS_CONTINUATION_BYTES: usize = 15999;
pub const HARNESS_CONTINUATION_MESSAGES: usize = 6;
pub const MODEL_REFUSALS: usize = 256;
pub const MODEL_REFUSAL_REASON_BYTES: usize = 4096;
pub const EXPERIMENT_EXPORT_PANES: usize = 64;
pub const EXPERIMENT_EXPORT_ROWS: usize = 100000;
pub const EXPERIMENT_EXPORT_BYTES: usize = 67108864;
/// The most strokes one `ink.recognize` request carries.
pub const INK_STROKES: usize = 64;
/// The most points one stroke of an `ink.recognize` request carries.
pub const INK_STROKE_POINTS: usize = 2000;
/// The most points all the strokes of one `ink.recognize` request carry together.
pub const INK_TOTAL_POINTS: usize = 8000;
/// The most candidates an `ink.recognize` request may ask for and the engine answers with.
pub const INK_CANDIDATES: usize = 10;
/// How many candidates an `ink.recognize` request without `maxCandidates` gets.
pub const INK_CANDIDATES_DEFAULT: usize = 5;
/// The most language tags one `ink.recognize` request names.
pub const INK_LANGUAGES: usize = 8;
/// The longest language tag (in UTF-8 bytes) of an `ink.recognize` request; the length a BCP 47 tag may have.
pub const INK_LANGUAGE_BYTES: usize = 35;
/// The largest absolute value of a stroke coordinate in an `ink.recognize` request, in the client's own units (the engine scales the writing, so the unit is the client's choice).
pub const INK_COORDINATE: usize = 1000000;
/// The longest a stroke point's time since the first point of the writing may be in an `ink.recognize` request, in milliseconds.
pub const INK_DURATION_MS: usize = 3600000;
/// The longest text (in UTF-8 bytes) of one candidate the engine answers `ink.recognize` with; a longer one is cut at a character.
pub const INK_CANDIDATE_BYTES: usize = 2048;
/// The longest the engine takes to answer one `ink.recognize` request, the wait behind other recognitions included; one that outlives it is answered with `internal_error`.
pub const INK_DEADLINE_SEC: usize = 10;
/// The longest the engine waits for the system to take or let go of the wake lock before it answers `settings.set` of `power.keepAwake` with an error; a client waits this long, and the margin of `x-clientPolicy`, for the answer.
pub const POWER_LOCK_WAIT_SEC: usize = 30;
/// The most avatars the library holds. `avatar.create` beyond it is `invalid_params`.
pub const AVATAR_COUNT: usize = 200;
/// The longest avatar name (in characters); the `maxLength` of `Avatar.name`.
pub const AVATAR_NAME_CHARS: usize = 80;
/// The largest source picture (a PNG) `avatar.create` takes; a larger one is `attachment_limit_exceeded`.
pub const AVATAR_PICTURE_BYTES: usize = 10485760;
/// The largest width or height, in pixels, the PNG header of a source picture may declare.
pub const AVATAR_PICTURE_DIMENSION: usize = 4096;
/// The longest persona text (in characters) of a binding; the `maxLength` of `AvatarBinding.persona`. Never written to a log.
pub const AVATAR_PERSONA_CHARS: usize = 16000;
/// The longest speech provider identifier (in characters) of an `AvatarVoice` or `AvatarHearing`.
pub const AVATAR_PROVIDER_ID_CHARS: usize = 64;
/// The longest voice identifier (in characters) of an `AvatarVoice`.
pub const AVATAR_VOICE_ID_CHARS: usize = 128;
/// The longest language tag (in characters) of an `AvatarHearing`; the length a BCP 47 tag may have.
pub const AVATAR_LANGUAGE_CHARS: usize = 35;
/// The longest model or effort name (in characters) of a binding.
pub const AVATAR_SETTING_CHARS: usize = 128;
/// The longest image provider or image model catalogue id (in characters) of an avatar.
pub const AVATAR_CATALOGUE_ID_CHARS: usize = 128;
/// The longest `Avatar.kind` (in characters).
pub const AVATAR_KIND_CHARS: usize = 32;
/// The longest stage name (in characters) of an `avatar.build.progress` or `avatar.models.progress` event, and the longest `id` of an `AvatarModel`; the engine drops a step with a longer one.
pub const AVATAR_BUILD_STAGE_CHARS: usize = 32;
/// The longest failure kind (in characters) of a build or an install, and the longest `reason` of an `AvatarModel`: a stable word, never a message.
pub const AVATAR_FAILURE_KIND_CHARS: usize = 64;
/// The longest name, summary, license name or key address (in characters) of an `AvatarImageProvider`.
pub const AVATAR_IMAGE_TEXT_CHARS: usize = 1024;
/// The longest provider address (in characters) of `avatar.provider.key.set`, `avatar.provider.key.clear` and an `AvatarImageProvider`.
pub const AVATAR_IMAGE_ENDPOINT_CHARS: usize = 2048;
/// The longest image provider key (in characters) `avatar.provider.key.set` takes; a longer one is `invalid_params`. A real key is a hundred characters or so.
pub const AVATAR_IMAGE_KEY_CHARS: usize = 1000;
/// The longest project name (in characters) of `project.folder.create`.
pub const PROJECT_NAME_CHARS: usize = 128;
/// The longest folder name (in characters) `project.folder.create` makes from a project name: the name is cut there. A number that tells two folders of one name apart follows it.
pub const PROJECT_FOLDER_NAME_CHARS: usize = 48;
/// How many times the engine prompts the executor to retry a task blocked as `external_error`, after the delay, before the block becomes `missing_information` for the person.
pub const TASK_EXTERNAL_RETRIES: usize = 2;
/// How long the engine waits after a task is blocked as `external_error` before it prompts the executor to retry.
pub const TASK_EXTERNAL_RETRY_DELAY_SEC: usize = 30;
/// How many times the engine sends CI or review feedback to the owning pane of one task; after that it sends no more and the agent checks the checks itself.
pub const TASK_FEEDBACK_DELIVERIES: usize = 3;
/// The longest message (in bytes) of an attention item, which the person reads in the inbox of a workspace; the store refuses a longer one.
pub const ATTENTION_MESSAGE_BYTES: usize = 1024;
/// The number of open panes a workspace holds at or above which `agent.pane.open` is refused: a chief fills a workspace no further. A person's `pane.create` has no such limit.
pub const CHIEF_OPEN_PANES_CEILING: usize = 16;
/// All the artifacts of one move together (in bytes).
pub const MOVE_BYTES: usize = 100663296;
/// The git artifact of a move: the commits origin does not have, and the carried work (in bytes).
pub const MOVE_GIT_BYTES: usize = 67108864;
/// The harness's own session files in a move (in bytes). Over it, the move continues with the package.
pub const MOVE_NATIVE_BYTES: usize = 25165824;
/// The transcript artifact of a move: messages, queue and draft (in bytes). The oldest messages are left out first.
pub const MOVE_TRANSCRIPT_BYTES: usize = 8388608;
/// One part of a move's artifact (in bytes): it is sent as the attachment of a response and must finish within `requestTimeoutMs`.
pub const MOVE_PART_BYTES: usize = 1048576;
/// The parts of one artifact of a move.
pub const MOVE_PARTS: usize = 96;
/// An untracked file over this size (in bytes) stays on the source and is listed.
pub const MOVE_FILE_BYTES: usize = 8388608;
/// The file names a manifest, a refusal or the sheet lists; the rest is counted.
pub const MOVE_LISTED_FILES: usize = 200;
/// The longest file name (in bytes) a move lists; a longer one is cut.
pub const MOVE_LISTED_NAME_BYTES: usize = 256;
/// How long `move.push` may take: the engine answers `push_failed` when it has not finished, and a client waits this long and the engine deadline margin for the answer, so it never gives up on a push that is still running.
pub const MOVE_PUSH_TIMEOUT_SEC: usize = 300;
/// The moves an engine has open at once, counting both ends.
pub const MOVE_ACTIVE: usize = 2;
/// How long a `receiving` or `received` move waits for a request before the engine cancels it.
pub const MOVE_IDLE_HOURS: usize = 24;
/// How long an `arrived` move waits to be started before the engine cancels it.
pub const MOVE_STAGE_DAYS: usize = 7;
/// How long after the commit a source refuses a forced release, by its own clock.
pub const MOVE_LEASE_SEC: usize = 300;
/// How long the references of a move stay in the source's repository.
pub const MOVE_KEEP_DAYS: usize = 30;
/// The most items one `pane.view.read` answers with; the `maximum` of `limit`.
pub const RENDERED_VIEW_PAGE_ITEMS: usize = 200;
/// The most bytes of items one `pane.view.read` answers with (each item as it is sent); the page stops before an item that would pass it and says `hasMore`. A page holds at least one item.
pub const RENDERED_VIEW_PAGE_BYTES: usize = 524288;
/// The items of a terminal pane's rendered view the engine holds; the oldest are let go first, and `earlier` says so.
pub const RENDERED_VIEW_WINDOW_ITEMS: usize = 2000;
/// The longest text (in UTF-8 bytes) of one rendered item; a longer one is cut at a character and marked `truncated`.
pub const RENDERED_VIEW_ITEM_BYTES: usize = 65536;
/// The longest line (in bytes) of a harness's record the engine decodes; a longer line is skipped and counted in `ignoredRecords`.
pub const RENDERED_VIEW_LINE_BYTES: usize = 2097152;
/// The most bytes the engine reads from a harness's record at one time: its newest bytes when the view starts, and each step after it.
pub const RENDERED_VIEW_READ_BYTES: usize = 4194304;
/// How often the engine looks for new lines in a record a client is reading, in milliseconds.
pub const RENDERED_VIEW_POLL_MS: usize = 500;
/// How often it looks once a record has given nothing new for a few looks, in milliseconds; the first new line takes it back to `renderedViewPollMs`.
pub const RENDERED_VIEW_IDLE_POLL_MS: usize = 2000;
/// How often a conversation a harness keeps in a server is listed for a client that reads a pane which has written nothing since the last listing, in milliseconds. A listing is a process: output of the pane is what brings the next one back to the poll cadence.
pub const RENDERED_VIEW_SERVED_IDLE_MS: usize = 10000;
/// How long after its last `pane.view.read` the engine keeps looking for new lines in a pane's record.
pub const RENDERED_VIEW_WATCH_SEC: usize = 30;
/// With `power.keepAwakeOnlyWhileAgentsWork`, how long after the last sign of an agent at work the engine keeps the computer awake, so that it does not sleep between two turns (contract 27, section 7).
pub const POWER_AGENT_GRACE_SEC: usize = 120;
/// With `power.keepAwakeOnlyWhileAgentsWork`, how long after the question was asked a pane that waits for the person keeps the computer awake, so that it can be answered from another device (contract 27, section 7).
pub const POWER_AGENT_WAITING_HOLD_SEC: usize = 1800;
/// The most answers one `permission_request` of the rendered view offers; the ones after it are dropped.
pub const RENDERED_VIEW_CHOICES: usize = 8;
/// The most bytes (UTF-8) of the text one answer types into the pane (its `optionId`). An answer with more is dropped whole, never cut, because cut keys would type something else.
pub const RENDERED_VIEW_CHOICE_KEYS_BYTES: usize = 16;
/// The most characters of the name of one answer of a `permission_request`; a longer name is cut.
pub const RENDERED_VIEW_CHOICE_LABEL_CHARS: usize = 80;
/// The most characters of the one line that says what a tool call or a `permission_request` of the rendered view does (a command, a path). A longer line is cut, and a `permission_request` whose line was cut, or is not one plain line, is shown with no answers and `truncated` set: a person never answers a question about a command they were not shown as it runs.
pub const RENDERED_VIEW_SUMMARY_CHARS: usize = 200;
/// The most columns, and the most rows, a terminal pane is sized to (`pane.create`, `pane.resize` and `pane.size.claim`).
pub const PANE_MAX_CELLS: usize = 1000;
/// The most characters of a device's name that `sizedBy` of a pane carries.
pub const PANE_SIZED_BY_NAME_CHARS: usize = 64;
/// How long the engine keeps a language server that nothing needs (no editor of its language open, no work unfinished) before it stops it, in milliseconds. Three minutes: enough to look at another file and come back without the server indexing the project again, short enough that an abandoned one gives its memory back.
pub const LSP_IDLE_GRACE_MS: usize = 180000;
/// The longest status sequence (`OSC 7501`) of a terminal's output that the engine reads, its two ends included; a longer one is dropped.
pub const STATUS_SEQUENCE_BYTES: usize = 4096;
/// The most reports of a harness the engine holds for one terminal pane; the least recently changed goes first.
pub const STATUS_REPORTS: usize = 64;
/// The longest `id` of a status report; a report with a longer one is dropped.
pub const STATUS_ID_BYTES: usize = 128;
/// The most parts, joined by `/`, of the `id` of a status report.
pub const STATUS_ID_PARTS: usize = 8;
/// The longest program name (`app`) of a status report, and the longest part of its `id`.
pub const STATUS_NAME_BYTES: usize = 32;
pub const FRAME_KIND_JSON: u8 = 1;
pub const FRAME_KIND_TERMINAL: u8 = 2;
pub const FRAME_KIND_ATTACHMENT: u8 = 3;
