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

@Test func theHomeFolderIsATildeInATerminalHeader() {
  #expect(PaneFolderText.display(cwd: "/Users/u/qa/demo", home: "/Users/u") == "~/qa/demo")
  #expect(PaneFolderText.display(cwd: "/Users/u", home: "/Users/u/") == "~")
  #expect(PaneFolderText.display(cwd: "/Users/un/x", home: "/Users/u") == "/Users/un/x")
  #expect(PaneFolderText.display(cwd: "C:\\Users\\u\\w", home: "C:\\Users\\u") == "~\\w")
  #expect(PaneFolderText.display(cwd: "/", home: "/") == "/")
  #expect(PaneFolderText.display(cwd: "/srv/app", home: nil) == "/srv/app")
}
