import Foundation
import SoyehtProtocol
import Testing

@testable import SoyehtClient

/// A file of `contracts/vectors`: the cases the Mac client and the desktop client both pass.
enum ContractVector {
  static func load(_ name: String, file: String = #filePath) throws -> JsonValue {
    let root = URL(fileURLWithPath: file)
      .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
      .deletingLastPathComponent().deletingLastPathComponent()
    let data = try Data(contentsOf: root.appendingPathComponent("contracts/vectors/\(name).json"))
    return try JSONDecoder().decode(JsonValue.self, from: data)
  }

  /// Fails when a case has a key the test does not read.
  static func expectKeys(_ value: JsonValue, _ keys: Set<String>, _ what: String) throws {
    guard case .object(let fields) = value else {
      throw ContractVectorError(description: "\(what) is not an object")
    }
    let unknown = Set(fields.keys).subtracting(keys)
    guard unknown.isEmpty else {
      throw ContractVectorError(description: "\(what) has keys nothing reads: \(unknown.sorted())")
    }
  }

  /// The state of a machine the vectors call `name`.
  static func machineState(_ name: String) throws -> MachineStatus.State {
    let states: [String: MachineStatus.State] = [
      "connecting": .connecting, "connected": .connected, "notReachable": .notReachable,
      "needsPerson": .needsPerson, "changed": .changed, "sameEngine": .sameEngine,
      "revoked": .revoked,
    ]
    return try #require(states[name], "the vectors name a state this test does not know")
  }

  /// The strings of an array.
  static func strings(_ value: JsonValue, _ what: String) throws -> [String] {
    try need(value.array, what).map { try need($0.string, what) }
  }

  /// The cases under `key`. A missing or empty section fails the test, so a misspelled key
  /// cannot make a vector pass without checking anything.
  static func cases(
    _ vector: JsonValue, _ key: String, sourceLocation: SourceLocation = #_sourceLocation
  ) -> [JsonValue] {
    guard let cases = vector[key].array, !cases.isEmpty else {
      Issue.record("The vector has no cases under \"\(key)\"", sourceLocation: sourceLocation)
      return []
    }
    return cases
  }
}

extension JsonValue {
  var bool: Bool? { if case .bool(let value) = self { value } else { nil } }
  var double: Double? {
    switch self {
    case .integer(let value): Double(value)
    case .number(let value): value
    default: nil
    }
  }
}

/// A case of a vector that lacks a key it needs, or has one of the wrong type: the test fails
/// instead of passing on a default.
struct ContractVectorError: Error, CustomStringConvertible {
  let description: String
}

func need<Value>(_ value: Value?, _ what: @autoclosure () -> String) throws -> Value {
  guard let value else { throw ContractVectorError(description: "missing or mistyped: \(what())") }
  return value
}
