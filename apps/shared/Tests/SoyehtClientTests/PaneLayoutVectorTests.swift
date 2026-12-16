import Foundation
import SoyehtProtocol
import Testing

@testable import SoyehtClient

/// The cases of `contracts/vectors/pane-layout.json`, which the desktop client passes as well.
private func vector() throws -> JsonValue { try ContractVector.load("pane-layout") }

private func tree(_ value: JsonValue) throws -> PaneLayoutTree {
  if let paneId = value["paneId"].string {
    let kind = try #require(value["kind"].string.flatMap(PaneLayoutKind.init(rawValue:)))
    return .leaf(PaneLayoutLeaf(paneId: paneId, kind: kind))
  }
  let axis = try #require(value["axis"].string.flatMap(PaneLayoutAxis.init(rawValue:)))
  let children = try (value["children"].array ?? []).map {
    PaneLayoutBranch(weight: try #require($0["weight"].double), tree: try tree($0["node"]))
  }
  let companion = value["companion"]
  return .split(
    PaneLayoutSplit(
      axis: axis, children: children,
      companion: companion["writingPaneId"].string.map {
        PaneLayoutCompanion(
          writingPaneId: $0, agentPaneId: companion["agentPaneId"].string ?? "")
      }))
}

private func optionalTree(_ value: JsonValue) throws -> PaneLayoutTree? {
  value == .null ? nil : try tree(value)
}

private func pane(_ entry: JsonValue) throws -> Pane {
  var fields: [String: JsonValue] = [
    "paneId": entry["paneId"], "workspaceId": .string("w"), "name": entry["paneId"],
    "cwd": .string("/work"), "mode": entry["mode"], "state": .string("idle"),
    "source": .string("none"), "confidence": .number(0), "phrase": .string(""),
    "generation": .integer(1), "cols": .integer(80), "rows": .integer(24), "record": .bool(false),
  ]
  if entry["writingKind"] != .null { fields["writingKind"] = entry["writingKind"] }
  return try JsonValue.object(fields).decoded(Pane.self)
}

/// The file's floor for every kind, except the kinds a case lists in `floors`.
private func sizing(_ all: JsonValue, floors listed: JsonValue = .null) throws
  -> PaneLayoutSizingPolicy
{
  let floor = PaneLayoutSize(
    width: try #require(all["floor"]["width"].double),
    height: try #require(all["floor"]["height"].double))
  let gap = try #require(all["gap"].double)
  var floors = Dictionary(uniqueKeysWithValues: PaneLayoutKind.allCases.map { ($0, floor) })
  if case .object(let sizes) = listed {
    for (name, size) in sizes {
      let kind = try #require(PaneLayoutKind(rawValue: name))
      floors[kind] = PaneLayoutSize(
        width: try #require(size.array?[0].double), height: try #require(size.array?[1].double))
    }
  }
  return PaneLayoutSizingPolicy(
    floors: floors, gaps: PaneLayoutGaps(horizontal: gap, vertical: gap))
}

@Test func normalizingMergesAndCollapsesAsTheVectorSays() throws {
  for item in ContractVector.cases(try vector(), "normalize") {
    let name = item["name"].string ?? ""
    #expect(try tree(item["tree"]).normalized() == tree(item["expected"]), "\(name)")
  }
}

/// The pane a case adds to the tree, and the axis it goes along.
private func addition(_ item: JsonValue) throws -> (leaf: PaneLayoutLeaf, axis: PaneLayoutAxis) {
  let newPane = item["newPane"]
  let leaf = PaneLayoutLeaf(
    paneId: newPane["paneId"].string ?? "",
    kind: PaneLayoutKind(
      mode: try JsonValue.string(newPane["mode"].string ?? "").decoded(PaneMode.self)))
  return (leaf, try #require(item["axis"].string.flatMap(PaneLayoutAxis.init(rawValue:))))
}

@Test func splittingPlacesTheNewPaneAsTheVectorSays() throws {
  for item in ContractVector.cases(try vector(), "split") {
    let (leaf, axis) = try addition(item)
    let placed = try? PaneLayoutTreeMutation.splitting(
      try tree(item["tree"]), anchorPaneId: item["anchor"].string ?? "", newLeaf: leaf,
      axis: axis)
    #expect(placed == (try optionalTree(item["expected"])), "\(item["name"].string ?? "")")
  }
}

@Test func anAgentBesideAWritingPaneIsItsCompanionAsTheVectorSays() throws {
  for item in ContractVector.cases(try vector(), "companionSplit") {
    let (leaf, axis) = try addition(item)
    let paired = try? PaneLayoutTreeMutation.splittingWritingCompanion(
      try tree(item["tree"]), writingPaneId: item["writing"].string ?? "", agentLeaf: leaf,
      axis: axis)
    #expect(paired == (try optionalTree(item["expected"])), "\(item["name"].string ?? "")")
  }
}

@Test func aStoredArrangementIsReadAsTheVectorSays() throws {
  for item in ContractVector.cases(try vector(), "stored") {
    let name = item["name"].string ?? ""
    let panes = try (item["live"].array ?? []).map(pane)
    let state = PaneLayoutState(workspaceLayout: item["layout"], livePanes: panes)
    #expect(state.tree == (try optionalTree(item["expected"])), "\(name)")
  }
}

@Test func theWidthATreeNeedsIsTheVectorMinimum() throws {
  let all = try vector()
  let policy = try sizing(all)
  for item in ContractVector.cases(all, "minimumWidth") {
    let size = try PaneLayoutMinimumSize.require(
      for: tree(item["tree"]), floors: policy.floors, gaps: policy.gaps)
    #expect(size.width == item["minimumWidth"].double, "\(item["name"].string ?? "")")
  }
}

/// The panes of the cases of `section` laid out at the least room their tree needs along `axis`
/// (as wide, or as tall, as the tree's minimum, with all the room across), checked against the
/// case's `spans`: [start, extent] of each pane along that axis.
private func expectSpans(of section: String, along axis: PaneLayoutAxis) throws {
  let all = try vector()
  for item in ContractVector.cases(all, section) {
    let name = item["name"].string ?? ""
    let node = try tree(item["tree"])
    let policy = try sizing(all, floors: item["floors"])
    let minimum = try PaneLayoutMinimumSize.require(
      for: node, floors: policy.floors, gaps: policy.gaps)
    let viewport =
      axis == .horizontal
      ? PaneLayoutSize(width: minimum.width, height: 5000)
      : PaneLayoutSize(width: 5000, height: minimum.height)
    let rects = try PaneLayoutGeometry.layout(tree: node, viewport: viewport, sizing: policy)
      .paneRects
    guard case .object(let spans) = item["spans"] else { continue }
    for (id, span) in spans {
      let rect = try #require(rects[id], "\(name): \(id)")
      let (start, extent) =
        axis == .horizontal ? (rect.origin.x, rect.size.width) : (rect.origin.y, rect.size.height)
      #expect(start == span.array?[0].double, "\(name): \(id)")
      #expect(extent == span.array?[1].double, "\(name): \(id)")
    }
    #expect(rects["gone"] == nil)
  }
}

@Test func panesSitWhereTheVectorSaysAtTheMinimumWidth() throws {
  try expectSpans(of: "paneSpans", along: .horizontal)
}

@Test func panesStackedInAColumnAreAGapApartAsTheVectorSays() throws {
  try expectSpans(of: "columnSpans", along: .vertical)
}

@Test func panesTheTreeDoesNotListAreArrangedAsTheVectorSays() throws {
  let all = try vector()
  #expect(all["companionStrip"].double == PaneLayoutContentMetrics.companionTabStripHeight)
  for item in ContractVector.cases(all, "arrange") {
    let name = item["name"].string ?? ""
    let panes = try (item["live"].array ?? []).map(pane)
    let policy = try sizing(all, floors: item["floors"])
    var state = PaneLayoutState(workspaceLayout: item["layout"], livePanes: panes)
    try state.reconcile(livePanes: panes, sizing: policy)
    #expect(state.tree == (try optionalTree(item["expected"])), "\(name)")
  }
}

private func nodePath(_ item: JsonValue) -> PaneLayoutNodePath {
  PaneLayoutNodePath(
    components: (item["splitPath"].array ?? []).compactMap { $0.double.map(Int.init) })
}

private func viewport(_ item: JsonValue) throws -> PaneLayoutSize {
  PaneLayoutSize(
    width: try #require(item["viewport"]["width"].double),
    height: try #require(item["viewport"]["height"].double))
}

@Test func draggingADividerResizesAsTheVectorSays() throws {
  let all = try vector()
  for item in ContractVector.cases(all, "resize") {
    let name = item["name"].string ?? ""
    let resized = try? PaneLayoutTreeMutation.resizing(
      try tree(item["tree"]), splitAt: nodePath(item),
      dividerIndex: Int(try #require(item["dividerIndex"].double)),
      delta: try #require(item["delta"].double), viewport: try viewport(item),
      sizing: try sizing(all, floors: item["floors"]))
    #expect(resized == (try optionalTree(item["expected"])), "\(name)")
  }
}

@Test func equalizingASplitSharesItAsTheVectorSays() throws {
  let all = try vector()
  for item in ContractVector.cases(all, "equalize") {
    let name = item["name"].string ?? ""
    let equalized = try? PaneLayoutTreeMutation.equalizing(
      try tree(item["tree"]), splitAt: nodePath(item), viewport: try viewport(item),
      sizing: try sizing(all, floors: item["floors"]))
    #expect(equalized == (try optionalTree(item["expected"])), "\(name)")
  }
}

private func dropRect(_ value: JsonValue) throws -> PaneLayoutRect {
  PaneLayoutRect(
    origin: PaneLayoutPoint(
      x: try #require(value["x"].double), y: try #require(value["y"].double)),
    size: PaneLayoutSize(
      width: try #require(value["width"].double), height: try #require(value["height"].double)))
}

@Test func theEdgeOfAPaneIsTheVectorFraction() throws {
  #expect(try vector()["edgeFraction"].double == PaneLayoutDropGeometry.edgeFraction)
}

@Test func aDropLandsInTheZoneTheVectorSays() throws {
  for item in ContractVector.cases(try vector(), "dropZone") {
    let name = item["name"].string ?? ""
    let rect = try dropRect(item["rect"])
    let point = PaneLayoutPoint(
      x: try #require(item["point"]["x"].double), y: try #require(item["point"]["y"].double))
    let target = PaneLayoutDropGeometry.target(
      at: point, sourceWorkspaceId: "w", targetWorkspaceId: "w", targetPaneId: "t",
      paneArea: rect, targetPaneRect: rect)
    #expect(target?.zone.rawValue == item["expected"].string, "\(name)")
  }
}

@Test func aZoneLightsUpThePartOfThePaneTheVectorSays() throws {
  for item in ContractVector.cases(try vector(), "dropZoneRect") {
    let name = item["name"].string ?? ""
    let zone = try #require(item["zone"].string.flatMap(PaneLayoutDropZone.init(rawValue:)))
    let rect = PaneLayoutDropGeometry.rect(for: zone, in: try dropRect(item["rect"]))
    #expect(rect == (try dropRect(item["expected"])), "\(name)")
  }
}

@Test func movingAPaneRearrangesAsTheVectorSays() throws {
  for item in ContractVector.cases(try vector(), "move") {
    let name = item["name"].string ?? ""
    let zone = try #require(item["zone"].string.flatMap(PaneLayoutDropZone.init(rawValue:)))
    let moved = try? PaneLayoutTreeMutation.moving(
      try tree(item["tree"]), paneId: item["paneId"].string ?? "",
      relativeTo: item["target"].string ?? "", zone: zone)
    #expect(moved == (try optionalTree(item["expected"])), "\(name)")
  }
}

private func fontMetric(_ value: JsonValue) throws -> PaneLayoutFontMetric {
  PaneLayoutFontMetric(
    characterWidth: try #require(value["characterWidth"].double),
    lineHeight: try #require(value["lineHeight"].double),
    pointSize: try #require(value["pointSize"].double))
}

private func floorFonts(_ held: JsonValue) throws -> PaneLayoutFontMetrics {
  let fonts = held["fonts"]
  return PaneLayoutFontMetrics(
    terminal: try fontMetric(fonts["terminal"]), editor: try fontMetric(fonts["editor"]),
    chrome: try fontMetric(fonts["chrome"]), agent: try fontMetric(fonts["agent"]),
    prose: try fontMetric(fonts["prose"]), screenplay: try fontMetric(fonts["screenplay"]))
}

/// The floors hold exactly the kinds `held` names, at the sizes it gives.
private func expectFloors(
  _ floors: [PaneLayoutKind: PaneLayoutSize], _ held: JsonValue
) throws {
  guard case .object(let sizes) = held else {
    Issue.record("the floors of the vector are not an object")
    return
  }
  #expect(Set(sizes.keys) == Set(floors.keys.map(\.rawValue)))
  for (name, size) in sizes {
    let kind = try #require(PaneLayoutKind(rawValue: name))
    #expect(
      floors[kind]
        == PaneLayoutSize(
          width: try #require(size.array?[0].double), height: try #require(size.array?[1].double)),
      "\(name)")
  }
}

@Test func everyKindOfPaneHasTheFloorTheVectorSays() throws {
  let held = try vector()["kindFloors"]
  let floors = PaneLayoutFloorFormula.surfaceFloors(fonts: try floorFonts(held))
  #expect(Set(floors.keys) == Set(PaneLayoutKind.allCases))
  try expectFloors(floors, held["surfaces"])
}

@Test func aKindThatFoldsChromeAwayHasTheCompactFloorTheVectorSays() throws {
  let held = try vector()["kindFloors"]
  try expectFloors(
    PaneLayoutFloorFormula.compactFootprintFloors(fonts: try floorFonts(held), halo: 0),
    held["compactSurfaces"])
}

@Test func theEditorShowsThePreviewWhenItsTextAreaHoldsTheLinesAndThePreview() throws {
  let held = try vector()["kindFloors"]
  let metrics = try floorFonts(held)
  for item in try #require(held["editorPreview"].array) {
    let name = try #require(item["name"].string)
    let width = try #require(item["textAreaWidth"].double)
    #expect(
      PaneLayoutFloorFormula.editorShowsPreview(textAreaWidth: width, fonts: metrics)
        == (try #require(item["shows"].bool)),
      "\(name)")
  }
}
