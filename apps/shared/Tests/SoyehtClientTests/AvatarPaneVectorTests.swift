import Foundation
import SoyehtProtocol
import Testing

@testable import SoyehtClient
@testable import SoyehtVoice

/// `contracts/vectors/avatar-pane.json`: the rules of an avatar pane, which the Windows and Linux
/// app passes too.
private func message(_ entry: JsonValue) throws -> TranscriptMessage {
  TranscriptMessage(
    localId: try need(entry["id"].string, "id"), generation: 1,
    seq: try need(entry["seq"].string, "seq"),
    role: try need(TranscriptRole(rawValue: entry["role"].string ?? ""), "role"),
    kind: try need(TranscriptKind(rawValue: entry["kind"].string ?? ""), "kind"),
    text: try need(entry["text"].string, "text"),
    complete: try need(entry["complete"].bool, "complete"),
    subagentId: entry["subagent"].bool == true ? "sub" : nil)
}

private func messages(_ entries: JsonValue) throws -> [TranscriptMessage] {
  try (entries.array ?? []).map(message)
}

/// The replies the pane holds, named by their ids alone.
private func held(_ ids: JsonValue) -> [TranscriptMessage] {
  (ids.array ?? []).compactMap(\.string).map { transcriptMessage($0, "x") }
}

@Test func theFaceFollowsThePhaseThePersonAndTheAgentOfTheSharedVector() throws {
  let vector = try ContractVector.load("avatar-pane")
  for entry in ContractVector.cases(vector, "face") {
    let phase = try need(VoiceTurnPhase(rawValue: entry["phase"].string ?? ""), "phase")
    let face = AvatarPaneRule.state(
      voice: phase.state, phase: phase, hearsPerson: try need(entry["hearsPerson"].bool, "hears"),
      agentWorking: try need(entry["agentWorking"].bool, "working"))
    #expect(face.rawValue == entry["face"].string, "\(entry["name"].string ?? "")")
  }
}

@Test func theAgentIsToldWhatWasHeardAsInTheSharedVector() throws {
  let vector = try ContractVector.load("avatar-pane")
  for entry in ContractVector.cases(vector, "prompt") {
    let turn = VoiceTurn(
      text: try need(entry["text"].string, "text"), heardOfInterruptedReply: entry["heard"].string)
    #expect(AvatarPaneRule.prompt(for: turn) == entry["prompt"].string)
  }
}

@Test func theRepliesOfATranscriptAreReportedAsInTheSharedVector() throws {
  let vector = try ContractVector.load("avatar-pane")
  for entry in ContractVector.cases(vector, "replies") {
    var diff = AvatarReplyDiff(history: try messages(entry["history"]))
    for step in entry["steps"].array ?? [] {
      let got = diff.updates(from: try messages(step["messages"]))
      let expected = try (step["updates"].array ?? []).map {
        AvatarReplyUpdate(
          id: try need($0["id"].string, "id"), markdown: try need($0["markdown"].string, "text"),
          final: try need($0["final"].bool, "final"))
      }
      #expect(got == expected, "\(entry["name"].string ?? "")")
    }
  }
}

@Test func aCancelledTurnIsDroppedWholeAsInTheSharedVector() throws {
  let vector = try ContractVector.load("avatar-pane")
  for entry in ContractVector.cases(vector, "gate") {
    var gate = AvatarSpeechGate()
    gate.begin(over: try messages(entry["history"]))
    for step in entry["steps"].array ?? [] {
      let active = step["activePrompt"].string
      switch step["op"].string {
      case "cancel":
        gate.cancel(over: held(step["ids"]), activePrompt: active)
      case "admits":
        let update = AvatarReplyUpdate(
          id: try need(step["id"].string, "id"), markdown: "x", final: false)
        #expect(
          gate.admits(update, activePrompt: active) == step["admitted"].bool,
          "\(entry["name"].string ?? "") \(step["id"].string ?? "")")
      default: Issue.record("an operation the vector does not have")
      }
    }
  }
}

@Test func aPaneReadAgainKeepsTheReplyThatWasSpokenAndTheCancellationAsInTheSharedVector() throws {
  let vector = try ContractVector.load("avatar-pane")
  for entry in ContractVector.cases(vector, "reread") {
    let history = try messages(entry["history"])
    var diff = AvatarReplyDiff(history: history)
    var gate = AvatarSpeechGate()
    gate.begin(over: history)
    for step in entry["steps"].array ?? [] {
      let active = step["activePrompt"].string
      switch step["op"].string {
      case "look":
        let got = try diff.updates(from: messages(step["messages"])).map {
          "\($0.id) \($0.final) \(gate.admits($0, activePrompt: active))"
        }
        let expected = try (step["updates"].array ?? []).map {
          "\(try need($0["id"].string, "id")) \(try need($0["final"].bool, "final")) "
            + "\(try need($0["spoken"].bool, "spoken"))"
        }
        #expect(got == expected, "\(entry["name"].string ?? "")")
      case "reread":
        gate.skipUnknown(in: try messages(step["messages"]), to: diff)
      case "begin":
        gate.begin(over: try messages(step["messages"]))
      case "cancel":
        gate.cancel(over: held(step["ids"]), activePrompt: active)
      default: Issue.record("an operation the vector does not have")
      }
    }
  }
}

@Test func theModeFollowsTheVoiceTheSpeakerAndTheStageAsInTheSharedVector() throws {
  let vector = try ContractVector.load("avatar-pane")
  for entry in ContractVector.cases(vector, "mode") {
    let mode = AvatarPaneRule.mode(
      voiceOn: try need(entry["voiceOn"].bool, "voiceOn"),
      speakReplies: try need(entry["speakReplies"].bool, "speakReplies"),
      stageShown: try need(entry["stageShown"].bool, "stageShown"))
    #expect(mode.rawValue == entry["mode"].string, "\(entry["name"].string ?? "")")
  }
}

@Test func theCaptionNamesTheStateAndGivesWayToANoticeAsInTheSharedVector() throws {
  let vector = try ContractVector.load("avatar-pane")
  for entry in ContractVector.cases(vector, "caption") {
    let state = try need(AvatarState(rawValue: entry["face"].string ?? ""), "face")
    let line = AvatarPaneCaption.line(state: state, notice: entry["notice"].string)
    #expect(line?.text == entry["text"].string, "\(entry["name"].string ?? "")")
    if line != nil { #expect(line?.isNotice == entry["isNotice"].bool) }
  }
}
