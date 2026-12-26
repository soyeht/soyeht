import Foundation
import SoyehtProtocol

@testable import SoyehtClient

/// What each scripted engine does with each method: the states of section 8.2.
extension MoveEngine {
  private func refused(_ kind: ErrorKind, _ reason: String? = nil) -> MoveMachineFailure {
    remote(kind, reason, end)
  }

  func dispatch(_ method: RequestMethod, _ params: JsonValue) throws -> JsonValue {
    switch (method, end) {
    case (.moveCheck, .source), (.moveTargetCheck, .target): return check()
    case (.movePush, .source): return try push()
    case (.movePrepare, .source): return prepare()
    case (.moveReceive, .target): return receive(params)
    case (.moveMaterialize, .target): return materialize()
    case (.moveCommit, .source): return commit()
    case (.moveStart, .target): return try start(params["commitSeq"].string ?? "")
    case (.moveCancel, _):
      return try cancel(
        targetCancelled: params["targetCancelled"].bool == true, force: params["force"].bool == true
      )
    case (.moveStatus, _): return try status()
    default: throw refused(.invalid_params)
    }
  }

  /// What a source that can move answers.
  private func readySource() -> JsonValue {
    json(
      """
      {"movable": true, "refusals": [], "warnings": [],
       "summary": {"branch": "feat/x", "head": "abc", "repoKey": "host/a/b",
                   "origin": "https://host/a/b", "changedFiles": 1, "newFiles": 0,
                   "estimatedBytes": "64", "harness": "claude",
                   "leftBehind": {"ignored": 0, "large": {"names": [], "count": 0},
                                  "secret": {"names": [], "count": 0}},
                   "turnRunning": false, "nativeLikely": true}}
      """)
  }

  private func check() -> JsonValue {
    let reason = config["refuse"].string
    switch (reason, end) {
    // A turn that runs is refused with the facts the sheet shows (it offers to stop it).
    case ("turn_running", .source):
      var answer = readySource().with("movable", .bool(false)).with(
        "refusals", json("[{\"reason\": \"turn_running\"}]"))
      answer = answer.with("summary", answer["summary"].with("turnRunning", .bool(true)))
      return answer
    case (.some(let reason), .source):
      return json(
        "{\"movable\": false, \"refusals\": [{\"reason\": \"\(reason)\"}], \"warnings\": []}")
    case (.some(let reason), .target):
      let cloneable = config["cloneable"].bool.map { ", \"cloneable\": \($0)" } ?? ""
      return json(
        """
        {"ready": false, "refusals": [{"reason": "\(reason)"}], "workspaces": [],
         "otherOrigins": []\(cloneable)}
        """)
    case (nil, .source): return readySource()
    case (nil, .target):
      // The project the sheet moves to, for a case that goes through it.
      let project = """
        {"workspaceId": "workspace-target", "name": "target", "folder": "/work/target",
         "trust": "trusted", "harness": "ready"}
        """
      return json(
        """
        {"ready": true, "refusals": [], "workspaces": [\(config["withProject"].bool == true ? project : "")],
         "otherOrigins": []}
        """)
    }
  }

  /// "Push the branch": the source pushes, or the case says why it cannot.
  private func push() throws -> JsonValue {
    if let reason = config["pushRefuse"].string { throw refused(.move_refused, reason) }
    return json("{\"branch\": \"feat/x\", \"head\": \"abc\"}")
  }

  private func prepare() -> JsonValue {
    state.withLock { held in
      if held.state == nil {
        if let reason = config["releaseAtPrepare"].string {
          held.reason = reason
          push(&held, .released, json("{\"reason\": \"\(reason)\"}"))
        } else {
          held.manifest = scenarioManifest(world.scenario)
          push(&held, .preparing, json("{}"))
          if config["stayPreparing"].bool == true {
            return json("{\"moveId\": \"\(world.moveId)\", \"state\": \"preparing\"}")
          }
          let manifest = (try? JsonValue.encoded(held.manifest)) ?? .null
          push(&held, .prepared, json("{}").with("manifest", manifest))
        }
      }
      return json("{\"moveId\": \"\(world.moveId)\", \"state\": \"preparing\"}")
    }
  }

  private func receive(_ params: JsonValue) -> JsonValue {
    state.withLock { held in
      if held.state == nil {
        held.manifest = try? params["manifest"].decoded(MoveManifest.self)
        push(&held, .receiving, json("{}"))
      }
      let missing = lacking(&held)
      return json("{\"state\": \"\(held.state?.rawValue ?? "")\"}").with("missing", missing)
    }
  }

  private func materialize() -> JsonValue {
    state.withLock { held in
      if held.state == .received {
        push(&held, .materializing, json("{}"))
        if config["stayMaterializing"].bool == true {
          return json("{\"state\": \"materializing\"}")
        }
        if let reason = config["cancelOnMaterialize"].string {
          held.reason = reason
          push(&held, .cancelled, json("{\"reason\": \"\(reason)\"}"))
        } else {
          let arrival = world.scenario["arrival"]
          let extra = json("{\"workspaceId\": \"ws-arrival\", \"warnings\": []}")
            .with("paneId", arrival["paneId"]).with("branch", arrival["branch"])
          push(&held, .arrived, extra)
        }
      }
      return json("{\"state\": \"materializing\"}")
    }
  }

  private func commit() -> JsonValue {
    state.withLock { held in
      if held.state == .prepared {
        push(&held, .committing, json("{}"))
        if config["changedAtCommit"].bool == true {
          held.reason = "changed_since_prepare"
          push(&held, .prepared, json("{\"reason\": \"changed_since_prepare\"}"))
        } else if config["commitFails"].bool == true {
          held.reason = "commit_failed"
          push(&held, .prepared, json("{\"reason\": \"commit_failed\"}"))
        } else {
          let seq = world.scenario["commitSeq"].string ?? ""
          held.commitSeq = seq
          held.committedAt = world.clock.withLock { $0 }
          push(&held, .committed, json("{}").with("commitSeq", .string(seq)))
        }
      }
      return json("{\"state\": \"committing\"}")
    }
  }

  private func start(_ commitSeq: String) throws -> JsonValue {
    if world.sourceState.withLock({ $0 }) != .committed {
      world.startedEarly.withLock { $0 = true }
    }
    return try state.withLock { held in
      if commitSeq != world.scenario["commitSeq"].string { throw refused(.invalid_params) }
      if held.state == .arrived {
        push(&held, .starting, json("{}"))
        run(&held)
      }
      return json("{\"state\": \"starting\"}")
    }
  }

  /// The session runs here.
  private func run(_ held: inout State) {
    let continuation = config["continuation"].string ?? "native"
    var extra = json("{}").with("continuation", .string(continuation))
    if let reason = config["reason"].string { extra = extra.with("reason", .string(reason)) }
    push(&held, .started, extra)
  }

  private func cancel(targetCancelled: Bool, force: Bool) throws -> JsonValue {
    try state.withLock { held in
      switch (end, held.state) {
      case (_, nil): throw refused(.not_found)
      case (.target, .started): break
      case (.target, _): push(&held, .cancelled, json("{}"))
      case (.source, .committed):
        if force {
          try forceRelease(&held)
        } else if targetCancelled {
          push(&held, .released, json("{}"))
        } else {
          throw refused(.move_refused, "already_moved")
        }
      case (.source, _): push(&held, .released, json("{}"))
      }
      return json("{\"state\": \"\(held.state?.rawValue ?? "")\"}")
    }
  }

  /// The source's own judgement of a forced release: its lease, on its own clock.
  private func forceRelease(_ held: inout State) throws {
    let lease = UInt64(world.scenario["leaseMs"].int ?? 0)
    let now = world.clock.withLock { $0 }
    if now &- held.committedAt < lease { throw refused(.move_refused, "lease_running") }
    held.reason = "forced"
    push(&held, .released, json("{\"reason\": \"forced\"}"))
  }

  private func status() throws -> JsonValue {
    try state.withLock { held in
      // Another client released the source between the commit and the carrier's look.
      if config["releasedBeforeGuard"].bool == true, held.state == .committed, !held.flipped {
        held.flipped = true
        push(&held, .released, json("{}"))
      }
      // A target that regresses from `starting` back to `arrived` on the second status read.
      if config["regressOnStatus"].bool == true, held.state == .starting {
        if !held.flipped {
          held.flipped = true
        } else {
          held.state = .arrived
        }
      }
      // An in-flight step finishes on the second status read, after `open` saw it in flight.
      if config["finishOnStatus"].bool == true {
        if !held.flipped {
          held.flipped = true
        } else {
          switch held.state {
          case .preparing:
            // ignored: manifest encoding only fails if the fixture itself is malformed
            let manifest = (try? JsonValue.encoded(held.manifest)) ?? .null
            push(&held, .prepared, json("{}").with("manifest", manifest))
          case .materializing:
            let arrival = world.scenario["arrival"]
            let extra = json("{\"workspaceId\": \"ws-arrival\", \"warnings\": []}")
              .with("paneId", arrival["paneId"]).with("branch", arrival["branch"])
            push(&held, .arrived, extra)
          case .starting: run(&held)
          default: break
          }
        }
      }
      if held.state == nil { throw refused(.not_found) }
      return json("{}").with("moves", .array([info(held)]))
    }
  }
}
