// Generated from contracts/protocol.json. Do not edit.
import Foundation



public typealias Id = String

public typealias Decimal = String

public typealias ByteString = String

public enum Role: String, Codable, Sendable, CaseIterable {
    case `human_local` = "human_local"
    case `human_device` = "human_device"
    case `agent` = "agent"
    case `chief` = "chief"
}

public enum AgentPaneRole: String, Codable, Sendable, CaseIterable {
    case `worker` = "worker"
    case `chief` = "chief"
}

public enum PaneMode: String, Codable, Sendable, CaseIterable {
    case `terminal` = "terminal"
    case `agent` = "agent"
    case `editor` = "editor"
    case `web` = "web"
    case `writing` = "writing"
}

public enum PaneState: String, Codable, Sendable, CaseIterable {
    case `starting` = "starting"
    case `working` = "working"
    case `idle` = "idle"
    case `waiting_for_you` = "waiting_for_you"
    case `cancelling` = "cancelling"
    case `no_signal` = "no_signal"
    case `recovering` = "recovering"
    case `dead` = "dead"
    case `unknown` = "unknown"
}

public enum StateSource: String, Codable, Sendable, CaseIterable {
    case `protocol` = "protocol"
    case `hook` = "hook"
    case `osc` = "osc"
    case `screen` = "screen"
    case `none` = "none"
}

public enum SnapshotSection: RawRepresentable, Codable, Hashable, Sendable, CaseIterable {
    case `workspaces`
    case `panes`
    case `tasks`
    case `requests`
    case `attention`
    case `loops`
    case `devices`
    case `capabilities`
    case `streams`
    case `files`
    case `writing`
    case `trust`
    case `moves`
    /// A value a later engine sends: shown as it comes, never an error.
    case unknown(String)
    public static let allCases: [SnapshotSection] = [.`workspaces`, .`panes`, .`tasks`, .`requests`, .`attention`, .`loops`, .`devices`, .`capabilities`, .`streams`, .`files`, .`writing`, .`trust`, .`moves`]
    /// Never fails: a value this build does not know is `unknown`.
    public init?(rawValue: String) {
        switch rawValue {
        case "workspaces": self = .`workspaces`
        case "panes": self = .`panes`
        case "tasks": self = .`tasks`
        case "requests": self = .`requests`
        case "attention": self = .`attention`
        case "loops": self = .`loops`
        case "devices": self = .`devices`
        case "capabilities": self = .`capabilities`
        case "streams": self = .`streams`
        case "files": self = .`files`
        case "writing": self = .`writing`
        case "trust": self = .`trust`
        case "moves": self = .`moves`
        default: self = .unknown(rawValue)
        }
    }
    public var rawValue: String {
        switch self {
        case .`workspaces`: "workspaces"
        case .`panes`: "panes"
        case .`tasks`: "tasks"
        case .`requests`: "requests"
        case .`attention`: "attention"
        case .`loops`: "loops"
        case .`devices`: "devices"
        case .`capabilities`: "capabilities"
        case .`streams`: "streams"
        case .`files`: "files"
        case .`writing`: "writing"
        case .`trust`: "trust"
        case .`moves`: "moves"
        case .unknown(let value): value
        }
    }
    public init(from decoder: any Decoder) throws {
        let text = try decoder.singleValueContainer().decode(String.self)
        self = SnapshotSection(rawValue: text) ?? .unknown(text)
    }
    public func encode(to encoder: any Encoder) throws {
        var container = encoder.singleValueContainer()
        try container.encode(rawValue)
    }
}

public enum ErrorKind: RawRepresentable, Codable, Hashable, Sendable, CaseIterable {
    case `not_found`
    case `invalid_params`
    case `unauthorized`
    case `forbidden_role`
    case `pane_busy`
    case `task_has_owner`
    case `transition_refused`
    case `stale_version`
    case `idempotency_conflict`
    case `harness_unavailable`
    case `needs_login`
    case `cursor_too_old`
    case `resync_required`
    case `slow_consumer`
    case `protocol_version_unsupported`
    case `disk_full`
    case `ptyd_unavailable`
    case `stale_engine_generation`
    case `internal_error`
    case `snapshot_too_large`
    case `engine_identity_changed`
    case `stale_attempt`
    case `dependency_cycle`
    case `dependency_open`
    case `rate_limited`
    case `stale_reference`
    case `human_took_over`
    case `web_host_unavailable`
    case `navigation_refused`
    case `writing_kind_refused`
    case `writing_limit_exceeded`
    case `writing_sidecar_conflict`
    case `writing_line_not_found`
    case `writing_scene_not_found`
    case `writing_section_refused`
    case `harness_switch_failed`
    case `attachment_limit_exceeded`
    case `platform_unsupported`
    case `git_unavailable`
    case `file_not_text`
    case `file_too_large`
    case `adapter_not_acknowledged`
    case `workspace_folder_missing`
    case `push_unavailable`
    case `ink_unsupported`
    case `ink_language_unavailable`
    case `ink_limit_exceeded`
    case `ink_recognition_failed`
    case `pairing_code_invalid`
    case `too_many_open_files`
    case `move_refused`
    case `terminal_only`
    case `harness_busy`
    case `folder_unanswered`
    case `sender_unidentified`
    case `connection_limit_reached`
    case `input_left`
    /// A value a later engine sends: shown as it comes, never an error.
    case unknown(String)
    public static let allCases: [ErrorKind] = [.`not_found`, .`invalid_params`, .`unauthorized`, .`forbidden_role`, .`pane_busy`, .`task_has_owner`, .`transition_refused`, .`stale_version`, .`idempotency_conflict`, .`harness_unavailable`, .`needs_login`, .`cursor_too_old`, .`resync_required`, .`slow_consumer`, .`protocol_version_unsupported`, .`disk_full`, .`ptyd_unavailable`, .`stale_engine_generation`, .`internal_error`, .`snapshot_too_large`, .`engine_identity_changed`, .`stale_attempt`, .`dependency_cycle`, .`dependency_open`, .`rate_limited`, .`stale_reference`, .`human_took_over`, .`web_host_unavailable`, .`navigation_refused`, .`writing_kind_refused`, .`writing_limit_exceeded`, .`writing_sidecar_conflict`, .`writing_line_not_found`, .`writing_scene_not_found`, .`writing_section_refused`, .`harness_switch_failed`, .`attachment_limit_exceeded`, .`platform_unsupported`, .`git_unavailable`, .`file_not_text`, .`file_too_large`, .`adapter_not_acknowledged`, .`workspace_folder_missing`, .`push_unavailable`, .`ink_unsupported`, .`ink_language_unavailable`, .`ink_limit_exceeded`, .`ink_recognition_failed`, .`pairing_code_invalid`, .`too_many_open_files`, .`move_refused`, .`terminal_only`, .`harness_busy`, .`folder_unanswered`, .`sender_unidentified`, .`connection_limit_reached`, .`input_left`]
    /// Never fails: a value this build does not know is `unknown`.
    public init?(rawValue: String) {
        switch rawValue {
        case "not_found": self = .`not_found`
        case "invalid_params": self = .`invalid_params`
        case "unauthorized": self = .`unauthorized`
        case "forbidden_role": self = .`forbidden_role`
        case "pane_busy": self = .`pane_busy`
        case "task_has_owner": self = .`task_has_owner`
        case "transition_refused": self = .`transition_refused`
        case "stale_version": self = .`stale_version`
        case "idempotency_conflict": self = .`idempotency_conflict`
        case "harness_unavailable": self = .`harness_unavailable`
        case "needs_login": self = .`needs_login`
        case "cursor_too_old": self = .`cursor_too_old`
        case "resync_required": self = .`resync_required`
        case "slow_consumer": self = .`slow_consumer`
        case "protocol_version_unsupported": self = .`protocol_version_unsupported`
        case "disk_full": self = .`disk_full`
        case "ptyd_unavailable": self = .`ptyd_unavailable`
        case "stale_engine_generation": self = .`stale_engine_generation`
        case "internal_error": self = .`internal_error`
        case "snapshot_too_large": self = .`snapshot_too_large`
        case "engine_identity_changed": self = .`engine_identity_changed`
        case "stale_attempt": self = .`stale_attempt`
        case "dependency_cycle": self = .`dependency_cycle`
        case "dependency_open": self = .`dependency_open`
        case "rate_limited": self = .`rate_limited`
        case "stale_reference": self = .`stale_reference`
        case "human_took_over": self = .`human_took_over`
        case "web_host_unavailable": self = .`web_host_unavailable`
        case "navigation_refused": self = .`navigation_refused`
        case "writing_kind_refused": self = .`writing_kind_refused`
        case "writing_limit_exceeded": self = .`writing_limit_exceeded`
        case "writing_sidecar_conflict": self = .`writing_sidecar_conflict`
        case "writing_line_not_found": self = .`writing_line_not_found`
        case "writing_scene_not_found": self = .`writing_scene_not_found`
        case "writing_section_refused": self = .`writing_section_refused`
        case "harness_switch_failed": self = .`harness_switch_failed`
        case "attachment_limit_exceeded": self = .`attachment_limit_exceeded`
        case "platform_unsupported": self = .`platform_unsupported`
        case "git_unavailable": self = .`git_unavailable`
        case "file_not_text": self = .`file_not_text`
        case "file_too_large": self = .`file_too_large`
        case "adapter_not_acknowledged": self = .`adapter_not_acknowledged`
        case "workspace_folder_missing": self = .`workspace_folder_missing`
        case "push_unavailable": self = .`push_unavailable`
        case "ink_unsupported": self = .`ink_unsupported`
        case "ink_language_unavailable": self = .`ink_language_unavailable`
        case "ink_limit_exceeded": self = .`ink_limit_exceeded`
        case "ink_recognition_failed": self = .`ink_recognition_failed`
        case "pairing_code_invalid": self = .`pairing_code_invalid`
        case "too_many_open_files": self = .`too_many_open_files`
        case "move_refused": self = .`move_refused`
        case "terminal_only": self = .`terminal_only`
        case "harness_busy": self = .`harness_busy`
        case "folder_unanswered": self = .`folder_unanswered`
        case "sender_unidentified": self = .`sender_unidentified`
        case "connection_limit_reached": self = .`connection_limit_reached`
        case "input_left": self = .`input_left`
        default: self = .unknown(rawValue)
        }
    }
    public var rawValue: String {
        switch self {
        case .`not_found`: "not_found"
        case .`invalid_params`: "invalid_params"
        case .`unauthorized`: "unauthorized"
        case .`forbidden_role`: "forbidden_role"
        case .`pane_busy`: "pane_busy"
        case .`task_has_owner`: "task_has_owner"
        case .`transition_refused`: "transition_refused"
        case .`stale_version`: "stale_version"
        case .`idempotency_conflict`: "idempotency_conflict"
        case .`harness_unavailable`: "harness_unavailable"
        case .`needs_login`: "needs_login"
        case .`cursor_too_old`: "cursor_too_old"
        case .`resync_required`: "resync_required"
        case .`slow_consumer`: "slow_consumer"
        case .`protocol_version_unsupported`: "protocol_version_unsupported"
        case .`disk_full`: "disk_full"
        case .`ptyd_unavailable`: "ptyd_unavailable"
        case .`stale_engine_generation`: "stale_engine_generation"
        case .`internal_error`: "internal_error"
        case .`snapshot_too_large`: "snapshot_too_large"
        case .`engine_identity_changed`: "engine_identity_changed"
        case .`stale_attempt`: "stale_attempt"
        case .`dependency_cycle`: "dependency_cycle"
        case .`dependency_open`: "dependency_open"
        case .`rate_limited`: "rate_limited"
        case .`stale_reference`: "stale_reference"
        case .`human_took_over`: "human_took_over"
        case .`web_host_unavailable`: "web_host_unavailable"
        case .`navigation_refused`: "navigation_refused"
        case .`writing_kind_refused`: "writing_kind_refused"
        case .`writing_limit_exceeded`: "writing_limit_exceeded"
        case .`writing_sidecar_conflict`: "writing_sidecar_conflict"
        case .`writing_line_not_found`: "writing_line_not_found"
        case .`writing_scene_not_found`: "writing_scene_not_found"
        case .`writing_section_refused`: "writing_section_refused"
        case .`harness_switch_failed`: "harness_switch_failed"
        case .`attachment_limit_exceeded`: "attachment_limit_exceeded"
        case .`platform_unsupported`: "platform_unsupported"
        case .`git_unavailable`: "git_unavailable"
        case .`file_not_text`: "file_not_text"
        case .`file_too_large`: "file_too_large"
        case .`adapter_not_acknowledged`: "adapter_not_acknowledged"
        case .`workspace_folder_missing`: "workspace_folder_missing"
        case .`push_unavailable`: "push_unavailable"
        case .`ink_unsupported`: "ink_unsupported"
        case .`ink_language_unavailable`: "ink_language_unavailable"
        case .`ink_limit_exceeded`: "ink_limit_exceeded"
        case .`ink_recognition_failed`: "ink_recognition_failed"
        case .`pairing_code_invalid`: "pairing_code_invalid"
        case .`too_many_open_files`: "too_many_open_files"
        case .`move_refused`: "move_refused"
        case .`terminal_only`: "terminal_only"
        case .`harness_busy`: "harness_busy"
        case .`folder_unanswered`: "folder_unanswered"
        case .`sender_unidentified`: "sender_unidentified"
        case .`connection_limit_reached`: "connection_limit_reached"
        case .`input_left`: "input_left"
        case .unknown(let value): value
        }
    }
    public init(from decoder: any Decoder) throws {
        let text = try decoder.singleValueContainer().decode(String.self)
        self = ErrorKind(rawValue: text) ?? .unknown(text)
    }
    public func encode(to encoder: any Encoder) throws {
        var container = encoder.singleValueContainer()
        try container.encode(rawValue)
    }
}

public struct RpcError: Codable, Sendable {
    public var `code`: Int64
    public var `message`: String
    public var `data`: ErrorData
    public init(`code`: Int64, `message`: String, `data`: ErrorData) {
        self.`code` = `code`
        self.`message` = `message`
        self.`data` = `data`
    }
}

public struct ErrorData: Codable, Sendable {
    public var `kind`: ErrorKind
    public var `detail`: String?
    public var `retryAfterSec`: UInt32?
    public var `moveReason`: MoveRefusal?
    public var `side`: MoveSide?
    public init(`kind`: ErrorKind, `detail`: String? = nil, `retryAfterSec`: UInt32? = nil, `moveReason`: MoveRefusal? = nil, `side`: MoveSide? = nil) {
        self.`kind` = `kind`
        self.`detail` = `detail`
        self.`retryAfterSec` = `retryAfterSec`
        self.`moveReason` = `moveReason`
        self.`side` = `side`
    }
}

public struct Actor: Codable, Sendable {
    public var `role`: Role
    public var `client`: String
    public var `deviceId`: Id?
    public var `paneId`: Id?
    public init(`role`: Role, `client`: String, `deviceId`: Id? = nil, `paneId`: Id? = nil) {
        self.`role` = `role`
        self.`client` = `client`
        self.`deviceId` = `deviceId`
        self.`paneId` = `paneId`
    }
}

public enum WorkspacePaneLayoutMode: String, Codable, Sendable, CaseIterable {
    case `automatic` = "automatic"
    case `custom` = "custom"
}

public enum WorkspacePaneLayoutKind: String, Codable, Sendable, CaseIterable {
    case `terminal` = "terminal"
    case `agent` = "agent"
    case `editor` = "editor"
    case `web` = "web"
    case `text` = "text"
    case `presentation` = "presentation"
    case `screenplay` = "screenplay"
    case `unknown_writing` = "unknown_writing"
}

public enum WorkspacePaneLayoutAxis: String, Codable, Sendable, CaseIterable {
    case `horizontal` = "horizontal"
    case `vertical` = "vertical"
}

public struct WorkspacePaneLayoutLeaf: Codable, Sendable {
    public var `paneId`: Id
    public var `kind`: WorkspacePaneLayoutKind
    public init(`paneId`: Id, `kind`: WorkspacePaneLayoutKind) {
        self.`paneId` = `paneId`
        self.`kind` = `kind`
    }
}

public struct WorkspacePaneLayoutBranch: Codable, Sendable {
    public var `weight`: Double
    public var `node`: WorkspacePaneLayoutNode
    public init(`weight`: Double, `node`: WorkspacePaneLayoutNode) {
        self.`weight` = `weight`
        self.`node` = `node`
    }
}

public struct WorkspacePaneLayoutCompanion: Codable, Sendable {
    public var `writingPaneId`: Id
    public var `agentPaneId`: Id
    public init(`writingPaneId`: Id, `agentPaneId`: Id) {
        self.`writingPaneId` = `writingPaneId`
        self.`agentPaneId` = `agentPaneId`
    }
}

public struct WorkspacePaneLayoutSplit: Codable, Sendable {
    public var `axis`: WorkspacePaneLayoutAxis
    public var `children`: [WorkspacePaneLayoutBranch]
    public var `companion`: WorkspacePaneLayoutCompanion?
    public init(`axis`: WorkspacePaneLayoutAxis, `children`: [WorkspacePaneLayoutBranch], `companion`: WorkspacePaneLayoutCompanion? = nil) {
        self.`axis` = `axis`
        self.`children` = `children`
        self.`companion` = `companion`
    }
}

public enum WorkspacePaneLayoutNode: Codable, Sendable {
    case v0(WorkspacePaneLayoutLeaf)
    case v1(WorkspacePaneLayoutSplit)
    public init(from decoder: any Decoder) throws {
        let container = try decoder.singleValueContainer()
        if let value = try? container.decode(WorkspacePaneLayoutLeaf.self) { self = .v0(value); return }
        if let value = try? container.decode(WorkspacePaneLayoutSplit.self) { self = .v1(value); return }
        throw DecodingError.dataCorruptedError(in: container, debugDescription: "No matching WorkspacePaneLayoutNode variant")
    }
    public func encode(to encoder: any Encoder) throws {
        var container = encoder.singleValueContainer()
        switch self {
        case .v0(let value): try container.encode(value)
        case .v1(let value): try container.encode(value)
        }
    }
}

public struct WorkspacePaneLayoutEnvelope: Codable, Sendable {
    public var `version`: UInt32
    public var `mode`: WorkspacePaneLayoutMode
    public var `tree`: WorkspacePaneLayoutNode?
    public init(`version`: UInt32, `mode`: WorkspacePaneLayoutMode, `tree`: WorkspacePaneLayoutNode? = nil) {
        self.`version` = `version`
        self.`mode` = `mode`
        self.`tree` = `tree`
    }
}

public struct Workspace: Codable, Sendable {
    public var `workspaceId`: Id
    public var `name`: String
    public var `path`: String
    public var `layout`: JsonValue
    public init(`workspaceId`: Id, `name`: String, `path`: String, `layout`: JsonValue) {
        self.`workspaceId` = `workspaceId`
        self.`name` = `name`
        self.`path` = `path`
        self.`layout` = `layout`
    }
}

public struct Pane: Codable, Sendable {
    public var `paneId`: Id
    public var `workspaceId`: Id
    public var `name`: String
    public var `cwd`: String
    public var `mode`: PaneMode
    public var `state`: PaneState
    public var `source`: StateSource
    public var `confidence`: Double
    public var `phrase`: String
    public var `generation`: UInt32
    public var `cols`: UInt32
    public var `rows`: UInt32
    public var `record`: Bool
    public var `experimentCapture`: PaneExperimentCapture?
    public var `pid`: UInt32?
    public var `exitCode`: Int64?
    public var `streamId`: Id?
    public var `agent`: AgentSession?
    public var `url`: String?
    public var `title`: String?
    public var `viewport`: WebViewport?
    public var `projectPath`: String?
    public var `incognito`: Bool?
    public var `webSession`: WebSessionState?
    public var `writingKind`: WritingKind?
    public var `writingSection`: WritingSection?
    public var `terminalHarness`: TerminalHarness?
    public var `move`: PaneMove?
    public var `arrival`: PaneArrival?
    public var `sizedBy`: PaneSizedBy?
    public var `terminalMessages`: [TerminalMessageItem]?
    public init(`paneId`: Id, `workspaceId`: Id, `name`: String, `cwd`: String, `mode`: PaneMode, `state`: PaneState, `source`: StateSource, `confidence`: Double, `phrase`: String, `generation`: UInt32, `cols`: UInt32, `rows`: UInt32, `record`: Bool, `experimentCapture`: PaneExperimentCapture? = nil, `pid`: UInt32? = nil, `exitCode`: Int64? = nil, `streamId`: Id? = nil, `agent`: AgentSession? = nil, `url`: String? = nil, `title`: String? = nil, `viewport`: WebViewport? = nil, `projectPath`: String? = nil, `incognito`: Bool? = nil, `webSession`: WebSessionState? = nil, `writingKind`: WritingKind? = nil, `writingSection`: WritingSection? = nil, `terminalHarness`: TerminalHarness? = nil, `move`: PaneMove? = nil, `arrival`: PaneArrival? = nil, `sizedBy`: PaneSizedBy? = nil, `terminalMessages`: [TerminalMessageItem]? = nil) {
        self.`paneId` = `paneId`
        self.`workspaceId` = `workspaceId`
        self.`name` = `name`
        self.`cwd` = `cwd`
        self.`mode` = `mode`
        self.`state` = `state`
        self.`source` = `source`
        self.`confidence` = `confidence`
        self.`phrase` = `phrase`
        self.`generation` = `generation`
        self.`cols` = `cols`
        self.`rows` = `rows`
        self.`record` = `record`
        self.`experimentCapture` = `experimentCapture`
        self.`pid` = `pid`
        self.`exitCode` = `exitCode`
        self.`streamId` = `streamId`
        self.`agent` = `agent`
        self.`url` = `url`
        self.`title` = `title`
        self.`viewport` = `viewport`
        self.`projectPath` = `projectPath`
        self.`incognito` = `incognito`
        self.`webSession` = `webSession`
        self.`writingKind` = `writingKind`
        self.`writingSection` = `writingSection`
        self.`terminalHarness` = `terminalHarness`
        self.`move` = `move`
        self.`arrival` = `arrival`
        self.`sizedBy` = `sizedBy`
        self.`terminalMessages` = `terminalMessages`
    }
}

public struct Device: Codable, Sendable {
    public var `deviceId`: Id
    public var `name`: String
    public var `fingerprint`: String
    public var `revoked`: Bool
    public var `kind`: DeviceKind?
    public var `addedAt`: String?
    public var `node`: String?
    public init(`deviceId`: Id, `name`: String, `fingerprint`: String, `revoked`: Bool, `kind`: DeviceKind? = nil, `addedAt`: String? = nil, `node`: String? = nil) {
        self.`deviceId` = `deviceId`
        self.`name` = `name`
        self.`fingerprint` = `fingerprint`
        self.`revoked` = `revoked`
        self.`kind` = `kind`
        self.`addedAt` = `addedAt`
        self.`node` = `node`
    }
}

public struct StreamInfo: Codable, Sendable {
    public var `streamId`: Id
    public var `paneId`: Id
    public var `generation`: UInt32
    public var `firstRetainedOffset`: Decimal
    public var `nextOffset`: Decimal
    public var `binaryPaneRef`: UInt32
    public init(`streamId`: Id, `paneId`: Id, `generation`: UInt32, `firstRetainedOffset`: Decimal, `nextOffset`: Decimal, `binaryPaneRef`: UInt32) {
        self.`streamId` = `streamId`
        self.`paneId` = `paneId`
        self.`generation` = `generation`
        self.`firstRetainedOffset` = `firstRetainedOffset`
        self.`nextOffset` = `nextOffset`
        self.`binaryPaneRef` = `binaryPaneRef`
    }
}

public struct PtydStatus: Codable, Sendable {
    public var `connected`: Bool
    public var `version`: UInt32
    public var `generation`: UInt32
    public init(`connected`: Bool, `version`: UInt32, `generation`: UInt32) {
        self.`connected` = `connected`
        self.`version` = `version`
        self.`generation` = `generation`
    }
}

public struct DbStatus: Codable, Sendable {
    public var `id`: Id
    public var `schemaVersion`: UInt32
    public init(`id`: Id, `schemaVersion`: UInt32) {
        self.`id` = `id`
        self.`schemaVersion` = `schemaVersion`
    }
}

public struct StreamCursor: Codable, Sendable {
    public var `streamId`: Id
    public var `offset`: Decimal
    public init(`streamId`: Id, `offset`: Decimal) {
        self.`streamId` = `streamId`
        self.`offset` = `offset`
    }
}

public enum ReplayFrom: Codable, Sendable {
    case v0(TailSelector)
    case v1(StreamCursor)
    public init(from decoder: any Decoder) throws {
        let container = try decoder.singleValueContainer()
        if let value = try? container.decode(TailSelector.self) { self = .v0(value); return }
        if let value = try? container.decode(StreamCursor.self) { self = .v1(value); return }
        throw DecodingError.dataCorruptedError(in: container, debugDescription: "No matching ReplayFrom variant")
    }
    public func encode(to encoder: any Encoder) throws {
        var container = encoder.singleValueContainer()
        switch self {
        case .v0(let value): try container.encode(value)
        case .v1(let value): try container.encode(value)
        }
    }
}

public struct Welcome: Codable, Sendable {
    public var `engineVersion`: String
    public var `protocolVersion`: UInt32
    public var `connectionId`: Id
    public var `role`: Role
    public var `capabilities`: [String]
    public var `dbId`: Id
    public var `engineProof`: ByteString?
    public var `machine`: EngineMachine?
    public init(`engineVersion`: String, `protocolVersion`: UInt32, `connectionId`: Id, `role`: Role, `capabilities`: [String], `dbId`: Id, `engineProof`: ByteString? = nil, `machine`: EngineMachine? = nil) {
        self.`engineVersion` = `engineVersion`
        self.`protocolVersion` = `protocolVersion`
        self.`connectionId` = `connectionId`
        self.`role` = `role`
        self.`capabilities` = `capabilities`
        self.`dbId` = `dbId`
        self.`engineProof` = `engineProof`
        self.`machine` = `machine`
    }
}

public enum MachineSystem: RawRepresentable, Codable, Hashable, Sendable, CaseIterable {
    case `macos`
    case `linux`
    case `windows`
    /// A value a later engine sends: shown as it comes, never an error.
    case unknown(String)
    public static let allCases: [MachineSystem] = [.`macos`, .`linux`, .`windows`]
    /// Never fails: a value this build does not know is `unknown`.
    public init?(rawValue: String) {
        switch rawValue {
        case "macos": self = .`macos`
        case "linux": self = .`linux`
        case "windows": self = .`windows`
        default: self = .unknown(rawValue)
        }
    }
    public var rawValue: String {
        switch self {
        case .`macos`: "macos"
        case .`linux`: "linux"
        case .`windows`: "windows"
        case .unknown(let value): value
        }
    }
    public init(from decoder: any Decoder) throws {
        let text = try decoder.singleValueContainer().decode(String.self)
        self = MachineSystem(rawValue: text) ?? .unknown(text)
    }
    public func encode(to encoder: any Encoder) throws {
        var container = encoder.singleValueContainer()
        try container.encode(rawValue)
    }
}

public struct EngineMachine: Codable, Sendable {
    public var `name`: String
    public var `system`: MachineSystem
    public var `architecture`: String?
    public var `user`: String?
    public init(`name`: String, `system`: MachineSystem, `architecture`: String? = nil, `user`: String? = nil) {
        self.`name` = `name`
        self.`system` = `system`
        self.`architecture` = `architecture`
        self.`user` = `user`
    }
}

public struct Empty: Codable, Sendable {

    public init() {

    }
}

public struct HelloParams: Codable, Sendable {
    public var `client`: String
    public var `clientVersion`: String
    public var `protocolVersion`: UInt32
    public var `deviceToken`: String?
    public var `proof`: ByteString?
    public var `clientNonce`: ByteString?
    public var `binding`: String?
    public var `capabilities`: [ClientCapability]?
    public init(`client`: String, `clientVersion`: String, `protocolVersion`: UInt32, `deviceToken`: String? = nil, `proof`: ByteString? = nil, `clientNonce`: ByteString? = nil, `binding`: String? = nil, `capabilities`: [ClientCapability]? = nil) {
        self.`client` = `client`
        self.`clientVersion` = `clientVersion`
        self.`protocolVersion` = `protocolVersion`
        self.`deviceToken` = `deviceToken`
        self.`proof` = `proof`
        self.`clientNonce` = `clientNonce`
        self.`binding` = `binding`
        self.`capabilities` = `capabilities`
    }
}

public struct StateSnapshotParams: Codable, Sendable {

    public init() {

    }
}

public struct StateSnapshotResult: Codable, Sendable {
    public var `snapshotId`: Id
    public var `cursor`: Decimal
    public var `parts`: UInt32
    public var `focus`: ClientFocus?
    public init(`snapshotId`: Id, `cursor`: Decimal, `parts`: UInt32, `focus`: ClientFocus? = nil) {
        self.`snapshotId` = `snapshotId`
        self.`cursor` = `cursor`
        self.`parts` = `parts`
        self.`focus` = `focus`
    }
}

public struct EventsSubscribeParams: Codable, Sendable {
    public var `since`: Decimal
    public init(`since`: Decimal) {
        self.`since` = `since`
    }
}

public struct EventsSubscribeResult: Codable, Sendable {
    public var `subscriptionId`: Id
    public var `through`: Decimal
    public init(`subscriptionId`: Id, `through`: Decimal) {
        self.`subscriptionId` = `subscriptionId`
        self.`through` = `through`
    }
}

public struct WorkspaceListParams: Codable, Sendable {

    public init() {

    }
}

public struct WorkspaceListResult: Codable, Sendable {
    public var `items`: [Workspace]
    public init(`items`: [Workspace]) {
        self.`items` = `items`
    }
}

public struct WorkspaceCreateParams: Codable, Sendable {
    public var `name`: String
    public var `path`: String
    public var `idempotencyKey`: Id
    public init(`name`: String, `path`: String, `idempotencyKey`: Id) {
        self.`name` = `name`
        self.`path` = `path`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct WorkspaceCreateResult: Codable, Sendable {
    public var `workspace`: Workspace
    public init(`workspace`: Workspace) {
        self.`workspace` = `workspace`
    }
}

public struct WorkspaceRenameParams: Codable, Sendable {
    public var `workspaceId`: Id
    public var `name`: String
    public var `idempotencyKey`: Id
    public init(`workspaceId`: Id, `name`: String, `idempotencyKey`: Id) {
        self.`workspaceId` = `workspaceId`
        self.`name` = `name`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct WorkspaceRenameResult: Codable, Sendable {
    public var `workspace`: Workspace
    public init(`workspace`: Workspace) {
        self.`workspace` = `workspace`
    }
}

public struct WorkspaceLayoutSetParams: Codable, Sendable {
    public var `workspaceId`: Id
    public var `layout`: WorkspacePaneLayoutEnvelope
    public var `idempotencyKey`: Id
    public init(`workspaceId`: Id, `layout`: WorkspacePaneLayoutEnvelope, `idempotencyKey`: Id) {
        self.`workspaceId` = `workspaceId`
        self.`layout` = `layout`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct WorkspaceLayoutSetResult: Codable, Sendable {
    public var `workspace`: Workspace
    public init(`workspace`: Workspace) {
        self.`workspace` = `workspace`
    }
}

public struct WorkspaceCloseParams: Codable, Sendable {
    public var `workspaceId`: Id
    public var `idempotencyKey`: Id
    public init(`workspaceId`: Id, `idempotencyKey`: Id) {
        self.`workspaceId` = `workspaceId`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct WorkspaceCloseResult: Codable, Sendable {
    public var `workspaceId`: Id
    public init(`workspaceId`: Id) {
        self.`workspaceId` = `workspaceId`
    }
}

public struct WorkspaceFocusParams: Codable, Sendable {
    public var `workspaceId`: Id
    public var `idempotencyKey`: Id
    public init(`workspaceId`: Id, `idempotencyKey`: Id) {
        self.`workspaceId` = `workspaceId`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct WorkspaceFocusResult: Codable, Sendable {
    public var `workspaceId`: Id
    public init(`workspaceId`: Id) {
        self.`workspaceId` = `workspaceId`
    }
}

public struct PaneCreateParams: Codable, Sendable {
    public var `workspaceId`: Id
    public var `mode`: PaneMode
    public var `cwd`: String?
    public var `name`: String?
    public var `cols`: UInt32?
    public var `rows`: UInt32?
    public var `idempotencyKey`: Id
    public var `harness`: Id?
    public var `model`: String?
    public var `effort`: String?
    public var `permissionMode`: Id?
    public var `acknowledgedPackage`: String?
    public var `url`: String?
    public var `incognito`: Bool?
    public var `path`: String?
    public var `writingKind`: WritingKind?
    public var `writingSection`: WritingSection?
    public init(`workspaceId`: Id, `mode`: PaneMode, `cwd`: String? = nil, `name`: String? = nil, `cols`: UInt32? = nil, `rows`: UInt32? = nil, `idempotencyKey`: Id, `harness`: Id? = nil, `model`: String? = nil, `effort`: String? = nil, `permissionMode`: Id? = nil, `acknowledgedPackage`: String? = nil, `url`: String? = nil, `incognito`: Bool? = nil, `path`: String? = nil, `writingKind`: WritingKind? = nil, `writingSection`: WritingSection? = nil) {
        self.`workspaceId` = `workspaceId`
        self.`mode` = `mode`
        self.`cwd` = `cwd`
        self.`name` = `name`
        self.`cols` = `cols`
        self.`rows` = `rows`
        self.`idempotencyKey` = `idempotencyKey`
        self.`harness` = `harness`
        self.`model` = `model`
        self.`effort` = `effort`
        self.`permissionMode` = `permissionMode`
        self.`acknowledgedPackage` = `acknowledgedPackage`
        self.`url` = `url`
        self.`incognito` = `incognito`
        self.`path` = `path`
        self.`writingKind` = `writingKind`
        self.`writingSection` = `writingSection`
    }
}

public struct PaneCreateResult: Codable, Sendable {
    public var `paneId`: Id
    public init(`paneId`: Id) {
        self.`paneId` = `paneId`
    }
}

public struct PaneCloseParams: Codable, Sendable {
    public var `paneId`: Id
    public var `idempotencyKey`: Id
    public init(`paneId`: Id, `idempotencyKey`: Id) {
        self.`paneId` = `paneId`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct PaneCloseResult: Codable, Sendable {
    public var `paneId`: Id
    public init(`paneId`: Id) {
        self.`paneId` = `paneId`
    }
}

public struct PaneFocusParams: Codable, Sendable {
    public var `paneId`: Id
    public var `idempotencyKey`: Id
    public init(`paneId`: Id, `idempotencyKey`: Id) {
        self.`paneId` = `paneId`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct PaneFocusResult: Codable, Sendable {
    public var `paneId`: Id
    public init(`paneId`: Id) {
        self.`paneId` = `paneId`
    }
}

public struct PaneRenameParams: Codable, Sendable {
    public var `paneId`: Id
    public var `name`: String
    public var `idempotencyKey`: Id
    public init(`paneId`: Id, `name`: String, `idempotencyKey`: Id) {
        self.`paneId` = `paneId`
        self.`name` = `name`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct PaneRenameResult: Codable, Sendable {
    public var `pane`: Pane
    public init(`pane`: Pane) {
        self.`pane` = `pane`
    }
}

public struct PaneResizeParams: Codable, Sendable {
    public var `paneId`: Id
    public var `cols`: UInt32
    public var `rows`: UInt32
    public var `idempotencyKey`: Id
    public init(`paneId`: Id, `cols`: UInt32, `rows`: UInt32, `idempotencyKey`: Id) {
        self.`paneId` = `paneId`
        self.`cols` = `cols`
        self.`rows` = `rows`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct PaneResizeResult: Codable, Sendable {
    public var `cols`: UInt32
    public var `rows`: UInt32
    public init(`cols`: UInt32, `rows`: UInt32) {
        self.`cols` = `cols`
        self.`rows` = `rows`
    }
}

public struct PaneInputParams: Codable, Sendable {
    public var `paneId`: Id
    public var `bytes`: ByteString
    public var `idempotencyKey`: Id
    public init(`paneId`: Id, `bytes`: ByteString, `idempotencyKey`: Id) {
        self.`paneId` = `paneId`
        self.`bytes` = `bytes`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct PaneInputResult: Codable, Sendable {
    public var `acceptedBytes`: UInt32
    public init(`acceptedBytes`: UInt32) {
        self.`acceptedBytes` = `acceptedBytes`
    }
}

public struct PaneStreamSubscribeParams: Codable, Sendable {
    public var `paneId`: Id
    public var `from`: ReplayFrom
    public init(`paneId`: Id, `from`: ReplayFrom) {
        self.`paneId` = `paneId`
        self.`from` = `from`
    }
}

public struct PaneStreamUnsubscribeParams: Codable, Sendable {
    public var `paneId`: Id
    public init(`paneId`: Id) {
        self.`paneId` = `paneId`
    }
}

public struct PaneRecordSetParams: Codable, Sendable {
    public var `paneId`: Id
    public var `on`: Bool
    public var `idempotencyKey`: Id
    public init(`paneId`: Id, `on`: Bool, `idempotencyKey`: Id) {
        self.`paneId` = `paneId`
        self.`on` = `on`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct PaneRecordSetResult: Codable, Sendable {
    public var `on`: Bool
    public init(`on`: Bool) {
        self.`on` = `on`
    }
}

public struct PaneExperimentCapture: Codable, Sendable {
    public var `on`: Bool
    public var `failure`: String?
    public init(`on`: Bool, `failure`: String? = nil) {
        self.`on` = `on`
        self.`failure` = `failure`
    }
}

public struct PaneExperimentSetParams: Codable, Sendable {
    public var `paneId`: Id
    public var `on`: Bool
    public var `idempotencyKey`: Id
    public init(`paneId`: Id, `on`: Bool, `idempotencyKey`: Id) {
        self.`paneId` = `paneId`
        self.`on` = `on`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct PaneExperimentSetResult: Codable, Sendable {
    public var `capture`: PaneExperimentCapture
    public init(`capture`: PaneExperimentCapture) {
        self.`capture` = `capture`
    }
}

public struct PaneExperimentDeleteParams: Codable, Sendable {
    public var `paneId`: Id
    public var `idempotencyKey`: Id
    public init(`paneId`: Id, `idempotencyKey`: Id) {
        self.`paneId` = `paneId`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct PaneExperimentDeleteResult: Codable, Sendable {
    public var `files`: UInt32
    public var `bytes`: Decimal
    public var `nothingRemained`: Bool
    public var `exportsPath`: String?
    public init(`files`: UInt32, `bytes`: Decimal, `nothingRemained`: Bool, `exportsPath`: String? = nil) {
        self.`files` = `files`
        self.`bytes` = `bytes`
        self.`nothingRemained` = `nothingRemained`
        self.`exportsPath` = `exportsPath`
    }
}

public struct PaneExperimentExportParams: Codable, Sendable {
    public var `paneIds`: [Id]
    public var `fromMs`: Decimal
    public var `toMs`: Decimal
    public var `idempotencyKey`: Id
    public init(`paneIds`: [Id], `fromMs`: Decimal, `toMs`: Decimal, `idempotencyKey`: Id) {
        self.`paneIds` = `paneIds`
        self.`fromMs` = `fromMs`
        self.`toMs` = `toMs`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct PaneExperimentSkippedSource: Codable, Sendable {
    public var `paneId`: Id
    public var `schemaVersion`: UInt32
    public var `segments`: UInt32
    public init(`paneId`: Id, `schemaVersion`: UInt32, `segments`: UInt32) {
        self.`paneId` = `paneId`
        self.`schemaVersion` = `schemaVersion`
        self.`segments` = `segments`
    }
}

public struct PaneExperimentExportResult: Codable, Sendable {
    public var `path`: String
    public var `rows`: UInt32
    public var `bytes`: Decimal
    public var `sha256`: String
    public var `actualFromMs`: Decimal?
    public var `actualToMs`: Decimal?
    public var `staleTemporaryFilesRemoved`: UInt32?
    public var `staleTemporaryBytesRemoved`: Decimal?
    public var `skippedSources`: [PaneExperimentSkippedSource]?
    public var `skippedSourceNotice`: String?
    public init(`path`: String, `rows`: UInt32, `bytes`: Decimal, `sha256`: String, `actualFromMs`: Decimal? = nil, `actualToMs`: Decimal? = nil, `staleTemporaryFilesRemoved`: UInt32? = nil, `staleTemporaryBytesRemoved`: Decimal? = nil, `skippedSources`: [PaneExperimentSkippedSource]? = nil, `skippedSourceNotice`: String? = nil) {
        self.`path` = `path`
        self.`rows` = `rows`
        self.`bytes` = `bytes`
        self.`sha256` = `sha256`
        self.`actualFromMs` = `actualFromMs`
        self.`actualToMs` = `actualToMs`
        self.`staleTemporaryFilesRemoved` = `staleTemporaryFilesRemoved`
        self.`staleTemporaryBytesRemoved` = `staleTemporaryBytesRemoved`
        self.`skippedSources` = `skippedSources`
        self.`skippedSourceNotice` = `skippedSourceNotice`
    }
}

public struct DevicePairStartParams: Codable, Sendable {
    public var `idempotencyKey`: Id
    public var `confirmTailnet`: Bool?
    public var `confirmTailnetPin`: String?
    public init(`idempotencyKey`: Id, `confirmTailnet`: Bool? = nil, `confirmTailnetPin`: String? = nil) {
        self.`idempotencyKey` = `idempotencyKey`
        self.`confirmTailnet` = `confirmTailnet`
        self.`confirmTailnetPin` = `confirmTailnetPin`
    }
}

public struct DevicePairStartResult: Codable, Sendable {
    public var `code`: String
    public var `expiresAt`: String
    public var `uri`: String
    public var `qr`: String?
    public var `reachability`: EngineReachability?
    public var `tailnetChanged`: Bool?
    public var `tailnetName`: String?
    public var `tailnetPin`: String?
    public init(`code`: String, `expiresAt`: String, `uri`: String, `qr`: String? = nil, `reachability`: EngineReachability? = nil, `tailnetChanged`: Bool? = nil, `tailnetName`: String? = nil, `tailnetPin`: String? = nil) {
        self.`code` = `code`
        self.`expiresAt` = `expiresAt`
        self.`uri` = `uri`
        self.`qr` = `qr`
        self.`reachability` = `reachability`
        self.`tailnetChanged` = `tailnetChanged`
        self.`tailnetName` = `tailnetName`
        self.`tailnetPin` = `tailnetPin`
    }
}

public struct DevicePairDecideParams: Codable, Sendable {
    public var `requestId`: Id
    public var `approve`: Bool
    public var `approvalCode`: String?
    public var `idempotencyKey`: Id
    public init(`requestId`: Id, `approve`: Bool, `approvalCode`: String? = nil, `idempotencyKey`: Id) {
        self.`requestId` = `requestId`
        self.`approve` = `approve`
        self.`approvalCode` = `approvalCode`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct DevicePairDecideResult: Codable, Sendable {
    public var `requestId`: Id
    public var `approved`: Bool
    public init(`requestId`: Id, `approved`: Bool) {
        self.`requestId` = `requestId`
        self.`approved` = `approved`
    }
}

public struct DeviceListParams: Codable, Sendable {

    public init() {

    }
}

public struct DeviceListResult: Codable, Sendable {
    public var `items`: [Device]
    public init(`items`: [Device]) {
        self.`items` = `items`
    }
}

public struct DeviceRevokeParams: Codable, Sendable {
    public var `deviceId`: Id
    public var `idempotencyKey`: Id
    public init(`deviceId`: Id, `idempotencyKey`: Id) {
        self.`deviceId` = `deviceId`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct DeviceRevokeResult: Codable, Sendable {
    public var `deviceId`: Id
    public init(`deviceId`: Id) {
        self.`deviceId` = `deviceId`
    }
}

public struct DeviceNoticeListParams: Codable, Sendable {

    public init() {

    }
}

public struct DeviceNoticeListResult: Codable, Sendable {
    public var `items`: [Device]
    public init(`items`: [Device]) {
        self.`items` = `items`
    }
}

public struct DeviceNoticeDismissParams: Codable, Sendable {
    public var `through`: String
    public var `idempotencyKey`: Id
    public init(`through`: String, `idempotencyKey`: Id) {
        self.`through` = `through`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct DeviceNoticeDismissResult: Codable, Sendable {
    public var `through`: String
    public init(`through`: String) {
        self.`through` = `through`
    }
}

public struct DevicePanesListParams: Codable, Sendable {
    public var `deviceId`: Id
    public init(`deviceId`: Id) {
        self.`deviceId` = `deviceId`
    }
}

public struct DevicePanesListResult: Codable, Sendable {
    public var `items`: [Pane]
    public init(`items`: [Pane]) {
        self.`items` = `items`
    }
}

public enum PushPlatform: String, Codable, Sendable, CaseIterable {
    case `apns` = "apns"
}

public enum PushEnvironment: String, Codable, Sendable, CaseIterable {
    case `sandbox` = "sandbox"
    case `production` = "production"
}

public struct PushRegisterParams: Codable, Sendable {
    public var `platform`: PushPlatform
    public var `token`: String
    public var `environment`: PushEnvironment
    public var `idempotencyKey`: Id
    public init(`platform`: PushPlatform, `token`: String, `environment`: PushEnvironment, `idempotencyKey`: Id) {
        self.`platform` = `platform`
        self.`token` = `token`
        self.`environment` = `environment`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct PushRegisterResult: Codable, Sendable {
    public var `deviceId`: Id
    public init(`deviceId`: Id) {
        self.`deviceId` = `deviceId`
    }
}

public struct PushUnregisterParams: Codable, Sendable {
    public var `idempotencyKey`: Id
    public init(`idempotencyKey`: Id) {
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct PushUnregisterResult: Codable, Sendable {
    public var `deviceId`: Id
    public init(`deviceId`: Id) {
        self.`deviceId` = `deviceId`
    }
}

public struct PairBeginParams: Codable, Sendable {
    public var `code`: String?
    public var `codeId`: ByteString?
    public var `deviceName`: String
    public var `devicePublicKey`: ByteString
    public var `idempotencyKey`: Id
    public var `deviceKind`: String?
    public init(`code`: String? = nil, `codeId`: ByteString? = nil, `deviceName`: String, `devicePublicKey`: ByteString, `idempotencyKey`: Id, `deviceKind`: String? = nil) {
        self.`code` = `code`
        self.`codeId` = `codeId`
        self.`deviceName` = `deviceName`
        self.`devicePublicKey` = `devicePublicKey`
        self.`idempotencyKey` = `idempotencyKey`
        self.`deviceKind` = `deviceKind`
    }
}

public enum DeviceKind: RawRepresentable, Codable, Hashable, Sendable, CaseIterable {
    case `phone`
    case `tablet`
    case `computer`
    /// A value a later engine sends: shown as it comes, never an error.
    case unknown(String)
    public static let allCases: [DeviceKind] = [.`phone`, .`tablet`, .`computer`]
    /// Never fails: a value this build does not know is `unknown`.
    public init?(rawValue: String) {
        switch rawValue {
        case "phone": self = .`phone`
        case "tablet": self = .`tablet`
        case "computer": self = .`computer`
        default: self = .unknown(rawValue)
        }
    }
    public var rawValue: String {
        switch self {
        case .`phone`: "phone"
        case .`tablet`: "tablet"
        case .`computer`: "computer"
        case .unknown(let value): value
        }
    }
    public init(from decoder: any Decoder) throws {
        let text = try decoder.singleValueContainer().decode(String.self)
        self = DeviceKind(rawValue: text) ?? .unknown(text)
    }
    public func encode(to encoder: any Encoder) throws {
        var container = encoder.singleValueContainer()
        try container.encode(rawValue)
    }
}

public struct PairBeginResult: Codable, Sendable {
    public var `requestId`: Id
    public var `challenge`: ByteString
    public var `engineProof`: ByteString?
    public init(`requestId`: Id, `challenge`: ByteString, `engineProof`: ByteString? = nil) {
        self.`requestId` = `requestId`
        self.`challenge` = `challenge`
        self.`engineProof` = `engineProof`
    }
}

public struct PairProveParams: Codable, Sendable {
    public var `requestId`: Id
    public var `proof`: ByteString
    public var `idempotencyKey`: Id
    public init(`requestId`: Id, `proof`: ByteString, `idempotencyKey`: Id) {
        self.`requestId` = `requestId`
        self.`proof` = `proof`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct PairProveResult: Codable, Sendable {
    public var `status`: String
    public var `approvalCode`: String?
    public init(`status`: String, `approvalCode`: String? = nil) {
        self.`status` = `status`
        self.`approvalCode` = `approvalCode`
    }
}

public enum EngineReachabilityReason: RawRepresentable, Codable, Hashable, Sendable, CaseIterable {
    case `tailnet_address_not_found`
    case `tailnet_lookup_failed`
    case `tailnet_listen_failed`
    case `tailnet_port_in_use`
    case `loopback_only`
    /// A value a later engine sends: shown as it comes, never an error.
    case unknown(String)
    public static let allCases: [EngineReachabilityReason] = [.`tailnet_address_not_found`, .`tailnet_lookup_failed`, .`tailnet_listen_failed`, .`tailnet_port_in_use`, .`loopback_only`]
    /// Never fails: a value this build does not know is `unknown`.
    public init?(rawValue: String) {
        switch rawValue {
        case "tailnet_address_not_found": self = .`tailnet_address_not_found`
        case "tailnet_lookup_failed": self = .`tailnet_lookup_failed`
        case "tailnet_listen_failed": self = .`tailnet_listen_failed`
        case "tailnet_port_in_use": self = .`tailnet_port_in_use`
        case "loopback_only": self = .`loopback_only`
        default: self = .unknown(rawValue)
        }
    }
    public var rawValue: String {
        switch self {
        case .`tailnet_address_not_found`: "tailnet_address_not_found"
        case .`tailnet_lookup_failed`: "tailnet_lookup_failed"
        case .`tailnet_listen_failed`: "tailnet_listen_failed"
        case .`tailnet_port_in_use`: "tailnet_port_in_use"
        case .`loopback_only`: "loopback_only"
        case .unknown(let value): value
        }
    }
    public init(from decoder: any Decoder) throws {
        let text = try decoder.singleValueContainer().decode(String.self)
        self = EngineReachabilityReason(rawValue: text) ?? .unknown(text)
    }
    public func encode(to encoder: any Encoder) throws {
        var container = encoder.singleValueContainer()
        try container.encode(rawValue)
    }
}

public struct EngineReachability: Codable, Sendable {
    public var `remote`: Bool
    public var `reason`: EngineReachabilityReason?
    public init(`remote`: Bool, `reason`: EngineReachabilityReason? = nil) {
        self.`remote` = `remote`
        self.`reason` = `reason`
    }
}

public struct EngineStatusParams: Codable, Sendable {

    public init() {

    }
}

public struct EngineStatusResult: Codable, Sendable {
    public var `version`: String
    public var `generation`: UInt32
    public var `ptyd`: PtydStatus
    public var `db`: DbStatus
    public var `reachability`: EngineReachability?
    public var `keepsRunningAfterLogout`: Bool?
    public init(`version`: String, `generation`: UInt32, `ptyd`: PtydStatus, `db`: DbStatus, `reachability`: EngineReachability? = nil, `keepsRunningAfterLogout`: Bool? = nil) {
        self.`version` = `version`
        self.`generation` = `generation`
        self.`ptyd` = `ptyd`
        self.`db` = `db`
        self.`reachability` = `reachability`
        self.`keepsRunningAfterLogout` = `keepsRunningAfterLogout`
    }
}

public enum ReadinessSystem: RawRepresentable, Codable, Hashable, Sendable, CaseIterable {
    case `macos`
    case `debian`
    case `fedora`
    case `windows`
    case `other`
    /// A value a later engine sends: shown as it comes, never an error.
    case unknown(String)
    public static let allCases: [ReadinessSystem] = [.`macos`, .`debian`, .`fedora`, .`windows`, .`other`]
    /// Never fails: a value this build does not know is `unknown`.
    public init?(rawValue: String) {
        switch rawValue {
        case "macos": self = .`macos`
        case "debian": self = .`debian`
        case "fedora": self = .`fedora`
        case "windows": self = .`windows`
        case "other": self = .`other`
        default: self = .unknown(rawValue)
        }
    }
    public var rawValue: String {
        switch self {
        case .`macos`: "macos"
        case .`debian`: "debian"
        case .`fedora`: "fedora"
        case .`windows`: "windows"
        case .`other`: "other"
        case .unknown(let value): value
        }
    }
    public init(from decoder: any Decoder) throws {
        let text = try decoder.singleValueContainer().decode(String.self)
        self = ReadinessSystem(rawValue: text) ?? .unknown(text)
    }
    public func encode(to encoder: any Encoder) throws {
        var container = encoder.singleValueContainer()
        try container.encode(rawValue)
    }
}

public enum ReadinessKind: String, Codable, Sendable, CaseIterable {
    case `tool` = "tool"
    case `harness` = "harness"
}

public struct ReadinessItem: Codable, Sendable {
    public var `id`: String
    public var `name`: String
    public var `kind`: ReadinessKind
    public var `required`: Bool
    public var `found`: Bool
    public var `hint`: String?
    public var `note`: String?
    public init(`id`: String, `name`: String, `kind`: ReadinessKind, `required`: Bool, `found`: Bool, `hint`: String? = nil, `note`: String? = nil) {
        self.`id` = `id`
        self.`name` = `name`
        self.`kind` = `kind`
        self.`required` = `required`
        self.`found` = `found`
        self.`hint` = `hint`
        self.`note` = `note`
    }
}

public struct EngineReadinessParams: Codable, Sendable {

    public init() {

    }
}

public struct EngineReadinessResult: Codable, Sendable {
    public var `system`: ReadinessSystem
    public var `items`: [ReadinessItem]
    public init(`system`: ReadinessSystem, `items`: [ReadinessItem]) {
        self.`system` = `system`
        self.`items` = `items`
    }
}

public struct SettingsGetParams: Codable, Sendable {
    public var `key`: String
    public init(`key`: String) {
        self.`key` = `key`
    }
}

public struct SettingsGetResult: Codable, Sendable {
    public var `key`: String
    public var `value`: JsonValue
    public init(`key`: String, `value`: JsonValue) {
        self.`key` = `key`
        self.`value` = `value`
    }
}

public struct SettingsSetParams: Codable, Sendable {
    public var `key`: String
    public var `value`: JsonValue
    public var `idempotencyKey`: Id
    public init(`key`: String, `value`: JsonValue, `idempotencyKey`: Id) {
        self.`key` = `key`
        self.`value` = `value`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct SettingsSetResult: Codable, Sendable {
    public var `key`: String
    public var `value`: JsonValue
    public init(`key`: String, `value`: JsonValue) {
        self.`key` = `key`
        self.`value` = `value`
    }
}

public struct PowerStatusParams: Codable, Sendable {

    public init() {

    }
}

public enum PowerState: RawRepresentable, Codable, Hashable, Sendable, CaseIterable {
    case `off`
    case `held`
    case `paused`
    case `unsupported`
    case `failed`
    case `needs_approval`
    /// A value a later engine sends: shown as it comes, never an error.
    case unknown(String)
    public static let allCases: [PowerState] = [.`off`, .`held`, .`paused`, .`unsupported`, .`failed`, .`needs_approval`]
    /// Never fails: a value this build does not know is `unknown`.
    public init?(rawValue: String) {
        switch rawValue {
        case "off": self = .`off`
        case "held": self = .`held`
        case "paused": self = .`paused`
        case "unsupported": self = .`unsupported`
        case "failed": self = .`failed`
        case "needs_approval": self = .`needs_approval`
        default: self = .unknown(rawValue)
        }
    }
    public var rawValue: String {
        switch self {
        case .`off`: "off"
        case .`held`: "held"
        case .`paused`: "paused"
        case .`unsupported`: "unsupported"
        case .`failed`: "failed"
        case .`needs_approval`: "needs_approval"
        case .unknown(let value): value
        }
    }
    public init(from decoder: any Decoder) throws {
        let text = try decoder.singleValueContainer().decode(String.self)
        self = PowerState(rawValue: text) ?? .unknown(text)
    }
    public func encode(to encoder: any Encoder) throws {
        var container = encoder.singleValueContainer()
        try container.encode(rawValue)
    }
}

public enum PowerPauseReason: RawRepresentable, Codable, Hashable, Sendable, CaseIterable {
    case `battery_floor`
    case `battery_only`
    case `no_agent_working`
    /// A value a later engine sends: shown as it comes, never an error.
    case unknown(String)
    public static let allCases: [PowerPauseReason] = [.`battery_floor`, .`battery_only`, .`no_agent_working`]
    /// Never fails: a value this build does not know is `unknown`.
    public init?(rawValue: String) {
        switch rawValue {
        case "battery_floor": self = .`battery_floor`
        case "battery_only": self = .`battery_only`
        case "no_agent_working": self = .`no_agent_working`
        default: self = .unknown(rawValue)
        }
    }
    public var rawValue: String {
        switch self {
        case .`battery_floor`: "battery_floor"
        case .`battery_only`: "battery_only"
        case .`no_agent_working`: "no_agent_working"
        case .unknown(let value): value
        }
    }
    public init(from decoder: any Decoder) throws {
        let text = try decoder.singleValueContainer().decode(String.self)
        self = PowerPauseReason(rawValue: text) ?? .unknown(text)
    }
    public func encode(to encoder: any Encoder) throws {
        var container = encoder.singleValueContainer()
        try container.encode(rawValue)
    }
}

public struct PowerStatus: Codable, Sendable {
    public var `keepAwake`: Bool
    public var `state`: PowerState
    public var `pausedReason`: PowerPauseReason?
    public var `releaseAt`: String?
    public var `lidCovered`: Bool
    public var `batteryPercent`: UInt32?
    public init(`keepAwake`: Bool, `state`: PowerState, `pausedReason`: PowerPauseReason? = nil, `releaseAt`: String? = nil, `lidCovered`: Bool, `batteryPercent`: UInt32? = nil) {
        self.`keepAwake` = `keepAwake`
        self.`state` = `state`
        self.`pausedReason` = `pausedReason`
        self.`releaseAt` = `releaseAt`
        self.`lidCovered` = `lidCovered`
        self.`batteryPercent` = `batteryPercent`
    }
}

public enum RenderedViewState: RawRepresentable, Codable, Hashable, Sendable, CaseIterable {
    case `unbound`
    case `pending`
    case `live`
    case `unreadable`
    /// A value a later engine sends: shown as it comes, never an error.
    case unknown(String)
    public static let allCases: [RenderedViewState] = [.`unbound`, .`pending`, .`live`, .`unreadable`]
    /// Never fails: a value this build does not know is `unknown`.
    public init?(rawValue: String) {
        switch rawValue {
        case "unbound": self = .`unbound`
        case "pending": self = .`pending`
        case "live": self = .`live`
        case "unreadable": self = .`unreadable`
        default: self = .unknown(rawValue)
        }
    }
    public var rawValue: String {
        switch self {
        case .`unbound`: "unbound"
        case .`pending`: "pending"
        case .`live`: "live"
        case .`unreadable`: "unreadable"
        case .unknown(let value): value
        }
    }
    public init(from decoder: any Decoder) throws {
        let text = try decoder.singleValueContainer().decode(String.self)
        self = RenderedViewState(rawValue: text) ?? .unknown(text)
    }
    public func encode(to encoder: any Encoder) throws {
        var container = encoder.singleValueContainer()
        try container.encode(rawValue)
    }
}

public enum RenderedItemKind: RawRepresentable, Codable, Hashable, Sendable, CaseIterable {
    case `user_message`
    case `assistant_text`
    case `tool_call`
    case `permission_request`
    case `turn_end`
    /// A value a later engine sends: shown as it comes, never an error.
    case unknown(String)
    public static let allCases: [RenderedItemKind] = [.`user_message`, .`assistant_text`, .`tool_call`, .`permission_request`, .`turn_end`]
    /// Never fails: a value this build does not know is `unknown`.
    public init?(rawValue: String) {
        switch rawValue {
        case "user_message": self = .`user_message`
        case "assistant_text": self = .`assistant_text`
        case "tool_call": self = .`tool_call`
        case "permission_request": self = .`permission_request`
        case "turn_end": self = .`turn_end`
        default: self = .unknown(rawValue)
        }
    }
    public var rawValue: String {
        switch self {
        case .`user_message`: "user_message"
        case .`assistant_text`: "assistant_text"
        case .`tool_call`: "tool_call"
        case .`permission_request`: "permission_request"
        case .`turn_end`: "turn_end"
        case .unknown(let value): value
        }
    }
    public init(from decoder: any Decoder) throws {
        let text = try decoder.singleValueContainer().decode(String.self)
        self = RenderedItemKind(rawValue: text) ?? .unknown(text)
    }
    public func encode(to encoder: any Encoder) throws {
        var container = encoder.singleValueContainer()
        try container.encode(rawValue)
    }
}

public struct RenderedItem: Codable, Sendable {
    public var `localId`: Id
    public var `seq`: Decimal
    public var `order`: Decimal
    public var `kind`: RenderedItemKind
    public var `at`: String?
    public var `text`: String?
    public var `truncated`: Bool?
    public var `tool`: ToolCall?
    public var `options`: [PermissionOption]?
    public var `stopReason`: TurnStopReason?
    public init(`localId`: Id, `seq`: Decimal, `order`: Decimal, `kind`: RenderedItemKind, `at`: String? = nil, `text`: String? = nil, `truncated`: Bool? = nil, `tool`: ToolCall? = nil, `options`: [PermissionOption]? = nil, `stopReason`: TurnStopReason? = nil) {
        self.`localId` = `localId`
        self.`seq` = `seq`
        self.`order` = `order`
        self.`kind` = `kind`
        self.`at` = `at`
        self.`text` = `text`
        self.`truncated` = `truncated`
        self.`tool` = `tool`
        self.`options` = `options`
        self.`stopReason` = `stopReason`
    }
}

public struct PaneViewReadParams: Codable, Sendable {
    public var `paneId`: Id
    public var `afterSeq`: Decimal?
    public var `epoch`: String?
    public var `limit`: UInt32?
    public init(`paneId`: Id, `afterSeq`: Decimal? = nil, `epoch`: String? = nil, `limit`: UInt32? = nil) {
        self.`paneId` = `paneId`
        self.`afterSeq` = `afterSeq`
        self.`epoch` = `epoch`
        self.`limit` = `limit`
    }
}

public struct PaneViewBindParams: Codable, Sendable {
    public var `harness`: String
    public var `sessionId`: String
    public var `transcriptPath`: String?
    public var `source`: String?
    public var `attemptId`: String?
    public init(`harness`: String, `sessionId`: String, `transcriptPath`: String? = nil, `source`: String? = nil, `attemptId`: String? = nil) {
        self.`harness` = `harness`
        self.`sessionId` = `sessionId`
        self.`transcriptPath` = `transcriptPath`
        self.`source` = `source`
        self.`attemptId` = `attemptId`
    }
}

public struct PaneViewBindResult: Codable, Sendable {
    public var `paneId`: Id
    public var `harness`: String
    public init(`paneId`: Id, `harness`: String) {
        self.`paneId` = `paneId`
        self.`harness` = `harness`
    }
}

public enum PaneViewAskEvent: String, Codable, Sendable, CaseIterable {
    case `asked` = "asked"
    case `settled` = "settled"
    case `working` = "working"
}

public struct PaneViewAskParams: Codable, Sendable {
    public var `harness`: String
    public var `event`: PaneViewAskEvent
    public var `tool`: String?
    public var `summary`: String?
    public var `truncated`: Bool?
    public var `turnEnded`: Bool?
    public var `promptSent`: Bool?
    public init(`harness`: String, `event`: PaneViewAskEvent, `tool`: String? = nil, `summary`: String? = nil, `truncated`: Bool? = nil, `turnEnded`: Bool? = nil, `promptSent`: Bool? = nil) {
        self.`harness` = `harness`
        self.`event` = `event`
        self.`tool` = `tool`
        self.`summary` = `summary`
        self.`truncated` = `truncated`
        self.`turnEnded` = `turnEnded`
        self.`promptSent` = `promptSent`
    }
}

public struct PaneViewAskResult: Codable, Sendable {
    public var `paneId`: Id
    public var `shown`: Bool
    public init(`paneId`: Id, `shown`: Bool) {
        self.`paneId` = `paneId`
        self.`shown` = `shown`
    }
}

public struct PaneViewAnswerParams: Codable, Sendable {
    public var `paneId`: Id
    public var `itemId`: Id
    public var `optionId`: String
    public var `idempotencyKey`: Id
    public init(`paneId`: Id, `itemId`: Id, `optionId`: String, `idempotencyKey`: Id) {
        self.`paneId` = `paneId`
        self.`itemId` = `itemId`
        self.`optionId` = `optionId`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct PaneViewSayParams: Codable, Sendable {
    public var `paneId`: Id
    public var `epoch`: String
    public var `afterSeq`: Decimal
    public var `text`: String
    public var `idempotencyKey`: Id
    public init(`paneId`: Id, `epoch`: String, `afterSeq`: Decimal, `text`: String, `idempotencyKey`: Id) {
        self.`paneId` = `paneId`
        self.`epoch` = `epoch`
        self.`afterSeq` = `afterSeq`
        self.`text` = `text`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct PaneViewSayResult: Codable, Sendable {
    public var `acceptedBytes`: UInt32
    public var `complete`: Bool
    public var `refused`: ErrorKind?
    public init(`acceptedBytes`: UInt32, `complete`: Bool, `refused`: ErrorKind? = nil) {
        self.`acceptedBytes` = `acceptedBytes`
        self.`complete` = `complete`
        self.`refused` = `refused`
    }
}

public struct PaneViewPage: Codable, Sendable {
    public var `paneId`: Id
    public var `harness`: String?
    public var `state`: RenderedViewState
    public var `items`: [RenderedItem]
    public var `epoch`: String
    public var `lastSeq`: Decimal
    public var `hasMore`: Bool
    public var `earlier`: Bool
    public var `reset`: Bool
    public var `ignoredRecords`: UInt32
    public var `reportsQuestions`: Bool?
    public var `started`: Bool?
    public var `idle`: Bool?
    public init(`paneId`: Id, `harness`: String? = nil, `state`: RenderedViewState, `items`: [RenderedItem], `epoch`: String, `lastSeq`: Decimal, `hasMore`: Bool, `earlier`: Bool, `reset`: Bool, `ignoredRecords`: UInt32, `reportsQuestions`: Bool? = nil, `started`: Bool? = nil, `idle`: Bool? = nil) {
        self.`paneId` = `paneId`
        self.`harness` = `harness`
        self.`state` = `state`
        self.`items` = `items`
        self.`epoch` = `epoch`
        self.`lastSeq` = `lastSeq`
        self.`hasMore` = `hasMore`
        self.`earlier` = `earlier`
        self.`reset` = `reset`
        self.`ignoredRecords` = `ignoredRecords`
        self.`reportsQuestions` = `reportsQuestions`
        self.`started` = `started`
        self.`idle` = `idle`
    }
}

public struct PaneViewChangedEvent: Codable, Sendable {
    public var `paneId`: Id
    public var `state`: RenderedViewState
    public var `lastSeq`: Decimal
    public init(`paneId`: Id, `state`: RenderedViewState, `lastSeq`: Decimal) {
        self.`paneId` = `paneId`
        self.`state` = `state`
        self.`lastSeq` = `lastSeq`
    }
}

public struct AuthChallengeEvent: Codable, Sendable {
    public var `nonce`: ByteString
    public var `engineId`: Id
    public init(`nonce`: ByteString, `engineId`: Id) {
        self.`nonce` = `nonce`
        self.`engineId` = `engineId`
    }
}

public struct StateSnapshotPartEvent: Codable, Sendable {
    public var `snapshotId`: Id
    public var `index`: UInt32
    public var `of`: UInt32
    public var `section`: SnapshotSection
    public var `data`: JsonValue
    public init(`snapshotId`: Id, `index`: UInt32, `of`: UInt32, `section`: SnapshotSection, `data`: JsonValue) {
        self.`snapshotId` = `snapshotId`
        self.`index` = `index`
        self.`of` = `of`
        self.`section` = `section`
        self.`data` = `data`
    }
}

public struct WorkspaceCreatedEvent: Codable, Sendable {
    public var `eventId`: Decimal
    public var `at`: String
    public var `actor`: Actor?
    public var `workspace`: Workspace
    public init(`eventId`: Decimal, `at`: String, `actor`: Actor? = nil, `workspace`: Workspace) {
        self.`eventId` = `eventId`
        self.`at` = `at`
        self.`actor` = `actor`
        self.`workspace` = `workspace`
    }
}

public struct WorkspaceRenamedEvent: Codable, Sendable {
    public var `eventId`: Decimal
    public var `at`: String
    public var `actor`: Actor?
    public var `workspace`: Workspace
    public init(`eventId`: Decimal, `at`: String, `actor`: Actor? = nil, `workspace`: Workspace) {
        self.`eventId` = `eventId`
        self.`at` = `at`
        self.`actor` = `actor`
        self.`workspace` = `workspace`
    }
}

public struct WorkspaceLayoutUpdatedEvent: Codable, Sendable {
    public var `workspace`: Workspace
    public var `eventId`: Decimal
    public var `at`: String
    public var `actor`: Actor?
    public init(`workspace`: Workspace, `eventId`: Decimal, `at`: String, `actor`: Actor? = nil) {
        self.`workspace` = `workspace`
        self.`eventId` = `eventId`
        self.`at` = `at`
        self.`actor` = `actor`
    }
}

public struct WorkspaceClosedEvent: Codable, Sendable {
    public var `eventId`: Decimal
    public var `at`: String
    public var `actor`: Actor?
    public var `workspaceId`: Id
    public init(`eventId`: Decimal, `at`: String, `actor`: Actor? = nil, `workspaceId`: Id) {
        self.`eventId` = `eventId`
        self.`at` = `at`
        self.`actor` = `actor`
        self.`workspaceId` = `workspaceId`
    }
}

public struct PaneCreatedEvent: Codable, Sendable {
    public var `eventId`: Decimal
    public var `at`: String
    public var `actor`: Actor?
    public var `pane`: Pane
    public var `file`: FileDocument?
    public var `writingDocument`: WritingDocument?
    public init(`eventId`: Decimal, `at`: String, `actor`: Actor? = nil, `pane`: Pane, `file`: FileDocument? = nil, `writingDocument`: WritingDocument? = nil) {
        self.`eventId` = `eventId`
        self.`at` = `at`
        self.`actor` = `actor`
        self.`pane` = `pane`
        self.`file` = `file`
        self.`writingDocument` = `writingDocument`
    }
}

public struct PaneRenamedEvent: Codable, Sendable {
    public var `eventId`: Decimal
    public var `at`: String
    public var `actor`: Actor?
    public var `pane`: Pane
    public init(`eventId`: Decimal, `at`: String, `actor`: Actor? = nil, `pane`: Pane) {
        self.`eventId` = `eventId`
        self.`at` = `at`
        self.`actor` = `actor`
        self.`pane` = `pane`
    }
}

public struct PaneClosedEvent: Codable, Sendable {
    public var `eventId`: Decimal
    public var `at`: String
    public var `actor`: Actor?
    public var `paneId`: Id
    public var `workspaceId`: Id
    public init(`eventId`: Decimal, `at`: String, `actor`: Actor? = nil, `paneId`: Id, `workspaceId`: Id) {
        self.`eventId` = `eventId`
        self.`at` = `at`
        self.`actor` = `actor`
        self.`paneId` = `paneId`
        self.`workspaceId` = `workspaceId`
    }
}

public struct PaneStateChangedEvent: Codable, Sendable {
    public var `eventId`: Decimal
    public var `at`: String
    public var `actor`: Actor?
    public var `paneId`: Id
    public var `state`: PaneState
    public var `confidence`: Double
    public var `phrase`: String
    public var `source`: StateSource
    public init(`eventId`: Decimal, `at`: String, `actor`: Actor? = nil, `paneId`: Id, `state`: PaneState, `confidence`: Double, `phrase`: String, `source`: StateSource) {
        self.`eventId` = `eventId`
        self.`at` = `at`
        self.`actor` = `actor`
        self.`paneId` = `paneId`
        self.`state` = `state`
        self.`confidence` = `confidence`
        self.`phrase` = `phrase`
        self.`source` = `source`
    }
}

public struct StreamSize: Codable, Sendable {
    public var `fromOffset`: Decimal
    public var `cols`: UInt32
    public var `rows`: UInt32
    public init(`fromOffset`: Decimal, `cols`: UInt32, `rows`: UInt32) {
        self.`fromOffset` = `fromOffset`
        self.`cols` = `cols`
        self.`rows` = `rows`
    }
}

public struct StreamResizedEvent: Codable, Sendable {
    public var `streamId`: Id
    public var `generation`: UInt32
    public var `size`: StreamSize
    public init(`streamId`: Id, `generation`: UInt32, `size`: StreamSize) {
        self.`streamId` = `streamId`
        self.`generation` = `generation`
        self.`size` = `size`
    }
}

public struct StreamReplayStartEvent: Codable, Sendable {
    public var `streamId`: Id
    public var `generation`: UInt32
    public var `fromOffset`: Decimal
    public var `toOffset`: Decimal
    public var `reset`: Bool
    public var `sizes`: [StreamSize]?
    public init(`streamId`: Id, `generation`: UInt32, `fromOffset`: Decimal, `toOffset`: Decimal, `reset`: Bool, `sizes`: [StreamSize]? = nil) {
        self.`streamId` = `streamId`
        self.`generation` = `generation`
        self.`fromOffset` = `fromOffset`
        self.`toOffset` = `toOffset`
        self.`reset` = `reset`
        self.`sizes` = `sizes`
    }
}

public struct StreamReplayDoneEvent: Codable, Sendable {
    public var `streamId`: Id
    public var `nextOffset`: Decimal
    public init(`streamId`: Id, `nextOffset`: Decimal) {
        self.`streamId` = `streamId`
        self.`nextOffset` = `nextOffset`
    }
}

public struct StreamGapEvent: Codable, Sendable {
    public var `streamId`: Id
    public var `fromOffset`: Decimal
    public var `toOffset`: Decimal
    public init(`streamId`: Id, `fromOffset`: Decimal, `toOffset`: Decimal) {
        self.`streamId` = `streamId`
        self.`fromOffset` = `fromOffset`
        self.`toOffset` = `toOffset`
    }
}

public struct DevicePairRequestedEvent: Codable, Sendable {
    public var `eventId`: Decimal
    public var `at`: String
    public var `actor`: Actor?
    public var `requestId`: Id
    public var `deviceName`: String
    public var `fingerprint`: String
    public var `deviceKind`: DeviceKind?
    public init(`eventId`: Decimal, `at`: String, `actor`: Actor? = nil, `requestId`: Id, `deviceName`: String, `fingerprint`: String, `deviceKind`: DeviceKind? = nil) {
        self.`eventId` = `eventId`
        self.`at` = `at`
        self.`actor` = `actor`
        self.`requestId` = `requestId`
        self.`deviceName` = `deviceName`
        self.`fingerprint` = `fingerprint`
        self.`deviceKind` = `deviceKind`
    }
}

public struct DevicePairedEvent: Codable, Sendable {
    public var `eventId`: Decimal
    public var `at`: String
    public var `actor`: Actor?
    public var `device`: Device
    public init(`eventId`: Decimal, `at`: String, `actor`: Actor? = nil, `device`: Device) {
        self.`eventId` = `eventId`
        self.`at` = `at`
        self.`actor` = `actor`
        self.`device` = `device`
    }
}

public struct DevicePairTailnetChangedEvent: Codable, Sendable {
    public var `tailnetChanged`: Bool
    public var `tailnetName`: String?
    public var `tailnetPin`: String?
    public init(`tailnetChanged`: Bool, `tailnetName`: String? = nil, `tailnetPin`: String? = nil) {
        self.`tailnetChanged` = `tailnetChanged`
        self.`tailnetName` = `tailnetName`
        self.`tailnetPin` = `tailnetPin`
    }
}

public struct DeviceRevokedEvent: Codable, Sendable {
    public var `eventId`: Decimal
    public var `at`: String
    public var `actor`: Actor?
    public var `deviceId`: Id
    public init(`eventId`: Decimal, `at`: String, `actor`: Actor? = nil, `deviceId`: Id) {
        self.`eventId` = `eventId`
        self.`at` = `at`
        self.`actor` = `actor`
        self.`deviceId` = `deviceId`
    }
}

public struct PairResultEvent: Codable, Sendable {
    public var `requestId`: Id
    public var `approved`: Bool
    public var `deviceToken`: String?
    public var `deviceId`: Id?
    public var `reason`: String?
    public init(`requestId`: Id, `approved`: Bool, `deviceToken`: String? = nil, `deviceId`: Id? = nil, `reason`: String? = nil) {
        self.`requestId` = `requestId`
        self.`approved` = `approved`
        self.`deviceToken` = `deviceToken`
        self.`deviceId` = `deviceId`
        self.`reason` = `reason`
    }
}

public struct EngineUpdatingEvent: Codable, Sendable {
    public var `eventId`: Decimal
    public var `at`: String
    public var `actor`: Actor?
    public var `generation`: UInt32
    public init(`eventId`: Decimal, `at`: String, `actor`: Actor? = nil, `generation`: UInt32) {
        self.`eventId` = `eventId`
        self.`at` = `at`
        self.`actor` = `actor`
        self.`generation` = `generation`
    }
}

public struct EngineRestartedEvent: Codable, Sendable {
    public var `eventId`: Decimal
    public var `at`: String
    public var `actor`: Actor?
    public var `generation`: UInt32
    public init(`eventId`: Decimal, `at`: String, `actor`: Actor? = nil, `generation`: UInt32) {
        self.`eventId` = `eventId`
        self.`at` = `at`
        self.`actor` = `actor`
        self.`generation` = `generation`
    }
}

public struct PtydReconnectedEvent: Codable, Sendable {
    public var `eventId`: Decimal
    public var `at`: String
    public var `actor`: Actor?
    public var `generation`: UInt32
    public init(`eventId`: Decimal, `at`: String, `actor`: Actor? = nil, `generation`: UInt32) {
        self.`eventId` = `eventId`
        self.`at` = `at`
        self.`actor` = `actor`
        self.`generation` = `generation`
    }
}

public struct PtydLostEvent: Codable, Sendable {
    public var `eventId`: Decimal
    public var `at`: String
    public var `actor`: Actor?
    public var `reason`: String
    public init(`eventId`: Decimal, `at`: String, `actor`: Actor? = nil, `reason`: String) {
        self.`eventId` = `eventId`
        self.`at` = `at`
        self.`actor` = `actor`
        self.`reason` = `reason`
    }
}

public enum TailSelector: String, Codable, Sendable, CaseIterable {
    case `tail` = "tail"
}

public enum RpcVersion: String, Codable, Sendable, CaseIterable {
    case `v20` = "2.0"
}

public typealias RpcStringId = String

public typealias RpcNumericId = Int64

public typealias RpcNullId = JsonNull

public enum RpcId: Codable, Sendable {
    case v0(RpcStringId)
    case v1(RpcNumericId)
    case v2(RpcNullId)
    public init(from decoder: any Decoder) throws {
        let container = try decoder.singleValueContainer()
        if let value = try? container.decode(RpcStringId.self) { self = .v0(value); return }
        if let value = try? container.decode(RpcNumericId.self) { self = .v1(value); return }
        if let value = try? container.decode(RpcNullId.self) { self = .v2(value); return }
        throw DecodingError.dataCorruptedError(in: container, debugDescription: "No matching RpcId variant")
    }
    public func encode(to encoder: any Encoder) throws {
        var container = encoder.singleValueContainer()
        switch self {
        case .v0(let value): try container.encode(value)
        case .v1(let value): try container.encode(value)
        case .v2(let value): try container.encode(value)
        }
    }
}

public struct RequestEnvelope: Codable, Sendable {
    public var `jsonrpc`: RpcVersion
    public var `id`: RpcId
    public var `method`: String
    public var `params`: JsonValue
    public init(`jsonrpc`: RpcVersion, `id`: RpcId, `method`: String, `params`: JsonValue) {
        self.`jsonrpc` = `jsonrpc`
        self.`id` = `id`
        self.`method` = `method`
        self.`params` = `params`
    }
}

public struct NotificationEnvelope: Codable, Sendable {
    public var `jsonrpc`: RpcVersion
    public var `method`: String
    public var `params`: JsonValue
    public init(`jsonrpc`: RpcVersion, `method`: String, `params`: JsonValue) {
        self.`jsonrpc` = `jsonrpc`
        self.`method` = `method`
        self.`params` = `params`
    }
}

public struct SuccessEnvelope: Codable, Sendable {
    public var `jsonrpc`: RpcVersion
    public var `id`: RpcId
    public var `result`: JsonValue
    public init(`jsonrpc`: RpcVersion, `id`: RpcId, `result`: JsonValue) {
        self.`jsonrpc` = `jsonrpc`
        self.`id` = `id`
        self.`result` = `result`
    }
}

public struct ErrorEnvelope: Codable, Sendable {
    public var `jsonrpc`: RpcVersion
    public var `id`: RpcId
    public var `error`: RpcError
    public init(`jsonrpc`: RpcVersion, `id`: RpcId, `error`: RpcError) {
        self.`jsonrpc` = `jsonrpc`
        self.`id` = `id`
        self.`error` = `error`
    }
}

public struct PaneUpdatedEvent: Codable, Sendable {
    public var `eventId`: Decimal
    public var `at`: String
    public var `actor`: Actor?
    public var `pane`: Pane
    public init(`eventId`: Decimal, `at`: String, `actor`: Actor? = nil, `pane`: Pane) {
        self.`eventId` = `eventId`
        self.`at` = `at`
        self.`actor` = `actor`
        self.`pane` = `pane`
    }
}

public struct SettingsChangedEvent: Codable, Sendable {
    public var `eventId`: Decimal
    public var `at`: String
    public var `actor`: Actor?
    public var `key`: String
    public var `value`: JsonValue
    public init(`eventId`: Decimal, `at`: String, `actor`: Actor? = nil, `key`: String, `value`: JsonValue) {
        self.`eventId` = `eventId`
        self.`at` = `at`
        self.`actor` = `actor`
        self.`key` = `key`
        self.`value` = `value`
    }
}

public struct DevicePairPending: Codable, Sendable {
    public var `kind`: String
    public var `requestId`: Id
    public var `deviceName`: String
    public var `fingerprint`: String
    public var `deviceKind`: DeviceKind?
    public var `expiresAt`: String
    public init(`kind`: String, `requestId`: Id, `deviceName`: String, `fingerprint`: String, `deviceKind`: DeviceKind? = nil, `expiresAt`: String) {
        self.`kind` = `kind`
        self.`requestId` = `requestId`
        self.`deviceName` = `deviceName`
        self.`fingerprint` = `fingerprint`
        self.`deviceKind` = `deviceKind`
        self.`expiresAt` = `expiresAt`
    }
}

public struct ClientFocus: Codable, Sendable {
    public var `workspaceId`: Id?
    public var `paneId`: Id?
    public init(`workspaceId`: Id? = nil, `paneId`: Id? = nil) {
        self.`workspaceId` = `workspaceId`
        self.`paneId` = `paneId`
    }
}

public enum PromptOrigin: String, Codable, Sendable, CaseIterable {
    case `human` = "human"
    case `automatic` = "automatic"
}

public enum PromptStatus: RawRepresentable, Codable, Hashable, Sendable, CaseIterable {
    case `queued`
    case `active`
    case `completed`
    case `cancelled`
    /// A value a later engine sends: shown as it comes, never an error.
    case unknown(String)
    public static let allCases: [PromptStatus] = [.`queued`, .`active`, .`completed`, .`cancelled`]
    /// Never fails: a value this build does not know is `unknown`.
    public init?(rawValue: String) {
        switch rawValue {
        case "queued": self = .`queued`
        case "active": self = .`active`
        case "completed": self = .`completed`
        case "cancelled": self = .`cancelled`
        default: self = .unknown(rawValue)
        }
    }
    public var rawValue: String {
        switch self {
        case .`queued`: "queued"
        case .`active`: "active"
        case .`completed`: "completed"
        case .`cancelled`: "cancelled"
        case .unknown(let value): value
        }
    }
    public init(from decoder: any Decoder) throws {
        let text = try decoder.singleValueContainer().decode(String.self)
        self = PromptStatus(rawValue: text) ?? .unknown(text)
    }
    public func encode(to encoder: any Encoder) throws {
        var container = encoder.singleValueContainer()
        try container.encode(rawValue)
    }
}

public enum TranscriptRole: String, Codable, Sendable, CaseIterable {
    case `user` = "user"
    case `assistant` = "assistant"
    case `system` = "system"
}

public enum TranscriptKind: RawRepresentable, Codable, Hashable, Sendable, CaseIterable {
    case `message`
    case `thought`
    case `tool`
    case `terminal`
    case `plan`
    case `usage`
    case `system`
    case `handover`
    case `subagent`
    /// A value a later engine sends: shown as it comes, never an error.
    case unknown(String)
    public static let allCases: [TranscriptKind] = [.`message`, .`thought`, .`tool`, .`terminal`, .`plan`, .`usage`, .`system`, .`handover`, .`subagent`]
    /// Never fails: a value this build does not know is `unknown`.
    public init?(rawValue: String) {
        switch rawValue {
        case "message": self = .`message`
        case "thought": self = .`thought`
        case "tool": self = .`tool`
        case "terminal": self = .`terminal`
        case "plan": self = .`plan`
        case "usage": self = .`usage`
        case "system": self = .`system`
        case "handover": self = .`handover`
        case "subagent": self = .`subagent`
        default: self = .unknown(rawValue)
        }
    }
    public var rawValue: String {
        switch self {
        case .`message`: "message"
        case .`thought`: "thought"
        case .`tool`: "tool"
        case .`terminal`: "terminal"
        case .`plan`: "plan"
        case .`usage`: "usage"
        case .`system`: "system"
        case .`handover`: "handover"
        case .`subagent`: "subagent"
        case .unknown(let value): value
        }
    }
    public init(from decoder: any Decoder) throws {
        let text = try decoder.singleValueContainer().decode(String.self)
        self = TranscriptKind(rawValue: text) ?? .unknown(text)
    }
    public func encode(to encoder: any Encoder) throws {
        var container = encoder.singleValueContainer()
        try container.encode(rawValue)
    }
}

public enum PermissionOptionKind: RawRepresentable, Codable, Hashable, Sendable, CaseIterable {
    case `allow_once`
    case `allow_always`
    case `reject_once`
    case `reject_always`
    /// A value a later engine sends: shown as it comes, never an error.
    case unknown(String)
    public static let allCases: [PermissionOptionKind] = [.`allow_once`, .`allow_always`, .`reject_once`, .`reject_always`]
    /// Never fails: a value this build does not know is `unknown`.
    public init?(rawValue: String) {
        switch rawValue {
        case "allow_once": self = .`allow_once`
        case "allow_always": self = .`allow_always`
        case "reject_once": self = .`reject_once`
        case "reject_always": self = .`reject_always`
        default: self = .unknown(rawValue)
        }
    }
    public var rawValue: String {
        switch self {
        case .`allow_once`: "allow_once"
        case .`allow_always`: "allow_always"
        case .`reject_once`: "reject_once"
        case .`reject_always`: "reject_always"
        case .unknown(let value): value
        }
    }
    public init(from decoder: any Decoder) throws {
        let text = try decoder.singleValueContainer().decode(String.self)
        self = PermissionOptionKind(rawValue: text) ?? .unknown(text)
    }
    public func encode(to encoder: any Encoder) throws {
        var container = encoder.singleValueContainer()
        try container.encode(rawValue)
    }
}

public enum PermissionResult: String, Codable, Sendable, CaseIterable {
    case `selected` = "selected"
    case `cancelled` = "cancelled"
    case `expired` = "expired"
}

public enum ElicitationResult: String, Codable, Sendable, CaseIterable {
    case `submitted` = "submitted"
    case `cancelled` = "cancelled"
    case `expired` = "expired"
}

public enum DecisionBy: String, Codable, Sendable, CaseIterable {
    case `mac` = "mac"
    case `iphone` = "iphone"
    case `rule` = "rule"
    case `system` = "system"
}

public enum ProbeResult: String, Codable, Sendable, CaseIterable {
    case `worked` = "worked"
    case `unsupported` = "unsupported"
    case `unauthenticated` = "unauthenticated"
    case `inconclusive` = "inconclusive"
}

public enum ConfigType: String, Codable, Sendable, CaseIterable {
    case `select` = "select"
    case `boolean` = "boolean"
}

public enum ToolStatus: RawRepresentable, Codable, Hashable, Sendable, CaseIterable {
    case `pending`
    case `in_progress`
    case `completed`
    case `failed`
    case `cancelled`
    /// A value a later engine sends: shown as it comes, never an error.
    case unknown(String)
    public static let allCases: [ToolStatus] = [.`pending`, .`in_progress`, .`completed`, .`failed`, .`cancelled`]
    /// Never fails: a value this build does not know is `unknown`.
    public init?(rawValue: String) {
        switch rawValue {
        case "pending": self = .`pending`
        case "in_progress": self = .`in_progress`
        case "completed": self = .`completed`
        case "failed": self = .`failed`
        case "cancelled": self = .`cancelled`
        default: self = .unknown(rawValue)
        }
    }
    public var rawValue: String {
        switch self {
        case .`pending`: "pending"
        case .`in_progress`: "in_progress"
        case .`completed`: "completed"
        case .`failed`: "failed"
        case .`cancelled`: "cancelled"
        case .unknown(let value): value
        }
    }
    public init(from decoder: any Decoder) throws {
        let text = try decoder.singleValueContainer().decode(String.self)
        self = ToolStatus(rawValue: text) ?? .unknown(text)
    }
    public func encode(to encoder: any Encoder) throws {
        var container = encoder.singleValueContainer()
        try container.encode(rawValue)
    }
}

public enum PlanStatus: String, Codable, Sendable, CaseIterable {
    case `pending` = "pending"
    case `in_progress` = "in_progress"
    case `completed` = "completed"
}

public enum PlanPriority: String, Codable, Sendable, CaseIterable {
    case `high` = "high"
    case `medium` = "medium"
    case `low` = "low"
}

public enum SessionRecovery: String, Codable, Sendable, CaseIterable {
    case `resumed` = "resumed"
    case `new_session` = "new_session"
    case `needs_login` = "needs_login"
}

public enum ConfigValue: Codable, Sendable {
    case v0(String)
    case v1(Bool)
    public init(from decoder: any Decoder) throws {
        let container = try decoder.singleValueContainer()
        if let value = try? container.decode(String.self) { self = .v0(value); return }
        if let value = try? container.decode(Bool.self) { self = .v1(value); return }
        throw DecodingError.dataCorruptedError(in: container, debugDescription: "No matching ConfigValue variant")
    }
    public func encode(to encoder: any Encoder) throws {
        var container = encoder.singleValueContainer()
        switch self {
        case .v0(let value): try container.encode(value)
        case .v1(let value): try container.encode(value)
        }
    }
}

public struct ConfigChoice: Codable, Sendable {
    public var `value`: Id
    public var `name`: String
    public var `description`: String?
    public var `kind`: String?
    public init(`value`: Id, `name`: String, `description`: String? = nil, `kind`: String? = nil) {
        self.`value` = `value`
        self.`name` = `name`
        self.`description` = `description`
        self.`kind` = `kind`
    }
}

public struct ConfigOption: Codable, Sendable {
    public var `id`: Id
    public var `name`: String
    public var `description`: String?
    public var `category`: String?
    public var `type`: ConfigType
    public var `currentValue`: ConfigValue
    public var `options`: [ConfigChoice]
    public init(`id`: Id, `name`: String, `description`: String? = nil, `category`: String? = nil, `type`: ConfigType, `currentValue`: ConfigValue, `options`: [ConfigChoice]) {
        self.`id` = `id`
        self.`name` = `name`
        self.`description` = `description`
        self.`category` = `category`
        self.`type` = `type`
        self.`currentValue` = `currentValue`
        self.`options` = `options`
    }
}

public struct ConfigOperation: Codable, Sendable {
    public var `operationId`: Id
    public var `configId`: Id
    public var `value`: ConfigValue
    public var `startedAt`: String
    public init(`operationId`: Id, `configId`: Id, `value`: ConfigValue, `startedAt`: String) {
        self.`operationId` = `operationId`
        self.`configId` = `configId`
        self.`value` = `value`
        self.`startedAt` = `startedAt`
    }
}

public struct PromptItem: Codable, Sendable {
    public var `promptId`: Id
    public var `text`: String
    public var `origin`: PromptOrigin
    public var `status`: PromptStatus
    public var `queuedAt`: String
    public var `generation`: UInt32?
    public var `attachments`: [PromptAttachment]?
    public var `agentMessage`: AgentMessageSource?
    public init(`promptId`: Id, `text`: String, `origin`: PromptOrigin, `status`: PromptStatus, `queuedAt`: String, `generation`: UInt32? = nil, `attachments`: [PromptAttachment]? = nil, `agentMessage`: AgentMessageSource? = nil) {
        self.`promptId` = `promptId`
        self.`text` = `text`
        self.`origin` = `origin`
        self.`status` = `status`
        self.`queuedAt` = `queuedAt`
        self.`generation` = `generation`
        self.`attachments` = `attachments`
        self.`agentMessage` = `agentMessage`
    }
}

public enum AgentMessageKind: RawRepresentable, Codable, Hashable, Sendable, CaseIterable {
    case `agent`
    case `terminal`
    case `web`
    /// A value a later engine sends: shown as it comes, never an error.
    case unknown(String)
    public static let allCases: [AgentMessageKind] = [.`agent`, .`terminal`, .`web`]
    /// Never fails: a value this build does not know is `unknown`.
    public init?(rawValue: String) {
        switch rawValue {
        case "agent": self = .`agent`
        case "terminal": self = .`terminal`
        case "web": self = .`web`
        default: self = .unknown(rawValue)
        }
    }
    public var rawValue: String {
        switch self {
        case .`agent`: "agent"
        case .`terminal`: "terminal"
        case .`web`: "web"
        case .unknown(let value): value
        }
    }
    public init(from decoder: any Decoder) throws {
        let text = try decoder.singleValueContainer().decode(String.self)
        self = AgentMessageKind(rawValue: text) ?? .unknown(text)
    }
    public func encode(to encoder: any Encoder) throws {
        var container = encoder.singleValueContainer()
        try container.encode(rawValue)
    }
}

public struct TerminalHarness: Codable, Sendable {
    public var `id`: String
    public var `name`: String
    public var `version`: String?
    public init(`id`: String, `name`: String, `version`: String? = nil) {
        self.`id` = `id`
        self.`name` = `name`
        self.`version` = `version`
    }
}

public struct AgentMessageSource: Codable, Sendable {
    public var `paneId`: Id
    public var `name`: String
    public var `harness`: String
    public var `kind`: AgentMessageKind?
    public var `workspaceName`: String?
    public init(`paneId`: Id, `name`: String, `harness`: String, `kind`: AgentMessageKind? = nil, `workspaceName`: String? = nil) {
        self.`paneId` = `paneId`
        self.`name` = `name`
        self.`harness` = `harness`
        self.`kind` = `kind`
        self.`workspaceName` = `workspaceName`
    }
}

public struct AgentListParams: Codable, Sendable {

    public init() {

    }
}

public struct AgentListItem: Codable, Sendable {
    public var `paneId`: Id
    public var `name`: String
    public var `harness`: String
    public var `kind`: AgentMessageKind?
    public var `workspaceName`: String?
    public var `canReceive`: Bool?
    public var `reason`: AgentMessageReason?
    public init(`paneId`: Id, `name`: String, `harness`: String, `kind`: AgentMessageKind? = nil, `workspaceName`: String? = nil, `canReceive`: Bool? = nil, `reason`: AgentMessageReason? = nil) {
        self.`paneId` = `paneId`
        self.`name` = `name`
        self.`harness` = `harness`
        self.`kind` = `kind`
        self.`workspaceName` = `workspaceName`
        self.`canReceive` = `canReceive`
        self.`reason` = `reason`
    }
}

public struct AgentListResult: Codable, Sendable {
    public var `items`: [AgentListItem]
    public init(`items`: [AgentListItem]) {
        self.`items` = `items`
    }
}

public struct AgentMessageParams: Codable, Sendable {
    public var `targetPaneId`: Id?
    public var `targetName`: String?
    public var `inReplyTo`: String?
    public var `text`: String
    public var `idempotencyKey`: Id
    public init(`targetPaneId`: Id? = nil, `targetName`: String? = nil, `inReplyTo`: String? = nil, `text`: String, `idempotencyKey`: Id) {
        self.`targetPaneId` = `targetPaneId`
        self.`targetName` = `targetName`
        self.`inReplyTo` = `inReplyTo`
        self.`text` = `text`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct AgentMessageResult: Codable, Sendable {
    public var `promptId`: Id
    public var `queued`: Bool
    public var `messageId`: String?
    public var `delivery`: AgentMessageDelivery?
    public var `reason`: AgentMessageReason?
    public init(`promptId`: Id, `queued`: Bool, `messageId`: String? = nil, `delivery`: AgentMessageDelivery? = nil, `reason`: AgentMessageReason? = nil) {
        self.`promptId` = `promptId`
        self.`queued` = `queued`
        self.`messageId` = `messageId`
        self.`delivery` = `delivery`
        self.`reason` = `reason`
    }
}

public enum AgentMessageDelivery: RawRepresentable, Codable, Hashable, Sendable, CaseIterable {
    case `typing_now`
    case `waiting`
    case `held`
    /// A value a later engine sends: shown as it comes, never an error.
    case unknown(String)
    public static let allCases: [AgentMessageDelivery] = [.`typing_now`, .`waiting`, .`held`]
    /// Never fails: a value this build does not know is `unknown`.
    public init?(rawValue: String) {
        switch rawValue {
        case "typing_now": self = .`typing_now`
        case "waiting": self = .`waiting`
        case "held": self = .`held`
        default: self = .unknown(rawValue)
        }
    }
    public var rawValue: String {
        switch self {
        case .`typing_now`: "typing_now"
        case .`waiting`: "waiting"
        case .`held`: "held"
        case .unknown(let value): value
        }
    }
    public init(from decoder: any Decoder) throws {
        let text = try decoder.singleValueContainer().decode(String.self)
        self = AgentMessageDelivery(rawValue: text) ?? .unknown(text)
    }
    public func encode(to encoder: any Encoder) throws {
        var container = encoder.singleValueContainer()
        try container.encode(rawValue)
    }
}

public enum AgentMessageReason: RawRepresentable, Codable, Hashable, Sendable, CaseIterable {
    case `busy`
    case `draft`
    case `question`
    case `starting`
    case `behind`
    case `not_running`
    case `turn_end`
    case `by_hand`
    case `unverified`
    case `no_paste`
    /// A value a later engine sends: shown as it comes, never an error.
    case unknown(String)
    public static let allCases: [AgentMessageReason] = [.`busy`, .`draft`, .`question`, .`starting`, .`behind`, .`not_running`, .`turn_end`, .`by_hand`, .`unverified`, .`no_paste`]
    /// Never fails: a value this build does not know is `unknown`.
    public init?(rawValue: String) {
        switch rawValue {
        case "busy": self = .`busy`
        case "draft": self = .`draft`
        case "question": self = .`question`
        case "starting": self = .`starting`
        case "behind": self = .`behind`
        case "not_running": self = .`not_running`
        case "turn_end": self = .`turn_end`
        case "by_hand": self = .`by_hand`
        case "unverified": self = .`unverified`
        case "no_paste": self = .`no_paste`
        default: self = .unknown(rawValue)
        }
    }
    public var rawValue: String {
        switch self {
        case .`busy`: "busy"
        case .`draft`: "draft"
        case .`question`: "question"
        case .`starting`: "starting"
        case .`behind`: "behind"
        case .`not_running`: "not_running"
        case .`turn_end`: "turn_end"
        case .`by_hand`: "by_hand"
        case .`unverified`: "unverified"
        case .`no_paste`: "no_paste"
        case .unknown(let value): value
        }
    }
    public init(from decoder: any Decoder) throws {
        let text = try decoder.singleValueContainer().decode(String.self)
        self = AgentMessageReason(rawValue: text) ?? .unknown(text)
    }
    public func encode(to encoder: any Encoder) throws {
        var container = encoder.singleValueContainer()
        try container.encode(rawValue)
    }
}

public enum TerminalMessageState: RawRepresentable, Codable, Hashable, Sendable, CaseIterable {
    case `queued`
    case `typing`
    case `typed`
    case `pasted`
    case `delivered`
    case `unconfirmed`
    case `needs_you`
    case `dismissed`
    case `expired`
    case `closed`
    /// A value a later engine sends: shown as it comes, never an error.
    case unknown(String)
    public static let allCases: [TerminalMessageState] = [.`queued`, .`typing`, .`typed`, .`pasted`, .`delivered`, .`unconfirmed`, .`needs_you`, .`dismissed`, .`expired`, .`closed`]
    /// Never fails: a value this build does not know is `unknown`.
    public init?(rawValue: String) {
        switch rawValue {
        case "queued": self = .`queued`
        case "typing": self = .`typing`
        case "typed": self = .`typed`
        case "pasted": self = .`pasted`
        case "delivered": self = .`delivered`
        case "unconfirmed": self = .`unconfirmed`
        case "needs_you": self = .`needs_you`
        case "dismissed": self = .`dismissed`
        case "expired": self = .`expired`
        case "closed": self = .`closed`
        default: self = .unknown(rawValue)
        }
    }
    public var rawValue: String {
        switch self {
        case .`queued`: "queued"
        case .`typing`: "typing"
        case .`typed`: "typed"
        case .`pasted`: "pasted"
        case .`delivered`: "delivered"
        case .`unconfirmed`: "unconfirmed"
        case .`needs_you`: "needs_you"
        case .`dismissed`: "dismissed"
        case .`expired`: "expired"
        case .`closed`: "closed"
        case .unknown(let value): value
        }
    }
    public init(from decoder: any Decoder) throws {
        let text = try decoder.singleValueContainer().decode(String.self)
        self = TerminalMessageState(rawValue: text) ?? .unknown(text)
    }
    public func encode(to encoder: any Encoder) throws {
        var container = encoder.singleValueContainer()
        try container.encode(rawValue)
    }
}

public struct TerminalMessageItem: Codable, Sendable {
    public var `messageId`: String
    public var `promptId`: Id
    public var `source`: AgentMessageSource
    public var `state`: TerminalMessageState
    public var `reason`: AgentMessageReason?
    public var `preview`: String
    public var `acceptedAt`: String
    public var `attempts`: UInt32
    public init(`messageId`: String, `promptId`: Id, `source`: AgentMessageSource, `state`: TerminalMessageState, `reason`: AgentMessageReason? = nil, `preview`: String, `acceptedAt`: String, `attempts`: UInt32) {
        self.`messageId` = `messageId`
        self.`promptId` = `promptId`
        self.`source` = `source`
        self.`state` = `state`
        self.`reason` = `reason`
        self.`preview` = `preview`
        self.`acceptedAt` = `acceptedAt`
        self.`attempts` = `attempts`
    }
}

public struct PaneMessageEvent: Codable, Sendable {
    public var `paneId`: Id
    public var `message`: TerminalMessageItem
    public init(`paneId`: Id, `message`: TerminalMessageItem) {
        self.`paneId` = `paneId`
        self.`message` = `message`
    }
}

public struct AgentMessageStatusParams: Codable, Sendable {
    public var `messageId`: String
    public init(`messageId`: String) {
        self.`messageId` = `messageId`
    }
}

public struct AgentMessageStatusResult: Codable, Sendable {
    public var `messageId`: String
    public var `promptId`: Id
    public var `recipient`: AgentMessageSource
    public var `state`: TerminalMessageState
    public var `delivery`: AgentMessageDelivery?
    public var `reason`: AgentMessageReason?
    public var `attempts`: UInt32
    public var `acceptedAt`: String
    public var `changedAt`: String
    public var `confirmable`: Bool
    public init(`messageId`: String, `promptId`: Id, `recipient`: AgentMessageSource, `state`: TerminalMessageState, `delivery`: AgentMessageDelivery? = nil, `reason`: AgentMessageReason? = nil, `attempts`: UInt32, `acceptedAt`: String, `changedAt`: String, `confirmable`: Bool) {
        self.`messageId` = `messageId`
        self.`promptId` = `promptId`
        self.`recipient` = `recipient`
        self.`state` = `state`
        self.`delivery` = `delivery`
        self.`reason` = `reason`
        self.`attempts` = `attempts`
        self.`acceptedAt` = `acceptedAt`
        self.`changedAt` = `changedAt`
        self.`confirmable` = `confirmable`
    }
}

public struct PaneMessagePasteParams: Codable, Sendable {
    public var `paneId`: Id
    public var `messageId`: String
    public var `idempotencyKey`: Id
    public init(`paneId`: Id, `messageId`: String, `idempotencyKey`: Id) {
        self.`paneId` = `paneId`
        self.`messageId` = `messageId`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct PaneMessagePasteResult: Codable, Sendable {
    public var `messageId`: String
    public var `state`: TerminalMessageState
    public var `acceptedBytes`: UInt32
    public var `complete`: Bool
    public init(`messageId`: String, `state`: TerminalMessageState, `acceptedBytes`: UInt32, `complete`: Bool) {
        self.`messageId` = `messageId`
        self.`state` = `state`
        self.`acceptedBytes` = `acceptedBytes`
        self.`complete` = `complete`
    }
}

public struct PaneMessageDismissParams: Codable, Sendable {
    public var `paneId`: Id
    public var `messageId`: String?
    public var `sourcePaneId`: Id?
    public var `idempotencyKey`: Id
    public init(`paneId`: Id, `messageId`: String? = nil, `sourcePaneId`: Id? = nil, `idempotencyKey`: Id) {
        self.`paneId` = `paneId`
        self.`messageId` = `messageId`
        self.`sourcePaneId` = `sourcePaneId`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct PaneMessageDismissResult: Codable, Sendable {
    public var `messageIds`: [String]
    public init(`messageIds`: [String]) {
        self.`messageIds` = `messageIds`
    }
}

public enum AgentProblemKind: String, Codable, Sendable, CaseIterable {
    case `tool_failed` = "tool_failed"
    case `limit_reached` = "limit_reached"
    case `instruction_unclear` = "instruction_unclear"
    case `environment_broken` = "environment_broken"
    case `other` = "other"
}

public struct AgentReportProblemParams: Codable, Sendable {
    public var `kind`: AgentProblemKind
    public var `text`: String
    public var `idempotencyKey`: Id
    public init(`kind`: AgentProblemKind, `text`: String, `idempotencyKey`: Id) {
        self.`kind` = `kind`
        self.`text` = `text`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct AgentReportProblemResult: Codable, Sendable {
    public var `attentionId`: Id
    public var `message`: String
    public init(`attentionId`: Id, `message`: String) {
        self.`attentionId` = `attentionId`
        self.`message` = `message`
    }
}

public enum ChiefPaneMode: String, Codable, Sendable, CaseIterable {
    case `agent` = "agent"
    case `terminal` = "terminal"
    case `editor` = "editor"
}

public struct AgentPaneOpenParams: Codable, Sendable {
    public var `workspaceId`: Id?
    public var `mode`: ChiefPaneMode
    public var `name`: String?
    public var `harness`: Id?
    public var `model`: String?
    public var `effort`: String?
    public var `permissionMode`: Id?
    public var `path`: String?
    public var `idempotencyKey`: Id
    public init(`workspaceId`: Id? = nil, `mode`: ChiefPaneMode, `name`: String? = nil, `harness`: Id? = nil, `model`: String? = nil, `effort`: String? = nil, `permissionMode`: Id? = nil, `path`: String? = nil, `idempotencyKey`: Id) {
        self.`workspaceId` = `workspaceId`
        self.`mode` = `mode`
        self.`name` = `name`
        self.`harness` = `harness`
        self.`model` = `model`
        self.`effort` = `effort`
        self.`permissionMode` = `permissionMode`
        self.`path` = `path`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct AgentPaneOpenResult: Codable, Sendable {
    public var `paneId`: Id
    public init(`paneId`: Id) {
        self.`paneId` = `paneId`
    }
}

public struct PermissionOption: Codable, Sendable {
    public var `optionId`: Id
    public var `kind`: PermissionOptionKind
    public var `name`: String
    public init(`optionId`: Id, `kind`: PermissionOptionKind, `name`: String) {
        self.`optionId` = `optionId`
        self.`kind` = `kind`
        self.`name` = `name`
    }
}

public struct PermissionFileChange: Codable, Sendable {
    public var `path`: String
    public var `oldText`: String?
    public var `newText`: String
    public init(`path`: String, `oldText`: String? = nil, `newText`: String) {
        self.`path` = `path`
        self.`oldText` = `oldText`
        self.`newText` = `newText`
    }
}

public struct PermissionToolArgument: Codable, Sendable {
    public var `name`: String
    public var `value`: String
    public init(`name`: String, `value`: String) {
        self.`name` = `name`
        self.`value` = `value`
    }
}

public struct PermissionPresentation: Codable, Sendable {
    public var `targetPath`: String?
    public var `command`: String?
    public var `executionDetails`: [String]?
    public var `toolArguments`: [PermissionToolArgument]?
    public var `fileChanges`: [PermissionFileChange]
    public var `previewOmitted`: Bool
    public init(`targetPath`: String? = nil, `command`: String? = nil, `executionDetails`: [String]? = nil, `toolArguments`: [PermissionToolArgument]? = nil, `fileChanges`: [PermissionFileChange], `previewOmitted`: Bool) {
        self.`targetPath` = `targetPath`
        self.`command` = `command`
        self.`executionDetails` = `executionDetails`
        self.`toolArguments` = `toolArguments`
        self.`fileChanges` = `fileChanges`
        self.`previewOmitted` = `previewOmitted`
    }
}

public struct PermissionRequest: Codable, Sendable {
    public var `requestId`: Id
    public var `paneId`: Id
    public var `generation`: UInt32
    public var `promptId`: Id
    public var `title`: String
    public var `detail`: String
    public var `presentation`: PermissionPresentation?
    public var `options`: [PermissionOption]
    public var `expiresAt`: String
    public var `kind`: PermissionRequestKind?
    public var `domain`: String?
    public init(`requestId`: Id, `paneId`: Id, `generation`: UInt32, `promptId`: Id, `title`: String, `detail`: String, `presentation`: PermissionPresentation? = nil, `options`: [PermissionOption], `expiresAt`: String, `kind`: PermissionRequestKind? = nil, `domain`: String? = nil) {
        self.`requestId` = `requestId`
        self.`paneId` = `paneId`
        self.`generation` = `generation`
        self.`promptId` = `promptId`
        self.`title` = `title`
        self.`detail` = `detail`
        self.`presentation` = `presentation`
        self.`options` = `options`
        self.`expiresAt` = `expiresAt`
        self.`kind` = `kind`
        self.`domain` = `domain`
    }
}

public struct ElicitationRequest: Codable, Sendable {
    public var `requestId`: Id
    public var `paneId`: Id
    public var `generation`: UInt32
    public var `promptId`: Id
    public var `title`: String
    public var `schema`: JsonValue
    public var `expiresAt`: String
    public init(`requestId`: Id, `paneId`: Id, `generation`: UInt32, `promptId`: Id, `title`: String, `schema`: JsonValue, `expiresAt`: String) {
        self.`requestId` = `requestId`
        self.`paneId` = `paneId`
        self.`generation` = `generation`
        self.`promptId` = `promptId`
        self.`title` = `title`
        self.`schema` = `schema`
        self.`expiresAt` = `expiresAt`
    }
}

public enum AgentLoginPhase: RawRepresentable, Codable, Hashable, Sendable, CaseIterable {
    case `waiting`
    case `verifying`
    case `signing_out`
    /// A value a later engine sends: shown as it comes, never an error.
    case unknown(String)
    public static let allCases: [AgentLoginPhase] = [.`waiting`, .`verifying`, .`signing_out`]
    /// Never fails: a value this build does not know is `unknown`.
    public init?(rawValue: String) {
        switch rawValue {
        case "waiting": self = .`waiting`
        case "verifying": self = .`verifying`
        case "signing_out": self = .`signing_out`
        default: self = .unknown(rawValue)
        }
    }
    public var rawValue: String {
        switch self {
        case .`waiting`: "waiting"
        case .`verifying`: "verifying"
        case .`signing_out`: "signing_out"
        case .unknown(let value): value
        }
    }
    public init(from decoder: any Decoder) throws {
        let text = try decoder.singleValueContainer().decode(String.self)
        self = AgentLoginPhase(rawValue: text) ?? .unknown(text)
    }
    public func encode(to encoder: any Encoder) throws {
        var container = encoder.singleValueContainer()
        try container.encode(rawValue)
    }
}

public struct AgentLoginProgress: Codable, Sendable {
    public var `phase`: AgentLoginPhase
    public var `terminalPaneId`: Id?
    public init(`phase`: AgentLoginPhase, `terminalPaneId`: Id? = nil) {
        self.`phase` = `phase`
        self.`terminalPaneId` = `terminalPaneId`
    }
}

public struct AgentHarnessSwitch: Codable, Sendable {
    public var `fromHarness`: Id
    public var `toHarness`: Id
    public init(`fromHarness`: Id, `toHarness`: Id) {
        self.`fromHarness` = `fromHarness`
        self.`toHarness` = `toHarness`
    }
}

public struct AgentSession: Codable, Sendable {
    public var `harness`: Id
    public var `version`: String
    public var `fingerprint`: String
    public var `sessionId`: Id?
    public var `options`: [ConfigOption]
    public var `authMethods`: [AuthMethod]
    public var `operation`: ConfigOperation?
    public var `queue`: [QueuedPromptSummary]
    public var `draft`: Bool
    public var `activePromptId`: Id?
    public var `silentSince`: String?
    public var `queuePaused`: Bool?
    public var `role`: AgentPaneRole
    public var `harnessSwitch`: AgentHarnessSwitch?
    public var `login`: AgentLoginProgress?
    public var `reauthMethods`: [AuthMethod]?
    public var `canSignOut`: Bool?
    public init(`harness`: Id, `version`: String, `fingerprint`: String, `sessionId`: Id? = nil, `options`: [ConfigOption], `authMethods`: [AuthMethod], `operation`: ConfigOperation? = nil, `queue`: [QueuedPromptSummary], `draft`: Bool, `activePromptId`: Id? = nil, `silentSince`: String? = nil, `queuePaused`: Bool? = nil, `role`: AgentPaneRole, `harnessSwitch`: AgentHarnessSwitch? = nil, `login`: AgentLoginProgress? = nil, `reauthMethods`: [AuthMethod]? = nil, `canSignOut`: Bool? = nil) {
        self.`harness` = `harness`
        self.`version` = `version`
        self.`fingerprint` = `fingerprint`
        self.`sessionId` = `sessionId`
        self.`options` = `options`
        self.`authMethods` = `authMethods`
        self.`operation` = `operation`
        self.`queue` = `queue`
        self.`draft` = `draft`
        self.`activePromptId` = `activePromptId`
        self.`silentSince` = `silentSince`
        self.`queuePaused` = `queuePaused`
        self.`role` = `role`
        self.`harnessSwitch` = `harnessSwitch`
        self.`login` = `login`
        self.`reauthMethods` = `reauthMethods`
        self.`canSignOut` = `canSignOut`
    }
}

public struct AgentCommand: Codable, Sendable {
    public var `name`: String
    public var `description`: String
    public var `inputHint`: String?
    public init(`name`: String, `description`: String, `inputHint`: String? = nil) {
        self.`name` = `name`
        self.`description` = `description`
        self.`inputHint` = `inputHint`
    }
}

public struct PaneCommandsListParams: Codable, Sendable {
    public var `paneId`: Id
    public init(`paneId`: Id) {
        self.`paneId` = `paneId`
    }
}

public struct PaneCommandsListResult: Codable, Sendable {
    public var `paneId`: Id
    public var `items`: [AgentCommand]
    public init(`paneId`: Id, `items`: [AgentCommand]) {
        self.`paneId` = `paneId`
        self.`items` = `items`
    }
}

public struct PaneCommandsChangedEvent: Codable, Sendable {
    public var `eventId`: Decimal
    public var `at`: String
    public var `actor`: Actor?
    public var `paneId`: Id
    public init(`eventId`: Decimal, `at`: String, `actor`: Actor? = nil, `paneId`: Id) {
        self.`eventId` = `eventId`
        self.`at` = `at`
        self.`actor` = `actor`
        self.`paneId` = `paneId`
    }
}

public typealias SkillName = String

public enum SkillScope: String, Codable, Sendable, CaseIterable {
    case `user` = "user"
    case `workspace` = "workspace"
}

public struct Skill: Codable, Sendable {
    public var `name`: SkillName
    public var `scope`: SkillScope
    public var `workspaceId`: Id?
    public var `path`: String
    public var `description`: String?
    public var `allowedTools`: String?
    public var `revision`: String?
    public var `problem`: String?
    public init(`name`: SkillName, `scope`: SkillScope, `workspaceId`: Id? = nil, `path`: String, `description`: String? = nil, `allowedTools`: String? = nil, `revision`: String? = nil, `problem`: String? = nil) {
        self.`name` = `name`
        self.`scope` = `scope`
        self.`workspaceId` = `workspaceId`
        self.`path` = `path`
        self.`description` = `description`
        self.`allowedTools` = `allowedTools`
        self.`revision` = `revision`
        self.`problem` = `problem`
    }
}

public struct SkillsListParams: Codable, Sendable {
    public var `workspaceId`: Id?
    public init(`workspaceId`: Id? = nil) {
        self.`workspaceId` = `workspaceId`
    }
}

public struct SkillsListResult: Codable, Sendable {
    public var `items`: [Skill]
    public var `userDirectory`: String
    public var `workspaceDirectory`: String?
    public init(`items`: [Skill], `userDirectory`: String, `workspaceDirectory`: String? = nil) {
        self.`items` = `items`
        self.`userDirectory` = `userDirectory`
        self.`workspaceDirectory` = `workspaceDirectory`
    }
}

public struct SkillsReadParams: Codable, Sendable {
    public var `name`: SkillName
    public var `workspaceId`: Id?
    public init(`name`: SkillName, `workspaceId`: Id? = nil) {
        self.`name` = `name`
        self.`workspaceId` = `workspaceId`
    }
}

public struct SkillsReadResult: Codable, Sendable {
    public var `skill`: Skill
    public var `content`: String
    public init(`skill`: Skill, `content`: String) {
        self.`skill` = `skill`
        self.`content` = `content`
    }
}

public struct SkillsCreateParams: Codable, Sendable {
    public var `name`: SkillName
    public var `description`: String
    public var `instructions`: String?
    public var `workspaceId`: Id?
    public var `idempotencyKey`: Id
    public init(`name`: SkillName, `description`: String, `instructions`: String? = nil, `workspaceId`: Id? = nil, `idempotencyKey`: Id) {
        self.`name` = `name`
        self.`description` = `description`
        self.`instructions` = `instructions`
        self.`workspaceId` = `workspaceId`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct SkillsUpdateParams: Codable, Sendable {
    public var `name`: SkillName
    public var `content`: String
    public var `baseRevision`: String
    public var `workspaceId`: Id?
    public var `idempotencyKey`: Id
    public init(`name`: SkillName, `content`: String, `baseRevision`: String, `workspaceId`: Id? = nil, `idempotencyKey`: Id) {
        self.`name` = `name`
        self.`content` = `content`
        self.`baseRevision` = `baseRevision`
        self.`workspaceId` = `workspaceId`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct SkillsDeleteParams: Codable, Sendable {
    public var `name`: SkillName
    public var `workspaceId`: Id?
    public var `idempotencyKey`: Id
    public init(`name`: SkillName, `workspaceId`: Id? = nil, `idempotencyKey`: Id) {
        self.`name` = `name`
        self.`workspaceId` = `workspaceId`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct SkillMutationResult: Codable, Sendable {
    public var `skill`: Skill
    public init(`skill`: Skill) {
        self.`skill` = `skill`
    }
}

public struct SkillsDeleteResult: Codable, Sendable {
    public var `name`: SkillName
    public var `removed`: Bool
    public init(`name`: SkillName, `removed`: Bool) {
        self.`name` = `name`
        self.`removed` = `removed`
    }
}

public struct SkillsChangedEvent: Codable, Sendable {
    public var `scope`: SkillScope
    public var `workspaceId`: Id?
    public init(`scope`: SkillScope, `workspaceId`: Id? = nil) {
        self.`scope` = `scope`
        self.`workspaceId` = `workspaceId`
    }
}

public struct ProbeCapability: Codable, Sendable {
    public var `method`: String
    public var `result`: ProbeResult
    public var `checkedAt`: String
    public init(`method`: String, `result`: ProbeResult, `checkedAt`: String) {
        self.`method` = `method`
        self.`result` = `result`
        self.`checkedAt` = `checkedAt`
    }
}

public struct AuthMethod: Codable, Sendable {
    public var `id`: Id
    public var `name`: String
    public var `description`: String?
    public var `terminal`: Bool
    public init(`id`: Id, `name`: String, `description`: String? = nil, `terminal`: Bool) {
        self.`id` = `id`
        self.`name` = `name`
        self.`description` = `description`
        self.`terminal` = `terminal`
    }
}

public struct HarnessInfo: Codable, Sendable {
    public var `id`: Id
    public var `name`: String
    public var `available`: Bool
    public var `installed`: Bool?
    public var `version`: String?
    public var `fingerprint`: String?
    public var `capabilities`: [ProbeCapability]
    public var `options`: [ConfigOption]
    public var `authMethods`: [AuthMethod]
    public var `source`: HarnessSource?
    public var `setupState`: HarnessSetupState?
    public var `setupReason`: HarnessSetupReason?
    public var `lastReadyAtMs`: Decimal?
    public var `package`: String?
    public var `packageLocked`: Bool?
    public var `startsInTerminal`: Bool?
    public init(`id`: Id, `name`: String, `available`: Bool, `installed`: Bool? = nil, `version`: String? = nil, `fingerprint`: String? = nil, `capabilities`: [ProbeCapability], `options`: [ConfigOption], `authMethods`: [AuthMethod], `source`: HarnessSource? = nil, `setupState`: HarnessSetupState? = nil, `setupReason`: HarnessSetupReason? = nil, `lastReadyAtMs`: Decimal? = nil, `package`: String? = nil, `packageLocked`: Bool? = nil, `startsInTerminal`: Bool? = nil) {
        self.`id` = `id`
        self.`name` = `name`
        self.`available` = `available`
        self.`installed` = `installed`
        self.`version` = `version`
        self.`fingerprint` = `fingerprint`
        self.`capabilities` = `capabilities`
        self.`options` = `options`
        self.`authMethods` = `authMethods`
        self.`source` = `source`
        self.`setupState` = `setupState`
        self.`setupReason` = `setupReason`
        self.`lastReadyAtMs` = `lastReadyAtMs`
        self.`package` = `package`
        self.`packageLocked` = `packageLocked`
        self.`startsInTerminal` = `startsInTerminal`
    }
}

public struct ModelRefusal: Codable, Sendable {
    public var `reason`: String
    public var `observedAt`: String
    public init(`reason`: String, `observedAt`: String) {
        self.`reason` = `reason`
        self.`observedAt` = `observedAt`
    }
}

public struct ModelInfo: Codable, Sendable {
    public var `id`: Id
    public var `name`: String
    public var `description`: String?
    public var `observedRefusal`: ModelRefusal?
    public init(`id`: Id, `name`: String, `description`: String? = nil, `observedRefusal`: ModelRefusal? = nil) {
        self.`id` = `id`
        self.`name` = `name`
        self.`description` = `description`
        self.`observedRefusal` = `observedRefusal`
    }
}

public enum ModelListSource: String, Codable, Sendable, CaseIterable {
    case `not_probed` = "not_probed"
    case `native_session` = "native_session"
}

public struct HarnessLaunch: Codable, Sendable {
    public var `id`: Id
    public var `name`: String
    public var `command`: String
    public var `args`: [String]
    public var `version`: String
    public var `environment`: [HarnessEnvironmentVariable]?
    public init(`id`: Id, `name`: String, `command`: String, `args`: [String], `version`: String, `environment`: [HarnessEnvironmentVariable]? = nil) {
        self.`id` = `id`
        self.`name` = `name`
        self.`command` = `command`
        self.`args` = `args`
        self.`version` = `version`
        self.`environment` = `environment`
    }
}

public typealias HarnessConfiguration = [HarnessLaunch]

public struct ToolLocation: Codable, Sendable {
    public var `path`: String
    public var `line`: UInt32?
    public init(`path`: String, `line`: UInt32? = nil) {
        self.`path` = `path`
        self.`line` = `line`
    }
}

public struct ToolCall: Codable, Sendable {
    public var `toolCallId`: Id
    public var `title`: String
    public var `kind`: String?
    public var `status`: ToolStatus
    public var `content`: JsonValue?
    public var `locations`: [ToolLocation]
    public var `rawInput`: JsonValue?
    public var `rawOutput`: JsonValue?
    public init(`toolCallId`: Id, `title`: String, `kind`: String? = nil, `status`: ToolStatus, `content`: JsonValue? = nil, `locations`: [ToolLocation], `rawInput`: JsonValue? = nil, `rawOutput`: JsonValue? = nil) {
        self.`toolCallId` = `toolCallId`
        self.`title` = `title`
        self.`kind` = `kind`
        self.`status` = `status`
        self.`content` = `content`
        self.`locations` = `locations`
        self.`rawInput` = `rawInput`
        self.`rawOutput` = `rawOutput`
    }
}

public struct PlanEntry: Codable, Sendable {
    public var `content`: String
    public var `priority`: PlanPriority
    public var `status`: PlanStatus
    public init(`content`: String, `priority`: PlanPriority, `status`: PlanStatus) {
        self.`content` = `content`
        self.`priority` = `priority`
        self.`status` = `status`
    }
}

public struct TokenUsage: Codable, Sendable {
    public var `inputTokens`: Decimal?
    public var `outputTokens`: Decimal?
    public var `totalTokens`: Decimal
    public var `contextSize`: Decimal?
    public init(`inputTokens`: Decimal? = nil, `outputTokens`: Decimal? = nil, `totalTokens`: Decimal, `contextSize`: Decimal? = nil) {
        self.`inputTokens` = `inputTokens`
        self.`outputTokens` = `outputTokens`
        self.`totalTokens` = `totalTokens`
        self.`contextSize` = `contextSize`
    }
}

public struct TerminalOutput: Codable, Sendable {
    public var `terminalId`: Id
    public var `bytes`: ByteString
    public var `offset`: Decimal
    public var `truncated`: Bool
    public var `exitCode`: Int64?
    public init(`terminalId`: Id, `bytes`: ByteString, `offset`: Decimal, `truncated`: Bool, `exitCode`: Int64? = nil) {
        self.`terminalId` = `terminalId`
        self.`bytes` = `bytes`
        self.`offset` = `offset`
        self.`truncated` = `truncated`
        self.`exitCode` = `exitCode`
    }
}

public enum SubagentStatus: RawRepresentable, Codable, Hashable, Sendable, CaseIterable {
    case `running`
    case `completed`
    case `failed`
    case `cancelled`
    case `disconnected`
    /// A value a later engine sends: shown as it comes, never an error.
    case unknown(String)
    public static let allCases: [SubagentStatus] = [.`running`, .`completed`, .`failed`, .`cancelled`, .`disconnected`]
    /// Never fails: a value this build does not know is `unknown`.
    public init?(rawValue: String) {
        switch rawValue {
        case "running": self = .`running`
        case "completed": self = .`completed`
        case "failed": self = .`failed`
        case "cancelled": self = .`cancelled`
        case "disconnected": self = .`disconnected`
        default: self = .unknown(rawValue)
        }
    }
    public var rawValue: String {
        switch self {
        case .`running`: "running"
        case .`completed`: "completed"
        case .`failed`: "failed"
        case .`cancelled`: "cancelled"
        case .`disconnected`: "disconnected"
        case .unknown(let value): value
        }
    }
    public init(from decoder: any Decoder) throws {
        let text = try decoder.singleValueContainer().decode(String.self)
        self = SubagentStatus(rawValue: text) ?? .unknown(text)
    }
    public func encode(to encoder: any Encoder) throws {
        var container = encoder.singleValueContainer()
        try container.encode(rawValue)
    }
}

public struct SubagentRun: Codable, Sendable {
    public var `subagentId`: Id
    public var `name`: String
    public var `task`: String
    public var `status`: SubagentStatus
    public var `model`: String?
    public var `startedAt`: String?
    public var `finishedAt`: String?
    public var `summary`: String?
    public init(`subagentId`: Id, `name`: String, `task`: String, `status`: SubagentStatus, `model`: String? = nil, `startedAt`: String? = nil, `finishedAt`: String? = nil, `summary`: String? = nil) {
        self.`subagentId` = `subagentId`
        self.`name` = `name`
        self.`task` = `task`
        self.`status` = `status`
        self.`model` = `model`
        self.`startedAt` = `startedAt`
        self.`finishedAt` = `finishedAt`
        self.`summary` = `summary`
    }
}

public struct TranscriptMessage: Codable, Sendable {
    public var `localId`: Id
    public var `generation`: UInt32
    public var `seq`: Decimal
    public var `role`: TranscriptRole
    public var `kind`: TranscriptKind
    public var `text`: String
    public var `complete`: Bool
    public var `promptId`: Id?
    public var `tool`: ToolCall?
    public var `terminal`: TerminalOutput?
    public var `plan`: [PlanEntry]?
    public var `usage`: TokenUsage?
    public var `agentMessage`: AgentMessageSource?
    public var `subagent`: SubagentRun?
    public var `subagentId`: Id?
    public var `attachments`: [PromptAttachment]?
    public init(`localId`: Id, `generation`: UInt32, `seq`: Decimal, `role`: TranscriptRole, `kind`: TranscriptKind, `text`: String, `complete`: Bool, `promptId`: Id? = nil, `tool`: ToolCall? = nil, `terminal`: TerminalOutput? = nil, `plan`: [PlanEntry]? = nil, `usage`: TokenUsage? = nil, `agentMessage`: AgentMessageSource? = nil, `subagent`: SubagentRun? = nil, `subagentId`: Id? = nil, `attachments`: [PromptAttachment]? = nil) {
        self.`localId` = `localId`
        self.`generation` = `generation`
        self.`seq` = `seq`
        self.`role` = `role`
        self.`kind` = `kind`
        self.`text` = `text`
        self.`complete` = `complete`
        self.`promptId` = `promptId`
        self.`tool` = `tool`
        self.`terminal` = `terminal`
        self.`plan` = `plan`
        self.`usage` = `usage`
        self.`agentMessage` = `agentMessage`
        self.`subagent` = `subagent`
        self.`subagentId` = `subagentId`
        self.`attachments` = `attachments`
    }
}

public enum PromptAttachmentKind: String, Codable, Sendable, CaseIterable {
    case `image` = "image"
    case `audio` = "audio"
    case `text` = "text"
    case `file` = "file"
}

public struct PromptAttachment: Codable, Sendable {
    public var `kind`: PromptAttachmentKind
    public var `name`: String
    public var `mimeType`: String
    public var `bytes`: Decimal
    public var `attachmentId`: Id?
    public var `data`: String?
    public var `path`: String?
    public var `thumbnail`: String?
    public init(`kind`: PromptAttachmentKind, `name`: String, `mimeType`: String, `bytes`: Decimal, `attachmentId`: Id? = nil, `data`: String? = nil, `path`: String? = nil, `thumbnail`: String? = nil) {
        self.`kind` = `kind`
        self.`name` = `name`
        self.`mimeType` = `mimeType`
        self.`bytes` = `bytes`
        self.`attachmentId` = `attachmentId`
        self.`data` = `data`
        self.`path` = `path`
        self.`thumbnail` = `thumbnail`
    }
}

public struct AttachmentRef: Codable, Sendable {
    public var `attachmentId`: Id
    public var `mimeType`: String
    public var `name`: String
    public var `bytes`: Decimal
    public init(`attachmentId`: Id, `mimeType`: String, `name`: String, `bytes`: Decimal) {
        self.`attachmentId` = `attachmentId`
        self.`mimeType` = `mimeType`
        self.`name` = `name`
        self.`bytes` = `bytes`
    }
}

public struct PanePromptParams: Codable, Sendable {
    public var `paneId`: Id
    public var `text`: String
    public var `origin`: PromptOrigin?
    public var `attachments`: [PromptAttachment]?
    public var `idempotencyKey`: Id
    public init(`paneId`: Id, `text`: String, `origin`: PromptOrigin? = nil, `attachments`: [PromptAttachment]? = nil, `idempotencyKey`: Id) {
        self.`paneId` = `paneId`
        self.`text` = `text`
        self.`origin` = `origin`
        self.`attachments` = `attachments`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct PanePromptResult: Codable, Sendable {
    public var `promptId`: Id
    public var `queued`: Bool
    public init(`promptId`: Id, `queued`: Bool) {
        self.`promptId` = `promptId`
        self.`queued` = `queued`
    }
}

public struct PaneQueueListParams: Codable, Sendable {
    public var `paneId`: Id
    public var `cursor`: Id?
    public var `limit`: UInt32?
    public init(`paneId`: Id, `cursor`: Id? = nil, `limit`: UInt32? = nil) {
        self.`paneId` = `paneId`
        self.`cursor` = `cursor`
        self.`limit` = `limit`
    }
}

public struct PaneQueueListResult: Codable, Sendable {
    public var `items`: [PromptItem]
    public var `draft`: Bool
    public var `nextCursor`: Id?
    public var `paused`: Bool?
    public init(`items`: [PromptItem], `draft`: Bool, `nextCursor`: Id? = nil, `paused`: Bool? = nil) {
        self.`items` = `items`
        self.`draft` = `draft`
        self.`nextCursor` = `nextCursor`
        self.`paused` = `paused`
    }
}

public struct PaneQueueRemoveParams: Codable, Sendable {
    public var `paneId`: Id
    public var `promptId`: Id
    public var `idempotencyKey`: Id
    public init(`paneId`: Id, `promptId`: Id, `idempotencyKey`: Id) {
        self.`paneId` = `paneId`
        self.`promptId` = `promptId`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct PaneQueueRemoveResult: Codable, Sendable {
    public var `promptId`: Id
    public var `removed`: Bool
    public init(`promptId`: Id, `removed`: Bool) {
        self.`promptId` = `promptId`
        self.`removed` = `removed`
    }
}

public struct PaneCancelParams: Codable, Sendable {
    public var `paneId`: Id
    public var `idempotencyKey`: Id
    public init(`paneId`: Id, `idempotencyKey`: Id) {
        self.`paneId` = `paneId`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct PaneCancelResult: Codable, Sendable {
    public var `paneId`: Id
    public var `promptId`: Id?
    public var `cancelling`: Bool
    public init(`paneId`: Id, `promptId`: Id? = nil, `cancelling`: Bool) {
        self.`paneId` = `paneId`
        self.`promptId` = `promptId`
        self.`cancelling` = `cancelling`
    }
}

public struct PanePermissionAnswerParams: Codable, Sendable {
    public var `paneId`: Id
    public var `requestId`: Id
    public var `optionId`: Id
    public var `idempotencyKey`: Id
    public init(`paneId`: Id, `requestId`: Id, `optionId`: Id, `idempotencyKey`: Id) {
        self.`paneId` = `paneId`
        self.`requestId` = `requestId`
        self.`optionId` = `optionId`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct PanePermissionAnswerResult: Codable, Sendable {
    public var `requestId`: Id
    public var `result`: PermissionResult
    public var `optionId`: Id?
    public var `by`: DecisionBy
    public init(`requestId`: Id, `result`: PermissionResult, `optionId`: Id? = nil, `by`: DecisionBy) {
        self.`requestId` = `requestId`
        self.`result` = `result`
        self.`optionId` = `optionId`
        self.`by` = `by`
    }
}

public struct PaneElicitationAnswerParams: Codable, Sendable {
    public var `paneId`: Id
    public var `requestId`: Id
    public var `fields`: JsonValue?
    public var `cancel`: Bool?
    public var `idempotencyKey`: Id
    public init(`paneId`: Id, `requestId`: Id, `fields`: JsonValue? = nil, `cancel`: Bool? = nil, `idempotencyKey`: Id) {
        self.`paneId` = `paneId`
        self.`requestId` = `requestId`
        self.`fields` = `fields`
        self.`cancel` = `cancel`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct PaneElicitationAnswerResult: Codable, Sendable {
    public var `requestId`: Id
    public var `result`: ElicitationResult
    public var `by`: DecisionBy
    public init(`requestId`: Id, `result`: ElicitationResult, `by`: DecisionBy) {
        self.`requestId` = `requestId`
        self.`result` = `result`
        self.`by` = `by`
    }
}

public struct PaneConfigSetParams: Codable, Sendable {
    public var `paneId`: Id
    public var `configId`: Id
    public var `value`: ConfigValue
    public var `idempotencyKey`: Id
    public init(`paneId`: Id, `configId`: Id, `value`: ConfigValue, `idempotencyKey`: Id) {
        self.`paneId` = `paneId`
        self.`configId` = `configId`
        self.`value` = `value`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct PaneConfigSetResult: Codable, Sendable {
    public var `applied`: Bool
    public var `effective`: ConfigValue
    public var `sessionPreserved`: Bool
    public init(`applied`: Bool, `effective`: ConfigValue, `sessionPreserved`: Bool) {
        self.`applied` = `applied`
        self.`effective` = `effective`
        self.`sessionPreserved` = `sessionPreserved`
    }
}

public struct PaneSessionResetParams: Codable, Sendable {
    public var `paneId`: Id
    public var `idempotencyKey`: Id
    public init(`paneId`: Id, `idempotencyKey`: Id) {
        self.`paneId` = `paneId`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct PaneSessionResetResult: Codable, Sendable {
    public var `paneId`: Id
    public init(`paneId`: Id) {
        self.`paneId` = `paneId`
    }
}

public struct PaneHarnessSwitchParams: Codable, Sendable {
    public var `paneId`: Id
    public var `harness`: Id
    public var `model`: String?
    public var `effort`: String?
    public var `acknowledgedPackage`: String?
    public var `idempotencyKey`: Id
    public init(`paneId`: Id, `harness`: Id, `model`: String? = nil, `effort`: String? = nil, `acknowledgedPackage`: String? = nil, `idempotencyKey`: Id) {
        self.`paneId` = `paneId`
        self.`harness` = `harness`
        self.`model` = `model`
        self.`effort` = `effort`
        self.`acknowledgedPackage` = `acknowledgedPackage`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct PaneHarnessSwitchResult: Codable, Sendable {
    public var `paneId`: Id
    public var `fromHarness`: Id
    public var `toHarness`: Id
    public var `newSessionId`: Id
    public var `markerSeq`: Decimal
    public init(`paneId`: Id, `fromHarness`: Id, `toHarness`: Id, `newSessionId`: Id, `markerSeq`: Decimal) {
        self.`paneId` = `paneId`
        self.`fromHarness` = `fromHarness`
        self.`toHarness` = `toHarness`
        self.`newSessionId` = `newSessionId`
        self.`markerSeq` = `markerSeq`
    }
}

public struct PaneHarnessSwitchStartedEvent: Codable, Sendable {
    public var `eventId`: Decimal
    public var `at`: String
    public var `actor`: Actor?
    public var `paneId`: Id
    public var `fromHarness`: Id
    public var `toHarness`: Id
    public init(`eventId`: Decimal, `at`: String, `actor`: Actor? = nil, `paneId`: Id, `fromHarness`: Id, `toHarness`: Id) {
        self.`eventId` = `eventId`
        self.`at` = `at`
        self.`actor` = `actor`
        self.`paneId` = `paneId`
        self.`fromHarness` = `fromHarness`
        self.`toHarness` = `toHarness`
    }
}

public struct PaneHarnessSwitchDoneEvent: Codable, Sendable {
    public var `eventId`: Decimal
    public var `at`: String
    public var `actor`: Actor?
    public var `paneId`: Id
    public var `fromHarness`: Id
    public var `toHarness`: Id
    public var `newSessionId`: Id
    public var `markerSeq`: Decimal
    public init(`eventId`: Decimal, `at`: String, `actor`: Actor? = nil, `paneId`: Id, `fromHarness`: Id, `toHarness`: Id, `newSessionId`: Id, `markerSeq`: Decimal) {
        self.`eventId` = `eventId`
        self.`at` = `at`
        self.`actor` = `actor`
        self.`paneId` = `paneId`
        self.`fromHarness` = `fromHarness`
        self.`toHarness` = `toHarness`
        self.`newSessionId` = `newSessionId`
        self.`markerSeq` = `markerSeq`
    }
}

public struct PaneHarnessSwitchFailedEvent: Codable, Sendable {
    public var `eventId`: Decimal
    public var `at`: String
    public var `actor`: Actor?
    public var `paneId`: Id
    public var `fromHarness`: Id
    public var `toHarness`: Id
    public var `reason`: String
    public var `restored`: Bool
    public init(`eventId`: Decimal, `at`: String, `actor`: Actor? = nil, `paneId`: Id, `fromHarness`: Id, `toHarness`: Id, `reason`: String, `restored`: Bool) {
        self.`eventId` = `eventId`
        self.`at` = `at`
        self.`actor` = `actor`
        self.`paneId` = `paneId`
        self.`fromHarness` = `fromHarness`
        self.`toHarness` = `toHarness`
        self.`reason` = `reason`
        self.`restored` = `restored`
    }
}

public struct PaneAuthStartParams: Codable, Sendable {
    public var `paneId`: Id
    public var `authMethodId`: Id?
    public var `idempotencyKey`: Id
    public init(`paneId`: Id, `authMethodId`: Id? = nil, `idempotencyKey`: Id) {
        self.`paneId` = `paneId`
        self.`authMethodId` = `authMethodId`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct PaneAuthStartResult: Codable, Sendable {
    public var `paneId`: Id
    public var `terminalPaneId`: Id?
    public init(`paneId`: Id, `terminalPaneId`: Id? = nil) {
        self.`paneId` = `paneId`
        self.`terminalPaneId` = `terminalPaneId`
    }
}

public struct PaneAuthCancelParams: Codable, Sendable {
    public var `paneId`: Id
    public var `idempotencyKey`: Id
    public init(`paneId`: Id, `idempotencyKey`: Id) {
        self.`paneId` = `paneId`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct PaneAuthCancelResult: Codable, Sendable {
    public var `paneId`: Id
    public init(`paneId`: Id) {
        self.`paneId` = `paneId`
    }
}

public struct PaneAuthLogoutParams: Codable, Sendable {
    public var `paneId`: Id
    public var `idempotencyKey`: Id
    public init(`paneId`: Id, `idempotencyKey`: Id) {
        self.`paneId` = `paneId`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct PaneAuthLogoutResult: Codable, Sendable {
    public var `paneId`: Id
    public init(`paneId`: Id) {
        self.`paneId` = `paneId`
    }
}

public struct PaneTranscriptParams: Codable, Sendable {
    public var `paneId`: Id
    public var `before`: Decimal?
    public var `limit`: UInt32?
    public init(`paneId`: Id, `before`: Decimal? = nil, `limit`: UInt32? = nil) {
        self.`paneId` = `paneId`
        self.`before` = `before`
        self.`limit` = `limit`
    }
}

public struct PaneTranscriptResult: Codable, Sendable {
    public var `items`: [TranscriptMessage]
    public var `nextCursor`: Decimal?
    public init(`items`: [TranscriptMessage], `nextCursor`: Decimal? = nil) {
        self.`items` = `items`
        self.`nextCursor` = `nextCursor`
    }
}

public struct PaneDraftParams: Codable, Sendable {
    public var `paneId`: Id
    public var `active`: Bool
    public var `idempotencyKey`: Id
    public init(`paneId`: Id, `active`: Bool, `idempotencyKey`: Id) {
        self.`paneId` = `paneId`
        self.`active` = `active`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct PaneDraftResult: Codable, Sendable {
    public var `active`: Bool
    public init(`active`: Bool) {
        self.`active` = `active`
    }
}

public struct HarnessListParams: Codable, Sendable {
    public var `cursor`: Id?
    public var `limit`: UInt32?
    public var `rescan`: Bool?
    public init(`cursor`: Id? = nil, `limit`: UInt32? = nil, `rescan`: Bool? = nil) {
        self.`cursor` = `cursor`
        self.`limit` = `limit`
        self.`rescan` = `rescan`
    }
}

public struct HarnessListResult: Codable, Sendable {
    public var `items`: [HarnessInfo]
    public var `nextCursor`: Id?
    public var `environmentIssue`: HarnessEnvironmentIssue?
    public init(`items`: [HarnessInfo], `nextCursor`: Id? = nil, `environmentIssue`: HarnessEnvironmentIssue? = nil) {
        self.`items` = `items`
        self.`nextCursor` = `nextCursor`
        self.`environmentIssue` = `environmentIssue`
    }
}

public struct HarnessCustomListParams: Codable, Sendable {

    public init() {

    }
}

public struct HarnessCustomListResult: Codable, Sendable {
    public var `items`: [HarnessLaunch]
    public init(`items`: [HarnessLaunch]) {
        self.`items` = `items`
    }
}

public struct HarnessCustomCreateParams: Codable, Sendable {
    public var `harness`: HarnessLaunch
    public var `idempotencyKey`: Id
    public init(`harness`: HarnessLaunch, `idempotencyKey`: Id) {
        self.`harness` = `harness`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct HarnessCustomUpdateParams: Codable, Sendable {
    public var `harness`: HarnessLaunch
    public var `idempotencyKey`: Id
    public init(`harness`: HarnessLaunch, `idempotencyKey`: Id) {
        self.`harness` = `harness`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct HarnessCustomMutationResult: Codable, Sendable {
    public var `harness`: HarnessLaunch
    public init(`harness`: HarnessLaunch) {
        self.`harness` = `harness`
    }
}

public struct HarnessCustomRemoveParams: Codable, Sendable {
    public var `harnessId`: Id
    public var `idempotencyKey`: Id
    public init(`harnessId`: Id, `idempotencyKey`: Id) {
        self.`harnessId` = `harnessId`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct HarnessCustomRemoveResult: Codable, Sendable {
    public var `harnessId`: Id
    public var `removed`: Bool
    public init(`harnessId`: Id, `removed`: Bool) {
        self.`harnessId` = `harnessId`
        self.`removed` = `removed`
    }
}

public struct ModelListParams: Codable, Sendable {
    public var `harness`: Id
    public var `paneId`: Id?
    public var `cursor`: Id?
    public var `limit`: UInt32?
    public init(`harness`: Id, `paneId`: Id? = nil, `cursor`: Id? = nil, `limit`: UInt32? = nil) {
        self.`harness` = `harness`
        self.`paneId` = `paneId`
        self.`cursor` = `cursor`
        self.`limit` = `limit`
    }
}

public struct ModelListResult: Codable, Sendable {
    public var `items`: [ModelInfo]
    public var `options`: [ConfigOption]
    public var `source`: ModelListSource
    public var `nextCursor`: Id?
    public init(`items`: [ModelInfo], `options`: [ConfigOption], `source`: ModelListSource, `nextCursor`: Id? = nil) {
        self.`items` = `items`
        self.`options` = `options`
        self.`source` = `source`
        self.`nextCursor` = `nextCursor`
    }
}

public struct PaneSessionResetEvent: Codable, Sendable {
    public var `eventId`: Decimal
    public var `at`: String
    public var `actor`: Actor?
    public var `paneId`: Id
    public var `generation`: UInt32
    public init(`eventId`: Decimal, `at`: String, `actor`: Actor? = nil, `paneId`: Id, `generation`: UInt32) {
        self.`eventId` = `eventId`
        self.`at` = `at`
        self.`actor` = `actor`
        self.`paneId` = `paneId`
        self.`generation` = `generation`
    }
}

public struct PaneSessionStartedEvent: Codable, Sendable {
    public var `eventId`: Decimal
    public var `at`: String
    public var `actor`: Actor?
    public var `paneId`: Id
    public var `harness`: Id
    public var `version`: String
    public var `sessionId`: Id
    public var `generation`: UInt32
    public var `options`: [ConfigOption]
    public init(`eventId`: Decimal, `at`: String, `actor`: Actor? = nil, `paneId`: Id, `harness`: Id, `version`: String, `sessionId`: Id, `generation`: UInt32, `options`: [ConfigOption]) {
        self.`eventId` = `eventId`
        self.`at` = `at`
        self.`actor` = `actor`
        self.`paneId` = `paneId`
        self.`harness` = `harness`
        self.`version` = `version`
        self.`sessionId` = `sessionId`
        self.`generation` = `generation`
        self.`options` = `options`
    }
}

public struct PaneTurnEndedEvent: Codable, Sendable {
    public var `eventId`: Decimal
    public var `at`: String
    public var `actor`: Actor?
    public var `paneId`: Id
    public var `promptId`: Id
    public var `stopReason`: TurnStopReason
    public init(`eventId`: Decimal, `at`: String, `actor`: Actor? = nil, `paneId`: Id, `promptId`: Id, `stopReason`: TurnStopReason) {
        self.`eventId` = `eventId`
        self.`at` = `at`
        self.`actor` = `actor`
        self.`paneId` = `paneId`
        self.`promptId` = `promptId`
        self.`stopReason` = `stopReason`
    }
}

public struct PaneQueuedEvent: Codable, Sendable {
    public var `eventId`: Decimal
    public var `at`: String
    public var `actor`: Actor?
    public var `paneId`: Id
    public var `n`: UInt32
    public var `promptIds`: [Id]
    public var `draft`: Bool
    public var `agentMessage`: AgentMessageSource?
    public var `paneName`: String?
    public init(`eventId`: Decimal, `at`: String, `actor`: Actor? = nil, `paneId`: Id, `n`: UInt32, `promptIds`: [Id], `draft`: Bool, `agentMessage`: AgentMessageSource? = nil, `paneName`: String? = nil) {
        self.`eventId` = `eventId`
        self.`at` = `at`
        self.`actor` = `actor`
        self.`paneId` = `paneId`
        self.`n` = `n`
        self.`promptIds` = `promptIds`
        self.`draft` = `draft`
        self.`agentMessage` = `agentMessage`
        self.`paneName` = `paneName`
    }
}

public struct PanePermissionRequestedEvent: Codable, Sendable {
    public var `eventId`: Decimal
    public var `at`: String
    public var `actor`: Actor?
    public var `paneId`: Id
    public var `requestId`: Id
    public var `generation`: UInt32
    public var `promptId`: Id
    public var `title`: String
    public var `detail`: String
    public var `presentation`: PermissionPresentation?
    public var `options`: [PermissionOption]
    public var `expiresAt`: String
    public var `kind`: PermissionRequestKind?
    public var `domain`: String?
    public init(`eventId`: Decimal, `at`: String, `actor`: Actor? = nil, `paneId`: Id, `requestId`: Id, `generation`: UInt32, `promptId`: Id, `title`: String, `detail`: String, `presentation`: PermissionPresentation? = nil, `options`: [PermissionOption], `expiresAt`: String, `kind`: PermissionRequestKind? = nil, `domain`: String? = nil) {
        self.`eventId` = `eventId`
        self.`at` = `at`
        self.`actor` = `actor`
        self.`paneId` = `paneId`
        self.`requestId` = `requestId`
        self.`generation` = `generation`
        self.`promptId` = `promptId`
        self.`title` = `title`
        self.`detail` = `detail`
        self.`presentation` = `presentation`
        self.`options` = `options`
        self.`expiresAt` = `expiresAt`
        self.`kind` = `kind`
        self.`domain` = `domain`
    }
}

public struct PanePermissionAnsweredEvent: Codable, Sendable {
    public var `eventId`: Decimal
    public var `at`: String
    public var `actor`: Actor?
    public var `paneId`: Id
    public var `requestId`: Id
    public var `result`: PermissionResult
    public var `optionId`: Id?
    public var `by`: DecisionBy
    public init(`eventId`: Decimal, `at`: String, `actor`: Actor? = nil, `paneId`: Id, `requestId`: Id, `result`: PermissionResult, `optionId`: Id? = nil, `by`: DecisionBy) {
        self.`eventId` = `eventId`
        self.`at` = `at`
        self.`actor` = `actor`
        self.`paneId` = `paneId`
        self.`requestId` = `requestId`
        self.`result` = `result`
        self.`optionId` = `optionId`
        self.`by` = `by`
    }
}

public struct PaneElicitationRequestedEvent: Codable, Sendable {
    public var `eventId`: Decimal
    public var `at`: String
    public var `actor`: Actor?
    public var `paneId`: Id
    public var `requestId`: Id
    public var `generation`: UInt32
    public var `promptId`: Id
    public var `title`: String
    public var `schema`: JsonValue
    public var `expiresAt`: String
    public init(`eventId`: Decimal, `at`: String, `actor`: Actor? = nil, `paneId`: Id, `requestId`: Id, `generation`: UInt32, `promptId`: Id, `title`: String, `schema`: JsonValue, `expiresAt`: String) {
        self.`eventId` = `eventId`
        self.`at` = `at`
        self.`actor` = `actor`
        self.`paneId` = `paneId`
        self.`requestId` = `requestId`
        self.`generation` = `generation`
        self.`promptId` = `promptId`
        self.`title` = `title`
        self.`schema` = `schema`
        self.`expiresAt` = `expiresAt`
    }
}

public struct PaneElicitationAnsweredEvent: Codable, Sendable {
    public var `eventId`: Decimal
    public var `at`: String
    public var `actor`: Actor?
    public var `paneId`: Id
    public var `requestId`: Id
    public var `result`: ElicitationResult
    public var `by`: DecisionBy
    public init(`eventId`: Decimal, `at`: String, `actor`: Actor? = nil, `paneId`: Id, `requestId`: Id, `result`: ElicitationResult, `by`: DecisionBy) {
        self.`eventId` = `eventId`
        self.`at` = `at`
        self.`actor` = `actor`
        self.`paneId` = `paneId`
        self.`requestId` = `requestId`
        self.`result` = `result`
        self.`by` = `by`
    }
}

public struct PaneConfigChangingEvent: Codable, Sendable {
    public var `eventId`: Decimal
    public var `at`: String
    public var `actor`: Actor?
    public var `paneId`: Id
    public var `configId`: Id
    public var `value`: ConfigValue
    public var `operationId`: Id
    public init(`eventId`: Decimal, `at`: String, `actor`: Actor? = nil, `paneId`: Id, `configId`: Id, `value`: ConfigValue, `operationId`: Id) {
        self.`eventId` = `eventId`
        self.`at` = `at`
        self.`actor` = `actor`
        self.`paneId` = `paneId`
        self.`configId` = `configId`
        self.`value` = `value`
        self.`operationId` = `operationId`
    }
}

public struct PaneConfigChangedEvent: Codable, Sendable {
    public var `eventId`: Decimal
    public var `at`: String
    public var `actor`: Actor?
    public var `paneId`: Id
    public var `configId`: Id
    public var `value`: ConfigValue
    public var `options`: [ConfigOption]
    public var `sessionPreserved`: Bool
    public init(`eventId`: Decimal, `at`: String, `actor`: Actor? = nil, `paneId`: Id, `configId`: Id, `value`: ConfigValue, `options`: [ConfigOption], `sessionPreserved`: Bool) {
        self.`eventId` = `eventId`
        self.`at` = `at`
        self.`actor` = `actor`
        self.`paneId` = `paneId`
        self.`configId` = `configId`
        self.`value` = `value`
        self.`options` = `options`
        self.`sessionPreserved` = `sessionPreserved`
    }
}

public struct PaneConfigFailedEvent: Codable, Sendable {
    public var `eventId`: Decimal
    public var `at`: String
    public var `actor`: Actor?
    public var `paneId`: Id
    public var `configId`: Id
    public var `value`: ConfigValue
    public var `reason`: String
    public init(`eventId`: Decimal, `at`: String, `actor`: Actor? = nil, `paneId`: Id, `configId`: Id, `value`: ConfigValue, `reason`: String) {
        self.`eventId` = `eventId`
        self.`at` = `at`
        self.`actor` = `actor`
        self.`paneId` = `paneId`
        self.`configId` = `configId`
        self.`value` = `value`
        self.`reason` = `reason`
    }
}

public struct PaneSessionLostEvent: Codable, Sendable {
    public var `eventId`: Decimal
    public var `at`: String
    public var `actor`: Actor?
    public var `paneId`: Id
    public var `reason`: String
    public var `recovery`: SessionRecovery
    public init(`eventId`: Decimal, `at`: String, `actor`: Actor? = nil, `paneId`: Id, `reason`: String, `recovery`: SessionRecovery) {
        self.`eventId` = `eventId`
        self.`at` = `at`
        self.`actor` = `actor`
        self.`paneId` = `paneId`
        self.`reason` = `reason`
        self.`recovery` = `recovery`
    }
}

public struct PaneNeedsLoginEvent: Codable, Sendable {
    public var `eventId`: Decimal
    public var `at`: String
    public var `actor`: Actor?
    public var `paneId`: Id
    public var `harness`: Id
    public var `authMethods`: [AuthMethod]
    public init(`eventId`: Decimal, `at`: String, `actor`: Actor? = nil, `paneId`: Id, `harness`: Id, `authMethods`: [AuthMethod]) {
        self.`eventId` = `eventId`
        self.`at` = `at`
        self.`actor` = `actor`
        self.`paneId` = `paneId`
        self.`harness` = `harness`
        self.`authMethods` = `authMethods`
    }
}

public struct PaneAuthFinishedEvent: Codable, Sendable {
    public var `eventId`: Decimal
    public var `at`: String
    public var `actor`: Actor?
    public var `paneId`: Id
    public var `ok`: Bool
    public var `reason`: String?
    public init(`eventId`: Decimal, `at`: String, `actor`: Actor? = nil, `paneId`: Id, `ok`: Bool, `reason`: String? = nil) {
        self.`eventId` = `eventId`
        self.`at` = `at`
        self.`actor` = `actor`
        self.`paneId` = `paneId`
        self.`ok` = `ok`
        self.`reason` = `reason`
    }
}

public enum AgentMessageUpdateKind: String, Codable, Sendable, CaseIterable {
    case `agent_message_chunk` = "agent_message_chunk"
    case `system_message` = "system_message"
}

public struct AgentMessageUpdate: Codable, Sendable {
    public var `eventId`: Decimal
    public var `at`: String
    public var `actor`: Actor?
    public var `paneId`: Id
    public var `kind`: AgentMessageUpdateKind
    public var `generation`: UInt32
    public var `seq`: Decimal
    public var `localId`: Id
    public var `text`: String
    public var `complete`: Bool
    public var `subagentId`: Id?
    public init(`eventId`: Decimal, `at`: String, `actor`: Actor? = nil, `paneId`: Id, `kind`: AgentMessageUpdateKind, `generation`: UInt32, `seq`: Decimal, `localId`: Id, `text`: String, `complete`: Bool, `subagentId`: Id? = nil) {
        self.`eventId` = `eventId`
        self.`at` = `at`
        self.`actor` = `actor`
        self.`paneId` = `paneId`
        self.`kind` = `kind`
        self.`generation` = `generation`
        self.`seq` = `seq`
        self.`localId` = `localId`
        self.`text` = `text`
        self.`complete` = `complete`
        self.`subagentId` = `subagentId`
    }
}

public enum AgentThoughtUpdateKind: String, Codable, Sendable, CaseIterable {
    case `agent_thought_chunk` = "agent_thought_chunk"
}

public struct AgentThoughtUpdate: Codable, Sendable {
    public var `eventId`: Decimal
    public var `at`: String
    public var `actor`: Actor?
    public var `paneId`: Id
    public var `kind`: AgentThoughtUpdateKind
    public var `generation`: UInt32
    public var `seq`: Decimal
    public var `localId`: Id
    public var `text`: String
    public var `complete`: Bool
    public var `subagentId`: Id?
    public init(`eventId`: Decimal, `at`: String, `actor`: Actor? = nil, `paneId`: Id, `kind`: AgentThoughtUpdateKind, `generation`: UInt32, `seq`: Decimal, `localId`: Id, `text`: String, `complete`: Bool, `subagentId`: Id? = nil) {
        self.`eventId` = `eventId`
        self.`at` = `at`
        self.`actor` = `actor`
        self.`paneId` = `paneId`
        self.`kind` = `kind`
        self.`generation` = `generation`
        self.`seq` = `seq`
        self.`localId` = `localId`
        self.`text` = `text`
        self.`complete` = `complete`
        self.`subagentId` = `subagentId`
    }
}

public enum ToolCallUpdateKind: String, Codable, Sendable, CaseIterable {
    case `tool_call` = "tool_call"
}

public struct ToolCallUpdate: Codable, Sendable {
    public var `eventId`: Decimal
    public var `at`: String
    public var `actor`: Actor?
    public var `paneId`: Id
    public var `kind`: ToolCallUpdateKind
    public var `generation`: UInt32
    public var `seq`: Decimal
    public var `localId`: Id
    public var `tool`: ToolCall
    public var `subagentId`: Id?
    public init(`eventId`: Decimal, `at`: String, `actor`: Actor? = nil, `paneId`: Id, `kind`: ToolCallUpdateKind, `generation`: UInt32, `seq`: Decimal, `localId`: Id, `tool`: ToolCall, `subagentId`: Id? = nil) {
        self.`eventId` = `eventId`
        self.`at` = `at`
        self.`actor` = `actor`
        self.`paneId` = `paneId`
        self.`kind` = `kind`
        self.`generation` = `generation`
        self.`seq` = `seq`
        self.`localId` = `localId`
        self.`tool` = `tool`
        self.`subagentId` = `subagentId`
    }
}

public enum ToolProgressUpdateKind: String, Codable, Sendable, CaseIterable {
    case `tool_call_update` = "tool_call_update"
}

public struct ToolProgressUpdate: Codable, Sendable {
    public var `eventId`: Decimal
    public var `at`: String
    public var `actor`: Actor?
    public var `paneId`: Id
    public var `kind`: ToolProgressUpdateKind
    public var `generation`: UInt32
    public var `seq`: Decimal
    public var `localId`: Id
    public var `tool`: ToolCall
    public var `subagentId`: Id?
    public init(`eventId`: Decimal, `at`: String, `actor`: Actor? = nil, `paneId`: Id, `kind`: ToolProgressUpdateKind, `generation`: UInt32, `seq`: Decimal, `localId`: Id, `tool`: ToolCall, `subagentId`: Id? = nil) {
        self.`eventId` = `eventId`
        self.`at` = `at`
        self.`actor` = `actor`
        self.`paneId` = `paneId`
        self.`kind` = `kind`
        self.`generation` = `generation`
        self.`seq` = `seq`
        self.`localId` = `localId`
        self.`tool` = `tool`
        self.`subagentId` = `subagentId`
    }
}

public enum PlanUpdateKind: String, Codable, Sendable, CaseIterable {
    case `plan` = "plan"
}

public struct PlanUpdate: Codable, Sendable {
    public var `eventId`: Decimal
    public var `at`: String
    public var `actor`: Actor?
    public var `paneId`: Id
    public var `kind`: PlanUpdateKind
    public var `generation`: UInt32
    public var `seq`: Decimal
    public var `localId`: Id
    public var `entries`: [PlanEntry]
    public var `subagentId`: Id?
    public init(`eventId`: Decimal, `at`: String, `actor`: Actor? = nil, `paneId`: Id, `kind`: PlanUpdateKind, `generation`: UInt32, `seq`: Decimal, `localId`: Id, `entries`: [PlanEntry], `subagentId`: Id? = nil) {
        self.`eventId` = `eventId`
        self.`at` = `at`
        self.`actor` = `actor`
        self.`paneId` = `paneId`
        self.`kind` = `kind`
        self.`generation` = `generation`
        self.`seq` = `seq`
        self.`localId` = `localId`
        self.`entries` = `entries`
        self.`subagentId` = `subagentId`
    }
}

public enum SubagentUpdateKind: String, Codable, Sendable, CaseIterable {
    case `subagent` = "subagent"
}

public struct SubagentUpdate: Codable, Sendable {
    public var `eventId`: Decimal
    public var `at`: String
    public var `actor`: Actor?
    public var `paneId`: Id
    public var `kind`: SubagentUpdateKind
    public var `generation`: UInt32
    public var `seq`: Decimal
    public var `localId`: Id
    public var `subagent`: SubagentRun
    public var `subagentId`: Id?
    public init(`eventId`: Decimal, `at`: String, `actor`: Actor? = nil, `paneId`: Id, `kind`: SubagentUpdateKind, `generation`: UInt32, `seq`: Decimal, `localId`: Id, `subagent`: SubagentRun, `subagentId`: Id? = nil) {
        self.`eventId` = `eventId`
        self.`at` = `at`
        self.`actor` = `actor`
        self.`paneId` = `paneId`
        self.`kind` = `kind`
        self.`generation` = `generation`
        self.`seq` = `seq`
        self.`localId` = `localId`
        self.`subagent` = `subagent`
        self.`subagentId` = `subagentId`
    }
}

public enum UsageUpdateKind: String, Codable, Sendable, CaseIterable {
    case `usage` = "usage"
}

public struct UsageUpdate: Codable, Sendable {
    public var `eventId`: Decimal
    public var `at`: String
    public var `actor`: Actor?
    public var `paneId`: Id
    public var `kind`: UsageUpdateKind
    public var `generation`: UInt32
    public var `seq`: Decimal
    public var `localId`: Id
    public var `usage`: TokenUsage
    public init(`eventId`: Decimal, `at`: String, `actor`: Actor? = nil, `paneId`: Id, `kind`: UsageUpdateKind, `generation`: UInt32, `seq`: Decimal, `localId`: Id, `usage`: TokenUsage) {
        self.`eventId` = `eventId`
        self.`at` = `at`
        self.`actor` = `actor`
        self.`paneId` = `paneId`
        self.`kind` = `kind`
        self.`generation` = `generation`
        self.`seq` = `seq`
        self.`localId` = `localId`
        self.`usage` = `usage`
    }
}

public enum TerminalOutputUpdateKind: String, Codable, Sendable, CaseIterable {
    case `terminal_output` = "terminal_output"
}

public struct TerminalOutputUpdate: Codable, Sendable {
    public var `eventId`: Decimal
    public var `at`: String
    public var `actor`: Actor?
    public var `paneId`: Id
    public var `kind`: TerminalOutputUpdateKind
    public var `generation`: UInt32
    public var `seq`: Decimal
    public var `localId`: Id
    public var `terminalId`: Id
    public var `bytes`: ByteString
    public var `offset`: Decimal
    public var `truncated`: Bool
    public var `exitCode`: Int64?
    public init(`eventId`: Decimal, `at`: String, `actor`: Actor? = nil, `paneId`: Id, `kind`: TerminalOutputUpdateKind, `generation`: UInt32, `seq`: Decimal, `localId`: Id, `terminalId`: Id, `bytes`: ByteString, `offset`: Decimal, `truncated`: Bool, `exitCode`: Int64? = nil) {
        self.`eventId` = `eventId`
        self.`at` = `at`
        self.`actor` = `actor`
        self.`paneId` = `paneId`
        self.`kind` = `kind`
        self.`generation` = `generation`
        self.`seq` = `seq`
        self.`localId` = `localId`
        self.`terminalId` = `terminalId`
        self.`bytes` = `bytes`
        self.`offset` = `offset`
        self.`truncated` = `truncated`
        self.`exitCode` = `exitCode`
    }
}

public enum ConfigOptionUpdateKind: String, Codable, Sendable, CaseIterable {
    case `config_option_update` = "config_option_update"
}

public struct ConfigOptionUpdate: Codable, Sendable {
    public var `eventId`: Decimal
    public var `at`: String
    public var `actor`: Actor?
    public var `paneId`: Id
    public var `kind`: ConfigOptionUpdateKind
    public var `generation`: UInt32
    public var `seq`: Decimal
    public var `localId`: Id
    public var `options`: [ConfigOption]
    public var `text`: String?
    public init(`eventId`: Decimal, `at`: String, `actor`: Actor? = nil, `paneId`: Id, `kind`: ConfigOptionUpdateKind, `generation`: UInt32, `seq`: Decimal, `localId`: Id, `options`: [ConfigOption], `text`: String? = nil) {
        self.`eventId` = `eventId`
        self.`at` = `at`
        self.`actor` = `actor`
        self.`paneId` = `paneId`
        self.`kind` = `kind`
        self.`generation` = `generation`
        self.`seq` = `seq`
        self.`localId` = `localId`
        self.`options` = `options`
        self.`text` = `text`
    }
}

public enum PaneUpdateEvent: Codable, Sendable {
    case v0(AgentMessageUpdate)
    case v1(AgentThoughtUpdate)
    case v2(ToolCallUpdate)
    case v3(ToolProgressUpdate)
    case v4(PlanUpdate)
    case v5(UsageUpdate)
    case v6(TerminalOutputUpdate)
    case v7(ConfigOptionUpdate)
    case v8(SubagentUpdate)
    public init(from decoder: any Decoder) throws {
        let container = try decoder.singleValueContainer()
        if let value = try? container.decode(AgentMessageUpdate.self) { self = .v0(value); return }
        if let value = try? container.decode(AgentThoughtUpdate.self) { self = .v1(value); return }
        if let value = try? container.decode(ToolCallUpdate.self) { self = .v2(value); return }
        if let value = try? container.decode(ToolProgressUpdate.self) { self = .v3(value); return }
        if let value = try? container.decode(PlanUpdate.self) { self = .v4(value); return }
        if let value = try? container.decode(UsageUpdate.self) { self = .v5(value); return }
        if let value = try? container.decode(TerminalOutputUpdate.self) { self = .v6(value); return }
        if let value = try? container.decode(ConfigOptionUpdate.self) { self = .v7(value); return }
        if let value = try? container.decode(SubagentUpdate.self) { self = .v8(value); return }
        throw DecodingError.dataCorruptedError(in: container, debugDescription: "No matching PaneUpdateEvent variant")
    }
    public func encode(to encoder: any Encoder) throws {
        var container = encoder.singleValueContainer()
        switch self {
        case .v0(let value): try container.encode(value)
        case .v1(let value): try container.encode(value)
        case .v2(let value): try container.encode(value)
        case .v3(let value): try container.encode(value)
        case .v4(let value): try container.encode(value)
        case .v5(let value): try container.encode(value)
        case .v6(let value): try container.encode(value)
        case .v7(let value): try container.encode(value)
        case .v8(let value): try container.encode(value)
        }
    }
}

public struct AttentionItem: Codable, Sendable {
    public var `attentionId`: Id
    public var `paneId`: Id
    public var `requestId`: Id?
    public var `message`: String
    public var `createdAt`: String
    public init(`attentionId`: Id, `paneId`: Id, `requestId`: Id? = nil, `message`: String, `createdAt`: String) {
        self.`attentionId` = `attentionId`
        self.`paneId` = `paneId`
        self.`requestId` = `requestId`
        self.`message` = `message`
        self.`createdAt` = `createdAt`
    }
}

public struct AttentionChangedEvent: Codable, Sendable {
    public var `eventId`: Decimal
    public var `at`: String
    public var `actor`: Actor?
    public var `workspaceId`: Id
    public var `count`: UInt32
    public var `items`: [AttentionItem]
    public init(`eventId`: Decimal, `at`: String, `actor`: Actor? = nil, `workspaceId`: Id, `count`: UInt32, `items`: [AttentionItem]) {
        self.`eventId` = `eventId`
        self.`at` = `at`
        self.`actor` = `actor`
        self.`workspaceId` = `workspaceId`
        self.`count` = `count`
        self.`items` = `items`
    }
}

public enum TurnStopReason: RawRepresentable, Codable, Hashable, Sendable, CaseIterable {
    case `end_turn`
    case `max_tokens`
    case `max_turn_requests`
    case `refusal`
    case `cancelled`
    case `error`
    /// A value a later engine sends: shown as it comes, never an error.
    case unknown(String)
    public static let allCases: [TurnStopReason] = [.`end_turn`, .`max_tokens`, .`max_turn_requests`, .`refusal`, .`cancelled`, .`error`]
    /// Never fails: a value this build does not know is `unknown`.
    public init?(rawValue: String) {
        switch rawValue {
        case "end_turn": self = .`end_turn`
        case "max_tokens": self = .`max_tokens`
        case "max_turn_requests": self = .`max_turn_requests`
        case "refusal": self = .`refusal`
        case "cancelled": self = .`cancelled`
        case "error": self = .`error`
        default: self = .unknown(rawValue)
        }
    }
    public var rawValue: String {
        switch self {
        case .`end_turn`: "end_turn"
        case .`max_tokens`: "max_tokens"
        case .`max_turn_requests`: "max_turn_requests"
        case .`refusal`: "refusal"
        case .`cancelled`: "cancelled"
        case .`error`: "error"
        case .unknown(let value): value
        }
    }
    public init(from decoder: any Decoder) throws {
        let text = try decoder.singleValueContainer().decode(String.self)
        self = TurnStopReason(rawValue: text) ?? .unknown(text)
    }
    public func encode(to encoder: any Encoder) throws {
        var container = encoder.singleValueContainer()
        try container.encode(rawValue)
    }
}

public struct QueuedPromptSummary: Codable, Sendable {
    public var `promptId`: Id
    public var `origin`: PromptOrigin
    public var `status`: PromptStatus
    public var `queuedAt`: String
    public var `generation`: UInt32?
    public init(`promptId`: Id, `origin`: PromptOrigin, `status`: PromptStatus, `queuedAt`: String, `generation`: UInt32? = nil) {
        self.`promptId` = `promptId`
        self.`origin` = `origin`
        self.`status` = `status`
        self.`queuedAt` = `queuedAt`
        self.`generation` = `generation`
    }
}

public struct PaneQueueResumeParams: Codable, Sendable {
    public var `paneId`: Id
    public var `idempotencyKey`: Id
    public init(`paneId`: Id, `idempotencyKey`: Id) {
        self.`paneId` = `paneId`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct PaneQueueResumeResult: Codable, Sendable {
    public var `paneId`: Id
    public var `paused`: Bool
    public init(`paneId`: Id, `paused`: Bool) {
        self.`paneId` = `paneId`
        self.`paused` = `paused`
    }
}

public struct PaneQueueStateEvent: Codable, Sendable {
    public var `eventId`: Decimal
    public var `at`: String
    public var `actor`: Actor?
    public var `paneId`: Id
    public var `paused`: Bool
    public var `reason`: String?
    public init(`eventId`: Decimal, `at`: String, `actor`: Actor? = nil, `paneId`: Id, `paused`: Bool, `reason`: String? = nil) {
        self.`eventId` = `eventId`
        self.`at` = `at`
        self.`actor` = `actor`
        self.`paneId` = `paneId`
        self.`paused` = `paused`
        self.`reason` = `reason`
    }
}

public enum TaskState: String, Codable, Sendable, CaseIterable {
    case `todo` = "todo"
    case `in_progress` = "in_progress"
    case `in_review` = "in_review"
    case `completed` = "completed"
    case `cancelled` = "cancelled"
}

public enum TaskPriority: String, Codable, Sendable, CaseIterable {
    case `urgent` = "urgent"
    case `high` = "high"
    case `medium` = "medium"
    case `low` = "low"
}

public enum SubitemState: String, Codable, Sendable, CaseIterable {
    case `open` = "open"
    case `done` = "done"
}

public enum AttemptResult: String, Codable, Sendable, CaseIterable {
    case `completed` = "completed"
    case `returned` = "returned"
    case `failed` = "failed"
    case `cancelled` = "cancelled"
}

public enum BlockingKind: String, Codable, Sendable, CaseIterable {
    case `dependency` = "dependency"
    case `missing_information` = "missing_information"
    case `external_error` = "external_error"
}

public enum TaskCheckState: String, Codable, Sendable, CaseIterable {
    case `unknown` = "unknown"
    case `pending` = "pending"
    case `green` = "green"
    case `red` = "red"
    case `conflict` = "conflict"
}

public enum TaskReviewState: RawRepresentable, Codable, Hashable, Sendable, CaseIterable {
    case `none`
    case `awaiting_person`
    case `changes_requested`
    case `approved`
    /// A value a later engine sends: shown as it comes, never an error.
    case unknown(String)
    public static let allCases: [TaskReviewState] = [.`none`, .`awaiting_person`, .`changes_requested`, .`approved`]
    /// Never fails: a value this build does not know is `unknown`.
    public init?(rawValue: String) {
        switch rawValue {
        case "none": self = .`none`
        case "awaiting_person": self = .`awaiting_person`
        case "changes_requested": self = .`changes_requested`
        case "approved": self = .`approved`
        default: self = .unknown(rawValue)
        }
    }
    public var rawValue: String {
        switch self {
        case .`none`: "none"
        case .`awaiting_person`: "awaiting_person"
        case .`changes_requested`: "changes_requested"
        case .`approved`: "approved"
        case .unknown(let value): value
        }
    }
    public init(from decoder: any Decoder) throws {
        let text = try decoder.singleValueContainer().decode(String.self)
        self = TaskReviewState(rawValue: text) ?? .unknown(text)
    }
    public func encode(to encoder: any Encoder) throws {
        var container = encoder.singleValueContainer()
        try container.encode(rawValue)
    }
}

public enum TaskReviewBadge: String, Codable, Sendable, CaseIterable {
    case `system_turn` = "system_turn"
    case `your_turn` = "your_turn"
}

public enum LoopStopWhen: String, Codable, Sendable, CaseIterable {
    case `round_limit` = "round_limit"
    case `three_empty` = "three_empty"
    case `explicit_off` = "explicit_off"
}

public enum DriftLabel: String, Codable, Sendable, CaseIterable {
    case `equivalent` = "equivalent"
    case `style` = "style"
    case `algorithm` = "algorithm"
    case `input_gating` = "input_gating"
    case `silent_fallback` = "silent_fallback"
    case `error_handling` = "error_handling"
    case `return_shape` = "return_shape"
    case `external_effects` = "external_effects"
    case `extra_edits` = "extra_edits"
    case `incomplete` = "incomplete"
}

public struct TaskExecutor: Codable, Sendable {
    public var `workspaceDefault`: Bool
    public var `harness`: Id?
    public var `model`: String?
    public var `effort`: String?
    public var `permissionMode`: Id?
    public init(`workspaceDefault`: Bool, `harness`: Id? = nil, `model`: String? = nil, `effort`: String? = nil, `permissionMode`: Id? = nil) {
        self.`workspaceDefault` = `workspaceDefault`
        self.`harness` = `harness`
        self.`model` = `model`
        self.`effort` = `effort`
        self.`permissionMode` = `permissionMode`
    }
}

public struct TaskWorktree: Codable, Sendable {
    public var `path`: String
    public var `branch`: String
    public init(`path`: String, `branch`: String) {
        self.`path` = `path`
        self.`branch` = `branch`
    }
}

public struct TaskPullRequest: Codable, Sendable {
    public var `url`: String
    public var `checkState`: TaskCheckState
    public var `reviewState`: TaskReviewState
    public var `head`: String?
    public init(`url`: String, `checkState`: TaskCheckState, `reviewState`: TaskReviewState, `head`: String? = nil) {
        self.`url` = `url`
        self.`checkState` = `checkState`
        self.`reviewState` = `reviewState`
        self.`head` = `head`
    }
}

public struct Blocking: Codable, Sendable {
    public var `kind`: BlockingKind
    public var `reason`: String
    public var `dependencyTaskId`: Id?
    public var `retryCount`: UInt32?
    public init(`kind`: BlockingKind, `reason`: String, `dependencyTaskId`: Id? = nil, `retryCount`: UInt32? = nil) {
        self.`kind` = `kind`
        self.`reason` = `reason`
        self.`dependencyTaskId` = `dependencyTaskId`
        self.`retryCount` = `retryCount`
    }
}

public struct Subitem: Codable, Sendable {
    public var `subitemId`: Id
    public var `taskId`: Id
    public var `text`: String
    public var `agent`: Id?
    public var `instructions`: String?
    public var `state`: SubitemState
    public init(`subitemId`: Id, `taskId`: Id, `text`: String, `agent`: Id? = nil, `instructions`: String? = nil, `state`: SubitemState) {
        self.`subitemId` = `subitemId`
        self.`taskId` = `taskId`
        self.`text` = `text`
        self.`agent` = `agent`
        self.`instructions` = `instructions`
        self.`state` = `state`
    }
}

public struct Comment: Codable, Sendable {
    public var `commentId`: Id
    public var `taskId`: Id
    public var `author`: String
    public var `text`: String
    public var `at`: String
    public init(`commentId`: Id, `taskId`: Id, `author`: String, `text`: String, `at`: String) {
        self.`commentId` = `commentId`
        self.`taskId` = `taskId`
        self.`author` = `author`
        self.`text` = `text`
        self.`at` = `at`
    }
}

public struct Attempt: Codable, Sendable {
    public var `n`: UInt32
    public var `paneId`: Id
    public var `harness`: Id
    public var `model`: String
    public var `start`: String
    public var `end`: String?
    public var `result`: AttemptResult?
    public var `summary`: String?
    public init(`n`: UInt32, `paneId`: Id, `harness`: Id, `model`: String, `start`: String, `end`: String? = nil, `result`: AttemptResult? = nil, `summary`: String? = nil) {
        self.`n` = `n`
        self.`paneId` = `paneId`
        self.`harness` = `harness`
        self.`model` = `model`
        self.`start` = `start`
        self.`end` = `end`
        self.`result` = `result`
        self.`summary` = `summary`
    }
}

public struct TaskMove: Codable, Sendable {
    public var `actor`: String
    public var `from`: TaskState
    public var `to`: TaskState
    public var `reason`: String
    public var `at`: String
    public init(`actor`: String, `from`: TaskState, `to`: TaskState, `reason`: String, `at`: String) {
        self.`actor` = `actor`
        self.`from` = `from`
        self.`to` = `to`
        self.`reason` = `reason`
        self.`at` = `at`
    }
}

public struct ContractChange: Codable, Sendable {
    public var `path`: String
    public var `name`: String
    public var `label`: DriftLabel
    public var `contractRef`: String
    public init(`path`: String, `name`: String, `label`: DriftLabel, `contractRef`: String) {
        self.`path` = `path`
        self.`name` = `name`
        self.`label` = `label`
        self.`contractRef` = `contractRef`
    }
}

public struct OutOfScopeEdit: Codable, Sendable {
    public var `path`: String
    public var `reason`: String
    public init(`path`: String, `reason`: String) {
        self.`path` = `path`
        self.`reason` = `reason`
    }
}

public struct LoopConfig: Codable, Sendable {
    public var `prompt`: String
    public var `interval`: UInt32
    public var `maxRounds`: UInt32
    public var `stopWhen`: LoopStopWhen
    public var `enabled`: Bool
    public var `rounds`: UInt32?
    public var `emptyResults`: UInt32?
    public init(`prompt`: String, `interval`: UInt32, `maxRounds`: UInt32, `stopWhen`: LoopStopWhen, `enabled`: Bool, `rounds`: UInt32? = nil, `emptyResults`: UInt32? = nil) {
        self.`prompt` = `prompt`
        self.`interval` = `interval`
        self.`maxRounds` = `maxRounds`
        self.`stopWhen` = `stopWhen`
        self.`enabled` = `enabled`
        self.`rounds` = `rounds`
        self.`emptyResults` = `emptyResults`
    }
}

public struct TaskRecord: Codable, Sendable {
    public var `workspaceId`: Id
    public var `taskId`: Id
    public var `title`: String
    public var `description`: String
    public var `howToVerify`: String?
    public var `mustNotChange`: String
    public var `state`: TaskState
    public var `priority`: TaskPriority
    public var `plannedOwner`: Id?
    public var `ownerPaneId`: Id?
    public var `executor`: TaskExecutor?
    public var `dependencies`: [String]
    public var `worktree`: TaskWorktree?
    public var `inWorkspace`: Bool?
    public var `currentAttempt`: UInt32
    public var `blocking`: Blocking?
    public var `pr`: TaskPullRequest?
    public var `prContract`: Bool
    public var `createdAt`: String
    public var `createdBy`: String
    public var `version`: UInt32
    public var `phrase`: String
    public var `raceId`: Id?
    public var `reviewBadge`: TaskReviewBadge?
    public var `summary`: String?
    public var `contractChanges`: [ContractChange]?
    public var `outOfScopeEdits`: [OutOfScopeEdit]?
    public init(`workspaceId`: Id, `taskId`: Id, `title`: String, `description`: String, `howToVerify`: String? = nil, `mustNotChange`: String, `state`: TaskState, `priority`: TaskPriority, `plannedOwner`: Id? = nil, `ownerPaneId`: Id? = nil, `executor`: TaskExecutor? = nil, `dependencies`: [String], `worktree`: TaskWorktree? = nil, `inWorkspace`: Bool? = nil, `currentAttempt`: UInt32, `blocking`: Blocking? = nil, `pr`: TaskPullRequest? = nil, `prContract`: Bool, `createdAt`: String, `createdBy`: String, `version`: UInt32, `phrase`: String, `raceId`: Id? = nil, `reviewBadge`: TaskReviewBadge? = nil, `summary`: String? = nil, `contractChanges`: [ContractChange]? = nil, `outOfScopeEdits`: [OutOfScopeEdit]? = nil) {
        self.`workspaceId` = `workspaceId`
        self.`taskId` = `taskId`
        self.`title` = `title`
        self.`description` = `description`
        self.`howToVerify` = `howToVerify`
        self.`mustNotChange` = `mustNotChange`
        self.`state` = `state`
        self.`priority` = `priority`
        self.`plannedOwner` = `plannedOwner`
        self.`ownerPaneId` = `ownerPaneId`
        self.`executor` = `executor`
        self.`dependencies` = `dependencies`
        self.`worktree` = `worktree`
        self.`inWorkspace` = `inWorkspace`
        self.`currentAttempt` = `currentAttempt`
        self.`blocking` = `blocking`
        self.`pr` = `pr`
        self.`prContract` = `prContract`
        self.`createdAt` = `createdAt`
        self.`createdBy` = `createdBy`
        self.`version` = `version`
        self.`phrase` = `phrase`
        self.`raceId` = `raceId`
        self.`reviewBadge` = `reviewBadge`
        self.`summary` = `summary`
        self.`contractChanges` = `contractChanges`
        self.`outOfScopeEdits` = `outOfScopeEdits`
    }
}

public struct TaskCreateParams: Codable, Sendable {
    public var `workspaceId`: Id
    public var `title`: String
    public var `description`: String?
    public var `howToVerify`: String?
    public var `mustNotChange`: String
    public var `executor`: TaskExecutor?
    public var `priority`: TaskPriority?
    public var `createWorktree`: Bool?
    public var `permissionMode`: Id?
    public var `dependencies`: [String]?
    public var `dispatch`: Bool?
    public var `raceId`: Id?
    public var `idempotencyKey`: Id
    public init(`workspaceId`: Id, `title`: String, `description`: String? = nil, `howToVerify`: String? = nil, `mustNotChange`: String, `executor`: TaskExecutor? = nil, `priority`: TaskPriority? = nil, `createWorktree`: Bool? = nil, `permissionMode`: Id? = nil, `dependencies`: [String]? = nil, `dispatch`: Bool? = nil, `raceId`: Id? = nil, `idempotencyKey`: Id) {
        self.`workspaceId` = `workspaceId`
        self.`title` = `title`
        self.`description` = `description`
        self.`howToVerify` = `howToVerify`
        self.`mustNotChange` = `mustNotChange`
        self.`executor` = `executor`
        self.`priority` = `priority`
        self.`createWorktree` = `createWorktree`
        self.`permissionMode` = `permissionMode`
        self.`dependencies` = `dependencies`
        self.`dispatch` = `dispatch`
        self.`raceId` = `raceId`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct TaskCreateResult: Codable, Sendable {
    public var `task`: TaskRecord
    public var `paneId`: Id?
    public init(`task`: TaskRecord, `paneId`: Id? = nil) {
        self.`task` = `task`
        self.`paneId` = `paneId`
    }
}

public struct TaskNextParams: Codable, Sendable {
    public var `workspaceId`: Id
    public var `paneId`: Id
    public var `sessionGeneration`: UInt32
    public var `idempotencyKey`: Id
    public init(`workspaceId`: Id, `paneId`: Id, `sessionGeneration`: UInt32, `idempotencyKey`: Id) {
        self.`workspaceId` = `workspaceId`
        self.`paneId` = `paneId`
        self.`sessionGeneration` = `sessionGeneration`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct TaskNextResult: Codable, Sendable {
    public var `task`: TaskRecord?
    public var `empty`: Bool
    public var `willRestartSession`: Bool
    public init(`task`: TaskRecord? = nil, `empty`: Bool, `willRestartSession`: Bool) {
        self.`task` = `task`
        self.`empty` = `empty`
        self.`willRestartSession` = `willRestartSession`
    }
}

public struct TaskShowParams: Codable, Sendable {
    public var `workspaceId`: Id
    public var `taskId`: Id
    public init(`workspaceId`: Id, `taskId`: Id) {
        self.`workspaceId` = `workspaceId`
        self.`taskId` = `taskId`
    }
}

public struct TaskShowResult: Codable, Sendable {
    public var `task`: TaskRecord
    public var `subitems`: [Subitem]
    public var `comments`: [Comment]
    public var `attempts`: [Attempt]
    public var `history`: [TaskMove]
    public init(`task`: TaskRecord, `subitems`: [Subitem], `comments`: [Comment], `attempts`: [Attempt], `history`: [TaskMove]) {
        self.`task` = `task`
        self.`subitems` = `subitems`
        self.`comments` = `comments`
        self.`attempts` = `attempts`
        self.`history` = `history`
    }
}

public struct TaskListParams: Codable, Sendable {
    public var `workspaceId`: Id
    public var `state`: TaskState?
    public var `limit`: UInt32
    public var `cursor`: Id?
    public init(`workspaceId`: Id, `state`: TaskState? = nil, `limit`: UInt32, `cursor`: Id? = nil) {
        self.`workspaceId` = `workspaceId`
        self.`state` = `state`
        self.`limit` = `limit`
        self.`cursor` = `cursor`
    }
}

public struct TaskListResult: Codable, Sendable {
    public var `items`: [TaskRecord]
    public var `nextCursor`: Id?
    public init(`items`: [TaskRecord], `nextCursor`: Id? = nil) {
        self.`items` = `items`
        self.`nextCursor` = `nextCursor`
    }
}

public struct TaskCommentsParams: Codable, Sendable {
    public var `workspaceId`: Id
    public var `taskId`: Id
    public var `before`: Id?
    public var `limit`: UInt32
    public init(`workspaceId`: Id, `taskId`: Id, `before`: Id? = nil, `limit`: UInt32) {
        self.`workspaceId` = `workspaceId`
        self.`taskId` = `taskId`
        self.`before` = `before`
        self.`limit` = `limit`
    }
}

public struct TaskCommentsResult: Codable, Sendable {
    public var `items`: [Comment]
    public var `nextCursor`: Id?
    public init(`items`: [Comment], `nextCursor`: Id? = nil) {
        self.`items` = `items`
        self.`nextCursor` = `nextCursor`
    }
}

public struct TaskUpdateParams: Codable, Sendable {
    public var `workspaceId`: Id
    public var `taskId`: Id
    public var `version`: UInt32
    public var `title`: String?
    public var `description`: String?
    public var `howToVerify`: String?
    public var `mustNotChange`: String?
    public var `priority`: TaskPriority?
    public var `dependencies`: [String]?
    public var `plannedOwner`: Id?
    public var `idempotencyKey`: Id
    public init(`workspaceId`: Id, `taskId`: Id, `version`: UInt32, `title`: String? = nil, `description`: String? = nil, `howToVerify`: String? = nil, `mustNotChange`: String? = nil, `priority`: TaskPriority? = nil, `dependencies`: [String]? = nil, `plannedOwner`: Id? = nil, `idempotencyKey`: Id) {
        self.`workspaceId` = `workspaceId`
        self.`taskId` = `taskId`
        self.`version` = `version`
        self.`title` = `title`
        self.`description` = `description`
        self.`howToVerify` = `howToVerify`
        self.`mustNotChange` = `mustNotChange`
        self.`priority` = `priority`
        self.`dependencies` = `dependencies`
        self.`plannedOwner` = `plannedOwner`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct TaskUpdateResult: Codable, Sendable {
    public var `task`: TaskRecord
    public init(`task`: TaskRecord) {
        self.`task` = `task`
    }
}

public struct TaskCommentParams: Codable, Sendable {
    public var `workspaceId`: Id
    public var `taskId`: Id
    public var `text`: String
    public var `paneId`: Id?
    public var `sessionGeneration`: UInt32?
    public var `attempt`: UInt32?
    public var `idempotencyKey`: Id
    public init(`workspaceId`: Id, `taskId`: Id, `text`: String, `paneId`: Id? = nil, `sessionGeneration`: UInt32? = nil, `attempt`: UInt32? = nil, `idempotencyKey`: Id) {
        self.`workspaceId` = `workspaceId`
        self.`taskId` = `taskId`
        self.`text` = `text`
        self.`paneId` = `paneId`
        self.`sessionGeneration` = `sessionGeneration`
        self.`attempt` = `attempt`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct TaskCommentResult: Codable, Sendable {
    public var `comment`: Comment
    public init(`comment`: Comment) {
        self.`comment` = `comment`
    }
}

public struct TaskSubitemAddParams: Codable, Sendable {
    public var `workspaceId`: Id
    public var `taskId`: Id
    public var `text`: String
    public var `agent`: Id?
    public var `instructions`: String?
    public var `paneId`: Id?
    public var `sessionGeneration`: UInt32?
    public var `attempt`: UInt32?
    public var `idempotencyKey`: Id
    public init(`workspaceId`: Id, `taskId`: Id, `text`: String, `agent`: Id? = nil, `instructions`: String? = nil, `paneId`: Id? = nil, `sessionGeneration`: UInt32? = nil, `attempt`: UInt32? = nil, `idempotencyKey`: Id) {
        self.`workspaceId` = `workspaceId`
        self.`taskId` = `taskId`
        self.`text` = `text`
        self.`agent` = `agent`
        self.`instructions` = `instructions`
        self.`paneId` = `paneId`
        self.`sessionGeneration` = `sessionGeneration`
        self.`attempt` = `attempt`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct TaskSubitemAddResult: Codable, Sendable {
    public var `subitem`: Subitem
    public init(`subitem`: Subitem) {
        self.`subitem` = `subitem`
    }
}

public struct TaskSubitemDoneParams: Codable, Sendable {
    public var `workspaceId`: Id
    public var `taskId`: Id
    public var `subitemId`: Id
    public var `paneId`: Id?
    public var `sessionGeneration`: UInt32?
    public var `attempt`: UInt32?
    public var `idempotencyKey`: Id
    public init(`workspaceId`: Id, `taskId`: Id, `subitemId`: Id, `paneId`: Id? = nil, `sessionGeneration`: UInt32? = nil, `attempt`: UInt32? = nil, `idempotencyKey`: Id) {
        self.`workspaceId` = `workspaceId`
        self.`taskId` = `taskId`
        self.`subitemId` = `subitemId`
        self.`paneId` = `paneId`
        self.`sessionGeneration` = `sessionGeneration`
        self.`attempt` = `attempt`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct TaskSubitemDoneResult: Codable, Sendable {
    public var `subitem`: Subitem
    public init(`subitem`: Subitem) {
        self.`subitem` = `subitem`
    }
}

public struct TaskBlockParams: Codable, Sendable {
    public var `workspaceId`: Id
    public var `taskId`: Id
    public var `kind`: BlockingKind
    public var `reason`: String
    public var `dependencyTaskId`: Id?
    public var `paneId`: Id?
    public var `sessionGeneration`: UInt32?
    public var `attempt`: UInt32?
    public var `idempotencyKey`: Id
    public init(`workspaceId`: Id, `taskId`: Id, `kind`: BlockingKind, `reason`: String, `dependencyTaskId`: Id? = nil, `paneId`: Id? = nil, `sessionGeneration`: UInt32? = nil, `attempt`: UInt32? = nil, `idempotencyKey`: Id) {
        self.`workspaceId` = `workspaceId`
        self.`taskId` = `taskId`
        self.`kind` = `kind`
        self.`reason` = `reason`
        self.`dependencyTaskId` = `dependencyTaskId`
        self.`paneId` = `paneId`
        self.`sessionGeneration` = `sessionGeneration`
        self.`attempt` = `attempt`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct TaskBlockResult: Codable, Sendable {
    public var `task`: TaskRecord
    public init(`task`: TaskRecord) {
        self.`task` = `task`
    }
}

public struct TaskReleaseParams: Codable, Sendable {
    public var `workspaceId`: Id
    public var `taskId`: Id
    public var `reason`: String?
    public var `paneId`: Id?
    public var `sessionGeneration`: UInt32?
    public var `attempt`: UInt32?
    public var `idempotencyKey`: Id
    public init(`workspaceId`: Id, `taskId`: Id, `reason`: String? = nil, `paneId`: Id? = nil, `sessionGeneration`: UInt32? = nil, `attempt`: UInt32? = nil, `idempotencyKey`: Id) {
        self.`workspaceId` = `workspaceId`
        self.`taskId` = `taskId`
        self.`reason` = `reason`
        self.`paneId` = `paneId`
        self.`sessionGeneration` = `sessionGeneration`
        self.`attempt` = `attempt`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct TaskReleaseResult: Codable, Sendable {
    public var `task`: TaskRecord
    public init(`task`: TaskRecord) {
        self.`task` = `task`
    }
}

public struct TaskRequestReviewParams: Codable, Sendable {
    public var `workspaceId`: Id
    public var `taskId`: Id
    public var `reason`: String?
    public var `paneId`: Id?
    public var `sessionGeneration`: UInt32?
    public var `attempt`: UInt32?
    public var `idempotencyKey`: Id
    public init(`workspaceId`: Id, `taskId`: Id, `reason`: String? = nil, `paneId`: Id? = nil, `sessionGeneration`: UInt32? = nil, `attempt`: UInt32? = nil, `idempotencyKey`: Id) {
        self.`workspaceId` = `workspaceId`
        self.`taskId` = `taskId`
        self.`reason` = `reason`
        self.`paneId` = `paneId`
        self.`sessionGeneration` = `sessionGeneration`
        self.`attempt` = `attempt`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct TaskRequestReviewResult: Codable, Sendable {
    public var `task`: TaskRecord
    public init(`task`: TaskRecord) {
        self.`task` = `task`
    }
}

public struct TaskCompleteParams: Codable, Sendable {
    public var `workspaceId`: Id
    public var `taskId`: Id
    public var `summary`: String
    public var `contractChanges`: [ContractChange]
    public var `outOfScopeEdits`: [OutOfScopeEdit]
    public var `paneId`: Id?
    public var `sessionGeneration`: UInt32?
    public var `attempt`: UInt32?
    public var `idempotencyKey`: Id
    public init(`workspaceId`: Id, `taskId`: Id, `summary`: String, `contractChanges`: [ContractChange], `outOfScopeEdits`: [OutOfScopeEdit], `paneId`: Id? = nil, `sessionGeneration`: UInt32? = nil, `attempt`: UInt32? = nil, `idempotencyKey`: Id) {
        self.`workspaceId` = `workspaceId`
        self.`taskId` = `taskId`
        self.`summary` = `summary`
        self.`contractChanges` = `contractChanges`
        self.`outOfScopeEdits` = `outOfScopeEdits`
        self.`paneId` = `paneId`
        self.`sessionGeneration` = `sessionGeneration`
        self.`attempt` = `attempt`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct TaskCompleteResult: Codable, Sendable {
    public var `task`: TaskRecord
    public init(`task`: TaskRecord) {
        self.`task` = `task`
    }
}

public struct TaskDispatchParams: Codable, Sendable {
    public var `workspaceId`: Id
    public var `taskId`: Id
    public var `preset`: TaskExecutor
    public var `idempotencyKey`: Id
    public init(`workspaceId`: Id, `taskId`: Id, `preset`: TaskExecutor, `idempotencyKey`: Id) {
        self.`workspaceId` = `workspaceId`
        self.`taskId` = `taskId`
        self.`preset` = `preset`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct TaskDispatchResult: Codable, Sendable {
    public var `task`: TaskRecord
    public var `paneId`: Id
    public var `attempt`: UInt32
    public var `resumed`: Bool
    public init(`task`: TaskRecord, `paneId`: Id, `attempt`: UInt32, `resumed`: Bool) {
        self.`task` = `task`
        self.`paneId` = `paneId`
        self.`attempt` = `attempt`
        self.`resumed` = `resumed`
    }
}

public struct TaskUnblockParams: Codable, Sendable {
    public var `workspaceId`: Id
    public var `taskId`: Id
    public var `reason`: String?
    public var `idempotencyKey`: Id
    public init(`workspaceId`: Id, `taskId`: Id, `reason`: String? = nil, `idempotencyKey`: Id) {
        self.`workspaceId` = `workspaceId`
        self.`taskId` = `taskId`
        self.`reason` = `reason`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct TaskUnblockResult: Codable, Sendable {
    public var `task`: TaskRecord
    public init(`task`: TaskRecord) {
        self.`task` = `task`
    }
}

public struct TaskMoveParams: Codable, Sendable {
    public var `workspaceId`: Id
    public var `taskId`: Id
    public var `state`: TaskState
    public var `reason`: String
    public var `idempotencyKey`: Id
    public init(`workspaceId`: Id, `taskId`: Id, `state`: TaskState, `reason`: String, `idempotencyKey`: Id) {
        self.`workspaceId` = `workspaceId`
        self.`taskId` = `taskId`
        self.`state` = `state`
        self.`reason` = `reason`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct TaskMoveResult: Codable, Sendable {
    public var `task`: TaskRecord
    public init(`task`: TaskRecord) {
        self.`task` = `task`
    }
}

public struct TaskWorktreeCleanParams: Codable, Sendable {
    public var `workspaceId`: Id
    public var `taskId`: Id
    public var `idempotencyKey`: Id
    public init(`workspaceId`: Id, `taskId`: Id, `idempotencyKey`: Id) {
        self.`workspaceId` = `workspaceId`
        self.`taskId` = `taskId`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct TaskWorktreeCleanResult: Codable, Sendable {
    public var `cleaned`: Bool
    public var `reason`: String?
    public init(`cleaned`: Bool, `reason`: String? = nil) {
        self.`cleaned` = `cleaned`
        self.`reason` = `reason`
    }
}

public struct LoopSetParams: Codable, Sendable {
    public var `paneId`: Id
    public var `prompt`: String
    public var `interval`: UInt32
    public var `maxRounds`: UInt32
    public var `stopWhen`: LoopStopWhen
    public var `enabled`: Bool
    public var `idempotencyKey`: Id
    public init(`paneId`: Id, `prompt`: String, `interval`: UInt32, `maxRounds`: UInt32, `stopWhen`: LoopStopWhen, `enabled`: Bool, `idempotencyKey`: Id) {
        self.`paneId` = `paneId`
        self.`prompt` = `prompt`
        self.`interval` = `interval`
        self.`maxRounds` = `maxRounds`
        self.`stopWhen` = `stopWhen`
        self.`enabled` = `enabled`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct LoopSetResult: Codable, Sendable {
    public var `config`: LoopConfig
    public init(`config`: LoopConfig) {
        self.`config` = `config`
    }
}

public struct TaskCreatedEvent: Codable, Sendable {
    public var `eventId`: Decimal
    public var `at`: String
    public var `actor`: Actor?
    public var `task`: TaskRecord
    public init(`eventId`: Decimal, `at`: String, `actor`: Actor? = nil, `task`: TaskRecord) {
        self.`eventId` = `eventId`
        self.`at` = `at`
        self.`actor` = `actor`
        self.`task` = `task`
    }
}

public struct TaskMovedEvent: Codable, Sendable {
    public var `eventId`: Decimal
    public var `at`: String
    public var `workspaceId`: Id
    public var `taskId`: Id
    public var `actor`: String
    public var `from`: TaskState
    public var `to`: TaskState
    public var `reason`: String
    public init(`eventId`: Decimal, `at`: String, `workspaceId`: Id, `taskId`: Id, `actor`: String, `from`: TaskState, `to`: TaskState, `reason`: String) {
        self.`eventId` = `eventId`
        self.`at` = `at`
        self.`workspaceId` = `workspaceId`
        self.`taskId` = `taskId`
        self.`actor` = `actor`
        self.`from` = `from`
        self.`to` = `to`
        self.`reason` = `reason`
    }
}

public struct TaskClaimedEvent: Codable, Sendable {
    public var `eventId`: Decimal
    public var `at`: String
    public var `actor`: Actor?
    public var `workspaceId`: Id
    public var `taskId`: Id
    public var `paneId`: Id
    public var `attempt`: UInt32
    public init(`eventId`: Decimal, `at`: String, `actor`: Actor? = nil, `workspaceId`: Id, `taskId`: Id, `paneId`: Id, `attempt`: UInt32) {
        self.`eventId` = `eventId`
        self.`at` = `at`
        self.`actor` = `actor`
        self.`workspaceId` = `workspaceId`
        self.`taskId` = `taskId`
        self.`paneId` = `paneId`
        self.`attempt` = `attempt`
    }
}

public struct TaskReleasedEvent: Codable, Sendable {
    public var `eventId`: Decimal
    public var `at`: String
    public var `actor`: Actor?
    public var `workspaceId`: Id
    public var `taskId`: Id
    public var `reason`: String
    public var `attempt`: UInt32
    public init(`eventId`: Decimal, `at`: String, `actor`: Actor? = nil, `workspaceId`: Id, `taskId`: Id, `reason`: String, `attempt`: UInt32) {
        self.`eventId` = `eventId`
        self.`at` = `at`
        self.`actor` = `actor`
        self.`workspaceId` = `workspaceId`
        self.`taskId` = `taskId`
        self.`reason` = `reason`
        self.`attempt` = `attempt`
    }
}

public struct TaskCommentedEvent: Codable, Sendable {
    public var `eventId`: Decimal
    public var `at`: String
    public var `actor`: Actor?
    public var `workspaceId`: Id
    public var `taskId`: Id
    public var `comment`: Comment
    public init(`eventId`: Decimal, `at`: String, `actor`: Actor? = nil, `workspaceId`: Id, `taskId`: Id, `comment`: Comment) {
        self.`eventId` = `eventId`
        self.`at` = `at`
        self.`actor` = `actor`
        self.`workspaceId` = `workspaceId`
        self.`taskId` = `taskId`
        self.`comment` = `comment`
    }
}

public struct TaskSubitemChangedEvent: Codable, Sendable {
    public var `eventId`: Decimal
    public var `at`: String
    public var `actor`: Actor?
    public var `workspaceId`: Id
    public var `taskId`: Id
    public var `subitem`: Subitem
    public init(`eventId`: Decimal, `at`: String, `actor`: Actor? = nil, `workspaceId`: Id, `taskId`: Id, `subitem`: Subitem) {
        self.`eventId` = `eventId`
        self.`at` = `at`
        self.`actor` = `actor`
        self.`workspaceId` = `workspaceId`
        self.`taskId` = `taskId`
        self.`subitem` = `subitem`
    }
}

public struct TaskBlockedEvent: Codable, Sendable {
    public var `eventId`: Decimal
    public var `at`: String
    public var `actor`: Actor?
    public var `workspaceId`: Id
    public var `taskId`: Id
    public var `kind`: BlockingKind
    public var `reason`: String
    public init(`eventId`: Decimal, `at`: String, `actor`: Actor? = nil, `workspaceId`: Id, `taskId`: Id, `kind`: BlockingKind, `reason`: String) {
        self.`eventId` = `eventId`
        self.`at` = `at`
        self.`actor` = `actor`
        self.`workspaceId` = `workspaceId`
        self.`taskId` = `taskId`
        self.`kind` = `kind`
        self.`reason` = `reason`
    }
}

public struct TaskUnblockedEvent: Codable, Sendable {
    public var `eventId`: Decimal
    public var `at`: String
    public var `actor`: Actor?
    public var `workspaceId`: Id
    public var `taskId`: Id
    public var `reason`: String
    public init(`eventId`: Decimal, `at`: String, `actor`: Actor? = nil, `workspaceId`: Id, `taskId`: Id, `reason`: String) {
        self.`eventId` = `eventId`
        self.`at` = `at`
        self.`actor` = `actor`
        self.`workspaceId` = `workspaceId`
        self.`taskId` = `taskId`
        self.`reason` = `reason`
    }
}

public struct TaskPhraseChangedEvent: Codable, Sendable {
    public var `eventId`: Decimal
    public var `at`: String
    public var `actor`: Actor?
    public var `workspaceId`: Id
    public var `taskId`: Id
    public var `phrase`: String
    public init(`eventId`: Decimal, `at`: String, `actor`: Actor? = nil, `workspaceId`: Id, `taskId`: Id, `phrase`: String) {
        self.`eventId` = `eventId`
        self.`at` = `at`
        self.`actor` = `actor`
        self.`workspaceId` = `workspaceId`
        self.`taskId` = `taskId`
        self.`phrase` = `phrase`
    }
}

public struct TaskUpdatedEvent: Codable, Sendable {
    public var `eventId`: Decimal
    public var `at`: String
    public var `actor`: Actor?
    public var `workspaceId`: Id
    public var `taskId`: Id
    public var `version`: UInt32
    public init(`eventId`: Decimal, `at`: String, `actor`: Actor? = nil, `workspaceId`: Id, `taskId`: Id, `version`: UInt32) {
        self.`eventId` = `eventId`
        self.`at` = `at`
        self.`actor` = `actor`
        self.`workspaceId` = `workspaceId`
        self.`taskId` = `taskId`
        self.`version` = `version`
    }
}

public struct TaskAttentionEvent: Codable, Sendable {
    public var `eventId`: Decimal
    public var `at`: String
    public var `actor`: Actor?
    public var `workspaceId`: Id
    public var `taskId`: Id
    public var `n`: UInt32
    public init(`eventId`: Decimal, `at`: String, `actor`: Actor? = nil, `workspaceId`: Id, `taskId`: Id, `n`: UInt32) {
        self.`eventId` = `eventId`
        self.`at` = `at`
        self.`actor` = `actor`
        self.`workspaceId` = `workspaceId`
        self.`taskId` = `taskId`
        self.`n` = `n`
    }
}

public struct LoopTickEvent: Codable, Sendable {
    public var `eventId`: Decimal
    public var `at`: String
    public var `actor`: Actor?
    public var `paneId`: Id
    public var `round`: UInt32
    public var `of`: UInt32
    public init(`eventId`: Decimal, `at`: String, `actor`: Actor? = nil, `paneId`: Id, `round`: UInt32, `of`: UInt32) {
        self.`eventId` = `eventId`
        self.`at` = `at`
        self.`actor` = `actor`
        self.`paneId` = `paneId`
        self.`round` = `round`
        self.`of` = `of`
    }
}

public struct LoopStoppedEvent: Codable, Sendable {
    public var `eventId`: Decimal
    public var `at`: String
    public var `actor`: Actor?
    public var `paneId`: Id
    public var `reason`: String
    public init(`eventId`: Decimal, `at`: String, `actor`: Actor? = nil, `paneId`: Id, `reason`: String) {
        self.`eventId` = `eventId`
        self.`at` = `at`
        self.`actor` = `actor`
        self.`paneId` = `paneId`
        self.`reason` = `reason`
    }
}

public struct PaneRoleSetParams: Codable, Sendable {
    public var `paneId`: Id
    public var `role`: AgentPaneRole
    public var `idempotencyKey`: Id
    public init(`paneId`: Id, `role`: AgentPaneRole, `idempotencyKey`: Id) {
        self.`paneId` = `paneId`
        self.`role` = `role`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct PaneRoleSetResult: Codable, Sendable {
    public var `paneId`: Id
    public var `role`: AgentPaneRole
    public init(`paneId`: Id, `role`: AgentPaneRole) {
        self.`paneId` = `paneId`
        self.`role` = `role`
    }
}

public enum ProjectTrust: String, Codable, Sendable, CaseIterable {
    case `undecided` = "undecided"
    case `restricted` = "restricted"
    case `trusted` = "trusted"
}

public enum ProjectTrustChoice: String, Codable, Sendable, CaseIterable {
    case `restricted` = "restricted"
    case `trusted` = "trusted"
}

public struct ProjectTrustEntry: Codable, Sendable {
    public var `workspaceId`: Id
    public var `trust`: ProjectTrust
    public init(`workspaceId`: Id, `trust`: ProjectTrust) {
        self.`workspaceId` = `workspaceId`
        self.`trust` = `trust`
    }
}

public struct ProjectTrustSetParams: Codable, Sendable {
    public var `workspaceId`: Id
    public var `trust`: ProjectTrustChoice
    public var `idempotencyKey`: Id
    public init(`workspaceId`: Id, `trust`: ProjectTrustChoice, `idempotencyKey`: Id) {
        self.`workspaceId` = `workspaceId`
        self.`trust` = `trust`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct ProjectTrustSetResult: Codable, Sendable {
    public var `workspaceIds`: [Id]
    public var `trust`: ProjectTrust
    public init(`workspaceIds`: [Id], `trust`: ProjectTrust) {
        self.`workspaceIds` = `workspaceIds`
        self.`trust` = `trust`
    }
}

public struct ProjectTrustChangedEvent: Codable, Sendable {
    public var `eventId`: Decimal
    public var `at`: String
    public var `actor`: Actor?
    public var `workspaceIds`: [Id]
    public var `trust`: ProjectTrust
    public init(`eventId`: Decimal, `at`: String, `actor`: Actor? = nil, `workspaceIds`: [Id], `trust`: ProjectTrust) {
        self.`eventId` = `eventId`
        self.`at` = `at`
        self.`actor` = `actor`
        self.`workspaceIds` = `workspaceIds`
        self.`trust` = `trust`
    }
}

public enum UsageProvider: String, Codable, Sendable, CaseIterable {
    case `claude` = "claude"
    case `codex` = "codex"
    case `cursor` = "cursor"
    case `opencode` = "opencode"
    case `antigravity` = "antigravity"
}

public enum UsageState: RawRepresentable, Codable, Hashable, Sendable, CaseIterable {
    case `ok`
    case `stale`
    case `login_needed`
    case `no_access`
    case `unavailable`
    /// A value a later engine sends: shown as it comes, never an error.
    case unknown(String)
    public static let allCases: [UsageState] = [.`ok`, .`stale`, .`login_needed`, .`no_access`, .`unavailable`]
    /// Never fails: a value this build does not know is `unknown`.
    public init?(rawValue: String) {
        switch rawValue {
        case "ok": self = .`ok`
        case "stale": self = .`stale`
        case "login_needed": self = .`login_needed`
        case "no_access": self = .`no_access`
        case "unavailable": self = .`unavailable`
        default: self = .unknown(rawValue)
        }
    }
    public var rawValue: String {
        switch self {
        case .`ok`: "ok"
        case .`stale`: "stale"
        case .`login_needed`: "login_needed"
        case .`no_access`: "no_access"
        case .`unavailable`: "unavailable"
        case .unknown(let value): value
        }
    }
    public init(from decoder: any Decoder) throws {
        let text = try decoder.singleValueContainer().decode(String.self)
        self = UsageState(rawValue: text) ?? .unknown(text)
    }
    public func encode(to encoder: any Encoder) throws {
        var container = encoder.singleValueContainer()
        try container.encode(rawValue)
    }
}

public enum UsageUnavailableReason: RawRepresentable, Codable, Hashable, Sendable, CaseIterable {
    case `not_checked`
    case `no_data`
    case `tool_not_found`
    case `app_server_failed`
    case `invalid_response`
    case `rate_limited`
    case `network_error`
    case `login_needed`
    case `no_access`
    case `source_failed`
    case `plan_expired`
    /// A value a later engine sends: shown as it comes, never an error.
    case unknown(String)
    public static let allCases: [UsageUnavailableReason] = [.`not_checked`, .`no_data`, .`tool_not_found`, .`app_server_failed`, .`invalid_response`, .`rate_limited`, .`network_error`, .`login_needed`, .`no_access`, .`source_failed`, .`plan_expired`]
    /// Never fails: a value this build does not know is `unknown`.
    public init?(rawValue: String) {
        switch rawValue {
        case "not_checked": self = .`not_checked`
        case "no_data": self = .`no_data`
        case "tool_not_found": self = .`tool_not_found`
        case "app_server_failed": self = .`app_server_failed`
        case "invalid_response": self = .`invalid_response`
        case "rate_limited": self = .`rate_limited`
        case "network_error": self = .`network_error`
        case "login_needed": self = .`login_needed`
        case "no_access": self = .`no_access`
        case "source_failed": self = .`source_failed`
        case "plan_expired": self = .`plan_expired`
        default: self = .unknown(rawValue)
        }
    }
    public var rawValue: String {
        switch self {
        case .`not_checked`: "not_checked"
        case .`no_data`: "no_data"
        case .`tool_not_found`: "tool_not_found"
        case .`app_server_failed`: "app_server_failed"
        case .`invalid_response`: "invalid_response"
        case .`rate_limited`: "rate_limited"
        case .`network_error`: "network_error"
        case .`login_needed`: "login_needed"
        case .`no_access`: "no_access"
        case .`source_failed`: "source_failed"
        case .`plan_expired`: "plan_expired"
        case .unknown(let value): value
        }
    }
    public init(from decoder: any Decoder) throws {
        let text = try decoder.singleValueContainer().decode(String.self)
        self = UsageUnavailableReason(rawValue: text) ?? .unknown(text)
    }
    public func encode(to encoder: any Encoder) throws {
        var container = encoder.singleValueContainer()
        try container.encode(rawValue)
    }
}

public enum UsageSource: RawRepresentable, Codable, Hashable, Sendable, CaseIterable {
    case `claude_cli_usage`
    case `claude_oauth_endpoint`
    case `claude_desktop_cache`
    case `claude_web`
    case `codex_app_server`
    case `codex_account_endpoint`
    case `codex_access_token`
    case `cursor_current_period`
    case `cursor_app_login`
    case `cursor_cli_login`
    case `cursor_browser_cookies`
    case `opencode_go_allowance`
    case `opencode_zai_plan`
    case `opencode_local_history`
    /// A value a later engine sends: shown as it comes, never an error.
    case unknown(String)
    public static let allCases: [UsageSource] = [.`claude_cli_usage`, .`claude_oauth_endpoint`, .`claude_desktop_cache`, .`claude_web`, .`codex_app_server`, .`codex_account_endpoint`, .`codex_access_token`, .`cursor_current_period`, .`cursor_app_login`, .`cursor_cli_login`, .`cursor_browser_cookies`, .`opencode_go_allowance`, .`opencode_zai_plan`, .`opencode_local_history`]
    /// Never fails: a value this build does not know is `unknown`.
    public init?(rawValue: String) {
        switch rawValue {
        case "claude_cli_usage": self = .`claude_cli_usage`
        case "claude_oauth_endpoint": self = .`claude_oauth_endpoint`
        case "claude_desktop_cache": self = .`claude_desktop_cache`
        case "claude_web": self = .`claude_web`
        case "codex_app_server": self = .`codex_app_server`
        case "codex_account_endpoint": self = .`codex_account_endpoint`
        case "codex_access_token": self = .`codex_access_token`
        case "cursor_current_period": self = .`cursor_current_period`
        case "cursor_app_login": self = .`cursor_app_login`
        case "cursor_cli_login": self = .`cursor_cli_login`
        case "cursor_browser_cookies": self = .`cursor_browser_cookies`
        case "opencode_go_allowance": self = .`opencode_go_allowance`
        case "opencode_zai_plan": self = .`opencode_zai_plan`
        case "opencode_local_history": self = .`opencode_local_history`
        default: self = .unknown(rawValue)
        }
    }
    public var rawValue: String {
        switch self {
        case .`claude_cli_usage`: "claude_cli_usage"
        case .`claude_oauth_endpoint`: "claude_oauth_endpoint"
        case .`claude_desktop_cache`: "claude_desktop_cache"
        case .`claude_web`: "claude_web"
        case .`codex_app_server`: "codex_app_server"
        case .`codex_account_endpoint`: "codex_account_endpoint"
        case .`codex_access_token`: "codex_access_token"
        case .`cursor_current_period`: "cursor_current_period"
        case .`cursor_app_login`: "cursor_app_login"
        case .`cursor_cli_login`: "cursor_cli_login"
        case .`cursor_browser_cookies`: "cursor_browser_cookies"
        case .`opencode_go_allowance`: "opencode_go_allowance"
        case .`opencode_zai_plan`: "opencode_zai_plan"
        case .`opencode_local_history`: "opencode_local_history"
        case .unknown(let value): value
        }
    }
    public init(from decoder: any Decoder) throws {
        let text = try decoder.singleValueContainer().decode(String.self)
        self = UsageSource(rawValue: text) ?? .unknown(text)
    }
    public func encode(to encoder: any Encoder) throws {
        var container = encoder.singleValueContainer()
        try container.encode(rawValue)
    }
}

public struct UsageWindow: Codable, Sendable {
    public var `used`: Double
    public var `resetsAt`: String
    public var `label`: String
    public init(`used`: Double, `resetsAt`: String, `label`: String) {
        self.`used` = `used`
        self.`resetsAt` = `resetsAt`
        self.`label` = `label`
    }
}

public struct UsageActivity: Codable, Sendable {
    public var `label`: String
    public var `tokens`: Int64
    public var `costUsd`: Double?
    public init(`label`: String, `tokens`: Int64, `costUsd`: Double? = nil) {
        self.`label` = `label`
        self.`tokens` = `tokens`
        self.`costUsd` = `costUsd`
    }
}

public struct UsageReading: Codable, Sendable {
    public var `provider`: UsageProvider
    public var `state`: UsageState
    public var `unavailableReason`: UsageUnavailableReason?
    public var `primary`: UsageWindow?
    public var `secondary`: UsageWindow?
    public var `activity`: UsageActivity?
    public var `source`: UsageSource
    public var `fetchedAt`: String
    public init(`provider`: UsageProvider, `state`: UsageState, `unavailableReason`: UsageUnavailableReason? = nil, `primary`: UsageWindow? = nil, `secondary`: UsageWindow? = nil, `activity`: UsageActivity? = nil, `source`: UsageSource, `fetchedAt`: String) {
        self.`provider` = `provider`
        self.`state` = `state`
        self.`unavailableReason` = `unavailableReason`
        self.`primary` = `primary`
        self.`secondary` = `secondary`
        self.`activity` = `activity`
        self.`source` = `source`
        self.`fetchedAt` = `fetchedAt`
    }
}

public struct UsageListParams: Codable, Sendable {

    public init() {

    }
}

public struct UsageListResult: Codable, Sendable {
    public var `providers`: [UsageReading]
    public init(`providers`: [UsageReading]) {
        self.`providers` = `providers`
    }
}

public struct UsageRefreshParams: Codable, Sendable {
    public var `provider`: UsageProvider?
    public var `idempotencyKey`: Id
    public init(`provider`: UsageProvider? = nil, `idempotencyKey`: Id) {
        self.`provider` = `provider`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct UsageRefreshResult: Codable, Sendable {
    public var `providers`: [UsageReading]
    public init(`providers`: [UsageReading]) {
        self.`providers` = `providers`
    }
}

public struct UsageChangedEvent: Codable, Sendable {
    public var `eventId`: Decimal
    public var `at`: String
    public var `actor`: Actor?
    public var `provider`: UsageProvider
    public var `state`: UsageState
    public var `unavailableReason`: UsageUnavailableReason?
    public var `primary`: UsageWindow?
    public var `secondary`: UsageWindow?
    public var `activity`: UsageActivity?
    public var `source`: UsageSource
    public var `fetchedAt`: String
    public init(`eventId`: Decimal, `at`: String, `actor`: Actor? = nil, `provider`: UsageProvider, `state`: UsageState, `unavailableReason`: UsageUnavailableReason? = nil, `primary`: UsageWindow? = nil, `secondary`: UsageWindow? = nil, `activity`: UsageActivity? = nil, `source`: UsageSource, `fetchedAt`: String) {
        self.`eventId` = `eventId`
        self.`at` = `at`
        self.`actor` = `actor`
        self.`provider` = `provider`
        self.`state` = `state`
        self.`unavailableReason` = `unavailableReason`
        self.`primary` = `primary`
        self.`secondary` = `secondary`
        self.`activity` = `activity`
        self.`source` = `source`
        self.`fetchedAt` = `fetchedAt`
    }
}

public enum EditorLanguage: String, Codable, Sendable, CaseIterable {
    case `plain_text` = "plain_text"
    case `rust` = "rust"
    case `swift` = "swift"
    case `typescript` = "typescript"
    case `python` = "python"
    case `json` = "json"
    case `markdown` = "markdown"
    case `shell` = "shell"
}

public enum EditorContentSource: String, Codable, Sendable, CaseIterable {
    case `buffer` = "buffer"
    case `disk` = "disk"
    case `draft` = "draft"
    case `history` = "history"
}

public enum EditorSaveFailure: String, Codable, Sendable, CaseIterable {
    case `missing` = "missing"
    case `denied` = "denied"
    case `full` = "full"
    case `other` = "other"
}

public enum FileSearchScope: String, Codable, Sendable, CaseIterable {
    case `content` = "content"
    case `path` = "path"
}

public enum HighlightKind: String, Codable, Sendable, CaseIterable {
    case `keyword` = "keyword"
    case `string` = "string"
    case `comment` = "comment"
    case `number` = "number"
    case `type` = "type"
    case `function` = "function"
    case `property` = "property"
    case `operator` = "operator"
    case `punctuation` = "punctuation"
    case `constant` = "constant"
    case `variable` = "variable"
}

public enum DiagnosticSeverity: String, Codable, Sendable, CaseIterable {
    case `error` = "error"
    case `warning` = "warning"
    case `information` = "information"
    case `hint` = "hint"
}

public enum FileSymbolKind: String, Codable, Sendable, CaseIterable {
    case `function` = "function"
    case `type` = "type"
    case `method` = "method"
    case `property` = "property"
    case `variable` = "variable"
    case `module` = "module"
}

public enum DiffLineKind: String, Codable, Sendable, CaseIterable {
    case `context` = "context"
    case `added` = "added"
    case `removed` = "removed"
}

public enum LspState: RawRepresentable, Codable, Hashable, Sendable, CaseIterable {
    case `starting`
    case `ready`
    case `restarting`
    case `unavailable`
    case `restricted`
    /// A value a later engine sends: shown as it comes, never an error.
    case unknown(String)
    public static let allCases: [LspState] = [.`starting`, .`ready`, .`restarting`, .`unavailable`, .`restricted`]
    /// Never fails: a value this build does not know is `unknown`.
    public init?(rawValue: String) {
        switch rawValue {
        case "starting": self = .`starting`
        case "ready": self = .`ready`
        case "restarting": self = .`restarting`
        case "unavailable": self = .`unavailable`
        case "restricted": self = .`restricted`
        default: self = .unknown(rawValue)
        }
    }
    public var rawValue: String {
        switch self {
        case .`starting`: "starting"
        case .`ready`: "ready"
        case .`restarting`: "restarting"
        case .`unavailable`: "unavailable"
        case .`restricted`: "restricted"
        case .unknown(let value): value
        }
    }
    public init(from decoder: any Decoder) throws {
        let text = try decoder.singleValueContainer().decode(String.self)
        self = LspState(rawValue: text) ?? .unknown(text)
    }
    public func encode(to encoder: any Encoder) throws {
        var container = encoder.singleValueContainer()
        try container.encode(rawValue)
    }
}

public struct TextPosition: Codable, Sendable {
    public var `line`: UInt32
    public var `column`: UInt32
    public init(`line`: UInt32, `column`: UInt32) {
        self.`line` = `line`
        self.`column` = `column`
    }
}

public struct TextRange: Codable, Sendable {
    public var `start`: TextPosition
    public var `end`: TextPosition
    public init(`start`: TextPosition, `end`: TextPosition) {
        self.`start` = `start`
        self.`end` = `end`
    }
}

public struct TextEdit: Codable, Sendable {
    public var `range`: TextRange
    public var `text`: String
    public init(`range`: TextRange, `text`: String) {
        self.`range` = `range`
        self.`text` = `text`
    }
}

public struct HighlightSpan: Codable, Sendable {
    public var `startColumn`: UInt32
    public var `endColumn`: UInt32
    public var `kind`: HighlightKind
    public init(`startColumn`: UInt32, `endColumn`: UInt32, `kind`: HighlightKind) {
        self.`startColumn` = `startColumn`
        self.`endColumn` = `endColumn`
        self.`kind` = `kind`
    }
}

public struct EditorLine: Codable, Sendable {
    public var `line`: UInt32
    public var `text`: String
    public var `highlights`: [HighlightSpan]
    public init(`line`: UInt32, `text`: String, `highlights`: [HighlightSpan]) {
        self.`line` = `line`
        self.`text` = `text`
        self.`highlights` = `highlights`
    }
}

public struct FileAuthor: Codable, Sendable {
    public var `actor`: Actor
    public var `name`: String
    public init(`actor`: Actor, `name`: String) {
        self.`actor` = `actor`
        self.`name` = `name`
    }
}

public struct FileDocument: Codable, Sendable {
    public var `fileId`: Id
    public var `paneId`: Id
    public var `workspaceId`: Id
    public var `path`: String
    public var `language`: EditorLanguage
    public var `revision`: Decimal
    public var `diskRevision`: Decimal
    public var `lineCount`: UInt32
    public var `byteCount`: Decimal
    public var `dirty`: Bool
    public var `conflicted`: Bool
    public var `watching`: Bool
    public init(`fileId`: Id, `paneId`: Id, `workspaceId`: Id, `path`: String, `language`: EditorLanguage, `revision`: Decimal, `diskRevision`: Decimal, `lineCount`: UInt32, `byteCount`: Decimal, `dirty`: Bool, `conflicted`: Bool, `watching`: Bool) {
        self.`fileId` = `fileId`
        self.`paneId` = `paneId`
        self.`workspaceId` = `workspaceId`
        self.`path` = `path`
        self.`language` = `language`
        self.`revision` = `revision`
        self.`diskRevision` = `diskRevision`
        self.`lineCount` = `lineCount`
        self.`byteCount` = `byteCount`
        self.`dirty` = `dirty`
        self.`conflicted` = `conflicted`
        self.`watching` = `watching`
    }
}

public struct FileOpenParams: Codable, Sendable {
    public var `workspaceId`: Id
    public var `path`: String
    public var `line`: UInt32?
    public var `column`: UInt32?
    public var `preview`: Bool?
    public var `idempotencyKey`: Id
    public init(`workspaceId`: Id, `path`: String, `line`: UInt32? = nil, `column`: UInt32? = nil, `preview`: Bool? = nil, `idempotencyKey`: Id) {
        self.`workspaceId` = `workspaceId`
        self.`path` = `path`
        self.`line` = `line`
        self.`column` = `column`
        self.`preview` = `preview`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct FileOpenResult: Codable, Sendable {
    public var `file`: FileDocument
    public var `pane`: Pane
    public var `viewport`: FileReadResult
    public init(`file`: FileDocument, `pane`: Pane, `viewport`: FileReadResult) {
        self.`file` = `file`
        self.`pane` = `pane`
        self.`viewport` = `viewport`
    }
}

public struct FileReadParams: Codable, Sendable {
    public var `fileId`: Id
    public var `revision`: Decimal?
    public var `source`: EditorContentSource?
    public var `versionId`: Id?
    public var `fromLine`: UInt32
    public var `lineCount`: UInt32
    public init(`fileId`: Id, `revision`: Decimal? = nil, `source`: EditorContentSource? = nil, `versionId`: Id? = nil, `fromLine`: UInt32, `lineCount`: UInt32) {
        self.`fileId` = `fileId`
        self.`revision` = `revision`
        self.`source` = `source`
        self.`versionId` = `versionId`
        self.`fromLine` = `fromLine`
        self.`lineCount` = `lineCount`
    }
}

public struct FileReadResult: Codable, Sendable {
    public var `file`: FileDocument
    public var `source`: EditorContentSource
    public var `fromLine`: UInt32
    public var `toLine`: UInt32
    public var `lines`: [EditorLine]
    public var `saveFailure`: EditorSaveFailure?
    public init(`file`: FileDocument, `source`: EditorContentSource, `fromLine`: UInt32, `toLine`: UInt32, `lines`: [EditorLine], `saveFailure`: EditorSaveFailure? = nil) {
        self.`file` = `file`
        self.`source` = `source`
        self.`fromLine` = `fromLine`
        self.`toLine` = `toLine`
        self.`lines` = `lines`
        self.`saveFailure` = `saveFailure`
    }
}

public struct FileWriteParams: Codable, Sendable {
    public var `fileId`: Id
    public var `baseRevision`: Decimal
    public var `edits`: [TextEdit]
    public var `author`: FileAuthor
    public var `idempotencyKey`: Id
    public init(`fileId`: Id, `baseRevision`: Decimal, `edits`: [TextEdit], `author`: FileAuthor, `idempotencyKey`: Id) {
        self.`fileId` = `fileId`
        self.`baseRevision` = `baseRevision`
        self.`edits` = `edits`
        self.`author` = `author`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct FileWriteResult: Codable, Sendable {
    public var `file`: FileDocument
    public var `changedLines`: [UInt32]
    public init(`file`: FileDocument, `changedLines`: [UInt32]) {
        self.`file` = `file`
        self.`changedLines` = `changedLines`
    }
}

public struct FileSaveParams: Codable, Sendable {
    public var `fileId`: Id
    public var `keep`: FileConflictChoice?
    public var `baseRevision`: Decimal?
    public var `diskRevision`: Decimal?
    public init(`fileId`: Id, `keep`: FileConflictChoice? = nil, `baseRevision`: Decimal? = nil, `diskRevision`: Decimal? = nil) {
        self.`fileId` = `fileId`
        self.`keep` = `keep`
        self.`baseRevision` = `baseRevision`
        self.`diskRevision` = `diskRevision`
    }
}

public struct FileSaveResult: Codable, Sendable {
    public var `file`: FileDocument
    public init(`file`: FileDocument) {
        self.`file` = `file`
    }
}

public struct FileWatchParams: Codable, Sendable {
    public var `fileId`: Id
    public var `watch`: Bool
    public var `idempotencyKey`: Id
    public init(`fileId`: Id, `watch`: Bool, `idempotencyKey`: Id) {
        self.`fileId` = `fileId`
        self.`watch` = `watch`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct FileWatchResult: Codable, Sendable {
    public var `fileId`: Id
    public var `watching`: Bool
    public init(`fileId`: Id, `watching`: Bool) {
        self.`fileId` = `fileId`
        self.`watching` = `watching`
    }
}

public struct FileVersion: Codable, Sendable {
    public var `versionId`: Id
    public var `fileId`: Id
    public var `revision`: Decimal
    public var `createdAt`: String
    public var `author`: FileAuthor
    public var `byteCount`: Decimal
    public init(`versionId`: Id, `fileId`: Id, `revision`: Decimal, `createdAt`: String, `author`: FileAuthor, `byteCount`: Decimal) {
        self.`versionId` = `versionId`
        self.`fileId` = `fileId`
        self.`revision` = `revision`
        self.`createdAt` = `createdAt`
        self.`author` = `author`
        self.`byteCount` = `byteCount`
    }
}

public struct FileHistoryParams: Codable, Sendable {
    public var `fileId`: Id
    public var `cursor`: Id?
    public var `limit`: UInt32
    public init(`fileId`: Id, `cursor`: Id? = nil, `limit`: UInt32) {
        self.`fileId` = `fileId`
        self.`cursor` = `cursor`
        self.`limit` = `limit`
    }
}

public struct FileHistoryResult: Codable, Sendable {
    public var `items`: [FileVersion]
    public var `nextCursor`: Id?
    public init(`items`: [FileVersion], `nextCursor`: Id? = nil) {
        self.`items` = `items`
        self.`nextCursor` = `nextCursor`
    }
}

public struct FileRevertParams: Codable, Sendable {
    public var `fileId`: Id
    public var `versionId`: Id
    public var `baseRevision`: Decimal
    public var `idempotencyKey`: Id
    public init(`fileId`: Id, `versionId`: Id, `baseRevision`: Decimal, `idempotencyKey`: Id) {
        self.`fileId` = `fileId`
        self.`versionId` = `versionId`
        self.`baseRevision` = `baseRevision`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct FileRevertResult: Codable, Sendable {
    public var `file`: FileDocument
    public init(`file`: FileDocument) {
        self.`file` = `file`
    }
}

public struct FileUndoParams: Codable, Sendable {
    public var `fileId`: Id
    public var `baseRevision`: Decimal
    public var `idempotencyKey`: Id
    public init(`fileId`: Id, `baseRevision`: Decimal, `idempotencyKey`: Id) {
        self.`fileId` = `fileId`
        self.`baseRevision` = `baseRevision`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct FileUndoResult: Codable, Sendable {
    public var `file`: FileDocument
    public var `applied`: Bool
    public var `changedLines`: [UInt32]
    public var `cursor`: TextPosition?
    public init(`file`: FileDocument, `applied`: Bool, `changedLines`: [UInt32], `cursor`: TextPosition? = nil) {
        self.`file` = `file`
        self.`applied` = `applied`
        self.`changedLines` = `changedLines`
        self.`cursor` = `cursor`
    }
}

public enum ProjectEntryKind: String, Codable, Sendable, CaseIterable {
    case `file` = "file"
    case `directory` = "directory"
}

public struct ProjectEntry: Codable, Sendable {
    public var `name`: String
    public var `path`: String
    public var `kind`: ProjectEntryKind
    public var `ignored`: Bool
    public init(`name`: String, `path`: String, `kind`: ProjectEntryKind, `ignored`: Bool) {
        self.`name` = `name`
        self.`path` = `path`
        self.`kind` = `kind`
        self.`ignored` = `ignored`
    }
}

public struct ProjectTreeListParams: Codable, Sendable {
    public var `workspaceId`: Id
    public var `path`: String
    public var `showIgnored`: Bool?
    public init(`workspaceId`: Id, `path`: String, `showIgnored`: Bool? = nil) {
        self.`workspaceId` = `workspaceId`
        self.`path` = `path`
        self.`showIgnored` = `showIgnored`
    }
}

public struct ProjectTreeListResult: Codable, Sendable {
    public var `workspaceId`: Id
    public var `path`: String
    public var `entries`: [ProjectEntry]
    public var `truncated`: Bool
    public init(`workspaceId`: Id, `path`: String, `entries`: [ProjectEntry], `truncated`: Bool) {
        self.`workspaceId` = `workspaceId`
        self.`path` = `path`
        self.`entries` = `entries`
        self.`truncated` = `truncated`
    }
}

public struct ProjectTreeWatchParams: Codable, Sendable {
    public var `workspaceId`: Id
    public var `paths`: [String]
    public init(`workspaceId`: Id, `paths`: [String]) {
        self.`workspaceId` = `workspaceId`
        self.`paths` = `paths`
    }
}

public struct ProjectTreeWatchResult: Codable, Sendable {
    public var `workspaceId`: Id
    public var `paths`: [String]
    public init(`workspaceId`: Id, `paths`: [String]) {
        self.`workspaceId` = `workspaceId`
        self.`paths` = `paths`
    }
}

public struct ProjectTreeChangedEvent: Codable, Sendable {
    public var `workspaceId`: Id
    public var `paths`: [String]
    public init(`workspaceId`: Id, `paths`: [String]) {
        self.`workspaceId` = `workspaceId`
        self.`paths` = `paths`
    }
}

public struct ProjectEntryCreateParams: Codable, Sendable {
    public var `workspaceId`: Id
    public var `path`: String
    public var `kind`: ProjectEntryKind
    public var `idempotencyKey`: Id
    public init(`workspaceId`: Id, `path`: String, `kind`: ProjectEntryKind, `idempotencyKey`: Id) {
        self.`workspaceId` = `workspaceId`
        self.`path` = `path`
        self.`kind` = `kind`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct ProjectEntryCreateResult: Codable, Sendable {
    public var `workspaceId`: Id
    public var `entry`: ProjectEntry
    public init(`workspaceId`: Id, `entry`: ProjectEntry) {
        self.`workspaceId` = `workspaceId`
        self.`entry` = `entry`
    }
}

public struct ProjectFolderCreateParams: Codable, Sendable {
    public var `name`: String
    public var `idempotencyKey`: Id
    public init(`name`: String, `idempotencyKey`: Id) {
        self.`name` = `name`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct ProjectFolderCreateResult: Codable, Sendable {
    public var `path`: String
    public init(`path`: String) {
        self.`path` = `path`
    }
}

public struct FolderListParams: Codable, Sendable {
    public var `path`: String?
    public var `name`: String?
    public init(`path`: String? = nil, `name`: String? = nil) {
        self.`path` = `path`
        self.`name` = `name`
    }
}

public struct FolderListResult: Codable, Sendable {
    public var `path`: String
    public var `parent`: String?
    public var `roots`: [String]?
    public var `folders`: [String]
    public var `truncated`: Bool
    public init(`path`: String, `parent`: String? = nil, `roots`: [String]? = nil, `folders`: [String], `truncated`: Bool) {
        self.`path` = `path`
        self.`parent` = `parent`
        self.`roots` = `roots`
        self.`folders` = `folders`
        self.`truncated` = `truncated`
    }
}

public struct ProjectEntryRenameParams: Codable, Sendable {
    public var `workspaceId`: Id
    public var `from`: String
    public var `to`: String
    public var `idempotencyKey`: Id
    public init(`workspaceId`: Id, `from`: String, `to`: String, `idempotencyKey`: Id) {
        self.`workspaceId` = `workspaceId`
        self.`from` = `from`
        self.`to` = `to`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct ProjectEntryRenameResult: Codable, Sendable {
    public var `workspaceId`: Id
    public var `from`: String
    public var `to`: String
    public var `files`: [FileDocument]
    public init(`workspaceId`: Id, `from`: String, `to`: String, `files`: [FileDocument]) {
        self.`workspaceId` = `workspaceId`
        self.`from` = `from`
        self.`to` = `to`
        self.`files` = `files`
    }
}

public struct ProjectEntryRenamedEvent: Codable, Sendable {
    public var `eventId`: Decimal
    public var `at`: String
    public var `actor`: Actor?
    public var `workspaceId`: Id
    public var `from`: String
    public var `to`: String
    public var `files`: [FileDocument]
    public init(`eventId`: Decimal, `at`: String, `actor`: Actor? = nil, `workspaceId`: Id, `from`: String, `to`: String, `files`: [FileDocument]) {
        self.`eventId` = `eventId`
        self.`at` = `at`
        self.`actor` = `actor`
        self.`workspaceId` = `workspaceId`
        self.`from` = `from`
        self.`to` = `to`
        self.`files` = `files`
    }
}

public enum ProjectDeleteOutcome: String, Codable, Sendable, CaseIterable {
    case `trashed` = "trashed"
    case `deleted` = "deleted"
    case `needs_confirmation` = "needs_confirmation"
}

public struct ProjectEntryDeleteParams: Codable, Sendable {
    public var `workspaceId`: Id
    public var `path`: String
    public var `permanent`: Bool?
    public var `idempotencyKey`: Id
    public init(`workspaceId`: Id, `path`: String, `permanent`: Bool? = nil, `idempotencyKey`: Id) {
        self.`workspaceId` = `workspaceId`
        self.`path` = `path`
        self.`permanent` = `permanent`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct ProjectEntryDeleteResult: Codable, Sendable {
    public var `workspaceId`: Id
    public var `path`: String
    public var `outcome`: ProjectDeleteOutcome
    public init(`workspaceId`: Id, `path`: String, `outcome`: ProjectDeleteOutcome) {
        self.`workspaceId` = `workspaceId`
        self.`path` = `path`
        self.`outcome` = `outcome`
    }
}

public struct EditorTab: Codable, Sendable {
    public var `paneId`: Id
    public var `fileId`: Id
    public var `path`: String
    public var `preview`: Bool
    public var `previewRevision`: Decimal?
    public init(`paneId`: Id, `fileId`: Id, `path`: String, `preview`: Bool, `previewRevision`: Decimal? = nil) {
        self.`paneId` = `paneId`
        self.`fileId` = `fileId`
        self.`path` = `path`
        self.`preview` = `preview`
        self.`previewRevision` = `previewRevision`
    }
}

public struct EditorTabsListParams: Codable, Sendable {
    public var `workspaceId`: Id
    public init(`workspaceId`: Id) {
        self.`workspaceId` = `workspaceId`
    }
}

public struct EditorTabsListResult: Codable, Sendable {
    public var `workspaceId`: Id
    public var `tabs`: [EditorTab]
    public init(`workspaceId`: Id, `tabs`: [EditorTab]) {
        self.`workspaceId` = `workspaceId`
        self.`tabs` = `tabs`
    }
}

public struct EditorTabsMoveParams: Codable, Sendable {
    public var `workspaceId`: Id
    public var `paneId`: Id
    public var `index`: UInt32
    public var `idempotencyKey`: Id
    public init(`workspaceId`: Id, `paneId`: Id, `index`: UInt32, `idempotencyKey`: Id) {
        self.`workspaceId` = `workspaceId`
        self.`paneId` = `paneId`
        self.`index` = `index`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct EditorTabsUpdatedEvent: Codable, Sendable {
    public var `eventId`: Decimal
    public var `at`: String
    public var `actor`: Actor?
    public var `workspaceId`: Id
    public var `tabs`: [EditorTab]
    public init(`eventId`: Decimal, `at`: String, `actor`: Actor? = nil, `workspaceId`: Id, `tabs`: [EditorTab]) {
        self.`eventId` = `eventId`
        self.`at` = `at`
        self.`actor` = `actor`
        self.`workspaceId` = `workspaceId`
        self.`tabs` = `tabs`
    }
}

public struct FileSearchMatch: Codable, Sendable {
    public var `workspaceId`: Id
    public var `path`: String
    public var `range`: TextRange
    public var `preview`: String
    public init(`workspaceId`: Id, `path`: String, `range`: TextRange, `preview`: String) {
        self.`workspaceId` = `workspaceId`
        self.`path` = `path`
        self.`range` = `range`
        self.`preview` = `preview`
    }
}

public struct FileSearchParams: Codable, Sendable {
    public var `workspaceId`: Id
    public var `scope`: FileSearchScope?
    public var `query`: String
    public var `replacement`: String?
    public var `caseSensitive`: Bool
    public var `limit`: UInt32
    public var `idempotencyKey`: Id
    public init(`workspaceId`: Id, `scope`: FileSearchScope? = nil, `query`: String, `replacement`: String? = nil, `caseSensitive`: Bool, `limit`: UInt32, `idempotencyKey`: Id) {
        self.`workspaceId` = `workspaceId`
        self.`scope` = `scope`
        self.`query` = `query`
        self.`replacement` = `replacement`
        self.`caseSensitive` = `caseSensitive`
        self.`limit` = `limit`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct FileSearchResult: Codable, Sendable {
    public var `items`: [FileSearchMatch]
    public var `replaced`: UInt32
    public init(`items`: [FileSearchMatch], `replaced`: UInt32) {
        self.`items` = `items`
        self.`replaced` = `replaced`
    }
}

public enum FileFindDirection: String, Codable, Sendable, CaseIterable {
    case `next` = "next"
    case `previous` = "previous"
}

public struct FileFindQuery: Codable, Sendable {
    public var `text`: String
    public var `caseSensitive`: Bool
    public var `wholeWord`: Bool
    public var `regex`: Bool
    public init(`text`: String, `caseSensitive`: Bool, `wholeWord`: Bool, `regex`: Bool) {
        self.`text` = `text`
        self.`caseSensitive` = `caseSensitive`
        self.`wholeWord` = `wholeWord`
        self.`regex` = `regex`
    }
}

public struct FileFindParams: Codable, Sendable {
    public var `fileId`: Id
    public var `revision`: Decimal
    public var `query`: FileFindQuery
    public var `from`: TextPosition
    public var `direction`: FileFindDirection
    public var `visibleFromLine`: UInt32?
    public var `visibleLineCount`: UInt32?
    public init(`fileId`: Id, `revision`: Decimal, `query`: FileFindQuery, `from`: TextPosition, `direction`: FileFindDirection, `visibleFromLine`: UInt32? = nil, `visibleLineCount`: UInt32? = nil) {
        self.`fileId` = `fileId`
        self.`revision` = `revision`
        self.`query` = `query`
        self.`from` = `from`
        self.`direction` = `direction`
        self.`visibleFromLine` = `visibleFromLine`
        self.`visibleLineCount` = `visibleLineCount`
    }
}

public struct FileFindMatch: Codable, Sendable {
    public var `index`: UInt32
    public var `range`: TextRange
    public init(`index`: UInt32, `range`: TextRange) {
        self.`index` = `index`
        self.`range` = `range`
    }
}

public struct FileFindResult: Codable, Sendable {
    public var `revision`: Decimal
    public var `total`: UInt32
    public var `current`: FileFindMatch?
    public var `visible`: [TextRange]
    public init(`revision`: Decimal, `total`: UInt32, `current`: FileFindMatch? = nil, `visible`: [TextRange]) {
        self.`revision` = `revision`
        self.`total` = `total`
        self.`current` = `current`
        self.`visible` = `visible`
    }
}

public struct FileReplaceParams: Codable, Sendable {
    public var `fileId`: Id
    public var `baseRevision`: Decimal
    public var `query`: FileFindQuery
    public var `replacement`: String
    public var `range`: TextRange?
    public var `idempotencyKey`: Id
    public init(`fileId`: Id, `baseRevision`: Decimal, `query`: FileFindQuery, `replacement`: String, `range`: TextRange? = nil, `idempotencyKey`: Id) {
        self.`fileId` = `fileId`
        self.`baseRevision` = `baseRevision`
        self.`query` = `query`
        self.`replacement` = `replacement`
        self.`range` = `range`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct FileReplaceResult: Codable, Sendable {
    public var `file`: FileDocument
    public var `replaced`: UInt32
    public var `changedLines`: [UInt32]
    public var `cursor`: TextPosition?
    public init(`file`: FileDocument, `replaced`: UInt32, `changedLines`: [UInt32], `cursor`: TextPosition? = nil) {
        self.`file` = `file`
        self.`replaced` = `replaced`
        self.`changedLines` = `changedLines`
        self.`cursor` = `cursor`
    }
}

public struct FileSymbol: Codable, Sendable {
    public var `name`: String
    public var `kind`: FileSymbolKind
    public var `range`: TextRange
    public var `selectionRange`: TextRange
    public init(`name`: String, `kind`: FileSymbolKind, `range`: TextRange, `selectionRange`: TextRange) {
        self.`name` = `name`
        self.`kind` = `kind`
        self.`range` = `range`
        self.`selectionRange` = `selectionRange`
    }
}

public struct FileSymbolsParams: Codable, Sendable {
    public var `fileId`: Id
    public var `revision`: Decimal
    public init(`fileId`: Id, `revision`: Decimal) {
        self.`fileId` = `fileId`
        self.`revision` = `revision`
    }
}

public struct FileSymbolsResult: Codable, Sendable {
    public var `items`: [FileSymbol]
    public init(`items`: [FileSymbol]) {
        self.`items` = `items`
    }
}

public struct FileLocation: Codable, Sendable {
    public var `workspaceId`: Id
    public var `path`: String
    public var `range`: TextRange
    public init(`workspaceId`: Id, `path`: String, `range`: TextRange) {
        self.`workspaceId` = `workspaceId`
        self.`path` = `path`
        self.`range` = `range`
    }
}

public struct FilePositionParams: Codable, Sendable {
    public var `fileId`: Id
    public var `revision`: Decimal
    public var `position`: TextPosition
    public init(`fileId`: Id, `revision`: Decimal, `position`: TextPosition) {
        self.`fileId` = `fileId`
        self.`revision` = `revision`
        self.`position` = `position`
    }
}

public struct FileDefinitionResult: Codable, Sendable {
    public var `location`: FileLocation?
    public init(`location`: FileLocation? = nil) {
        self.`location` = `location`
    }
}

public struct FileReferencesResult: Codable, Sendable {
    public var `items`: [FileLocation]
    public init(`items`: [FileLocation]) {
        self.`items` = `items`
    }
}

public struct FileDiagnostic: Codable, Sendable {
    public var `diagnosticId`: Id
    public var `range`: TextRange
    public var `severity`: DiagnosticSeverity
    public var `message`: String
    public var `source`: String
    public init(`diagnosticId`: Id, `range`: TextRange, `severity`: DiagnosticSeverity, `message`: String, `source`: String) {
        self.`diagnosticId` = `diagnosticId`
        self.`range` = `range`
        self.`severity` = `severity`
        self.`message` = `message`
        self.`source` = `source`
    }
}

public struct FileDiagnosticsParams: Codable, Sendable {
    public var `fileId`: Id
    public var `revision`: Decimal
    public init(`fileId`: Id, `revision`: Decimal) {
        self.`fileId` = `fileId`
        self.`revision` = `revision`
    }
}

public struct FileDiagnosticsResult: Codable, Sendable {
    public var `items`: [FileDiagnostic]
    public init(`items`: [FileDiagnostic]) {
        self.`items` = `items`
    }
}

public struct FileBlame: Codable, Sendable {
    public var `line`: UInt32
    public var `commit`: String
    public var `author`: String
    public var `summary`: String
    public init(`line`: UInt32, `commit`: String, `author`: String, `summary`: String) {
        self.`line` = `line`
        self.`commit` = `commit`
        self.`author` = `author`
        self.`summary` = `summary`
    }
}

public struct DiffLine: Codable, Sendable {
    public var `kind`: DiffLineKind
    public var `oldLine`: UInt32?
    public var `newLine`: UInt32?
    public var `text`: String
    public var `author`: FileAuthor?
    public init(`kind`: DiffLineKind, `oldLine`: UInt32? = nil, `newLine`: UInt32? = nil, `text`: String, `author`: FileAuthor? = nil) {
        self.`kind` = `kind`
        self.`oldLine` = `oldLine`
        self.`newLine` = `newLine`
        self.`text` = `text`
        self.`author` = `author`
    }
}

public struct DiffHunk: Codable, Sendable {
    public var `hunkId`: Id
    public var `oldStart`: UInt32
    public var `oldLines`: UInt32
    public var `newStart`: UInt32
    public var `newLines`: UInt32
    public var `lines`: [DiffLine]
    public init(`hunkId`: Id, `oldStart`: UInt32, `oldLines`: UInt32, `newStart`: UInt32, `newLines`: UInt32, `lines`: [DiffLine]) {
        self.`hunkId` = `hunkId`
        self.`oldStart` = `oldStart`
        self.`oldLines` = `oldLines`
        self.`newStart` = `newStart`
        self.`newLines` = `newLines`
        self.`lines` = `lines`
    }
}

public struct FileDiffParams: Codable, Sendable {
    public var `fileId`: Id
    public var `revision`: Decimal
    public init(`fileId`: Id, `revision`: Decimal) {
        self.`fileId` = `fileId`
        self.`revision` = `revision`
    }
}

public struct FileDiffResult: Codable, Sendable {
    public var `fileId`: Id
    public var `revision`: Decimal
    public var `hunks`: [DiffHunk]
    public var `blame`: [FileBlame]
    public init(`fileId`: Id, `revision`: Decimal, `hunks`: [DiffHunk], `blame`: [FileBlame]) {
        self.`fileId` = `fileId`
        self.`revision` = `revision`
        self.`hunks` = `hunks`
        self.`blame` = `blame`
    }
}

public struct FileFormatParams: Codable, Sendable {
    public var `fileId`: Id
    public var `baseRevision`: Decimal
    public var `idempotencyKey`: Id
    public init(`fileId`: Id, `baseRevision`: Decimal, `idempotencyKey`: Id) {
        self.`fileId` = `fileId`
        self.`baseRevision` = `baseRevision`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct FileFormatResult: Codable, Sendable {
    public var `file`: FileDocument
    public init(`file`: FileDocument) {
        self.`file` = `file`
    }
}

public struct EditorReviewParams: Codable, Sendable {
    public var `fileId`: Id
    public var `hunkId`: Id
    public var `baseRevision`: Decimal
    public var `idempotencyKey`: Id
    public init(`fileId`: Id, `hunkId`: Id, `baseRevision`: Decimal, `idempotencyKey`: Id) {
        self.`fileId` = `fileId`
        self.`hunkId` = `hunkId`
        self.`baseRevision` = `baseRevision`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct EditorReviewResult: Codable, Sendable {
    public var `file`: FileDocument
    public var `hunkId`: Id
    public init(`file`: FileDocument, `hunkId`: Id) {
        self.`file` = `file`
        self.`hunkId` = `hunkId`
    }
}

public struct EditorReviewCommentParams: Codable, Sendable {
    public var `fileId`: Id
    public var `range`: TextRange
    public var `body`: String
    public var `idempotencyKey`: Id
    public init(`fileId`: Id, `range`: TextRange, `body`: String, `idempotencyKey`: Id) {
        self.`fileId` = `fileId`
        self.`range` = `range`
        self.`body` = `body`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct EditorReviewCommentResult: Codable, Sendable {
    public var `commentId`: Id
    public var `taskId`: Id?
    public var `delivered`: Bool
    public init(`commentId`: Id, `taskId`: Id? = nil, `delivered`: Bool) {
        self.`commentId` = `commentId`
        self.`taskId` = `taskId`
        self.`delivered` = `delivered`
    }
}

public struct LspServerStatus: Codable, Sendable {
    public var `language`: EditorLanguage
    public var `state`: LspState
    public var `generation`: UInt32
    public var `detail`: String?
    public var `safeMode`: Bool?
    public init(`language`: EditorLanguage, `state`: LspState, `generation`: UInt32, `detail`: String? = nil, `safeMode`: Bool? = nil) {
        self.`language` = `language`
        self.`state` = `state`
        self.`generation` = `generation`
        self.`detail` = `detail`
        self.`safeMode` = `safeMode`
    }
}

public struct LspStatusParams: Codable, Sendable {
    public var `workspaceId`: Id?
    public var `language`: EditorLanguage?
    public init(`workspaceId`: Id? = nil, `language`: EditorLanguage? = nil) {
        self.`workspaceId` = `workspaceId`
        self.`language` = `language`
    }
}

public struct LspStatusResult: Codable, Sendable {
    public var `servers`: [LspServerStatus]
    public init(`servers`: [LspServerStatus]) {
        self.`servers` = `servers`
    }
}

public struct FileChangedOnDiskEvent: Codable, Sendable {
    public var `eventId`: Decimal
    public var `at`: String
    public var `actor`: Actor?
    public var `fileId`: Id
    public var `diskRevision`: Decimal
    public var `changedLines`: [UInt32]
    public init(`eventId`: Decimal, `at`: String, `actor`: Actor? = nil, `fileId`: Id, `diskRevision`: Decimal, `changedLines`: [UInt32]) {
        self.`eventId` = `eventId`
        self.`at` = `at`
        self.`actor` = `actor`
        self.`fileId` = `fileId`
        self.`diskRevision` = `diskRevision`
        self.`changedLines` = `changedLines`
    }
}

public struct FileSavedEvent: Codable, Sendable {
    public var `eventId`: Decimal
    public var `at`: String
    public var `actor`: Actor?
    public var `file`: FileDocument
    public var `by`: FileAuthor
    public init(`eventId`: Decimal, `at`: String, `actor`: Actor? = nil, `file`: FileDocument, `by`: FileAuthor) {
        self.`eventId` = `eventId`
        self.`at` = `at`
        self.`actor` = `actor`
        self.`file` = `file`
        self.`by` = `by`
    }
}

public struct FileSaveFailedEvent: Codable, Sendable {
    public var `fileId`: Id
    public var `reason`: EditorSaveFailure
    public init(`fileId`: Id, `reason`: EditorSaveFailure) {
        self.`fileId` = `fileId`
        self.`reason` = `reason`
    }
}

public enum FileConflictChoice: String, Codable, Sendable, CaseIterable {
    case `draft` = "draft"
    case `disk` = "disk"
}

public struct FileConflictEvent: Codable, Sendable {
    public var `eventId`: Decimal
    public var `at`: String
    public var `actor`: Actor?
    public var `fileId`: Id
    public var `baseRevision`: Decimal
    public var `draftRevision`: Decimal
    public var `diskRevision`: Decimal
    public init(`eventId`: Decimal, `at`: String, `actor`: Actor? = nil, `fileId`: Id, `baseRevision`: Decimal, `draftRevision`: Decimal, `diskRevision`: Decimal) {
        self.`eventId` = `eventId`
        self.`at` = `at`
        self.`actor` = `actor`
        self.`fileId` = `fileId`
        self.`baseRevision` = `baseRevision`
        self.`draftRevision` = `draftRevision`
        self.`diskRevision` = `diskRevision`
    }
}

public struct LspDiagnosticsEvent: Codable, Sendable {
    public var `eventId`: Decimal
    public var `at`: String
    public var `actor`: Actor?
    public var `fileId`: Id
    public var `revision`: Decimal
    public var `items`: [FileDiagnostic]
    public init(`eventId`: Decimal, `at`: String, `actor`: Actor? = nil, `fileId`: Id, `revision`: Decimal, `items`: [FileDiagnostic]) {
        self.`eventId` = `eventId`
        self.`at` = `at`
        self.`actor` = `actor`
        self.`fileId` = `fileId`
        self.`revision` = `revision`
        self.`items` = `items`
    }
}

public struct EditorAgentCursorEvent: Codable, Sendable {
    public var `eventId`: Decimal
    public var `at`: String
    public var `actor`: Actor?
    public var `fileId`: Id
    public var `paneId`: Id
    public var `name`: String
    public var `position`: TextPosition
    public init(`eventId`: Decimal, `at`: String, `actor`: Actor? = nil, `fileId`: Id, `paneId`: Id, `name`: String, `position`: TextPosition) {
        self.`eventId` = `eventId`
        self.`at` = `at`
        self.`actor` = `actor`
        self.`fileId` = `fileId`
        self.`paneId` = `paneId`
        self.`name` = `name`
        self.`position` = `position`
    }
}

public struct EditorReviewRequestedEvent: Codable, Sendable {
    public var `eventId`: Decimal
    public var `at`: String
    public var `actor`: Actor?
    public var `fileId`: Id
    public var `revision`: Decimal
    public var `paneId`: Id
    public var `hunks`: [DiffHunk]
    public init(`eventId`: Decimal, `at`: String, `actor`: Actor? = nil, `fileId`: Id, `revision`: Decimal, `paneId`: Id, `hunks`: [DiffHunk]) {
        self.`eventId` = `eventId`
        self.`at` = `at`
        self.`actor` = `actor`
        self.`fileId` = `fileId`
        self.`revision` = `revision`
        self.`paneId` = `paneId`
        self.`hunks` = `hunks`
    }
}

public enum ClientCapability: String, Codable, Sendable, CaseIterable {
    case `web_host` = "web_host"
}

public enum EngineCapability: String, Codable, Sendable, CaseIterable {
    case `terminal` = "terminal"
    case `workspaces` = "workspaces"
    case `snapshot_parts` = "snapshot-parts"
    case `event_replay` = "event-replay"
    case `terminal_replay` = "terminal-replay"
    case `device_pairing` = "device-pairing"
    case `workspace_tasks` = "workspace-tasks"
    case `subscription_usage` = "subscription-usage"
    case `push` = "push"
    case `ink_recognition` = "ink-recognition"
    case `pairing_code` = "pairing-code"
    case `avatars` = "avatars"
    case `session_move` = "session-move"
    case `view_say` = "view-say"
    case `conflict_choice` = "conflict-choice"
    case `folder_list` = "folder-list"
    case `terminal_messages` = "terminal-messages"
}

public enum WebInteractionMode: String, Codable, Sendable, CaseIterable {
    case `structured` = "structured"
    case `human` = "human"
}

public enum WebNavigationAction: String, Codable, Sendable, CaseIterable {
    case `back` = "back"
    case `forward` = "forward"
    case `reload` = "reload"
    case `reload_ignoring_cache` = "reload_ignoring_cache"
}

public enum WebViewportPreset: String, Codable, Sendable, CaseIterable {
    case `iphone_se` = "iphone_se"
    case `iphone15_pro` = "iphone_15_pro"
    case `ipad` = "ipad"
    case `responsive` = "responsive"
}

public enum WebConsoleLevel: String, Codable, Sendable, CaseIterable {
    case `debug` = "debug"
    case `info` = "info"
    case `warning` = "warning"
    case `error` = "error"
}

public enum WebSessionState: String, Codable, Sendable, CaseIterable {
    case `anonymous` = "anonymous"
    case `permission_required` = "permission_required"
    case `granted` = "granted"
    case `incognito` = "incognito"
}

public enum WebCommandKind: String, Codable, Sendable, CaseIterable {
    case `navigate` = "navigate"
    case `snapshot` = "snapshot"
    case `click` = "click"
    case `type` = "type"
    case `press` = "press"
    case `hover` = "hover"
    case `select` = "select"
    case `scroll` = "scroll"
    case `wait` = "wait"
    case `evaluate` = "evaluate"
    case `screenshot` = "screenshot"
    case `read` = "read"
    case `console` = "console"
    case `network` = "network"
    case `resize` = "resize"
    case `close` = "close"
}

public struct WebViewport: Codable, Sendable {
    public var `width`: UInt32
    public var `height`: UInt32
    public var `preset`: WebViewportPreset
    public var `zoomPercent`: UInt32
    public init(`width`: UInt32, `height`: UInt32, `preset`: WebViewportPreset, `zoomPercent`: UInt32) {
        self.`width` = `width`
        self.`height` = `height`
        self.`preset` = `preset`
        self.`zoomPercent` = `zoomPercent`
    }
}

public struct WebRect: Codable, Sendable {
    public var `x`: Int64
    public var `y`: Int64
    public var `width`: UInt32
    public var `height`: UInt32
    public init(`x`: Int64, `y`: Int64, `width`: UInt32, `height`: UInt32) {
        self.`x` = `x`
        self.`y` = `y`
        self.`width` = `width`
        self.`height` = `height`
    }
}

public struct WebSnapshotNode: Codable, Sendable {
    public var `ref`: Id
    public var `role`: String
    public var `name`: String
    public var `state`: String
    public var `value`: String?
    public var `rect`: WebRect
    public var `parentRef`: Id?
    public init(`ref`: Id, `role`: String, `name`: String, `state`: String, `value`: String? = nil, `rect`: WebRect, `parentRef`: Id? = nil) {
        self.`ref` = `ref`
        self.`role` = `role`
        self.`name` = `name`
        self.`state` = `state`
        self.`value` = `value`
        self.`rect` = `rect`
        self.`parentRef` = `parentRef`
    }
}

public struct WebConsoleEntry: Codable, Sendable {
    public var `sequence`: Decimal
    public var `level`: WebConsoleLevel
    public var `text`: String
    public var `source`: String
    public var `at`: String
    public init(`sequence`: Decimal, `level`: WebConsoleLevel, `text`: String, `source`: String, `at`: String) {
        self.`sequence` = `sequence`
        self.`level` = `level`
        self.`text` = `text`
        self.`source` = `source`
        self.`at` = `at`
    }
}

public struct WebNetworkEntry: Codable, Sendable {
    public var `sequence`: Decimal
    public var `method`: String
    public var `url`: String
    public var `status`: UInt32
    public var `durationMs`: UInt32
    public var `bytes`: Decimal
    public var `at`: String
    public init(`sequence`: Decimal, `method`: String, `url`: String, `status`: UInt32, `durationMs`: UInt32, `bytes`: Decimal, `at`: String) {
        self.`sequence` = `sequence`
        self.`method` = `method`
        self.`url` = `url`
        self.`status` = `status`
        self.`durationMs` = `durationMs`
        self.`bytes` = `bytes`
        self.`at` = `at`
    }
}

public struct LocalServer: Codable, Sendable {
    public var `port`: UInt32
    public var `pid`: UInt32
    public var `command`: String
    public var `cwd`: String
    public var `title`: String?
    public init(`port`: UInt32, `pid`: UInt32, `command`: String, `cwd`: String, `title`: String? = nil) {
        self.`port` = `port`
        self.`pid` = `pid`
        self.`command` = `command`
        self.`cwd` = `cwd`
        self.`title` = `title`
    }
}

public struct WebComputedStyles: Codable, Sendable {
    public var `boxSizing`: String
    public var `color`: String
    public var `background`: String
    public var `font`: String
    public var `border`: String
    public var `borderRadius`: String
    public var `display`: String
    public var `position`: String
    public init(`boxSizing`: String, `color`: String, `background`: String, `font`: String, `border`: String, `borderRadius`: String, `display`: String, `position`: String) {
        self.`boxSizing` = `boxSizing`
        self.`color` = `color`
        self.`background` = `background`
        self.`font` = `font`
        self.`border` = `border`
        self.`borderRadius` = `borderRadius`
        self.`display` = `display`
        self.`position` = `position`
    }
}

public struct WebAccessibility: Codable, Sendable {
    public var `role`: String
    public var `name`: String
    public var `state`: String
    public init(`role`: String, `name`: String, `state`: String) {
        self.`role` = `role`
        self.`name` = `name`
        self.`state` = `state`
    }
}

public struct WebComponentSource: Codable, Sendable {
    public var `framework`: String
    public var `component`: String
    public var `sourceFile`: String?
    public var `line`: UInt32?
    public init(`framework`: String, `component`: String, `sourceFile`: String? = nil, `line`: UInt32? = nil) {
        self.`framework` = `framework`
        self.`component` = `component`
        self.`sourceFile` = `sourceFile`
        self.`line` = `line`
    }
}

public struct WebPickedElement: Codable, Sendable {
    public var `selector`: String
    public var `path`: [String]
    public var `outerHtml`: String
    public var `styles`: WebComputedStyles
    public var `accessibility`: WebAccessibility
    public var `viewportRect`: WebRect
    public var `pageRect`: WebRect
    public var `image`: AttachmentRef
    public var `component`: WebComponentSource?
    public init(`selector`: String, `path`: [String], `outerHtml`: String, `styles`: WebComputedStyles, `accessibility`: WebAccessibility, `viewportRect`: WebRect, `pageRect`: WebRect, `image`: AttachmentRef, `component`: WebComponentSource? = nil) {
        self.`selector` = `selector`
        self.`path` = `path`
        self.`outerHtml` = `outerHtml`
        self.`styles` = `styles`
        self.`accessibility` = `accessibility`
        self.`viewportRect` = `viewportRect`
        self.`pageRect` = `pageRect`
        self.`image` = `image`
        self.`component` = `component`
    }
}

public struct WebElementPackage: Codable, Sendable {
    public var `url`: String
    public var `title`: String
    public var `elements`: [WebPickedElement]
    public init(`url`: String, `title`: String, `elements`: [WebPickedElement]) {
        self.`url` = `url`
        self.`title` = `title`
        self.`elements` = `elements`
    }
}

public struct WebOpenParams: Codable, Sendable {
    public var `url`: String?
    public var `path`: String?
    public var `workspaceId`: Id?
    public var `newPane`: Bool?
    public var `incognito`: Bool?
    public var `mode`: WebInteractionMode?
    public var `idempotencyKey`: Id
    public init(`url`: String? = nil, `path`: String? = nil, `workspaceId`: Id? = nil, `newPane`: Bool? = nil, `incognito`: Bool? = nil, `mode`: WebInteractionMode? = nil, `idempotencyKey`: Id) {
        self.`url` = `url`
        self.`path` = `path`
        self.`workspaceId` = `workspaceId`
        self.`newPane` = `newPane`
        self.`incognito` = `incognito`
        self.`mode` = `mode`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct WebOpenResult: Codable, Sendable {
    public var `paneId`: Id
    public init(`paneId`: Id) {
        self.`paneId` = `paneId`
    }
}

public struct WebNavigateParams: Codable, Sendable {
    public var `paneId`: Id
    public var `url`: String?
    public var `action`: WebNavigationAction?
    public var `idempotencyKey`: Id
    public init(`paneId`: Id, `url`: String? = nil, `action`: WebNavigationAction? = nil, `idempotencyKey`: Id) {
        self.`paneId` = `paneId`
        self.`url` = `url`
        self.`action` = `action`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct WebNavigateResult: Codable, Sendable {
    public var `paneId`: Id
    public var `accepted`: Bool
    public init(`paneId`: Id, `accepted`: Bool) {
        self.`paneId` = `paneId`
        self.`accepted` = `accepted`
    }
}

public struct WebSnapshotParams: Codable, Sendable {
    public var `paneId`: Id
    public var `screenshot`: Bool?
    public init(`paneId`: Id, `screenshot`: Bool? = nil) {
        self.`paneId` = `paneId`
        self.`screenshot` = `screenshot`
    }
}

public struct WebSnapshotResult: Codable, Sendable {
    public var `paneId`: Id
    public var `navigationGeneration`: Decimal
    public var `title`: String
    public var `url`: String
    public var `nodes`: [WebSnapshotNode]
    public var `truncated`: Bool
    public var `screenshot`: AttachmentRef?
    public init(`paneId`: Id, `navigationGeneration`: Decimal, `title`: String, `url`: String, `nodes`: [WebSnapshotNode], `truncated`: Bool, `screenshot`: AttachmentRef? = nil) {
        self.`paneId` = `paneId`
        self.`navigationGeneration` = `navigationGeneration`
        self.`title` = `title`
        self.`url` = `url`
        self.`nodes` = `nodes`
        self.`truncated` = `truncated`
        self.`screenshot` = `screenshot`
    }
}

public struct WebActionResult: Codable, Sendable {
    public var `paneId`: Id
    public var `completed`: Bool
    public init(`paneId`: Id, `completed`: Bool) {
        self.`paneId` = `paneId`
        self.`completed` = `completed`
    }
}

public struct WebClickParams: Codable, Sendable {
    public var `paneId`: Id
    public var `ref`: Id
    public var `idempotencyKey`: Id
    public init(`paneId`: Id, `ref`: Id, `idempotencyKey`: Id) {
        self.`paneId` = `paneId`
        self.`ref` = `ref`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct WebTypeParams: Codable, Sendable {
    public var `paneId`: Id
    public var `ref`: Id
    public var `text`: String
    public var `submit`: Bool?
    public var `idempotencyKey`: Id
    public init(`paneId`: Id, `ref`: Id, `text`: String, `submit`: Bool? = nil, `idempotencyKey`: Id) {
        self.`paneId` = `paneId`
        self.`ref` = `ref`
        self.`text` = `text`
        self.`submit` = `submit`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct WebPressParams: Codable, Sendable {
    public var `paneId`: Id
    public var `key`: String
    public var `idempotencyKey`: Id
    public init(`paneId`: Id, `key`: String, `idempotencyKey`: Id) {
        self.`paneId` = `paneId`
        self.`key` = `key`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct WebHoverParams: Codable, Sendable {
    public var `paneId`: Id
    public var `ref`: Id
    public var `idempotencyKey`: Id
    public init(`paneId`: Id, `ref`: Id, `idempotencyKey`: Id) {
        self.`paneId` = `paneId`
        self.`ref` = `ref`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct WebSelectParams: Codable, Sendable {
    public var `paneId`: Id
    public var `ref`: Id
    public var `value`: String
    public var `idempotencyKey`: Id
    public init(`paneId`: Id, `ref`: Id, `value`: String, `idempotencyKey`: Id) {
        self.`paneId` = `paneId`
        self.`ref` = `ref`
        self.`value` = `value`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct WebScrollParams: Codable, Sendable {
    public var `paneId`: Id
    public var `ref`: Id?
    public var `dx`: Int64
    public var `dy`: Int64
    public var `idempotencyKey`: Id
    public init(`paneId`: Id, `ref`: Id? = nil, `dx`: Int64, `dy`: Int64, `idempotencyKey`: Id) {
        self.`paneId` = `paneId`
        self.`ref` = `ref`
        self.`dx` = `dx`
        self.`dy` = `dy`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct WebWaitParams: Codable, Sendable {
    public var `paneId`: Id
    public var `text`: String?
    public var `selector`: String?
    public var `networkIdle`: Bool?
    public var `timeoutMs`: UInt32
    public init(`paneId`: Id, `text`: String? = nil, `selector`: String? = nil, `networkIdle`: Bool? = nil, `timeoutMs`: UInt32) {
        self.`paneId` = `paneId`
        self.`text` = `text`
        self.`selector` = `selector`
        self.`networkIdle` = `networkIdle`
        self.`timeoutMs` = `timeoutMs`
    }
}

public struct WebWaitResult: Codable, Sendable {
    public var `paneId`: Id
    public var `matched`: Bool
    public init(`paneId`: Id, `matched`: Bool) {
        self.`paneId` = `paneId`
        self.`matched` = `matched`
    }
}

public struct WebEvaluateParams: Codable, Sendable {
    public var `paneId`: Id
    public var `js`: String
    public var `idempotencyKey`: Id
    public init(`paneId`: Id, `js`: String, `idempotencyKey`: Id) {
        self.`paneId` = `paneId`
        self.`js` = `js`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct WebEvaluateResult: Codable, Sendable {
    public var `paneId`: Id
    public var `value`: String
    public init(`paneId`: Id, `value`: String) {
        self.`paneId` = `paneId`
        self.`value` = `value`
    }
}

public struct WebScreenshotParams: Codable, Sendable {
    public var `paneId`: Id
    public var `fullPage`: Bool?
    public init(`paneId`: Id, `fullPage`: Bool? = nil) {
        self.`paneId` = `paneId`
        self.`fullPage` = `fullPage`
    }
}

public struct WebScreenshotResult: Codable, Sendable {
    public var `paneId`: Id
    public var `image`: AttachmentRef
    public var `endOfPage`: Bool?
    public init(`paneId`: Id, `image`: AttachmentRef, `endOfPage`: Bool? = nil) {
        self.`paneId` = `paneId`
        self.`image` = `image`
        self.`endOfPage` = `endOfPage`
    }
}

public struct WebReadParams: Codable, Sendable {
    public var `paneId`: Id
    public var `screens`: UInt32?
    public init(`paneId`: Id, `screens`: UInt32? = nil) {
        self.`paneId` = `paneId`
        self.`screens` = `screens`
    }
}

public struct WebReadLink: Codable, Sendable {
    public var `text`: String
    public var `href`: String
    public init(`text`: String, `href`: String) {
        self.`text` = `text`
        self.`href` = `href`
    }
}

public struct WebReadResult: Codable, Sendable {
    public var `paneId`: Id
    public var `navigationGeneration`: Decimal
    public var `title`: String
    public var `url`: String
    public var `screens`: UInt32
    public var `text`: String
    public var `links`: [WebReadLink]
    public var `endOfPage`: Bool
    public var `truncated`: Bool
    public var `image`: AttachmentRef
    public init(`paneId`: Id, `navigationGeneration`: Decimal, `title`: String, `url`: String, `screens`: UInt32, `text`: String, `links`: [WebReadLink], `endOfPage`: Bool, `truncated`: Bool, `image`: AttachmentRef) {
        self.`paneId` = `paneId`
        self.`navigationGeneration` = `navigationGeneration`
        self.`title` = `title`
        self.`url` = `url`
        self.`screens` = `screens`
        self.`text` = `text`
        self.`links` = `links`
        self.`endOfPage` = `endOfPage`
        self.`truncated` = `truncated`
        self.`image` = `image`
    }
}

public struct WebConsoleParams: Codable, Sendable {
    public var `paneId`: Id
    public var `since`: Decimal?
    public init(`paneId`: Id, `since`: Decimal? = nil) {
        self.`paneId` = `paneId`
        self.`since` = `since`
    }
}

public struct WebConsoleResult: Codable, Sendable {
    public var `paneId`: Id
    public var `entries`: [WebConsoleEntry]
    public var `next`: Decimal
    public var `truncated`: Bool
    public init(`paneId`: Id, `entries`: [WebConsoleEntry], `next`: Decimal, `truncated`: Bool) {
        self.`paneId` = `paneId`
        self.`entries` = `entries`
        self.`next` = `next`
        self.`truncated` = `truncated`
    }
}

public struct WebNetworkParams: Codable, Sendable {
    public var `paneId`: Id
    public var `since`: Decimal?
    public init(`paneId`: Id, `since`: Decimal? = nil) {
        self.`paneId` = `paneId`
        self.`since` = `since`
    }
}

public struct WebNetworkResult: Codable, Sendable {
    public var `paneId`: Id
    public var `entries`: [WebNetworkEntry]
    public var `next`: Decimal
    public var `truncated`: Bool
    public init(`paneId`: Id, `entries`: [WebNetworkEntry], `next`: Decimal, `truncated`: Bool) {
        self.`paneId` = `paneId`
        self.`entries` = `entries`
        self.`next` = `next`
        self.`truncated` = `truncated`
    }
}

public struct WebResizeParams: Codable, Sendable {
    public var `paneId`: Id
    public var `preset`: WebViewportPreset?
    public var `width`: UInt32?
    public var `height`: UInt32?
    public var `rotate`: Bool?
    public var `idempotencyKey`: Id
    public init(`paneId`: Id, `preset`: WebViewportPreset? = nil, `width`: UInt32? = nil, `height`: UInt32? = nil, `rotate`: Bool? = nil, `idempotencyKey`: Id) {
        self.`paneId` = `paneId`
        self.`preset` = `preset`
        self.`width` = `width`
        self.`height` = `height`
        self.`rotate` = `rotate`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct WebResizeResult: Codable, Sendable {
    public var `paneId`: Id
    public var `viewport`: WebViewport
    public init(`paneId`: Id, `viewport`: WebViewport) {
        self.`paneId` = `paneId`
        self.`viewport` = `viewport`
    }
}

public struct WebCloseParams: Codable, Sendable {
    public var `paneId`: Id
    public var `idempotencyKey`: Id
    public init(`paneId`: Id, `idempotencyKey`: Id) {
        self.`paneId` = `paneId`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct WebCloseResult: Codable, Sendable {
    public var `paneId`: Id
    public init(`paneId`: Id) {
        self.`paneId` = `paneId`
    }
}

public struct WebCommandParams: Codable, Sendable {
    public var `paneId`: Id
    public var `command`: WebCommandKind
    public var `args`: JsonValue
    public var `timeoutMs`: UInt32
    public var `operationKey`: Id
    public init(`paneId`: Id, `command`: WebCommandKind, `args`: JsonValue, `timeoutMs`: UInt32, `operationKey`: Id) {
        self.`paneId` = `paneId`
        self.`command` = `command`
        self.`args` = `args`
        self.`timeoutMs` = `timeoutMs`
        self.`operationKey` = `operationKey`
    }
}

public struct WebCommandResult: Codable, Sendable {
    public var `paneId`: Id
    public var `value`: JsonValue?
    public var `cookiesPresent`: Bool?
    public init(`paneId`: Id, `value`: JsonValue? = nil, `cookiesPresent`: Bool? = nil) {
        self.`paneId` = `paneId`
        self.`value` = `value`
        self.`cookiesPresent` = `cookiesPresent`
    }
}

public struct ServersLocalListParams: Codable, Sendable {

    public init() {

    }
}

public struct ServersLocalListResult: Codable, Sendable {
    public var `servers`: [LocalServer]
    public init(`servers`: [LocalServer]) {
        self.`servers` = `servers`
    }
}

public struct WebHostNavigatedParams: Codable, Sendable {
    public var `paneId`: Id
    public var `navigationGeneration`: Decimal
    public var `url`: String
    public var `title`: String
    public var `idempotencyKey`: Id
    public init(`paneId`: Id, `navigationGeneration`: Decimal, `url`: String, `title`: String, `idempotencyKey`: Id) {
        self.`paneId` = `paneId`
        self.`navigationGeneration` = `navigationGeneration`
        self.`url` = `url`
        self.`title` = `title`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct WebHostNavigatedResult: Codable, Sendable {
    public var `accepted`: Bool
    public init(`accepted`: Bool) {
        self.`accepted` = `accepted`
    }
}

public struct WebHostConsoleCountsParams: Codable, Sendable {
    public var `paneId`: Id
    public var `warnings`: UInt32
    public var `errors`: UInt32
    public var `idempotencyKey`: Id
    public init(`paneId`: Id, `warnings`: UInt32, `errors`: UInt32, `idempotencyKey`: Id) {
        self.`paneId` = `paneId`
        self.`warnings` = `warnings`
        self.`errors` = `errors`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct WebHostConsoleCountsResult: Codable, Sendable {
    public var `accepted`: Bool
    public init(`accepted`: Bool) {
        self.`accepted` = `accepted`
    }
}

public struct WebNavigatedEvent: Codable, Sendable {
    public var `eventId`: Decimal
    public var `at`: String
    public var `actor`: Actor?
    public var `paneId`: Id
    public var `navigationGeneration`: Decimal
    public var `url`: String
    public var `title`: String
    public init(`eventId`: Decimal, `at`: String, `actor`: Actor? = nil, `paneId`: Id, `navigationGeneration`: Decimal, `url`: String, `title`: String) {
        self.`eventId` = `eventId`
        self.`at` = `at`
        self.`actor` = `actor`
        self.`paneId` = `paneId`
        self.`navigationGeneration` = `navigationGeneration`
        self.`url` = `url`
        self.`title` = `title`
    }
}

public struct WebConsoleCountsEvent: Codable, Sendable {
    public var `paneId`: Id
    public var `warnings`: UInt32
    public var `errors`: UInt32
    public init(`paneId`: Id, `warnings`: UInt32, `errors`: UInt32) {
        self.`paneId` = `paneId`
        self.`warnings` = `warnings`
        self.`errors` = `errors`
    }
}

public struct WebAgentDrivingEvent: Codable, Sendable {
    public var `paneId`: Id
    public var `on`: Bool
    public var `domain`: String?
    public init(`paneId`: Id, `on`: Bool, `domain`: String? = nil) {
        self.`paneId` = `paneId`
        self.`on` = `on`
        self.`domain` = `domain`
    }
}

public struct ServersLocalChangedEvent: Codable, Sendable {
    public var `servers`: [LocalServer]
    public init(`servers`: [LocalServer]) {
        self.`servers` = `servers`
    }
}

public enum PermissionRequestKind: RawRepresentable, Codable, Hashable, Sendable, CaseIterable {
    case `agent`
    case `web_session`
    case `web_evaluate`
    /// A value a later engine sends: shown as it comes, never an error.
    case unknown(String)
    public static let allCases: [PermissionRequestKind] = [.`agent`, .`web_session`, .`web_evaluate`]
    /// Never fails: a value this build does not know is `unknown`.
    public init?(rawValue: String) {
        switch rawValue {
        case "agent": self = .`agent`
        case "web_session": self = .`web_session`
        case "web_evaluate": self = .`web_evaluate`
        default: self = .unknown(rawValue)
        }
    }
    public var rawValue: String {
        switch self {
        case .`agent`: "agent"
        case .`web_session`: "web_session"
        case .`web_evaluate`: "web_evaluate"
        case .unknown(let value): value
        }
    }
    public init(from decoder: any Decoder) throws {
        let text = try decoder.singleValueContainer().decode(String.self)
        self = PermissionRequestKind(rawValue: text) ?? .unknown(text)
    }
    public func encode(to encoder: any Encoder) throws {
        var container = encoder.singleValueContainer()
        try container.encode(rawValue)
    }
}

public enum WritingKind: String, Codable, Sendable, CaseIterable {
    case `text` = "text"
    case `presentation` = "presentation"
    case `screenplay` = "screenplay"
}

public enum WritingSection: String, Codable, Sendable, CaseIterable {
    case `texts` = "texts"
    case `presentations` = "presentations"
    case `screenplays` = "screenplays"
}

public enum WritingFont: String, Codable, Sendable, CaseIterable {
    case `reading_serif` = "reading_serif"
    case `classic_serif` = "classic_serif"
    case `sans` = "sans"
}

public enum WritingFormatKind: String, Codable, Sendable, CaseIterable {
    case `heading1` = "heading_1"
    case `heading2` = "heading_2"
    case `heading3` = "heading_3"
    case `bold` = "bold"
    case `italic` = "italic"
    case `bullet_list` = "bullet_list"
    case `numbered_list` = "numbered_list"
    case `quote` = "quote"
    case `link` = "link"
    case `image` = "image"
}

public enum ScreenplayElementKind: String, Codable, Sendable, CaseIterable {
    case `scene_heading` = "scene_heading"
    case `action` = "action"
    case `character` = "character"
    case `parenthetical` = "parenthetical"
    case `dialogue` = "dialogue"
    case `transition` = "transition"
    case `shot` = "shot"
}

public enum BeatCategory: String, Codable, Sendable, CaseIterable {
    case `story` = "story"
    case `character` = "character"
    case `setting` = "setting"
    case `research` = "research"
}

public struct WritingDocument: Codable, Sendable {
    public var `file`: FileDocument
    public var `kind`: WritingKind
    public var `section`: WritingSection
    public var `sidecarRevision`: Decimal
    public var `font`: WritingFont
    public var `focusMode`: Bool
    public var `fullWidth`: Bool
    public init(`file`: FileDocument, `kind`: WritingKind, `section`: WritingSection, `sidecarRevision`: Decimal, `font`: WritingFont, `focusMode`: Bool, `fullWidth`: Bool) {
        self.`file` = `file`
        self.`kind` = `kind`
        self.`section` = `section`
        self.`sidecarRevision` = `sidecarRevision`
        self.`font` = `font`
        self.`focusMode` = `focusMode`
        self.`fullWidth` = `fullWidth`
    }
}

public struct WritingSectionEntry: Codable, Sendable {
    public var `path`: String
    public var `title`: String
    public var `kind`: WritingKind
    public var `section`: WritingSection
    public var `fileId`: Id?
    public var `modifiedAt`: String
    public var `byteCount`: Decimal
    public init(`path`: String, `title`: String, `kind`: WritingKind, `section`: WritingSection, `fileId`: Id? = nil, `modifiedAt`: String, `byteCount`: Decimal) {
        self.`path` = `path`
        self.`title` = `title`
        self.`kind` = `kind`
        self.`section` = `section`
        self.`fileId` = `fileId`
        self.`modifiedAt` = `modifiedAt`
        self.`byteCount` = `byteCount`
    }
}

public struct WritingSlide: Codable, Sendable {
    public var `index`: UInt32
    public var `startLine`: UInt32
    public var `endLine`: UInt32
    public var `heading`: String
    public var `notes`: String
    public var `imagePaths`: [String]
    public init(`index`: UInt32, `startLine`: UInt32, `endLine`: UInt32, `heading`: String, `notes`: String, `imagePaths`: [String]) {
        self.`index` = `index`
        self.`startLine` = `startLine`
        self.`endLine` = `endLine`
        self.`heading` = `heading`
        self.`notes` = `notes`
        self.`imagePaths` = `imagePaths`
    }
}

public struct ScreenplayElement: Codable, Sendable {
    public var `elementId`: Id
    public var `kind`: ScreenplayElementKind
    public var `startLine`: UInt32
    public var `endLine`: UInt32
    public var `text`: String
    public var `sceneId`: Id?
    public init(`elementId`: Id, `kind`: ScreenplayElementKind, `startLine`: UInt32, `endLine`: UInt32, `text`: String, `sceneId`: Id? = nil) {
        self.`elementId` = `elementId`
        self.`kind` = `kind`
        self.`startLine` = `startLine`
        self.`endLine` = `endLine`
        self.`text` = `text`
        self.`sceneId` = `sceneId`
    }
}

public struct ScreenplayScene: Codable, Sendable {
    public var `sceneId`: Id
    public var `ordinal`: UInt32
    public var `heading`: String
    public var `line`: UInt32
    public var `referenceImage`: String?
    public var `caption`: String?
    public var `promptIdea`: String?
    public var `linkedBeatIds`: [Id]
    public init(`sceneId`: Id, `ordinal`: UInt32, `heading`: String, `line`: UInt32, `referenceImage`: String? = nil, `caption`: String? = nil, `promptIdea`: String? = nil, `linkedBeatIds`: [Id]) {
        self.`sceneId` = `sceneId`
        self.`ordinal` = `ordinal`
        self.`heading` = `heading`
        self.`line` = `line`
        self.`referenceImage` = `referenceImage`
        self.`caption` = `caption`
        self.`promptIdea` = `promptIdea`
        self.`linkedBeatIds` = `linkedBeatIds`
    }
}

public struct WritingVariant: Codable, Sendable {
    public var `variantId`: Id
    public var `text`: String
    public var `author`: FileAuthor
    public init(`variantId`: Id, `text`: String, `author`: FileAuthor) {
        self.`variantId` = `variantId`
        self.`text` = `text`
        self.`author` = `author`
    }
}

public struct WritingLineVariants: Codable, Sendable {
    public var `lineId`: Id
    public var `line`: UInt32
    public var `alternates`: [WritingVariant]
    public var `selectedIndex`: UInt32
    public init(`lineId`: Id, `line`: UInt32, `alternates`: [WritingVariant], `selectedIndex`: UInt32) {
        self.`lineId` = `lineId`
        self.`line` = `line`
        self.`alternates` = `alternates`
        self.`selectedIndex` = `selectedIndex`
    }
}

public struct BeatCard: Codable, Sendable {
    public var `beatId`: Id
    public var `title`: String
    public var `body`: String
    public var `category`: BeatCategory
    public var `order`: UInt32
    public var `sceneId`: Id?
    public init(`beatId`: Id, `title`: String, `body`: String, `category`: BeatCategory, `order`: UInt32, `sceneId`: Id? = nil) {
        self.`beatId` = `beatId`
        self.`title` = `title`
        self.`body` = `body`
        self.`category` = `category`
        self.`order` = `order`
        self.`sceneId` = `sceneId`
    }
}

public struct WritingSectionListParams: Codable, Sendable {
    public var `workspaceId`: Id
    public var `section`: WritingSection
    public var `cursor`: Id?
    public var `limit`: UInt32
    public init(`workspaceId`: Id, `section`: WritingSection, `cursor`: Id? = nil, `limit`: UInt32) {
        self.`workspaceId` = `workspaceId`
        self.`section` = `section`
        self.`cursor` = `cursor`
        self.`limit` = `limit`
    }
}

public struct WritingSectionListResult: Codable, Sendable {
    public var `entries`: [WritingSectionEntry]
    public var `nextCursor`: Id?
    public init(`entries`: [WritingSectionEntry], `nextCursor`: Id? = nil) {
        self.`entries` = `entries`
        self.`nextCursor` = `nextCursor`
    }
}

public struct WritingDocumentCreateParams: Codable, Sendable {
    public var `workspaceId`: Id
    public var `section`: WritingSection
    public var `title`: String
    public var `relativeFolder`: String?
    public var `idempotencyKey`: Id
    public init(`workspaceId`: Id, `section`: WritingSection, `title`: String, `relativeFolder`: String? = nil, `idempotencyKey`: Id) {
        self.`workspaceId` = `workspaceId`
        self.`section` = `section`
        self.`title` = `title`
        self.`relativeFolder` = `relativeFolder`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct WritingDocumentCreateResult: Codable, Sendable {
    public var `document`: WritingDocument
    public var `pane`: Pane
    public var `viewport`: FileReadResult
    public init(`document`: WritingDocument, `pane`: Pane, `viewport`: FileReadResult) {
        self.`document` = `document`
        self.`pane` = `pane`
        self.`viewport` = `viewport`
    }
}

public struct WritingDocumentOpenParams: Codable, Sendable {
    public var `workspaceId`: Id
    public var `path`: String
    public var `kind`: WritingKind
    public var `idempotencyKey`: Id
    public init(`workspaceId`: Id, `path`: String, `kind`: WritingKind, `idempotencyKey`: Id) {
        self.`workspaceId` = `workspaceId`
        self.`path` = `path`
        self.`kind` = `kind`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct WritingDocumentOpenResult: Codable, Sendable {
    public var `document`: WritingDocument
    public var `pane`: Pane
    public var `viewport`: FileReadResult
    public init(`document`: WritingDocument, `pane`: Pane, `viewport`: FileReadResult) {
        self.`document` = `document`
        self.`pane` = `pane`
        self.`viewport` = `viewport`
    }
}

public struct WritingStructureParams: Codable, Sendable {
    public var `fileId`: Id
    public var `revision`: Decimal
    public init(`fileId`: Id, `revision`: Decimal) {
        self.`fileId` = `fileId`
        self.`revision` = `revision`
    }
}

public struct WritingStructureResult: Codable, Sendable {
    public var `document`: WritingDocument
    public var `slides`: [WritingSlide]
    public var `scenes`: [ScreenplayScene]
    public var `elements`: [ScreenplayElement]
    public var `variants`: [WritingLineVariants]
    public var `beats`: [BeatCard]
    public var `wordCount`: UInt32
    public var `truncated`: Bool
    public init(`document`: WritingDocument, `slides`: [WritingSlide], `scenes`: [ScreenplayScene], `elements`: [ScreenplayElement], `variants`: [WritingLineVariants], `beats`: [BeatCard], `wordCount`: UInt32, `truncated`: Bool) {
        self.`document` = `document`
        self.`slides` = `slides`
        self.`scenes` = `scenes`
        self.`elements` = `elements`
        self.`variants` = `variants`
        self.`beats` = `beats`
        self.`wordCount` = `wordCount`
        self.`truncated` = `truncated`
    }
}

public struct WritingFormatParams: Codable, Sendable {
    public var `fileId`: Id
    public var `baseRevision`: Decimal
    public var `range`: TextRange
    public var `kind`: WritingFormatKind
    public var `value`: String?
    public var `image`: AttachmentRef?
    public var `idempotencyKey`: Id
    public init(`fileId`: Id, `baseRevision`: Decimal, `range`: TextRange, `kind`: WritingFormatKind, `value`: String? = nil, `image`: AttachmentRef? = nil, `idempotencyKey`: Id) {
        self.`fileId` = `fileId`
        self.`baseRevision` = `baseRevision`
        self.`range` = `range`
        self.`kind` = `kind`
        self.`value` = `value`
        self.`image` = `image`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct WritingFormatResult: Codable, Sendable {
    public var `file`: FileDocument
    public init(`file`: FileDocument) {
        self.`file` = `file`
    }
}

public struct WritingAssetReadParams: Codable, Sendable {
    public var `fileId`: Id
    public var `revision`: Decimal
    public var `asset`: String
    public init(`fileId`: Id, `revision`: Decimal, `asset`: String) {
        self.`fileId` = `fileId`
        self.`revision` = `revision`
        self.`asset` = `asset`
    }
}

public struct WritingAssetReadResult: Codable, Sendable {
    public var `fileId`: Id
    public var `revision`: Decimal
    public var `image`: AttachmentRef
    public init(`fileId`: Id, `revision`: Decimal, `image`: AttachmentRef) {
        self.`fileId` = `fileId`
        self.`revision` = `revision`
        self.`image` = `image`
    }
}

public struct WritingPreferencesParams: Codable, Sendable {
    public var `fileId`: Id
    public var `baseRevision`: Decimal
    public var `font`: WritingFont?
    public var `focusMode`: Bool?
    public var `fullWidth`: Bool?
    public var `idempotencyKey`: Id
    public init(`fileId`: Id, `baseRevision`: Decimal, `font`: WritingFont? = nil, `focusMode`: Bool? = nil, `fullWidth`: Bool? = nil, `idempotencyKey`: Id) {
        self.`fileId` = `fileId`
        self.`baseRevision` = `baseRevision`
        self.`font` = `font`
        self.`focusMode` = `focusMode`
        self.`fullWidth` = `fullWidth`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct WritingPreferencesResult: Codable, Sendable {
    public var `document`: WritingDocument
    public init(`document`: WritingDocument) {
        self.`document` = `document`
    }
}

public struct WritingVariantRequestParams: Codable, Sendable {
    public var `fileId`: Id
    public var `lineId`: Id
    public var `baseRevision`: Decimal
    public var `agentPaneId`: Id
    public var `instruction`: String?
    public var `idempotencyKey`: Id
    public init(`fileId`: Id, `lineId`: Id, `baseRevision`: Decimal, `agentPaneId`: Id, `instruction`: String? = nil, `idempotencyKey`: Id) {
        self.`fileId` = `fileId`
        self.`lineId` = `lineId`
        self.`baseRevision` = `baseRevision`
        self.`agentPaneId` = `agentPaneId`
        self.`instruction` = `instruction`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct WritingVariantRequestResult: Codable, Sendable {
    public var `requestId`: Id
    public var `delivered`: Bool
    public init(`requestId`: Id, `delivered`: Bool) {
        self.`requestId` = `requestId`
        self.`delivered` = `delivered`
    }
}

public struct WritingVariantAddParams: Codable, Sendable {
    public var `fileId`: Id
    public var `lineId`: Id
    public var `baseRevision`: Decimal
    public var `text`: String
    public var `idempotencyKey`: Id
    public init(`fileId`: Id, `lineId`: Id, `baseRevision`: Decimal, `text`: String, `idempotencyKey`: Id) {
        self.`fileId` = `fileId`
        self.`lineId` = `lineId`
        self.`baseRevision` = `baseRevision`
        self.`text` = `text`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct WritingVariantSelectParams: Codable, Sendable {
    public var `fileId`: Id
    public var `lineId`: Id
    public var `variantId`: Id
    public var `baseRevision`: Decimal
    public var `idempotencyKey`: Id
    public init(`fileId`: Id, `lineId`: Id, `variantId`: Id, `baseRevision`: Decimal, `idempotencyKey`: Id) {
        self.`fileId` = `fileId`
        self.`lineId` = `lineId`
        self.`variantId` = `variantId`
        self.`baseRevision` = `baseRevision`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct WritingVariantRemoveParams: Codable, Sendable {
    public var `fileId`: Id
    public var `lineId`: Id
    public var `variantId`: Id
    public var `baseRevision`: Decimal
    public var `idempotencyKey`: Id
    public init(`fileId`: Id, `lineId`: Id, `variantId`: Id, `baseRevision`: Decimal, `idempotencyKey`: Id) {
        self.`fileId` = `fileId`
        self.`lineId` = `lineId`
        self.`variantId` = `variantId`
        self.`baseRevision` = `baseRevision`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct WritingVariantResult: Codable, Sendable {
    public var `document`: WritingDocument
    public var `variants`: WritingLineVariants
    public init(`document`: WritingDocument, `variants`: WritingLineVariants) {
        self.`document` = `document`
        self.`variants` = `variants`
    }
}

public struct WritingBeatListParams: Codable, Sendable {
    public var `fileId`: Id
    public var `revision`: Decimal
    public init(`fileId`: Id, `revision`: Decimal) {
        self.`fileId` = `fileId`
        self.`revision` = `revision`
    }
}

public struct WritingBeatListResult: Codable, Sendable {
    public var `beats`: [BeatCard]
    public init(`beats`: [BeatCard]) {
        self.`beats` = `beats`
    }
}

public struct WritingBeatPutParams: Codable, Sendable {
    public var `fileId`: Id
    public var `baseRevision`: Decimal
    public var `beatId`: Id?
    public var `title`: String
    public var `body`: String
    public var `category`: BeatCategory
    public var `order`: UInt32
    public var `sceneId`: Id?
    public var `idempotencyKey`: Id
    public init(`fileId`: Id, `baseRevision`: Decimal, `beatId`: Id? = nil, `title`: String, `body`: String, `category`: BeatCategory, `order`: UInt32, `sceneId`: Id? = nil, `idempotencyKey`: Id) {
        self.`fileId` = `fileId`
        self.`baseRevision` = `baseRevision`
        self.`beatId` = `beatId`
        self.`title` = `title`
        self.`body` = `body`
        self.`category` = `category`
        self.`order` = `order`
        self.`sceneId` = `sceneId`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct WritingBeatDeleteParams: Codable, Sendable {
    public var `fileId`: Id
    public var `baseRevision`: Decimal
    public var `beatId`: Id
    public var `idempotencyKey`: Id
    public init(`fileId`: Id, `baseRevision`: Decimal, `beatId`: Id, `idempotencyKey`: Id) {
        self.`fileId` = `fileId`
        self.`baseRevision` = `baseRevision`
        self.`beatId` = `beatId`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct WritingBeatResult: Codable, Sendable {
    public var `document`: WritingDocument
    public var `beat`: BeatCard?
    public init(`document`: WritingDocument, `beat`: BeatCard? = nil) {
        self.`document` = `document`
        self.`beat` = `beat`
    }
}

public struct WritingChangedEvent: Codable, Sendable {
    public var `eventId`: Decimal
    public var `at`: String
    public var `actor`: Actor?
    public var `fileId`: Id
    public var `paneId`: Id
    public var `revision`: Decimal
    public var `sidecarRevision`: Decimal
    public init(`eventId`: Decimal, `at`: String, `actor`: Actor? = nil, `fileId`: Id, `paneId`: Id, `revision`: Decimal, `sidecarRevision`: Decimal) {
        self.`eventId` = `eventId`
        self.`at` = `at`
        self.`actor` = `actor`
        self.`fileId` = `fileId`
        self.`paneId` = `paneId`
        self.`revision` = `revision`
        self.`sidecarRevision` = `sidecarRevision`
    }
}

public enum HarnessSource: String, Codable, Sendable, CaseIterable {
    case `built_in` = "built_in"
    case `custom` = "custom"
}

public enum HarnessSetupState: RawRepresentable, Codable, Hashable, Sendable, CaseIterable {
    case `ready`
    case `not_checked`
    case `not_installed`
    case `sign_in`
    case `check_setup`
    /// A value a later engine sends: shown as it comes, never an error.
    case unknown(String)
    public static let allCases: [HarnessSetupState] = [.`ready`, .`not_checked`, .`not_installed`, .`sign_in`, .`check_setup`]
    /// Never fails: a value this build does not know is `unknown`.
    public init?(rawValue: String) {
        switch rawValue {
        case "ready": self = .`ready`
        case "not_checked": self = .`not_checked`
        case "not_installed": self = .`not_installed`
        case "sign_in": self = .`sign_in`
        case "check_setup": self = .`check_setup`
        default: self = .unknown(rawValue)
        }
    }
    public var rawValue: String {
        switch self {
        case .`ready`: "ready"
        case .`not_checked`: "not_checked"
        case .`not_installed`: "not_installed"
        case .`sign_in`: "sign_in"
        case .`check_setup`: "check_setup"
        case .unknown(let value): value
        }
    }
    public init(from decoder: any Decoder) throws {
        let text = try decoder.singleValueContainer().decode(String.self)
        self = HarnessSetupState(rawValue: text) ?? .unknown(text)
    }
    public func encode(to encoder: any Encoder) throws {
        var container = encoder.singleValueContainer()
        try container.encode(rawValue)
    }
}

public enum HarnessSetupReason: RawRepresentable, Codable, Hashable, Sendable, CaseIterable {
    case `never_started`
    case `executable_missing`
    case `registry_package_unverified`
    case `authentication_required`
    case `session_failed`
    case `launch_failed`
    case `environment_unavailable`
    /// A value a later engine sends: shown as it comes, never an error.
    case unknown(String)
    public static let allCases: [HarnessSetupReason] = [.`never_started`, .`executable_missing`, .`registry_package_unverified`, .`authentication_required`, .`session_failed`, .`launch_failed`, .`environment_unavailable`]
    /// Never fails: a value this build does not know is `unknown`.
    public init?(rawValue: String) {
        switch rawValue {
        case "never_started": self = .`never_started`
        case "executable_missing": self = .`executable_missing`
        case "registry_package_unverified": self = .`registry_package_unverified`
        case "authentication_required": self = .`authentication_required`
        case "session_failed": self = .`session_failed`
        case "launch_failed": self = .`launch_failed`
        case "environment_unavailable": self = .`environment_unavailable`
        default: self = .unknown(rawValue)
        }
    }
    public var rawValue: String {
        switch self {
        case .`never_started`: "never_started"
        case .`executable_missing`: "executable_missing"
        case .`registry_package_unverified`: "registry_package_unverified"
        case .`authentication_required`: "authentication_required"
        case .`session_failed`: "session_failed"
        case .`launch_failed`: "launch_failed"
        case .`environment_unavailable`: "environment_unavailable"
        case .unknown(let value): value
        }
    }
    public init(from decoder: any Decoder) throws {
        let text = try decoder.singleValueContainer().decode(String.self)
        self = HarnessSetupReason(rawValue: text) ?? .unknown(text)
    }
    public func encode(to encoder: any Encoder) throws {
        var container = encoder.singleValueContainer()
        try container.encode(rawValue)
    }
}

public enum HarnessEnvironmentIssue: RawRepresentable, Codable, Hashable, Sendable, CaseIterable {
    case `missing_shell`
    case `unsupported_shell`
    case `unavailable_shell`
    case `probe_failed`
    case `probe_timed_out`
    case `output_too_large`
    case `invalid_output`
    /// A value a later engine sends: shown as it comes, never an error.
    case unknown(String)
    public static let allCases: [HarnessEnvironmentIssue] = [.`missing_shell`, .`unsupported_shell`, .`unavailable_shell`, .`probe_failed`, .`probe_timed_out`, .`output_too_large`, .`invalid_output`]
    /// Never fails: a value this build does not know is `unknown`.
    public init?(rawValue: String) {
        switch rawValue {
        case "missing_shell": self = .`missing_shell`
        case "unsupported_shell": self = .`unsupported_shell`
        case "unavailable_shell": self = .`unavailable_shell`
        case "probe_failed": self = .`probe_failed`
        case "probe_timed_out": self = .`probe_timed_out`
        case "output_too_large": self = .`output_too_large`
        case "invalid_output": self = .`invalid_output`
        default: self = .unknown(rawValue)
        }
    }
    public var rawValue: String {
        switch self {
        case .`missing_shell`: "missing_shell"
        case .`unsupported_shell`: "unsupported_shell"
        case .`unavailable_shell`: "unavailable_shell"
        case .`probe_failed`: "probe_failed"
        case .`probe_timed_out`: "probe_timed_out"
        case .`output_too_large`: "output_too_large"
        case .`invalid_output`: "invalid_output"
        case .unknown(let value): value
        }
    }
    public init(from decoder: any Decoder) throws {
        let text = try decoder.singleValueContainer().decode(String.self)
        self = HarnessEnvironmentIssue(rawValue: text) ?? .unknown(text)
    }
    public func encode(to encoder: any Encoder) throws {
        var container = encoder.singleValueContainer()
        try container.encode(rawValue)
    }
}

public struct HarnessEnvironmentVariable: Codable, Sendable {
    public var `key`: String
    public var `value`: String
    public init(`key`: String, `value`: String) {
        self.`key` = `key`
        self.`value` = `value`
    }
}

public enum ExperimentHookEvent: String, Codable, Sendable, CaseIterable {
    case `user_prompt_submit` = "UserPromptSubmit"
    case `permission_request` = "PermissionRequest"
    case `post_tool_use` = "PostToolUse"
    case `post_tool_use_failure` = "PostToolUseFailure"
    case `stop` = "Stop"
}

public struct PaneExperimentHookParams: Codable, Sendable {
    public var `event`: ExperimentHookEvent
    public var `capability`: String
    public var `idempotencyKey`: Id
    public init(`event`: ExperimentHookEvent, `capability`: String, `idempotencyKey`: Id) {
        self.`event` = `event`
        self.`capability` = `capability`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct PaneExperimentHookResult: Codable, Sendable {
    public var `recorded`: Bool
    public init(`recorded`: Bool) {
        self.`recorded` = `recorded`
    }
}

public struct InkPoint: Codable, Sendable {
    public var `x`: Double
    public var `y`: Double
    public var `t`: UInt32
    public init(`x`: Double, `y`: Double, `t`: UInt32) {
        self.`x` = `x`
        self.`y` = `y`
        self.`t` = `t`
    }
}

public typealias InkStroke = [InkPoint]

public struct InkRecognizeParams: Codable, Sendable {
    public var `strokes`: [InkStroke]
    public var `languages`: [String]
    public var `maxCandidates`: UInt32?
    public init(`strokes`: [InkStroke], `languages`: [String], `maxCandidates`: UInt32? = nil) {
        self.`strokes` = `strokes`
        self.`languages` = `languages`
        self.`maxCandidates` = `maxCandidates`
    }
}

public struct InkCandidate: Codable, Sendable {
    public var `text`: String
    public var `score`: Double?
    public init(`text`: String, `score`: Double? = nil) {
        self.`text` = `text`
        self.`score` = `score`
    }
}

public struct InkRecognizeResult: Codable, Sendable {
    public var `candidates`: [InkCandidate]
    public var `recognizer`: String
    public var `language`: String
    public init(`candidates`: [InkCandidate], `recognizer`: String, `language`: String) {
        self.`candidates` = `candidates`
        self.`recognizer` = `recognizer`
        self.`language` = `language`
    }
}

public enum InkUnsupportedReason: String, Codable, Sendable, CaseIterable {
    case `no_os_support` = "no_os_support"
    case `language_pack_missing` = "language_pack_missing"
    case `model_not_installed` = "model_not_installed"
}

public struct AvatarVoice: Codable, Sendable {
    public var `providerId`: String
    public var `voiceId`: String
    public init(`providerId`: String, `voiceId`: String) {
        self.`providerId` = `providerId`
        self.`voiceId` = `voiceId`
    }
}

public struct AvatarHearing: Codable, Sendable {
    public var `providerId`: String
    public var `language`: String?
    public init(`providerId`: String, `language`: String? = nil) {
        self.`providerId` = `providerId`
        self.`language` = `language`
    }
}

public struct Avatar: Codable, Sendable {
    public var `avatarId`: Id
    public var `name`: String
    public var `kind`: String
    public var `sourceHash`: String
    public var `imageProvider`: String?
    public var `imageModel`: String?
    public var `voice`: AvatarVoice?
    public var `createdAt`: String
    public var `build`: AvatarBuild?
    public init(`avatarId`: Id, `name`: String, `kind`: String, `sourceHash`: String, `imageProvider`: String? = nil, `imageModel`: String? = nil, `voice`: AvatarVoice? = nil, `createdAt`: String, `build`: AvatarBuild? = nil) {
        self.`avatarId` = `avatarId`
        self.`name` = `name`
        self.`kind` = `kind`
        self.`sourceHash` = `sourceHash`
        self.`imageProvider` = `imageProvider`
        self.`imageModel` = `imageModel`
        self.`voice` = `voice`
        self.`createdAt` = `createdAt`
        self.`build` = `build`
    }
}

public struct AvatarBuild: Codable, Sendable {
    public var `state`: String
    public var `failure`: String?
    public var `packageHash`: String?
    public var `files`: [AvatarPackageFile]?
    public init(`state`: String, `failure`: String? = nil, `packageHash`: String? = nil, `files`: [AvatarPackageFile]? = nil) {
        self.`state` = `state`
        self.`failure` = `failure`
        self.`packageHash` = `packageHash`
        self.`files` = `files`
    }
}

public struct AvatarPackageFile: Codable, Sendable {
    public var `path`: String
    public var `bytes`: Decimal
    public var `sha256`: String
    public init(`path`: String, `bytes`: Decimal, `sha256`: String) {
        self.`path` = `path`
        self.`bytes` = `bytes`
        self.`sha256` = `sha256`
    }
}

public struct AvatarBinding: Codable, Sendable {
    public var `workspaceId`: Id
    public var `avatarId`: Id
    public var `harness`: Id
    public var `model`: String?
    public var `effort`: String?
    public var `hearing`: AvatarHearing?
    public var `voice`: AvatarVoice?
    public var `persona`: String
    public var `revision`: Decimal
    public init(`workspaceId`: Id, `avatarId`: Id, `harness`: Id, `model`: String? = nil, `effort`: String? = nil, `hearing`: AvatarHearing? = nil, `voice`: AvatarVoice? = nil, `persona`: String, `revision`: Decimal) {
        self.`workspaceId` = `workspaceId`
        self.`avatarId` = `avatarId`
        self.`harness` = `harness`
        self.`model` = `model`
        self.`effort` = `effort`
        self.`hearing` = `hearing`
        self.`voice` = `voice`
        self.`persona` = `persona`
        self.`revision` = `revision`
    }
}

public struct AvatarListParams: Codable, Sendable {

    public init() {

    }
}

public struct AvatarListResult: Codable, Sendable {
    public var `avatars`: [Avatar]
    public var `bindings`: [AvatarBinding]
    public init(`avatars`: [Avatar], `bindings`: [AvatarBinding]) {
        self.`avatars` = `avatars`
        self.`bindings` = `bindings`
    }
}

public struct AvatarCreateParams: Codable, Sendable {
    public var `name`: String
    public var `kind`: String
    public var `picture`: AttachmentRef
    public var `imageProvider`: String?
    public var `imageModel`: String?
    public var `voice`: AvatarVoice?
    public var `idempotencyKey`: Id
    public init(`name`: String, `kind`: String, `picture`: AttachmentRef, `imageProvider`: String? = nil, `imageModel`: String? = nil, `voice`: AvatarVoice? = nil, `idempotencyKey`: Id) {
        self.`name` = `name`
        self.`kind` = `kind`
        self.`picture` = `picture`
        self.`imageProvider` = `imageProvider`
        self.`imageModel` = `imageModel`
        self.`voice` = `voice`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct AvatarCreateResult: Codable, Sendable {
    public var `avatar`: Avatar
    public init(`avatar`: Avatar) {
        self.`avatar` = `avatar`
    }
}

public struct AvatarRenameParams: Codable, Sendable {
    public var `avatarId`: Id
    public var `name`: String
    public var `idempotencyKey`: Id
    public init(`avatarId`: Id, `name`: String, `idempotencyKey`: Id) {
        self.`avatarId` = `avatarId`
        self.`name` = `name`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct AvatarRenameResult: Codable, Sendable {
    public var `avatar`: Avatar
    public init(`avatar`: Avatar) {
        self.`avatar` = `avatar`
    }
}

public struct AvatarDeleteParams: Codable, Sendable {
    public var `avatarId`: Id
    public var `idempotencyKey`: Id
    public init(`avatarId`: Id, `idempotencyKey`: Id) {
        self.`avatarId` = `avatarId`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct AvatarDeleteResult: Codable, Sendable {
    public var `avatarId`: Id
    public var `removed`: Bool
    public init(`avatarId`: Id, `removed`: Bool) {
        self.`avatarId` = `avatarId`
        self.`removed` = `removed`
    }
}

public struct AvatarAssignParams: Codable, Sendable {
    public var `workspaceId`: Id
    public var `avatarId`: Id
    public var `harness`: Id
    public var `model`: String?
    public var `effort`: String?
    public var `hearing`: AvatarHearing?
    public var `voice`: AvatarVoice?
    public var `persona`: String?
    public var `baseRevision`: Decimal
    public var `acknowledgedPackage`: String?
    public var `idempotencyKey`: Id
    public init(`workspaceId`: Id, `avatarId`: Id, `harness`: Id, `model`: String? = nil, `effort`: String? = nil, `hearing`: AvatarHearing? = nil, `voice`: AvatarVoice? = nil, `persona`: String? = nil, `baseRevision`: Decimal, `acknowledgedPackage`: String? = nil, `idempotencyKey`: Id) {
        self.`workspaceId` = `workspaceId`
        self.`avatarId` = `avatarId`
        self.`harness` = `harness`
        self.`model` = `model`
        self.`effort` = `effort`
        self.`hearing` = `hearing`
        self.`voice` = `voice`
        self.`persona` = `persona`
        self.`baseRevision` = `baseRevision`
        self.`acknowledgedPackage` = `acknowledgedPackage`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct AvatarAssignResult: Codable, Sendable {
    public var `binding`: AvatarBinding
    public var `paneId`: Id?
    public init(`binding`: AvatarBinding, `paneId`: Id? = nil) {
        self.`binding` = `binding`
        self.`paneId` = `paneId`
    }
}

public struct AvatarChangedEvent: Codable, Sendable {
    public var `eventId`: Decimal
    public var `at`: String
    public var `actor`: Actor?
    public var `avatarId`: Id
    public var `avatar`: Avatar?
    public var `workspaceId`: Id?
    public var `binding`: AvatarBinding?
    public var `removed`: Bool?
    public init(`eventId`: Decimal, `at`: String, `actor`: Actor? = nil, `avatarId`: Id, `avatar`: Avatar? = nil, `workspaceId`: Id? = nil, `binding`: AvatarBinding? = nil, `removed`: Bool? = nil) {
        self.`eventId` = `eventId`
        self.`at` = `at`
        self.`actor` = `actor`
        self.`avatarId` = `avatarId`
        self.`avatar` = `avatar`
        self.`workspaceId` = `workspaceId`
        self.`binding` = `binding`
        self.`removed` = `removed`
    }
}

public struct AvatarImageProvider: Codable, Sendable {
    public var `id`: String
    public var `name`: String
    public var `summary`: String
    public var `locality`: String
    public var `sends`: [String]
    public var `license`: AvatarImageLicense
    public var `needsKey`: Bool
    public var `keySet`: Bool
    public var `keyHosts`: [String]
    public var `endpoint`: String?
    public var `model`: String?
    public var `takesModel`: Bool
    public init(`id`: String, `name`: String, `summary`: String, `locality`: String, `sends`: [String], `license`: AvatarImageLicense, `needsKey`: Bool, `keySet`: Bool, `keyHosts`: [String], `endpoint`: String? = nil, `model`: String? = nil, `takesModel`: Bool) {
        self.`id` = `id`
        self.`name` = `name`
        self.`summary` = `summary`
        self.`locality` = `locality`
        self.`sends` = `sends`
        self.`license` = `license`
        self.`needsKey` = `needsKey`
        self.`keySet` = `keySet`
        self.`keyHosts` = `keyHosts`
        self.`endpoint` = `endpoint`
        self.`model` = `model`
        self.`takesModel` = `takesModel`
    }
}

public struct AvatarImageLicense: Codable, Sendable {
    public var `name`: String
    public var `commercialUse`: Bool?
    public init(`name`: String, `commercialUse`: Bool? = nil) {
        self.`name` = `name`
        self.`commercialUse` = `commercialUse`
    }
}

public struct AvatarProvidersParams: Codable, Sendable {

    public init() {

    }
}

public struct AvatarProvidersResult: Codable, Sendable {
    public var `providers`: [AvatarImageProvider]
    public init(`providers`: [AvatarImageProvider]) {
        self.`providers` = `providers`
    }
}

public struct AvatarProviderKeySetParams: Codable, Sendable {
    public var `providerId`: String
    public var `endpoint`: String?
    public var `key`: String
    public init(`providerId`: String, `endpoint`: String? = nil, `key`: String) {
        self.`providerId` = `providerId`
        self.`endpoint` = `endpoint`
        self.`key` = `key`
    }
}

public struct AvatarProviderKeyClearParams: Codable, Sendable {
    public var `providerId`: String
    public var `endpoint`: String?
    public init(`providerId`: String, `endpoint`: String? = nil) {
        self.`providerId` = `providerId`
        self.`endpoint` = `endpoint`
    }
}

public struct AvatarProviderKeyResult: Codable, Sendable {
    public var `provider`: AvatarImageProvider
    public init(`provider`: AvatarImageProvider) {
        self.`provider` = `provider`
    }
}

public struct AvatarBuildParams: Codable, Sendable {
    public var `avatarId`: Id
    public var `framesFolder`: String
    public var `idempotencyKey`: Id
    public init(`avatarId`: Id, `framesFolder`: String, `idempotencyKey`: Id) {
        self.`avatarId` = `avatarId`
        self.`framesFolder` = `framesFolder`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct AvatarBuildResult: Codable, Sendable {
    public var `avatar`: Avatar
    public init(`avatar`: Avatar) {
        self.`avatar` = `avatar`
    }
}

public struct AvatarPackageReadParams: Codable, Sendable {
    public var `avatarId`: Id
    public var `packageHash`: String
    public var `path`: String
    public var `offset`: Decimal
    public var `length`: Decimal
    public init(`avatarId`: Id, `packageHash`: String, `path`: String, `offset`: Decimal, `length`: Decimal) {
        self.`avatarId` = `avatarId`
        self.`packageHash` = `packageHash`
        self.`path` = `path`
        self.`offset` = `offset`
        self.`length` = `length`
    }
}

public struct AvatarPackageReadResult: Codable, Sendable {
    public var `avatarId`: Id
    public var `packageHash`: String
    public var `path`: String
    public var `offset`: Decimal
    public var `size`: Decimal
    public var `data`: AttachmentRef
    public init(`avatarId`: Id, `packageHash`: String, `path`: String, `offset`: Decimal, `size`: Decimal, `data`: AttachmentRef) {
        self.`avatarId` = `avatarId`
        self.`packageHash` = `packageHash`
        self.`path` = `path`
        self.`offset` = `offset`
        self.`size` = `size`
        self.`data` = `data`
    }
}

public struct AvatarBuildProgressEvent: Codable, Sendable {
    public var `avatarId`: Id
    public var `stage`: String
    public var `done`: UInt32
    public var `total`: UInt32
    public init(`avatarId`: Id, `stage`: String, `done`: UInt32, `total`: UInt32) {
        self.`avatarId` = `avatarId`
        self.`stage` = `stage`
        self.`done` = `done`
        self.`total` = `total`
    }
}

public struct AvatarModel: Codable, Sendable {
    public var `id`: String
    public var `bytes`: Decimal?
    public var `installed`: Bool
    public var `reason`: String?
    public init(`id`: String, `bytes`: Decimal? = nil, `installed`: Bool, `reason`: String? = nil) {
        self.`id` = `id`
        self.`bytes` = `bytes`
        self.`installed` = `installed`
        self.`reason` = `reason`
    }
}

public struct AvatarModelsStatus: Codable, Sendable {
    public var `models`: [AvatarModel]
    public var `installing`: Bool
    public var `failure`: String?
    public init(`models`: [AvatarModel], `installing`: Bool, `failure`: String? = nil) {
        self.`models` = `models`
        self.`installing` = `installing`
        self.`failure` = `failure`
    }
}

public struct AvatarModelsStatusParams: Codable, Sendable {

    public init() {

    }
}

public struct AvatarModelsInstallParams: Codable, Sendable {

    public init() {

    }
}

public struct AvatarFramesGenerateParams: Codable, Sendable {
    public var `avatarId`: Id
    public var `providerId`: String
    public var `endpoint`: String?
    public var `model`: String?
    public var `idempotencyKey`: Id
    public init(`avatarId`: Id, `providerId`: String, `endpoint`: String? = nil, `model`: String? = nil, `idempotencyKey`: Id) {
        self.`avatarId` = `avatarId`
        self.`providerId` = `providerId`
        self.`endpoint` = `endpoint`
        self.`model` = `model`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct AvatarModelsProgressEvent: Codable, Sendable {
    public var `stage`: String
    public var `done`: UInt32
    public var `total`: UInt32
    public init(`stage`: String, `done`: UInt32, `total`: UInt32) {
        self.`stage` = `stage`
        self.`done` = `done`
        self.`total` = `total`
    }
}

public typealias MoveHash = String

public enum MoveState: RawRepresentable, Codable, Hashable, Sendable, CaseIterable {
    case `preparing`
    case `prepared`
    case `committing`
    case `committed`
    case `released`
    case `receiving`
    case `received`
    case `materializing`
    case `arrived`
    case `starting`
    case `started`
    case `cancelled`
    /// A value a later engine sends: shown as it comes, never an error.
    case unknown(String)
    public static let allCases: [MoveState] = [.`preparing`, .`prepared`, .`committing`, .`committed`, .`released`, .`receiving`, .`received`, .`materializing`, .`arrived`, .`starting`, .`started`, .`cancelled`]
    /// Never fails: a value this build does not know is `unknown`.
    public init?(rawValue: String) {
        switch rawValue {
        case "preparing": self = .`preparing`
        case "prepared": self = .`prepared`
        case "committing": self = .`committing`
        case "committed": self = .`committed`
        case "released": self = .`released`
        case "receiving": self = .`receiving`
        case "received": self = .`received`
        case "materializing": self = .`materializing`
        case "arrived": self = .`arrived`
        case "starting": self = .`starting`
        case "started": self = .`started`
        case "cancelled": self = .`cancelled`
        default: self = .unknown(rawValue)
        }
    }
    public var rawValue: String {
        switch self {
        case .`preparing`: "preparing"
        case .`prepared`: "prepared"
        case .`committing`: "committing"
        case .`committed`: "committed"
        case .`released`: "released"
        case .`receiving`: "receiving"
        case .`received`: "received"
        case .`materializing`: "materializing"
        case .`arrived`: "arrived"
        case .`starting`: "starting"
        case .`started`: "started"
        case .`cancelled`: "cancelled"
        case .unknown(let value): value
        }
    }
    public init(from decoder: any Decoder) throws {
        let text = try decoder.singleValueContainer().decode(String.self)
        self = MoveState(rawValue: text) ?? .unknown(text)
    }
    public func encode(to encoder: any Encoder) throws {
        var container = encoder.singleValueContainer()
        try container.encode(rawValue)
    }
}

public enum MoveSide: String, Codable, Sendable, CaseIterable {
    case `source` = "source"
    case `target` = "target"
}

public enum MoveRefusal: RawRepresentable, Codable, Hashable, Sendable, CaseIterable {
    case `engine_too_old`
    case `repository_not_found`
    case `no_origin`
    case `base_missing`
    case `harness_not_installed`
    case `harness_needs_login`
    case `folder_not_trusted`
    case `no_space`
    case `unsafe_path`
    case `too_many_moves`
    case `not_an_agent_pane`
    case `no_repository`
    case `detached_head`
    case `no_commits`
    case `git_busy`
    case `conflicts`
    case `nested_repository`
    case `submodule_unpushed`
    case `lfs_unpushed`
    case `too_large`
    case `turn_running`
    case `owns_task`
    case `has_helpers`
    case `changed_since_prepare`
    case `already_moving`
    case `already_moved`
    case `lease_running`
    case `clone_failed`
    case `push_failed`
    /// A value a later engine sends: shown as it comes, never an error.
    case unknown(String)
    public static let allCases: [MoveRefusal] = [.`engine_too_old`, .`repository_not_found`, .`no_origin`, .`base_missing`, .`harness_not_installed`, .`harness_needs_login`, .`folder_not_trusted`, .`no_space`, .`unsafe_path`, .`too_many_moves`, .`not_an_agent_pane`, .`no_repository`, .`detached_head`, .`no_commits`, .`git_busy`, .`conflicts`, .`nested_repository`, .`submodule_unpushed`, .`lfs_unpushed`, .`too_large`, .`turn_running`, .`owns_task`, .`has_helpers`, .`changed_since_prepare`, .`already_moving`, .`already_moved`, .`lease_running`, .`clone_failed`, .`push_failed`]
    /// Never fails: a value this build does not know is `unknown`.
    public init?(rawValue: String) {
        switch rawValue {
        case "engine_too_old": self = .`engine_too_old`
        case "repository_not_found": self = .`repository_not_found`
        case "no_origin": self = .`no_origin`
        case "base_missing": self = .`base_missing`
        case "harness_not_installed": self = .`harness_not_installed`
        case "harness_needs_login": self = .`harness_needs_login`
        case "folder_not_trusted": self = .`folder_not_trusted`
        case "no_space": self = .`no_space`
        case "unsafe_path": self = .`unsafe_path`
        case "too_many_moves": self = .`too_many_moves`
        case "not_an_agent_pane": self = .`not_an_agent_pane`
        case "no_repository": self = .`no_repository`
        case "detached_head": self = .`detached_head`
        case "no_commits": self = .`no_commits`
        case "git_busy": self = .`git_busy`
        case "conflicts": self = .`conflicts`
        case "nested_repository": self = .`nested_repository`
        case "submodule_unpushed": self = .`submodule_unpushed`
        case "lfs_unpushed": self = .`lfs_unpushed`
        case "too_large": self = .`too_large`
        case "turn_running": self = .`turn_running`
        case "owns_task": self = .`owns_task`
        case "has_helpers": self = .`has_helpers`
        case "changed_since_prepare": self = .`changed_since_prepare`
        case "already_moving": self = .`already_moving`
        case "already_moved": self = .`already_moved`
        case "lease_running": self = .`lease_running`
        case "clone_failed": self = .`clone_failed`
        case "push_failed": self = .`push_failed`
        default: self = .unknown(rawValue)
        }
    }
    public var rawValue: String {
        switch self {
        case .`engine_too_old`: "engine_too_old"
        case .`repository_not_found`: "repository_not_found"
        case .`no_origin`: "no_origin"
        case .`base_missing`: "base_missing"
        case .`harness_not_installed`: "harness_not_installed"
        case .`harness_needs_login`: "harness_needs_login"
        case .`folder_not_trusted`: "folder_not_trusted"
        case .`no_space`: "no_space"
        case .`unsafe_path`: "unsafe_path"
        case .`too_many_moves`: "too_many_moves"
        case .`not_an_agent_pane`: "not_an_agent_pane"
        case .`no_repository`: "no_repository"
        case .`detached_head`: "detached_head"
        case .`no_commits`: "no_commits"
        case .`git_busy`: "git_busy"
        case .`conflicts`: "conflicts"
        case .`nested_repository`: "nested_repository"
        case .`submodule_unpushed`: "submodule_unpushed"
        case .`lfs_unpushed`: "lfs_unpushed"
        case .`too_large`: "too_large"
        case .`turn_running`: "turn_running"
        case .`owns_task`: "owns_task"
        case .`has_helpers`: "has_helpers"
        case .`changed_since_prepare`: "changed_since_prepare"
        case .`already_moving`: "already_moving"
        case .`already_moved`: "already_moved"
        case .`lease_running`: "lease_running"
        case .`clone_failed`: "clone_failed"
        case .`push_failed`: "push_failed"
        case .unknown(let value): value
        }
    }
    public init(from decoder: any Decoder) throws {
        let text = try decoder.singleValueContainer().decode(String.self)
        self = MoveRefusal(rawValue: text) ?? .unknown(text)
    }
    public func encode(to encoder: any Encoder) throws {
        var container = encoder.singleValueContainer()
        try container.encode(rawValue)
    }
}

public enum MoveWarningKind: RawRepresentable, Codable, Hashable, Sendable, CaseIterable {
    case `folder_shared`
    case `model_not_offered`
    case `effort_not_offered`
    case `mode_not_carried`
    case `worktree_untrusted`
    case `branch_in_use`
    case `lfs_pointers`
    /// A value a later engine sends: shown as it comes, never an error.
    case unknown(String)
    public static let allCases: [MoveWarningKind] = [.`folder_shared`, .`model_not_offered`, .`effort_not_offered`, .`mode_not_carried`, .`worktree_untrusted`, .`branch_in_use`, .`lfs_pointers`]
    /// Never fails: a value this build does not know is `unknown`.
    public init?(rawValue: String) {
        switch rawValue {
        case "folder_shared": self = .`folder_shared`
        case "model_not_offered": self = .`model_not_offered`
        case "effort_not_offered": self = .`effort_not_offered`
        case "mode_not_carried": self = .`mode_not_carried`
        case "worktree_untrusted": self = .`worktree_untrusted`
        case "branch_in_use": self = .`branch_in_use`
        case "lfs_pointers": self = .`lfs_pointers`
        default: self = .unknown(rawValue)
        }
    }
    public var rawValue: String {
        switch self {
        case .`folder_shared`: "folder_shared"
        case .`model_not_offered`: "model_not_offered"
        case .`effort_not_offered`: "effort_not_offered"
        case .`mode_not_carried`: "mode_not_carried"
        case .`worktree_untrusted`: "worktree_untrusted"
        case .`branch_in_use`: "branch_in_use"
        case .`lfs_pointers`: "lfs_pointers"
        case .unknown(let value): value
        }
    }
    public init(from decoder: any Decoder) throws {
        let text = try decoder.singleValueContainer().decode(String.self)
        self = MoveWarningKind(rawValue: text) ?? .unknown(text)
    }
    public func encode(to encoder: any Encoder) throws {
        var container = encoder.singleValueContainer()
        try container.encode(rawValue)
    }
}

public enum MoveArtifactKind: RawRepresentable, Codable, Hashable, Sendable, CaseIterable {
    case `git`
    case `transcript`
    case `native`
    /// A value a later engine sends: shown as it comes, never an error.
    case unknown(String)
    public static let allCases: [MoveArtifactKind] = [.`git`, .`transcript`, .`native`]
    /// Never fails: a value this build does not know is `unknown`.
    public init?(rawValue: String) {
        switch rawValue {
        case "git": self = .`git`
        case "transcript": self = .`transcript`
        case "native": self = .`native`
        default: self = .unknown(rawValue)
        }
    }
    public var rawValue: String {
        switch self {
        case .`git`: "git"
        case .`transcript`: "transcript"
        case .`native`: "native"
        case .unknown(let value): value
        }
    }
    public init(from decoder: any Decoder) throws {
        let text = try decoder.singleValueContainer().decode(String.self)
        self = MoveArtifactKind(rawValue: text) ?? .unknown(text)
    }
    public func encode(to encoder: any Encoder) throws {
        var container = encoder.singleValueContainer()
        try container.encode(rawValue)
    }
}

public enum MovePhase: RawRepresentable, Codable, Hashable, Sendable, CaseIterable {
    case `stopping`
    case `packing`
    case `sending`
    case `cloning`
    case `unpacking`
    case `starting`
    /// A value a later engine sends: shown as it comes, never an error.
    case unknown(String)
    public static let allCases: [MovePhase] = [.`stopping`, .`packing`, .`sending`, .`cloning`, .`unpacking`, .`starting`]
    /// Never fails: a value this build does not know is `unknown`.
    public init?(rawValue: String) {
        switch rawValue {
        case "stopping": self = .`stopping`
        case "packing": self = .`packing`
        case "sending": self = .`sending`
        case "cloning": self = .`cloning`
        case "unpacking": self = .`unpacking`
        case "starting": self = .`starting`
        default: self = .unknown(rawValue)
        }
    }
    public var rawValue: String {
        switch self {
        case .`stopping`: "stopping"
        case .`packing`: "packing"
        case .`sending`: "sending"
        case .`cloning`: "cloning"
        case .`unpacking`: "unpacking"
        case .`starting`: "starting"
        case .unknown(let value): value
        }
    }
    public init(from decoder: any Decoder) throws {
        let text = try decoder.singleValueContainer().decode(String.self)
        self = MovePhase(rawValue: text) ?? .unknown(text)
    }
    public func encode(to encoder: any Encoder) throws {
        var container = encoder.singleValueContainer()
        try container.encode(rawValue)
    }
}

public enum MoveContinuation: RawRepresentable, Codable, Hashable, Sendable, CaseIterable {
    case `native`
    case `package`
    /// A value a later engine sends: shown as it comes, never an error.
    case unknown(String)
    public static let allCases: [MoveContinuation] = [.`native`, .`package`]
    /// Never fails: a value this build does not know is `unknown`.
    public init?(rawValue: String) {
        switch rawValue {
        case "native": self = .`native`
        case "package": self = .`package`
        default: self = .unknown(rawValue)
        }
    }
    public var rawValue: String {
        switch self {
        case .`native`: "native"
        case .`package`: "package"
        case .unknown(let value): value
        }
    }
    public init(from decoder: any Decoder) throws {
        let text = try decoder.singleValueContainer().decode(String.self)
        self = MoveContinuation(rawValue: text) ?? .unknown(text)
    }
    public func encode(to encoder: any Encoder) throws {
        var container = encoder.singleValueContainer()
        try container.encode(rawValue)
    }
}

public struct MovePeer: Codable, Sendable {
    public var `engineId`: Id
    public var `name`: String
    public init(`engineId`: Id, `name`: String) {
        self.`engineId` = `engineId`
        self.`name` = `name`
    }
}

public struct MoveFileList: Codable, Sendable {
    public var `names`: [String]
    public var `count`: UInt32
    public init(`names`: [String], `count`: UInt32) {
        self.`names` = `names`
        self.`count` = `count`
    }
}

public struct MoveLeftBehind: Codable, Sendable {
    public var `ignored`: UInt32
    public var `large`: MoveFileList
    public var `secret`: MoveFileList
    public init(`ignored`: UInt32, `large`: MoveFileList, `secret`: MoveFileList) {
        self.`ignored` = `ignored`
        self.`large` = `large`
        self.`secret` = `secret`
    }
}

public struct MoveFinding: Codable, Sendable {
    public var `reason`: MoveRefusal
    public var `subject`: String?
    public var `size`: Decimal?
    public var `limit`: Decimal?
    public init(`reason`: MoveRefusal, `subject`: String? = nil, `size`: Decimal? = nil, `limit`: Decimal? = nil) {
        self.`reason` = `reason`
        self.`subject` = `subject`
        self.`size` = `size`
        self.`limit` = `limit`
    }
}

public struct MoveWarning: Codable, Sendable {
    public var `kind`: MoveWarningKind
    public var `subject`: String?
    public var `original`: String?
    public init(`kind`: MoveWarningKind, `subject`: String? = nil, `original`: String? = nil) {
        self.`kind` = `kind`
        self.`subject` = `subject`
        self.`original` = `original`
    }
}

public struct MoveSummary: Codable, Sendable {
    public var `branch`: String
    public var `head`: String
    public var `repoKey`: String
    public var `origin`: String?
    public var `subfolder`: String?
    public var `changedFiles`: UInt32
    public var `newFiles`: UInt32
    public var `leftBehind`: MoveLeftBehind
    public var `estimatedBytes`: Decimal
    public var `harness`: Id
    public var `model`: String?
    public var `effort`: String?
    public var `mode`: String?
    public var `turnRunning`: Bool
    public var `nativeLikely`: Bool
    public init(`branch`: String, `head`: String, `repoKey`: String, `origin`: String? = nil, `subfolder`: String? = nil, `changedFiles`: UInt32, `newFiles`: UInt32, `leftBehind`: MoveLeftBehind, `estimatedBytes`: Decimal, `harness`: Id, `model`: String? = nil, `effort`: String? = nil, `mode`: String? = nil, `turnRunning`: Bool, `nativeLikely`: Bool) {
        self.`branch` = `branch`
        self.`head` = `head`
        self.`repoKey` = `repoKey`
        self.`origin` = `origin`
        self.`subfolder` = `subfolder`
        self.`changedFiles` = `changedFiles`
        self.`newFiles` = `newFiles`
        self.`leftBehind` = `leftBehind`
        self.`estimatedBytes` = `estimatedBytes`
        self.`harness` = `harness`
        self.`model` = `model`
        self.`effort` = `effort`
        self.`mode` = `mode`
        self.`turnRunning` = `turnRunning`
        self.`nativeLikely` = `nativeLikely`
    }
}

public struct MoveWorkspace: Codable, Sendable {
    public var `workspaceId`: Id
    public var `name`: String
    public var `folder`: String
    public var `trust`: ProjectTrust
    public var `harness`: HarnessSetupState
    public var `origin`: String?
    public var `arrivesOn`: String?
    public init(`workspaceId`: Id, `name`: String, `folder`: String, `trust`: ProjectTrust, `harness`: HarnessSetupState, `origin`: String? = nil, `arrivesOn`: String? = nil) {
        self.`workspaceId` = `workspaceId`
        self.`name` = `name`
        self.`folder` = `folder`
        self.`trust` = `trust`
        self.`harness` = `harness`
        self.`origin` = `origin`
        self.`arrivesOn` = `arrivesOn`
    }
}

public struct MoveArtifact: Codable, Sendable {
    public var `kind`: MoveArtifactKind
    public var `bytes`: Decimal
    public var `sha256`: MoveHash
    public var `parts`: UInt32
    public var `partHashes`: [MoveHash]
    public init(`kind`: MoveArtifactKind, `bytes`: Decimal, `sha256`: MoveHash, `parts`: UInt32, `partHashes`: [MoveHash]) {
        self.`kind` = `kind`
        self.`bytes` = `bytes`
        self.`sha256` = `sha256`
        self.`parts` = `parts`
        self.`partHashes` = `partHashes`
    }
}

public struct MovePaneSpec: Codable, Sendable {
    public var `name`: String
    public var `harness`: Id
    public var `model`: String?
    public var `effort`: String?
    public var `mode`: String?
    public init(`name`: String, `harness`: Id, `model`: String? = nil, `effort`: String? = nil, `mode`: String? = nil) {
        self.`name` = `name`
        self.`harness` = `harness`
        self.`model` = `model`
        self.`effort` = `effort`
        self.`mode` = `mode`
    }
}

public struct MoveManifest: Codable, Sendable {
    public var `moveId`: Id
    public var `repoKey`: String
    public var `origin`: String
    public var `branch`: String
    public var `head`: String
    public var `subfolder`: String?
    public var `artifacts`: [MoveArtifact]
    public var `pane`: MovePaneSpec
    public var `harnessVersion`: String?
    public var `harnessFingerprint`: String?
    public var `leftBehind`: MoveLeftBehind
    public var `sourceName`: String
    public var `at`: String
    public init(`moveId`: Id, `repoKey`: String, `origin`: String, `branch`: String, `head`: String, `subfolder`: String? = nil, `artifacts`: [MoveArtifact], `pane`: MovePaneSpec, `harnessVersion`: String? = nil, `harnessFingerprint`: String? = nil, `leftBehind`: MoveLeftBehind, `sourceName`: String, `at`: String) {
        self.`moveId` = `moveId`
        self.`repoKey` = `repoKey`
        self.`origin` = `origin`
        self.`branch` = `branch`
        self.`head` = `head`
        self.`subfolder` = `subfolder`
        self.`artifacts` = `artifacts`
        self.`pane` = `pane`
        self.`harnessVersion` = `harnessVersion`
        self.`harnessFingerprint` = `harnessFingerprint`
        self.`leftBehind` = `leftBehind`
        self.`sourceName` = `sourceName`
        self.`at` = `at`
    }
}

public struct MoveMissing: Codable, Sendable {
    public var `artifact`: MoveArtifactKind
    public var `indexes`: [UInt32]
    public init(`artifact`: MoveArtifactKind, `indexes`: [UInt32]) {
        self.`artifact` = `artifact`
        self.`indexes` = `indexes`
    }
}

public struct MovePart: Codable, Sendable {
    public var `index`: UInt32
    public var `bytes`: Decimal
    public var `sha256`: MoveHash
    public var `data`: AttachmentRef
    public init(`index`: UInt32, `bytes`: Decimal, `sha256`: MoveHash, `data`: AttachmentRef) {
        self.`index` = `index`
        self.`bytes` = `bytes`
        self.`sha256` = `sha256`
        self.`data` = `data`
    }
}

public struct MoveInfo: Codable, Sendable {
    public var `moveId`: Id
    public var `side`: MoveSide
    public var `state`: MoveState
    public var `paneId`: Id?
    public var `workspaceId`: Id?
    public var `peer`: MovePeer?
    public var `reason`: String?
    public var `commitSeq`: Decimal?
    public var `branch`: String?
    public var `continuation`: MoveContinuation?
    public var `manifest`: MoveManifest?
    public init(`moveId`: Id, `side`: MoveSide, `state`: MoveState, `paneId`: Id? = nil, `workspaceId`: Id? = nil, `peer`: MovePeer? = nil, `reason`: String? = nil, `commitSeq`: Decimal? = nil, `branch`: String? = nil, `continuation`: MoveContinuation? = nil, `manifest`: MoveManifest? = nil) {
        self.`moveId` = `moveId`
        self.`side` = `side`
        self.`state` = `state`
        self.`paneId` = `paneId`
        self.`workspaceId` = `workspaceId`
        self.`peer` = `peer`
        self.`reason` = `reason`
        self.`commitSeq` = `commitSeq`
        self.`branch` = `branch`
        self.`continuation` = `continuation`
        self.`manifest` = `manifest`
    }
}

public struct PaneSizedBy: Codable, Sendable {
    public var `deviceId`: Id
    public var `name`: String
    public var `since`: String
    public var `cols`: UInt32
    public var `rows`: UInt32
    public init(`deviceId`: Id, `name`: String, `since`: String, `cols`: UInt32, `rows`: UInt32) {
        self.`deviceId` = `deviceId`
        self.`name` = `name`
        self.`since` = `since`
        self.`cols` = `cols`
        self.`rows` = `rows`
    }
}

public struct PaneSizeClaimParams: Codable, Sendable {
    public var `paneId`: Id
    public var `cols`: UInt32
    public var `rows`: UInt32
    public var `idempotencyKey`: Id
    public init(`paneId`: Id, `cols`: UInt32, `rows`: UInt32, `idempotencyKey`: Id) {
        self.`paneId` = `paneId`
        self.`cols` = `cols`
        self.`rows` = `rows`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct PaneSizeClaimResult: Codable, Sendable {
    public var `cols`: UInt32
    public var `rows`: UInt32
    public var `sizedBy`: PaneSizedBy
    public init(`cols`: UInt32, `rows`: UInt32, `sizedBy`: PaneSizedBy) {
        self.`cols` = `cols`
        self.`rows` = `rows`
        self.`sizedBy` = `sizedBy`
    }
}

public struct PaneSizeReleaseParams: Codable, Sendable {
    public var `paneId`: Id
    public var `idempotencyKey`: Id
    public init(`paneId`: Id, `idempotencyKey`: Id) {
        self.`paneId` = `paneId`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct PaneSizeReleaseResult: Codable, Sendable {
    public var `cols`: UInt32
    public var `rows`: UInt32
    public init(`cols`: UInt32, `rows`: UInt32) {
        self.`cols` = `cols`
        self.`rows` = `rows`
    }
}

public struct PaneMove: Codable, Sendable {
    public var `moveId`: Id
    public var `state`: MoveState
    public var `peer`: MovePeer
    public var `at`: String?
    public var `warnings`: [MoveWarning]?
    public init(`moveId`: Id, `state`: MoveState, `peer`: MovePeer, `at`: String? = nil, `warnings`: [MoveWarning]? = nil) {
        self.`moveId` = `moveId`
        self.`state` = `state`
        self.`peer` = `peer`
        self.`at` = `at`
        self.`warnings` = `warnings`
    }
}

public struct PaneArrival: Codable, Sendable {
    public var `moveId`: Id
    public var `peer`: MovePeer
    public var `at`: String?
    public var `continuation`: MoveContinuation
    public var `warnings`: [MoveWarning]?
    public init(`moveId`: Id, `peer`: MovePeer, `at`: String? = nil, `continuation`: MoveContinuation, `warnings`: [MoveWarning]? = nil) {
        self.`moveId` = `moveId`
        self.`peer` = `peer`
        self.`at` = `at`
        self.`continuation` = `continuation`
        self.`warnings` = `warnings`
    }
}

public struct MoveCheckParams: Codable, Sendable {
    public var `paneId`: Id
    public init(`paneId`: Id) {
        self.`paneId` = `paneId`
    }
}

public struct MoveCheckResult: Codable, Sendable {
    public var `movable`: Bool
    public var `refusals`: [MoveFinding]
    public var `warnings`: [MoveWarning]
    public var `summary`: MoveSummary?
    public init(`movable`: Bool, `refusals`: [MoveFinding], `warnings`: [MoveWarning], `summary`: MoveSummary? = nil) {
        self.`movable` = `movable`
        self.`refusals` = `refusals`
        self.`warnings` = `warnings`
        self.`summary` = `summary`
    }
}

public struct MoveTargetCheckParams: Codable, Sendable {
    public var `repoKey`: String
    public var `origin`: String
    public var `harness`: Id
    public var `estimatedBytes`: Decimal
    public var `branch`: String?
    public var `head`: String?
    public var `moveId`: Id?
    public var `sourceEngineId`: Id?
    public init(`repoKey`: String, `origin`: String, `harness`: Id, `estimatedBytes`: Decimal, `branch`: String? = nil, `head`: String? = nil, `moveId`: Id? = nil, `sourceEngineId`: Id? = nil) {
        self.`repoKey` = `repoKey`
        self.`origin` = `origin`
        self.`harness` = `harness`
        self.`estimatedBytes` = `estimatedBytes`
        self.`branch` = `branch`
        self.`head` = `head`
        self.`moveId` = `moveId`
        self.`sourceEngineId` = `sourceEngineId`
    }
}

public struct MoveTargetCheckResult: Codable, Sendable {
    public var `ready`: Bool
    public var `refusals`: [MoveFinding]
    public var `workspaces`: [MoveWorkspace]
    public var `otherOrigins`: [MoveWorkspace]
    public var `moveBack`: Bool?
    public var `cloneable`: Bool?
    public init(`ready`: Bool, `refusals`: [MoveFinding], `workspaces`: [MoveWorkspace], `otherOrigins`: [MoveWorkspace], `moveBack`: Bool? = nil, `cloneable`: Bool? = nil) {
        self.`ready` = `ready`
        self.`refusals` = `refusals`
        self.`workspaces` = `workspaces`
        self.`otherOrigins` = `otherOrigins`
        self.`moveBack` = `moveBack`
        self.`cloneable` = `cloneable`
    }
}

public struct MovePrepareParams: Codable, Sendable {
    public var `paneId`: Id
    public var `moveId`: Id
    public var `peer`: MovePeer
    public var `stopTurn`: Bool?
    public var `idempotencyKey`: Id
    public init(`paneId`: Id, `moveId`: Id, `peer`: MovePeer, `stopTurn`: Bool? = nil, `idempotencyKey`: Id) {
        self.`paneId` = `paneId`
        self.`moveId` = `moveId`
        self.`peer` = `peer`
        self.`stopTurn` = `stopTurn`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct MovePrepareResult: Codable, Sendable {
    public var `moveId`: Id
    public var `state`: MoveState
    public init(`moveId`: Id, `state`: MoveState) {
        self.`moveId` = `moveId`
        self.`state` = `state`
    }
}

public struct MovePartGetParams: Codable, Sendable {
    public var `moveId`: Id
    public var `artifact`: MoveArtifactKind
    public var `index`: UInt32
    public init(`moveId`: Id, `artifact`: MoveArtifactKind, `index`: UInt32) {
        self.`moveId` = `moveId`
        self.`artifact` = `artifact`
        self.`index` = `index`
    }
}

public struct MoveReceiveParams: Codable, Sendable {
    public var `moveId`: Id
    public var `manifest`: MoveManifest
    public var `peer`: MovePeer
    public var `workspaceId`: Id?
    public var `clone`: Bool?
    public var `confirmSameRepository`: Bool?
    public var `idempotencyKey`: Id
    public init(`moveId`: Id, `manifest`: MoveManifest, `peer`: MovePeer, `workspaceId`: Id? = nil, `clone`: Bool? = nil, `confirmSameRepository`: Bool? = nil, `idempotencyKey`: Id) {
        self.`moveId` = `moveId`
        self.`manifest` = `manifest`
        self.`peer` = `peer`
        self.`workspaceId` = `workspaceId`
        self.`clone` = `clone`
        self.`confirmSameRepository` = `confirmSameRepository`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct MoveReceiveResult: Codable, Sendable {
    public var `state`: MoveState
    public var `missing`: [MoveMissing]
    public init(`state`: MoveState, `missing`: [MoveMissing]) {
        self.`state` = `state`
        self.`missing` = `missing`
    }
}

public struct MovePartPutParams: Codable, Sendable {
    public var `moveId`: Id
    public var `artifact`: MoveArtifactKind
    public var `index`: UInt32
    public var `sha256`: MoveHash
    public var `data`: AttachmentRef
    public var `idempotencyKey`: Id
    public init(`moveId`: Id, `artifact`: MoveArtifactKind, `index`: UInt32, `sha256`: MoveHash, `data`: AttachmentRef, `idempotencyKey`: Id) {
        self.`moveId` = `moveId`
        self.`artifact` = `artifact`
        self.`index` = `index`
        self.`sha256` = `sha256`
        self.`data` = `data`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct MovePartPutResult: Codable, Sendable {
    public var `received`: UInt32
    public var `missing`: [MoveMissing]
    public init(`received`: UInt32, `missing`: [MoveMissing]) {
        self.`received` = `received`
        self.`missing` = `missing`
    }
}

public struct MoveMaterializeParams: Codable, Sendable {
    public var `moveId`: Id
    public var `trustWorktree`: Bool?
    public var `idempotencyKey`: Id
    public init(`moveId`: Id, `trustWorktree`: Bool? = nil, `idempotencyKey`: Id) {
        self.`moveId` = `moveId`
        self.`trustWorktree` = `trustWorktree`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct MoveStateResult: Codable, Sendable {
    public var `state`: MoveState
    public init(`state`: MoveState) {
        self.`state` = `state`
    }
}

public struct MoveCommitParams: Codable, Sendable {
    public var `moveId`: Id
    public var `idempotencyKey`: Id
    public init(`moveId`: Id, `idempotencyKey`: Id) {
        self.`moveId` = `moveId`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct MoveStartParams: Codable, Sendable {
    public var `moveId`: Id
    public var `commitSeq`: Decimal
    public var `continue`: Bool
    public var `idempotencyKey`: Id
    public init(`moveId`: Id, `commitSeq`: Decimal, `continue`: Bool, `idempotencyKey`: Id) {
        self.`moveId` = `moveId`
        self.`commitSeq` = `commitSeq`
        self.`continue` = `continue`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct MoveCancelParams: Codable, Sendable {
    public var `moveId`: Id
    public var `targetCancelled`: Bool?
    public var `force`: Bool?
    public var `idempotencyKey`: Id
    public init(`moveId`: Id, `targetCancelled`: Bool? = nil, `force`: Bool? = nil, `idempotencyKey`: Id) {
        self.`moveId` = `moveId`
        self.`targetCancelled` = `targetCancelled`
        self.`force` = `force`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct MovePushParams: Codable, Sendable {
    public var `paneId`: Id
    public var `idempotencyKey`: Id
    public init(`paneId`: Id, `idempotencyKey`: Id) {
        self.`paneId` = `paneId`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct MovePushResult: Codable, Sendable {
    public var `branch`: String
    public var `head`: String
    public init(`branch`: String, `head`: String) {
        self.`branch` = `branch`
        self.`head` = `head`
    }
}

public struct MoveWorktreeCleanParams: Codable, Sendable {
    public var `moveId`: Id
    public var `idempotencyKey`: Id
    public init(`moveId`: Id, `idempotencyKey`: Id) {
        self.`moveId` = `moveId`
        self.`idempotencyKey` = `idempotencyKey`
    }
}

public struct MoveWorktreeCleanResult: Codable, Sendable {
    public var `cleaned`: Bool
    public var `reason`: String?
    public init(`cleaned`: Bool, `reason`: String? = nil) {
        self.`cleaned` = `cleaned`
        self.`reason` = `reason`
    }
}

public struct MoveStatusParams: Codable, Sendable {
    public var `moveId`: Id?
    public init(`moveId`: Id? = nil) {
        self.`moveId` = `moveId`
    }
}

public struct MoveStatusResult: Codable, Sendable {
    public var `moves`: [MoveInfo]
    public init(`moves`: [MoveInfo]) {
        self.`moves` = `moves`
    }
}

public struct MoveUpdatedEvent: Codable, Sendable {
    public var `eventId`: Decimal
    public var `at`: String
    public var `actor`: Actor?
    public var `moveId`: Id
    public var `side`: MoveSide
    public var `state`: MoveState
    public var `paneId`: Id?
    public var `workspaceId`: Id?
    public var `peer`: MovePeer?
    public var `reason`: String?
    public var `manifest`: MoveManifest?
    public var `warnings`: [MoveWarning]?
    public var `continuation`: MoveContinuation?
    public var `commitSeq`: Decimal?
    public var `branch`: String?
    public init(`eventId`: Decimal, `at`: String, `actor`: Actor? = nil, `moveId`: Id, `side`: MoveSide, `state`: MoveState, `paneId`: Id? = nil, `workspaceId`: Id? = nil, `peer`: MovePeer? = nil, `reason`: String? = nil, `manifest`: MoveManifest? = nil, `warnings`: [MoveWarning]? = nil, `continuation`: MoveContinuation? = nil, `commitSeq`: Decimal? = nil, `branch`: String? = nil) {
        self.`eventId` = `eventId`
        self.`at` = `at`
        self.`actor` = `actor`
        self.`moveId` = `moveId`
        self.`side` = `side`
        self.`state` = `state`
        self.`paneId` = `paneId`
        self.`workspaceId` = `workspaceId`
        self.`peer` = `peer`
        self.`reason` = `reason`
        self.`manifest` = `manifest`
        self.`warnings` = `warnings`
        self.`continuation` = `continuation`
        self.`commitSeq` = `commitSeq`
        self.`branch` = `branch`
    }
}

public struct MoveProgressEvent: Codable, Sendable {
    public var `moveId`: Id
    public var `phase`: MovePhase
    public var `done`: UInt32
    public var `total`: UInt32
    public init(`moveId`: Id, `phase`: MovePhase, `done`: UInt32, `total`: UInt32) {
        self.`moveId` = `moveId`
        self.`phase` = `phase`
        self.`done` = `done`
        self.`total` = `total`
    }
}

public enum RequestMethod: String, Codable, Sendable, CaseIterable {
    case hello = "hello"
    case stateSnapshot = "state.snapshot"
    case eventsSubscribe = "events.subscribe"
    case workspaceList = "workspace.list"
    case workspaceCreate = "workspace.create"
    case workspaceRename = "workspace.rename"
    case workspaceLayoutSet = "workspace.layout.set"
    case workspaceClose = "workspace.close"
    case workspaceFocus = "workspace.focus"
    case paneCreate = "pane.create"
    case paneRoleSet = "pane.role.set"
    case paneClose = "pane.close"
    case paneFocus = "pane.focus"
    case paneRename = "pane.rename"
    case paneSizeClaim = "pane.size.claim"
    case paneSizeRelease = "pane.size.release"
    case paneResize = "pane.resize"
    case paneInput = "pane.input"
    case paneStreamSubscribe = "pane.stream.subscribe"
    case paneStreamUnsubscribe = "pane.stream.unsubscribe"
    case paneRecordSet = "pane.record.set"
    case paneExperimentSet = "pane.experiment.set"
    case paneExperimentDelete = "pane.experiment.delete"
    case paneExperimentExport = "pane.experiment.export"
    case devicePairStart = "device.pair.start"
    case devicePairDecide = "device.pair.decide"
    case deviceList = "device.list"
    case deviceRevoke = "device.revoke"
    case deviceNoticeList = "device.notice.list"
    case deviceNoticeDismiss = "device.notice.dismiss"
    case devicePanesList = "device.panes.list"
    case pushRegister = "push.register"
    case pushUnregister = "push.unregister"
    case pairBegin = "pair.begin"
    case pairProve = "pair.prove"
    case engineStatus = "engine.status"
    case engineReadiness = "engine.readiness"
    case settingsGet = "settings.get"
    case settingsSet = "settings.set"
    case powerStatus = "power.status"
    case panePrompt = "pane.prompt"
    case paneViewRead = "pane.view.read"
    case paneViewBind = "pane.view.bind"
    case paneViewAsk = "pane.view.ask"
    case paneViewAnswer = "pane.view.answer"
    case agentMessageStatus = "agent.message.status"
    case paneMessagePaste = "pane.message.paste"
    case paneMessageDismiss = "pane.message.dismiss"
    case paneViewSay = "pane.view.say"
    case agentList = "agent.list"
    case agentMessage = "agent.message"
    case agentReportProblem = "agent.report_problem"
    case agentPaneOpen = "agent.pane.open"
    case paneQueueList = "pane.queue.list"
    case paneQueueRemove = "pane.queue.remove"
    case paneCancel = "pane.cancel"
    case panePermissionAnswer = "pane.permission.answer"
    case paneElicitationAnswer = "pane.elicitation.answer"
    case paneConfigSet = "pane.config.set"
    case paneHarnessSwitch = "pane.harness.switch"
    case paneSessionReset = "pane.session.reset"
    case paneAuthStart = "pane.auth.start"
    case paneAuthCancel = "pane.auth.cancel"
    case paneAuthLogout = "pane.auth.logout"
    case paneTranscript = "pane.transcript"
    case paneDraft = "pane.draft"
    case harnessList = "harness.list"
    case harnessCustomList = "harness.custom.list"
    case harnessCustomCreate = "harness.custom.create"
    case harnessCustomUpdate = "harness.custom.update"
    case harnessCustomRemove = "harness.custom.remove"
    case paneCommandsList = "pane.commands.list"
    case skillsList = "skills.list"
    case skillsRead = "skills.read"
    case skillsCreate = "skills.create"
    case skillsUpdate = "skills.update"
    case skillsDelete = "skills.delete"
    case modelList = "model.list"
    case paneQueueResume = "pane.queue.resume"
    case taskCreate = "task.create"
    case taskNext = "task.next"
    case taskShow = "task.show"
    case taskList = "task.list"
    case taskComments = "task.comments"
    case taskUpdate = "task.update"
    case taskComment = "task.comment"
    case taskSubitemAdd = "task.subitem.add"
    case taskSubitemDone = "task.subitem.done"
    case taskBlock = "task.block"
    case taskRelease = "task.release"
    case taskRequestReview = "task.request_review"
    case taskComplete = "task.complete"
    case taskDispatch = "task.dispatch"
    case taskUnblock = "task.unblock"
    case taskMove = "task.move"
    case taskWorktreeClean = "task.worktree.clean"
    case loopSet = "loop.set"
    case usageList = "usage.list"
    case usageRefresh = "usage.refresh"
    case fileOpen = "file.open"
    case fileRead = "file.read"
    case fileWrite = "file.write"
    case fileSave = "file.save"
    case fileWatch = "file.watch"
    case fileHistory = "file.history"
    case fileRevert = "file.revert"
    case fileUndo = "file.undo"
    case fileRedo = "file.redo"
    case fileSearch = "file.search"
    case fileFind = "file.find"
    case fileReplace = "file.replace"
    case fileSymbols = "file.symbols"
    case fileDefinition = "file.definition"
    case fileReferences = "file.references"
    case fileDiagnostics = "file.diagnostics"
    case fileDiff = "file.diff"
    case fileFormat = "file.format"
    case projectTreeList = "project.tree.list"
    case projectTreeWatch = "project.tree.watch"
    case folderList = "folder.list"
    case projectFolderCreate = "project.folder.create"
    case projectEntryCreate = "project.entry.create"
    case projectEntryRename = "project.entry.rename"
    case projectEntryDelete = "project.entry.delete"
    case editorTabsList = "editor.tabs.list"
    case editorTabsMove = "editor.tabs.move"
    case editorReviewAccept = "editor.review.accept"
    case editorReviewReject = "editor.review.reject"
    case editorReviewComment = "editor.review.comment"
    case projectTrustSet = "project.trust.set"
    case lspStatus = "lsp.status"
    case serversLocalList = "servers.local.list"
    case webOpen = "web.open"
    case webNavigate = "web.navigate"
    case webSnapshot = "web.snapshot"
    case webClick = "web.click"
    case webType = "web.type"
    case webPress = "web.press"
    case webHover = "web.hover"
    case webSelect = "web.select"
    case webScroll = "web.scroll"
    case webWait = "web.wait"
    case webEvaluate = "web.evaluate"
    case webScreenshot = "web.screenshot"
    case webRead = "web.read"
    case webConsole = "web.console"
    case webNetwork = "web.network"
    case webResize = "web.resize"
    case webClose = "web.close"
    case webCommand = "web.command"
    case webHostNavigated = "web.host.navigated"
    case webHostConsoleCounts = "web.host.console_counts"
    case writingSectionList = "writing.section.list"
    case writingDocumentCreate = "writing.document.create"
    case writingDocumentOpen = "writing.document.open"
    case writingStructure = "writing.structure"
    case writingFormat = "writing.format"
    case writingAssetRead = "writing.asset.read"
    case writingPreferencesSet = "writing.preferences.set"
    case writingVariantRequest = "writing.variant.request"
    case writingVariantAdd = "writing.variant.add"
    case writingVariantSelect = "writing.variant.select"
    case writingVariantRemove = "writing.variant.remove"
    case writingBeatList = "writing.beat.list"
    case writingBeatPut = "writing.beat.put"
    case writingBeatDelete = "writing.beat.delete"
    case paneExperimentHook = "pane.experiment.hook"
    case inkRecognize = "ink.recognize"
    case avatarList = "avatar.list"
    case avatarCreate = "avatar.create"
    case avatarRename = "avatar.rename"
    case avatarDelete = "avatar.delete"
    case avatarAssign = "avatar.assign"
    case avatarBuild = "avatar.build"
    case avatarProviders = "avatar.providers"
    case avatarProviderKeySet = "avatar.provider.key.set"
    case avatarProviderKeyClear = "avatar.provider.key.clear"
    case avatarPackageRead = "avatar.package.read"
    case avatarModelsStatus = "avatar.models.status"
    case avatarModelsInstall = "avatar.models.install"
    case moveCheck = "move.check"
    case moveTargetCheck = "move.target.check"
    case movePrepare = "move.prepare"
    case movePartGet = "move.part.get"
    case moveReceive = "move.receive"
    case movePartPut = "move.part.put"
    case moveMaterialize = "move.materialize"
    case moveCommit = "move.commit"
    case moveStart = "move.start"
    case moveCancel = "move.cancel"
    case movePush = "move.push"
    case moveWorktreeClean = "move.worktree.clean"
    case moveStatus = "move.status"
    case avatarFramesGenerate = "avatar.frames.generate"
}

public enum EventName: String, Codable, Sendable, CaseIterable {
    case authChallenge = "auth.challenge"
    case stateSnapshotPart = "state.snapshot_part"
    case workspaceCreated = "workspace.created"
    case workspaceRenamed = "workspace.renamed"
    case workspaceLayoutUpdated = "workspace.layout_updated"
    case workspaceClosed = "workspace.closed"
    case paneCreated = "pane.created"
    case paneRenamed = "pane.renamed"
    case paneClosed = "pane.closed"
    case paneStateChanged = "pane.state_changed"
    case streamReplayStart = "stream.replay_start"
    case streamReplayDone = "stream.replay_done"
    case streamResized = "stream.resized"
    case streamGap = "stream.gap"
    case devicePairRequested = "device.pair_requested"
    case devicePaired = "device.paired"
    case deviceRevoked = "device.revoked"
    case devicePairTailnetChanged = "device.pair_tailnet_changed"
    case pairResult = "pair.result"
    case engineUpdating = "engine.updating"
    case engineRestarted = "engine.restarted"
    case engineReachabilityChanged = "engine.reachability_changed"
    case ptydReconnected = "ptyd.reconnected"
    case ptydLost = "ptyd.lost"
    case paneUpdated = "pane.updated"
    case settingsChanged = "settings.changed"
    case powerChanged = "power.changed"
    case projectTrustChanged = "project.trust_changed"
    case paneSessionStarted = "pane.session_started"
    case paneSessionReset = "pane.session_reset"
    case paneTurnEnded = "pane.turn_ended"
    case paneQueued = "pane.queued"
    case panePermissionRequested = "pane.permission_requested"
    case panePermissionAnswered = "pane.permission_answered"
    case paneElicitationRequested = "pane.elicitation_requested"
    case paneElicitationAnswered = "pane.elicitation_answered"
    case paneConfigChanging = "pane.config_changing"
    case paneConfigChanged = "pane.config_changed"
    case paneHarnessSwitchStarted = "pane.harness_switch_started"
    case paneHarnessSwitchDone = "pane.harness_switch_done"
    case paneHarnessSwitchFailed = "pane.harness_switch_failed"
    case paneConfigFailed = "pane.config_failed"
    case paneSessionLost = "pane.session_lost"
    case paneNeedsLogin = "pane.needs_login"
    case paneAuthFinished = "pane.auth_finished"
    case paneUpdate = "pane.update"
    case paneMessage = "pane.message"
    case paneViewChanged = "pane.view.changed"
    case paneCommandsChanged = "pane.commands_changed"
    case skillsChanged = "skills.changed"
    case attentionChanged = "attention.changed"
    case paneQueuePaused = "pane.queue.paused"
    case paneQueueResumed = "pane.queue.resumed"
    case taskCreated = "task.created"
    case taskMoved = "task.moved"
    case taskClaimed = "task.claimed"
    case taskReleased = "task.released"
    case taskCommented = "task.commented"
    case taskSubitemChanged = "task.subitem_changed"
    case taskBlocked = "task.blocked"
    case taskUnblocked = "task.unblocked"
    case taskPhraseChanged = "task.phrase_changed"
    case taskUpdated = "task.updated"
    case taskAttention = "task.attention"
    case loopTick = "loop.tick"
    case loopStopped = "loop.stopped"
    case usageChanged = "usage.changed"
    case fileChangedOnDisk = "file.changed_on_disk"
    case fileSaved = "file.saved"
    case fileConflict = "file.conflict"
    case fileSaveFailed = "file.save_failed"
    case lspDiagnostics = "lsp.diagnostics"
    case editorAgentCursor = "editor.agent_cursor"
    case editorReviewRequested = "editor.review_requested"
    case projectTreeChanged = "project.tree_changed"
    case projectEntryRenamed = "project.entry_renamed"
    case editorTabsUpdated = "editor.tabs_updated"
    case serversLocalChanged = "servers.local.changed"
    case webNavigated = "web.navigated"
    case webConsoleCounts = "web.console_counts"
    case webAgentDriving = "web.agent_driving"
    case writingChanged = "writing.changed"
    case avatarChanged = "avatar.changed"
    case avatarBuildProgress = "avatar.build.progress"
    case avatarModelsChanged = "avatar.models.changed"
    case avatarModelsProgress = "avatar.models.progress"
    case moveUpdated = "move.updated"
    case moveProgress = "move.progress"
}

public struct EventDescriptor: Sendable {
    public let paramsType: String
    public let durable: Bool
    public init(paramsType: String, durable: Bool) {
        self.paramsType = paramsType
        self.durable = durable
    }
}

public let eventRegistry: [EventName: EventDescriptor] = [
    .authChallenge: EventDescriptor(paramsType: "AuthChallengeEvent", durable: false),
    .stateSnapshotPart: EventDescriptor(paramsType: "StateSnapshotPartEvent", durable: false),
    .workspaceCreated: EventDescriptor(paramsType: "WorkspaceCreatedEvent", durable: true),
    .workspaceRenamed: EventDescriptor(paramsType: "WorkspaceRenamedEvent", durable: true),
    .workspaceLayoutUpdated: EventDescriptor(paramsType: "WorkspaceLayoutUpdatedEvent", durable: true),
    .workspaceClosed: EventDescriptor(paramsType: "WorkspaceClosedEvent", durable: true),
    .paneCreated: EventDescriptor(paramsType: "PaneCreatedEvent", durable: true),
    .paneRenamed: EventDescriptor(paramsType: "PaneRenamedEvent", durable: true),
    .paneClosed: EventDescriptor(paramsType: "PaneClosedEvent", durable: true),
    .paneStateChanged: EventDescriptor(paramsType: "PaneStateChangedEvent", durable: true),
    .streamReplayStart: EventDescriptor(paramsType: "StreamReplayStartEvent", durable: false),
    .streamReplayDone: EventDescriptor(paramsType: "StreamReplayDoneEvent", durable: false),
    .streamResized: EventDescriptor(paramsType: "StreamResizedEvent", durable: false),
    .streamGap: EventDescriptor(paramsType: "StreamGapEvent", durable: false),
    .devicePairRequested: EventDescriptor(paramsType: "DevicePairRequestedEvent", durable: true),
    .devicePaired: EventDescriptor(paramsType: "DevicePairedEvent", durable: true),
    .deviceRevoked: EventDescriptor(paramsType: "DeviceRevokedEvent", durable: true),
    .devicePairTailnetChanged: EventDescriptor(paramsType: "DevicePairTailnetChangedEvent", durable: false),
    .pairResult: EventDescriptor(paramsType: "PairResultEvent", durable: false),
    .engineUpdating: EventDescriptor(paramsType: "EngineUpdatingEvent", durable: true),
    .engineRestarted: EventDescriptor(paramsType: "EngineRestartedEvent", durable: true),
    .engineReachabilityChanged: EventDescriptor(paramsType: "EngineReachability", durable: false),
    .ptydReconnected: EventDescriptor(paramsType: "PtydReconnectedEvent", durable: true),
    .ptydLost: EventDescriptor(paramsType: "PtydLostEvent", durable: true),
    .paneUpdated: EventDescriptor(paramsType: "PaneUpdatedEvent", durable: true),
    .settingsChanged: EventDescriptor(paramsType: "SettingsChangedEvent", durable: true),
    .powerChanged: EventDescriptor(paramsType: "PowerStatus", durable: false),
    .projectTrustChanged: EventDescriptor(paramsType: "ProjectTrustChangedEvent", durable: true),
    .paneSessionStarted: EventDescriptor(paramsType: "PaneSessionStartedEvent", durable: true),
    .paneSessionReset: EventDescriptor(paramsType: "PaneSessionResetEvent", durable: true),
    .paneTurnEnded: EventDescriptor(paramsType: "PaneTurnEndedEvent", durable: true),
    .paneQueued: EventDescriptor(paramsType: "PaneQueuedEvent", durable: true),
    .panePermissionRequested: EventDescriptor(paramsType: "PanePermissionRequestedEvent", durable: true),
    .panePermissionAnswered: EventDescriptor(paramsType: "PanePermissionAnsweredEvent", durable: true),
    .paneElicitationRequested: EventDescriptor(paramsType: "PaneElicitationRequestedEvent", durable: true),
    .paneElicitationAnswered: EventDescriptor(paramsType: "PaneElicitationAnsweredEvent", durable: true),
    .paneConfigChanging: EventDescriptor(paramsType: "PaneConfigChangingEvent", durable: true),
    .paneConfigChanged: EventDescriptor(paramsType: "PaneConfigChangedEvent", durable: true),
    .paneHarnessSwitchStarted: EventDescriptor(paramsType: "PaneHarnessSwitchStartedEvent", durable: true),
    .paneHarnessSwitchDone: EventDescriptor(paramsType: "PaneHarnessSwitchDoneEvent", durable: true),
    .paneHarnessSwitchFailed: EventDescriptor(paramsType: "PaneHarnessSwitchFailedEvent", durable: true),
    .paneConfigFailed: EventDescriptor(paramsType: "PaneConfigFailedEvent", durable: true),
    .paneSessionLost: EventDescriptor(paramsType: "PaneSessionLostEvent", durable: true),
    .paneNeedsLogin: EventDescriptor(paramsType: "PaneNeedsLoginEvent", durable: true),
    .paneAuthFinished: EventDescriptor(paramsType: "PaneAuthFinishedEvent", durable: true),
    .paneUpdate: EventDescriptor(paramsType: "PaneUpdateEvent", durable: true),
    .paneMessage: EventDescriptor(paramsType: "PaneMessageEvent", durable: false),
    .paneViewChanged: EventDescriptor(paramsType: "PaneViewChangedEvent", durable: false),
    .paneCommandsChanged: EventDescriptor(paramsType: "PaneCommandsChangedEvent", durable: true),
    .skillsChanged: EventDescriptor(paramsType: "SkillsChangedEvent", durable: false),
    .attentionChanged: EventDescriptor(paramsType: "AttentionChangedEvent", durable: true),
    .paneQueuePaused: EventDescriptor(paramsType: "PaneQueueStateEvent", durable: true),
    .paneQueueResumed: EventDescriptor(paramsType: "PaneQueueStateEvent", durable: true),
    .taskCreated: EventDescriptor(paramsType: "TaskCreatedEvent", durable: true),
    .taskMoved: EventDescriptor(paramsType: "TaskMovedEvent", durable: true),
    .taskClaimed: EventDescriptor(paramsType: "TaskClaimedEvent", durable: true),
    .taskReleased: EventDescriptor(paramsType: "TaskReleasedEvent", durable: true),
    .taskCommented: EventDescriptor(paramsType: "TaskCommentedEvent", durable: true),
    .taskSubitemChanged: EventDescriptor(paramsType: "TaskSubitemChangedEvent", durable: true),
    .taskBlocked: EventDescriptor(paramsType: "TaskBlockedEvent", durable: true),
    .taskUnblocked: EventDescriptor(paramsType: "TaskUnblockedEvent", durable: true),
    .taskPhraseChanged: EventDescriptor(paramsType: "TaskPhraseChangedEvent", durable: true),
    .taskUpdated: EventDescriptor(paramsType: "TaskUpdatedEvent", durable: true),
    .taskAttention: EventDescriptor(paramsType: "TaskAttentionEvent", durable: true),
    .loopTick: EventDescriptor(paramsType: "LoopTickEvent", durable: true),
    .loopStopped: EventDescriptor(paramsType: "LoopStoppedEvent", durable: true),
    .usageChanged: EventDescriptor(paramsType: "UsageChangedEvent", durable: true),
    .fileChangedOnDisk: EventDescriptor(paramsType: "FileChangedOnDiskEvent", durable: true),
    .fileSaved: EventDescriptor(paramsType: "FileSavedEvent", durable: true),
    .fileConflict: EventDescriptor(paramsType: "FileConflictEvent", durable: true),
    .fileSaveFailed: EventDescriptor(paramsType: "FileSaveFailedEvent", durable: false),
    .lspDiagnostics: EventDescriptor(paramsType: "LspDiagnosticsEvent", durable: true),
    .editorAgentCursor: EventDescriptor(paramsType: "EditorAgentCursorEvent", durable: true),
    .editorReviewRequested: EventDescriptor(paramsType: "EditorReviewRequestedEvent", durable: true),
    .projectTreeChanged: EventDescriptor(paramsType: "ProjectTreeChangedEvent", durable: false),
    .projectEntryRenamed: EventDescriptor(paramsType: "ProjectEntryRenamedEvent", durable: true),
    .editorTabsUpdated: EventDescriptor(paramsType: "EditorTabsUpdatedEvent", durable: true),
    .serversLocalChanged: EventDescriptor(paramsType: "ServersLocalChangedEvent", durable: false),
    .webNavigated: EventDescriptor(paramsType: "WebNavigatedEvent", durable: true),
    .webConsoleCounts: EventDescriptor(paramsType: "WebConsoleCountsEvent", durable: false),
    .webAgentDriving: EventDescriptor(paramsType: "WebAgentDrivingEvent", durable: false),
    .writingChanged: EventDescriptor(paramsType: "WritingChangedEvent", durable: true),
    .avatarChanged: EventDescriptor(paramsType: "AvatarChangedEvent", durable: true),
    .avatarBuildProgress: EventDescriptor(paramsType: "AvatarBuildProgressEvent", durable: false),
    .avatarModelsChanged: EventDescriptor(paramsType: "AvatarModelsStatus", durable: false),
    .avatarModelsProgress: EventDescriptor(paramsType: "AvatarModelsProgressEvent", durable: false),
    .moveUpdated: EventDescriptor(paramsType: "MoveUpdatedEvent", durable: true),
    .moveProgress: EventDescriptor(paramsType: "MoveProgressEvent", durable: false),
]
