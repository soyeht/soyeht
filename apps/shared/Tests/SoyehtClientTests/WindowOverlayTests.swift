import Foundation
import Testing

@testable import SoyehtClient

private let view = UUID()

/// What the rule told the window's keyboard to do.
@MainActor private final class KeyboardLog: OverlayKeyboard {
  var said: [String] = []

  func overlayOpened(_ overlay: WindowOverlay) { said.append("take \(overlay)") }
  func overlayLeft(_ overlay: WindowOverlay) {}
  func paneMenuOpened() {}
  func paneMenuClosed() {}
  func fieldComing() {}
  func paneCloses() { said.append("closes") }
  func paneStays(selected: Bool) { said.append("stays \(selected)") }
  func paneGone() { said.append("gone") }
  func sheetAsked() { said.append("sheet") }
  func overlayClosed(_ overlay: WindowOverlay, returning: Bool, choosing paneId: String?) {
    said.append("\(returning ? "return" : "release") \(overlay)")
  }
}

@MainActor private func window(selected: String? = "a") -> (PaneMenuAvailability, KeyboardLog) {
  let (menu, keyboard) = (PaneMenuAvailability(), KeyboardLog())
  menu.keyboard = keyboard
  select(selected, in: menu)
  return (menu, keyboard)
}

@MainActor private func select(_ paneId: String?, in menu: PaneMenuAvailability) {
  var facts = PaneWindowFacts(destination: .agents)
  facts.selectedPaneId = paneId
  menu.report(facts, by: view)
}

private let covering = WindowOverlay.allCases.filter { $0 != .newPane }

/// Everything a menu can ask of the window, for the table of what a cover leaves enabled.
private let commands: [WindowCommand] =
  covering.map(WindowCommand.showsOverlay) + [.showsSheet, .changesWindow]

@MainActor @Test(arguments: WindowOverlay.allCases)
func anOverlayTakesTheKeyboardFromThePanesUntilItCloses(overlay: WindowOverlay) {
  let (menu, keyboard) = window()
  #expect(menu.panesTakeKeys)
  #expect(menu.open(overlay))
  #expect(menu.keyboardOverlay == overlay)
  #expect(!menu.panesTakeKeys)
  #expect(!menu.isEnabled, "the pane commands")
  #expect(keyboard.said == ["take \(overlay)"])
  #expect(menu.open(overlay), "asking again changes nothing")
  #expect(keyboard.said.count == 1)

  menu.close(overlay)
  #expect(menu.panesTakeKeys && menu.isEnabled)
  menu.close(overlay)
  #expect(keyboard.said == ["take \(overlay)", "return \(overlay)"])
}

/// What a pane typed is in the undo manager of the window the overlay is in.
@MainActor @Test func undoIsTheOverlaysWhileItHasTheKeyboard() {
  let (menu, _) = window()
  #expect(menu.undoIsTheWindows)
  for overlay in WindowOverlay.allCases {
    menu.open(overlay)
    #expect(!menu.undoIsTheWindows, "\(overlay)")
    // The editor of a skill or of a custom agent over Preferences: its window has its own.
    menu.reportSheet(attached: true, by: view)
    #expect(menu.undoIsTheWindows && !menu.panesTakeKeys, "a sheet over \(overlay)")
    menu.reportSheet(attached: false, by: view)
    #expect(!menu.undoIsTheWindows, "\(overlay) again")
    menu.close(overlay)
    #expect(menu.undoIsTheWindows, "\(overlay)")
  }
  menu.open(.newPane)
  menu.formGivesKeyboard(true)
  #expect(menu.undoIsTheWindows, "the person went back to a pane beside the form")
  menu.close(.newPane)
  menu.reportSheet(attached: true, by: view)
  #expect(menu.undoIsTheWindows, "a sheet over the panes")
}

@MainActor @Test func withAnOverlayUpOnlyItsOwnCommandActs() {
  let (menu, _) = window()
  #expect(commands.allSatisfy(menu.allows))
  for up in covering {
    menu.open(up)
    #expect(commands.filter(menu.allows) == [.showsOverlay(up)], "\(up)")
    for other in covering where other != up {
      #expect(!menu.open(other), "\(other) over \(up)")
      menu.close(other)
    }
    #expect(menu.overlay == up)
    menu.close(up)
  }
}

@MainActor @Test func aSheetHoldsEveryCommandAndThePanesKeys() {
  let (menu, keyboard) = window()
  menu.reportSheet(attached: true, by: view)
  #expect(!commands.contains(where: menu.allows))
  #expect(!menu.panesTakeKeys)
  #expect(!menu.open(.preferences))
  #expect(keyboard.said.isEmpty, "the sheet's window has the keys")
  menu.reportSheet(attached: false, by: view)
  #expect(commands.allSatisfy(menu.allows))

  // The window says it asked for the sheet before AppKit attaches it.
  var facts = PaneWindowFacts(destination: .agents)
  menu.asks(for: \.closingPane)
  #expect(!menu.panesTakeKeys && !commands.contains(where: menu.allows), "at once")
  #expect(keyboard.said == ["sheet"])
  facts.closingPane = true
  menu.report(facts, by: view)
  #expect(keyboard.said == ["sheet"], "the window's own report says the same")
  facts.closingPane = false
  menu.report(facts, by: view)
  #expect(menu.panesTakeKeys && keyboard.said == ["sheet", "sheet"])
}

/// A question of the engine's comes over an overlay, which is still there once it is answered.
@MainActor @Test func aSheetOverAnOverlayLeavesItUp() {
  let (menu, keyboard) = window()
  menu.open(.preferences)
  menu.reportSheet(attached: true, by: view)
  #expect(!commands.contains(where: menu.allows))
  menu.reportSheet(attached: false, by: view)
  #expect(menu.keyboardOverlay == .preferences)
  #expect(keyboard.said == ["take preferences"])
}

@MainActor @Test func theKeyboardDoesNotGoBackToAPaneThePersonLeft() {
  let (menu, keyboard) = window()
  menu.open(.needsYou)
  menu.close(.needsYou, choosing: "b")
  menu.open(.needsYou)
  menu.close(.needsYou, choosing: "a")
  menu.open(.editorPalette)
  select("b", in: menu)
  menu.close(.editorPalette)
  // A split selects its pane and opens the form before the window reports the selection.
  menu.open(.newPane, over: "c")
  menu.close(.newPane, choosing: "c")
  #expect(
    keyboard.said.filter { !$0.hasPrefix("take") } == [
      "release needsYou", "return needsYou", "release editorPalette", "return newPane",
    ])
}

@MainActor @Test func onlyTheCloseOfTheSelectedPaneTakesTheKeyboard() {
  let (menu, keyboard) = window()
  menu.paneCloses("b")
  #expect(keyboard.said.isEmpty, "another tab, closed by its button")
  menu.paneCloses("a")
  #expect(keyboard.said == ["closes"])
  menu.paneStays("a")
  select("b", in: menu)
  menu.paneStays("a")
  #expect(keyboard.said == ["closes", "stays true", "stays false"], "the tab beside it is shown")
  menu.paneCloses("b")
  menu.paneGone("a")
  #expect(keyboard.said.last == "closes", "the one that closes now is another")
  menu.paneGone("b")
  #expect(keyboard.said.last == "gone")
}

@MainActor @Test func theNewPaneFormHasTheKeyboardWithoutCoveringTheWindow() {
  let (menu, _) = window()
  menu.open(.newPane)
  #expect(menu.keyboardOverlay == .newPane && !menu.panesTakeKeys)
  #expect(!menu.isEnabled, "no pane command while one is being chosen")
  #expect(commands.allSatisfy(menu.allows))

  // A click in a pane beside it is the one thing that takes the keyboard there.
  menu.formGivesKeyboard(true)
  #expect(menu.panesTakeKeys && menu.newPaneForm && !menu.isEnabled)
  menu.formGivesKeyboard(false)
  #expect(menu.keyboardOverlay == .newPane)
  menu.close(.newPane)
  menu.formGivesKeyboard(true)
  menu.open(.newPane)
  #expect(menu.keyboardOverlay == .newPane, "a new form starts with the keyboard")
}

/// Opening a pane's menu is going to that pane, as a click in it is.
@MainActor @Test func aPanesMenuTakesTheKeysFromTheNewPaneFormAndFromNoCover() {
  let (menu, _) = window()
  #expect(menu.paneMenuOpened(), "over the panes alone")
  menu.open(.newPane)
  for cover in covering {
    menu.open(cover)
    #expect(!menu.paneMenuOpened(), "\(cover)")
    menu.close(cover)
  }
  menu.reportSheet(attached: true, by: view)
  #expect(!menu.paneMenuOpened(), "a sheet")
  menu.reportSheet(attached: false, by: view)
  #expect(menu.keyboardOverlay == .newPane, "the covers changed nothing for the form")
  #expect(menu.paneMenuOpened() && menu.panesTakeKeys && menu.newPaneForm)
}

@MainActor @Test func anOverlayOverTheNewPaneFormIsTheOneWithTheKeyboard() {
  let (menu, _) = window()
  menu.open(.newPane)
  #expect(menu.open(.preferences))
  #expect(menu.keyboardOverlay == .preferences)
  menu.close(.preferences)
  #expect(menu.keyboardOverlay == .newPane)
  menu.close(.newPane)
  // A form that comes up under an overlay waits for it.
  menu.open(.preferences)
  #expect(menu.open(.newPane))
  #expect(menu.keyboardOverlay == .preferences)
}

@MainActor @Test func anOverlayGoesWithTheWindowViewItWasOpenedOver() {
  let (menu, _) = window()
  menu.open(.newPane)
  menu.open(.slideShow)
  menu.report(PaneWindowFacts(destination: .agents), by: UUID())
  #expect(menu.overlay == nil && !menu.newPaneForm)
  let (closed, _) = window()
  closed.open(.preferences)
  closed.windowClosed(by: view)
  #expect(closed.overlay == nil)
}

@Test func aPopoverIgnoresAKeyUntilThePersonMovesInIt() {
  var keys = PopoverStrayKeys()
  let (space, enter, letter): (UInt16, UInt16, UInt16) = (49, 36, 0)
  let steps: [(key: UInt16, command: Bool, writing: Bool, passes: Bool, String)] = [
    (space, false, false, false, "the row the system focused"),
    (enter, false, false, false, "the same with Return"),
    (letter, false, false, false, "a letter"),
    (53, false, false, true, "Escape closes it"),
    (12, true, false, true, "a key of the menu bar"),
    (space, false, true, true, "a word in a field of its own"),
    (space, false, false, false, "still nobody moved"),
    (48, false, false, true, "Tab moves"),
    (space, false, false, true, "the row the person moved to"),
  ]
  for step in steps {
    let passes = keys.passes(keyCode: step.key, command: step.command, writing: step.writing)
    #expect(passes == step.passes, "\(step.4)")
  }
}
