import Foundation
import SoyehtProtocol
import Testing

@testable import SoyehtClient

private let cell = PaneLayoutFontMetric(characterWidth: 8, lineHeight: 17, pointSize: 13)

private func room(width: Double = 1_200, height: Double = 800, terminalsOnly: Bool = false)
  -> NewTerminalRoom
{
  NewTerminalRoom(
    stage: PaneLayoutSize(width: width, height: height), sizing: PaneLayoutFixture.sizing,
    halo: PaneLayoutFixture.halo, cell: cell, scrollerWidth: 16, terminalsOnly: terminalsOnly)
}

private func terminal(_ id: String) -> PaneLayoutTree {
  .leaf(PaneLayoutLeaf(paneId: id, kind: .terminal))
}

private func row(_ children: PaneLayoutTree...) -> PaneLayoutTree {
  .split(PaneLayoutSplit(axis: .horizontal, children: children.map { PaneLayoutBranch(tree: $0) }))
}

@Test func aTerminalAloneOnTheStageHasTheWholeOfItLessItsChrome() throws {
  let grid = try #require(try room().grid(of: "a", in: terminal("a")))
  let around = 2 * (PaneLayoutFixture.halo + PaneLayoutContentMetrics.paneCardInset)
  let header =
    PaneLayoutContentMetrics.genericPaneHeaderHeight + PaneLayoutContentMetrics.paneStackSpacing
  #expect(grid.cols == Int((1_200 - around - 16) / 8))
  #expect(grid.rows == Int((800 - around - header) / 17))
}

@Test func aTerminalInHalfTheStageHasHalfTheColumns() throws {
  let tree = row(terminal("a"), terminal("new"))
  let whole = try #require(try room().grid(of: "a", in: terminal("a")))
  let half = try #require(try room().grid(of: "new", in: tree))
  #expect(half.rows == whole.rows)
  #expect(half.cols < whole.cols / 2)
  #expect(half.cols > whole.cols / 2 - 8)
}

@Test func theTerminalPlaceGivesATerminalTheRoomOfThePanesItDoesNotShow() throws {
  let agent = PaneLayoutTree.leaf(PaneLayoutLeaf(paneId: "agent", kind: .agent))
  let tree = row(agent, terminal("new"))
  let alone = try room().grid(of: "new", in: terminal("new"))
  #expect(try room(terminalsOnly: true).grid(of: "new", in: tree) == alone)
  #expect(try room().grid(of: "new", in: tree) != alone)
}

@Test func aStageThatWasNeverLaidOutSaysNothing() throws {
  #expect(try room(width: 0, height: 0).grid(of: "a", in: terminal("a")) == nil)
  #expect(try room().grid(of: "gone", in: terminal("a")) == nil)
}

#if os(macOS)
  /// The size sent before the view exists is the size the view then asks for: otherwise the shell
  /// would be resized as soon as it is drawn.
  @MainActor @Test func theGridIsTheOneTheTerminalViewTakesInThatRoom() {
    PaneInteriorRendering.registerFonts()
    let room = NewTerminalRoom(
      stage: PaneLayoutSize(width: 1, height: 1), sizing: PaneLayoutFixture.sizing,
      halo: PaneLayoutFixture.halo, cell: MacTerminalFont.cell(),
      scrollerWidth: MacTerminal.scrollerWidth)
    let around = 2 * (room.halo + PaneLayoutContentMetrics.paneCardInset)
    let header =
      PaneLayoutContentMetrics.genericPaneHeaderHeight + PaneLayoutContentMetrics.paneStackSpacing
    let surface = TerminalSurface(font: MacTerminalFont.active())
    for step in 0..<120 {
      let size = CGSize(width: 320 + 9.5 * Double(step), height: 180 + 5.25 * Double(step))
      surface.setFrameSize(size)
      let view = surface.getTerminal()
      let grid = room.grid(
        inFootprint: PaneLayoutSize(
          width: size.width + around, height: size.height + around + header))
      #expect(grid == TerminalGrid(cols: view.cols, rows: view.rows), "\(size)")
    }
  }
#endif
