import Foundation
import SoyehtProtocol
import Testing

@testable import SoyehtClient

/// The ssh route's rules, run against `contracts/vectors/ssh-route.json`, which the desktop client
/// passes too (contract 22, section 4).
private func route() throws -> JsonValue { try ContractVector.load("ssh-route") }

@Test func theTargetsOfTheVectorAreParsedAndGetTheArgumentsAndTheCommandOfTheVector() throws {
  let vector = try route()
  let options = try ContractVector.strings(vector["options"], "options")
  for entry in ContractVector.cases(vector, "targets") {
    let text = try need(entry["text"].string, "text")
    let target = try #require(SSHTarget(parsing: text), "\(text)")
    #expect(target.user == entry["user"].string, "\(text)")
    #expect(target.host == entry["host"].string, "\(text)")
    #expect(target.port == entry["port"].int, "\(text)")
    #expect(try target.arguments == ContractVector.strings(entry["arguments"], text), "\(text)")
    #expect(target.arguments.starts(with: options), "\(text)")
    #expect(target.command == entry["shown"].string, "\(text)")
    #expect(SSHTarget(parsing: target.text) == target, "\(text)")
  }
  #expect(vector["command"].string == ClientPolicy.remoteBridgeCommand)
}

@Test func aTextThatIsNoTargetNeverGetsArguments() throws {
  for entry in ContractVector.cases(try route(), "refused") {
    let text = try need(entry["text"].string, "text")
    #expect(SSHTarget(parsing: text) == nil, "\(entry["why"].string ?? "")")
  }
}

@Test func theGreetingIsFoundWhereverTheBytesHappenToBeCut() throws {
  for entry in ContractVector.cases(try route(), "greetings") {
    var bytes = Data((entry["reads"].string ?? "").utf8)
    if let unit = entry["repeats"].string, let times = entry["times"].int {
      bytes =
        Data(String(repeating: unit, count: times).utf8) + Data((entry["then"].string ?? "").utf8)
    }
    let wanted: BridgeGreetingReader.Reading =
      switch entry["is"].string {
      case "bridge": .bridge(frames: Data((entry["frames"].string ?? "").utf8))
      case "version": .version
      case "not_soyeht": .notSoyeht
      default: .waiting
      }
    var whole = BridgeGreetingReader()
    #expect(whole.read(bytes) == wanted, "\(entry["why"].string ?? entry["reads"].string ?? "")")
    // Cut at every byte, the verdict is the same; the bytes after the greeting are the frames.
    if bytes.count < 200 {
      var cut = BridgeGreetingReader()
      var verdict = BridgeGreetingReader.Reading.waiting
      var after = Data()
      for (index, byte) in bytes.enumerated() where verdict == .waiting {
        verdict = cut.read(Data([byte]))
        after = Data(bytes.dropFirst(index + 1))
      }
      if case .bridge = wanted {
        #expect(verdict == .bridge(frames: Data()) && after == Data(wanted.framesAfter), "\(bytes)")
      } else {
        #expect(verdict == wanted, "\(bytes)")
      }
    }
  }
}

extension BridgeGreetingReader.Reading {
  fileprivate var framesAfter: Data {
    if case .bridge(let frames) = self { frames } else { Data() }
  }
}

@Test func aSplitGreetingAtThePreambleLimitIsStillFound() {
  let banner =
    Data(String(repeating: "a", count: ClientPolicy.capsBridgePreambleBytes - 1).utf8)
    + Data([0x0a])
  let cases: [(String, String, BridgeGreetingReader.Reading)] = [
    (ClientPolicy.remoteBridgeGreeting, "\nAB", .bridge(frames: Data("AB".utf8))),
    ("soyeht-connect 2", "\n", .version),
  ]
  for (partial, rest, wanted) in cases {
    var reader = BridgeGreetingReader()
    #expect(reader.read(banner) == .waiting)
    #expect(reader.read(Data(partial.utf8)) == .waiting)
    #expect(reader.read(Data(rest.utf8)) == wanted)
  }
  var overlong = BridgeGreetingReader()
  #expect(overlong.read(banner) == .waiting)
  #expect(overlong.read(Data(String(repeating: "x", count: 65).utf8)) == .notSoyeht)
}

@Test func anEndOfTheRouteHasTheReasonOfTheVector() throws {
  let vector = try route()
  let rules = ContractVector.cases(vector, "stderrRules")
  #expect(rules.count == RouteOutcome.standardErrorRules.count)
  for (rule, mine) in zip(rules, RouteOutcome.standardErrorRules) {
    #expect(try ContractVector.strings(rule["holds"], "holds") == mine.holds)
    #expect(rule["reason"].string == mine.reason.vectorName)
  }
  for entry in ContractVector.cases(vector, "outcomes") {
    let outcome = RouteOutcome(
      afterGreeting: entry["afterGreeting"].bool ?? false, spawned: entry["spawned"].bool ?? false,
      status: entry["status"].int.map(Int32.init), standardError: entry["stderr"].string ?? "")
    #expect(outcome.reason.vectorName == entry["reason"].string, "\(entry)")
  }
  // The reasons of this route and those the paired route adds (`paired-route.json`).
  let paired = try ContractVector.load("paired-route")
  #expect(
    Set(RouteEndReason.allCases.map(\.vectorName))
      == Set(try ContractVector.strings(vector["reasons"], "reasons"))
      .union(try ContractVector.strings(paired["states"], "states")))
  #expect(
    RouteEndReason.allCases.filter(\.retriedByTimer).map(\.vectorName).sorted()
      == Set(try ContractVector.strings(vector["retried"], "retried"))
      .union(try ContractVector.strings(paired["retried"], "retried")).sorted())
}

@Test func aFailedBridgeSaysItsKindAndEachWaitingReasonHasItsCommand() throws {
  let said = RouteOutcome(
    afterGreeting: false, spawned: true, status: 1,
    standardError: "motd\n{\"event\":\"cli.connect_failed\",\"kind\":\"data_directory\"}\n")
  #expect(said.bridgeKind == "data_directory")
  #expect(
    RouteOutcome(afterGreeting: false, spawned: true, status: 1, standardError: "").bridgeKind
      == nil)
  let target = try #require(SSHTarget(parsing: "ana@gpu-box:2222"))
  #expect(RouteEndReason.hostKey.command(for: target) == "ssh -p 2222 ana@gpu-box")
  #expect(RouteEndReason.needsLogin.command(for: target) == "ssh -p 2222 ana@gpu-box")
  #expect(RouteEndReason.notRegistered.command(for: target) == "soyeht service install")
  #expect(RouteEndReason.refused.command(for: target) == nil)
  #expect(Set(RouteEndReason.allCases.map(\.text)).count == RouteEndReason.allCases.count - 1)
}

@Test func theLingerCommandNamesOnlyAUserOfTheGrammar() throws {
  for entry in ContractVector.cases(try route(), "lingerCommands") {
    #expect(ClientPolicy.lingerCommand(for: entry["user"].string) == entry["command"].string)
  }
}

@Test func aWakeDialsAWaitingRouteAtOnceAndStartsItsWaitsOver() throws {
  let wake = try ContractVector.load("reconnect")["wake"]
  let ms = { (value: JsonValue) in (value.array ?? []).compactMap(\.int).map(Duration.milliseconds)
  }
  var backoff = ReconnectBackoff()
  let waiting = wake["waiting"]
  #expect(
    (0..<ms(waiting["waitsBeforeMs"]).count).map { _ in backoff.next() }
      == ms(waiting["waitsBeforeMs"]))
  #expect(backoff.wake() == .milliseconds(waiting["dialAfterMs"].int ?? -1))
  #expect((0..<3).map { _ in backoff.next() } == ms(waiting["waitsAfterMs"]))
  let live = wake["live"]
  #expect(ReconnectBackoff.liveProbe.method.rawValue == live["probe"].string)
  #expect(ReconnectBackoff.liveProbe.deadline == .milliseconds(live["probeDeadlineMs"].int ?? -1))
  #expect(live["answered"]["endsTheRoute"].bool == false)
  #expect(live["unanswered"]["endsTheRoute"].bool == true)
  #expect(ms(live["unanswered"]["waitsAfterMs"]) == ms(waiting["waitsAfterMs"]))
}

extension RouteEndReason {
  /// The name the vector gives the reason.
  var vectorName: String {
    switch self {
    case .needsLogin: "needs_login"
    case .hostKey: "host_key"
    case .sshUnusable: "ssh_unusable"
    case .notInstalled: "not_installed"
    case .notRegistered: "not_registered"
    case .notStarted: "not_started"
    case .notSoyeht: "not_soyeht"
    case .noTailnet: "no_tailnet"
    case .notPairedEngine: "not_paired_engine"
    case .connectionLimit: "connection_limit"
    default: "\(self)"
    }
  }
}
