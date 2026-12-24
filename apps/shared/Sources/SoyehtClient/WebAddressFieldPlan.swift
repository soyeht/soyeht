/// What the web pane's address field keeps as its width runs out. The address is what the person
/// reads and edits, so it is never cut to make room: the server's label shows only while the
/// whole address fits beside it, and an address too long for the field alone ends in an ellipsis.
public enum WebAddressFieldPlan {
  public static func showsServerLabel(
    fieldWidth: Double, addressWidth: Double, labelWidth: Double, spacing: Double
  ) -> Bool {
    addressWidth + spacing + labelWidth <= fieldWidth
  }
}
