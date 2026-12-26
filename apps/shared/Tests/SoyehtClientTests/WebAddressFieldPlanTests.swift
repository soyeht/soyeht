import Testing

@testable import SoyehtClient

@Test func theServerLabelGivesWayBeforeTheAddressIsCut() {
  func shows(field: Double) -> Bool {
    WebAddressFieldPlan.showsServerLabel(
      fieldWidth: field, addressWidth: 180, labelWidth: 70, spacing: 6)
  }
  #expect(shows(field: 400))
  #expect(shows(field: 256))
  #expect(!shows(field: 255))
  // Narrower than the address alone: the field truncates it, with nothing beside it.
  #expect(!shows(field: 120))
}
