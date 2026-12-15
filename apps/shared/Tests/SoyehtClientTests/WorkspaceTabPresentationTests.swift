import Testing

@testable import SoyehtClient

@Test func aWorkspaceWithAnAvatarShowsItsNameOverTheFolder() {
  let tab = WorkspaceTabPresentation(
    workspaceName: "demo", workspacePath: "/home/u/qa-sim/demo-project", avatarName: " Sabia ")
  #expect(tab.title == "Sabia")
  #expect(tab.subtitle == "demo-project")
}

@Test func aWorkspaceWithoutAnAvatarShowsItsOwnNameAlone() {
  for avatar in [nil, "", "  "] {
    let tab = WorkspaceTabPresentation(
      workspaceName: "demo", workspacePath: "/a/b", avatarName: avatar)
    #expect(tab.title == "demo")
    #expect(tab.subtitle == nil)
  }
}

@Test func aFolderWithNoNameFallsBackToTheWorkspaceName() {
  let tab = WorkspaceTabPresentation(workspaceName: "root", workspacePath: "/", avatarName: "Sabia")
  #expect(tab.subtitle == "root")
}
