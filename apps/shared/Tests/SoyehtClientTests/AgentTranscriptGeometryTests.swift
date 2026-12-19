import CoreGraphics
import Testing

@testable import SoyehtClient

private func geometry(content: CGFloat, container: CGFloat = 400, offset: CGFloat)
  -> AgentTranscriptGeometry
{
  AgentTranscriptGeometry(contentHeight: content, containerHeight: container, offsetY: offset)
}

@Test func aTranscriptAtItsBottomFollowsAReplyThatGrows() {
  let before = geometry(content: 1000, offset: 600)
  #expect(before.isAtBottom)
  // The streamed reply added three lines: the end moved away from the viewport.
  #expect(geometry(content: 1060, offset: 600).mustFollow(from: before))
}

@Test func aTranscriptAtItsBottomFollowsTheComposerThatGrows() {
  let before = geometry(content: 1000, container: 400, offset: 600)
  #expect(geometry(content: 1000, container: 340, offset: 600).mustFollow(from: before))
}

@Test func aTranscriptTheUserScrolledUpIsLeftWhereItIs() {
  let reading = geometry(content: 1000, offset: 300)
  #expect(!reading.isAtBottom)
  #expect(!geometry(content: 1060, offset: 300).mustFollow(from: reading))
  #expect(!geometry(content: 1000, container: 340, offset: 300).mustFollow(from: reading))
}

@Test func scrollingAwayFromTheBottomIsThePersonsOwn() {
  let before = geometry(content: 1000, offset: 600)
  #expect(!geometry(content: 1000, offset: 500).mustFollow(from: before))
}

@Test func aTranscriptThatIsStillAtItsBottomHasNothingToFollow() {
  let before = geometry(content: 1000, offset: 600)
  #expect(!geometry(content: 1010, offset: 610).mustFollow(from: before))
  // A few points off the end still count as the end.
  #expect(geometry(content: 1000, offset: 590).isAtBottom)
  #expect(!geometry(content: 1000, offset: 570).isAtBottom)
}

@Test func aScrollUpInTheSameEventAsAGrowthIsNotFollowed() {
  let before = geometry(content: 1000, offset: 600)
  // The reply grew while the person scrolled up: the offset went up, so they left the bottom.
  #expect(!geometry(content: 1060, offset: 500).mustFollow(from: before))
}
