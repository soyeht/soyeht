import Testing

@testable import SoyehtClient

@Test func aPopoverGivesTheKeyboardBackOnceAsItCloses() {
  #expect(PopoverFocusReturn.isDue(wasPresented: true, isPresented: false))
  #expect(!PopoverFocusReturn.isDue(wasPresented: false, isPresented: true))
  #expect(!PopoverFocusReturn.isDue(wasPresented: true, isPresented: true))
  #expect(!PopoverFocusReturn.isDue(wasPresented: false, isPresented: false))
}

@Test func theComposerFocusReturnRunsItsActionAndIsInertOutsideAComposer() {
  var returned = 0
  ComposerFocusReturn { returned += 1 }()
  #expect(returned == 1)
  ComposerFocusReturn()()
  #expect(returned == 1)
}
