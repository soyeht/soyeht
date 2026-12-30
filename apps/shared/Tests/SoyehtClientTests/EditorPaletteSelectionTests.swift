import SoyehtClient
import Testing

@Suite("EditorPaletteSelection")
struct EditorPaletteSelectionTests {
  @Test func firstRowMatchesSubmitPrimaryPriority() {
    #expect(EditorPaletteSelection(commands: 0, symbols: 0, matches: 0).row == nil)
    #expect(EditorPaletteSelection(commands: 3, symbols: 0, matches: 0).row == .command(0))
    #expect(EditorPaletteSelection(commands: 2, symbols: 1, matches: 3).row == .symbol(0))
    #expect(EditorPaletteSelection(commands: 2, symbols: 0, matches: 3).row == .match(0))
    #expect(EditorPaletteSelection(commands: 0, symbols: 2, matches: 3).row == .symbol(0))
    #expect(EditorPaletteSelection(commands: 0, symbols: 0, matches: 3).row == .match(0))
  }

  @Test func stepsMoveInDrawnOrderAndClampAtEnds() {
    var selection = EditorPaletteSelection(commands: 2, symbols: 1, matches: 2)
    #expect(selection.index == 2)
    #expect(selection.row == .symbol(0))

    selection.move(by: -1)
    #expect(selection.row == .command(1))
    selection.move(by: -1)
    #expect(selection.row == .command(0))
    selection.move(by: -1)
    #expect(selection.row == .command(0))

    selection.move(by: 1)
    #expect(selection.row == .command(1))
    selection.move(by: 1)
    #expect(selection.row == .symbol(0))
    selection.move(by: 1)
    #expect(selection.row == .match(0))
    selection.move(by: 1)
    #expect(selection.row == .match(1))
    selection.move(by: 1)
    #expect(selection.row == .match(1))
  }

  @Test func newResultsResetHighlightToFirstRow() {
    var selection = EditorPaletteSelection(commands: 0, symbols: 0, matches: 4)
    selection.move(by: 1)
    selection.move(by: 1)
    #expect(selection.row == .match(2))

    selection.reset(commands: 0, symbols: 0, matches: 4)
    #expect(selection.row == .match(0))

    selection.reset(commands: 2, symbols: 1, matches: 2)
    #expect(selection.index == 2)
    #expect(selection.row == .symbol(0))

    selection.reset(commands: 0, symbols: 0, matches: 0)
    #expect(selection.index == nil)
    #expect(selection.row == nil)
    selection.move(by: 1)
    #expect(selection.row == nil)
  }
}
