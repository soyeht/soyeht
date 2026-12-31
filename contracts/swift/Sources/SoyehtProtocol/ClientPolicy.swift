// Generated from contracts/protocol.json. Do not edit.

/// The rules every client shares, from `x-clientPolicy` in `contracts/protocol.json`.
public enum ClientPolicy {
    public static let requestTimeoutMs = 12000
    public static let requestTimeoutSeconds: Double = 12.0
    public static let engineDeadlineMarginMs = 5000
    public static let engineDeadlineMarginSeconds: Double = 5.0
    public static let greetingTimeoutMs = 5000
    public static let greetingTimeoutSeconds: Double = 5.0
    public static let reconnectDelayMs = 1000
    public static let reconnectDelaySeconds: Double = 1.0
    public static let reconnectCeilingMs = 30000
    public static let reconnectCeilingSeconds: Double = 30.0
    public static let draftBeatMs = 8000
    public static let draftBeatSeconds: Double = 8.0
    public static let agentPartialFlushMs = 16
    public static let agentPartialFlushSeconds: Double = 0.016
    public static let applyBudgetMs = 4
    public static let applyBudgetSeconds: Double = 0.004
    public static let diagnosticsMs = 30000
    public static let diagnosticsSeconds: Double = 30.0
    public static let copiedFeedbackMs = 1500
    public static let copiedFeedbackSeconds: Double = 1.5
    public static let approvalArmsMs = 500
    public static let approvalArmsSeconds: Double = 0.5
    public static let messageFlowMs = 4000
    public static let messageFlowSeconds: Double = 4.0
    public static let serviceCommandMs = 60000
    public static let serviceCommandSeconds: Double = 60.0
    public static let bridgeStartMs = 20000
    public static let bridgeStartSeconds: Double = 20.0
    public static let bridgeGreetingMs = 45000
    public static let bridgeGreetingSeconds: Double = 45.0
    public static let machineProbeMs = 3000
    public static let machineProbeSeconds: Double = 3.0
    public static let wakeDialFloorMs = 5000
    public static let wakeDialFloorSeconds: Double = 5.0
    public static let renderedViewKeepAliveMs = 10000
    public static let renderedViewKeepAliveSeconds: Double = 10.0
    public static let renderedSayRetryMs = 300
    public static let renderedSayRetrySeconds: Double = 0.3
    public static let editorFindWaitMs = 1000
    public static let editorFindWaitSeconds: Double = 1.0
    public static let webReadSettlePollMs = 80
    public static let webReadSettlePollSeconds: Double = 0.08
    public static let webReadDeadlineShare: Double = 0.8
    public static let terminalInputChunkBytes = 16384
    public static let terminalSizeSettleMs = 100
    public static let terminalSizeSettleSeconds: Double = 0.1
    public static let terminalInputQueueBytes = 1048576
    public static let terminalInputRetryDelayMs = 50
    public static let terminalInputRetryDelaySeconds: Double = 0.05
    public static let terminalInputRetryCeilingMs = 400
    public static let terminalInputRetryCeilingSeconds: Double = 0.4
    public static let terminalInputStallMs = 3000
    public static let terminalInputStallSeconds: Double = 3.0
    public static let terminalScrollbackLines = 10000
    public static let terminalOutputFlushMs = 16
    public static let terminalOutputFlushSeconds: Double = 0.016
    public static let terminalOutputFloodMs = 50
    public static let terminalOutputFloodSeconds: Double = 0.05
    public static let terminalOutputFloodBytes = 8192
    public static let terminalInteractiveWindowMs = 150
    public static let terminalInteractiveWindowSeconds: Double = 0.15
    public static let terminalOutputFlushBytes = 1048576
    public static let renderedInputPasteStart = "\u{001b}[200~"
    public static let renderedInputPasteEnd = "\u{001b}[201~"
    public static let renderedInputSubmit = "\r"
    public static let renderedInputInterrupt = "\u{001b}"
    public static let renderedInputInterruptReported = "\u{001b}[27u"
    public static let capsWaitingMessages = 1000
    public static let capsFileLinks = 128
    public static let capsWebLinks = 128
    public static let capsModelPages = 32
    public static let capsTickerHistory = 3
    public static let capsTickerSubjectChars = 60
    public static let capsInboxSummaryChars = 120
    public static let capsHeldMessages = 300
    public static let capsHeldMoveNotes = 32
    public static let capsOffscreenMessages = 50
    public static let capsFollowedReadTries = 3
    public static let capsRenderedSayTries = 3
    public static let capsDiagnosticsReportBytes = 4194304
    public static let capsIncomingQueueBytes = 33554432
    public static let capsRequestWindows = 2
    public static let capsRequestsInFlight = 2
    public static let capsRequestsQueued = 128
    public static let capsServiceReportBytes = 65536
    public static let capsBridgePreambleBytes = 65536
    public static let capsBridgeStderrBytes = 16384
    public static let capsEditorUnsentBytes = 4194304
    public static let capsQuitFilesNamed = 3
    public static let pageSizeQueue: UInt32 = 64
    public static let pageSizeHarnesses: UInt32 = 64
    public static let pageSizeModels: UInt32 = 64
    public static let pageSizeTranscript: UInt32 = 100
    public static let pageSizeTasks: UInt32 = 100
    public static let pageSizeWritingSection: UInt32 = 100
    public static let webAgentDriving = "Agent driving · {host}"
    public static let webAgentDrivingNoHost = "web pane"
    public static let requestNotAnswered = "The engine did not respond in time."
    public static let terminalNotTakingInput = "The terminal is not taking input. What was typed or pasted after that point was not sent."
    public static let renderedBlockDisconnected = "Not connected to the computer."
    public static let renderedBlockEnded = "The program has ended."
    public static let renderedBlockQuestion = "Answer the question first."
    public static let renderedBlockNotLive = "This conversation is not live: a dialog could be waiting on the terminal."
    public static let renderedBlockReading = "Still reading the conversation. Send again."
    public static let renderedBlockUnreportedHarness = "A dialog of this program would not show here."
    public static let renderedBlockTooLong = "Too long to type from here in one piece."
    public static let renderedBlockOlderEngine = "This computer's Soyeht is older and takes no message from here."
    public static let renderedBlockNotStarted = "The program was not seen at its prompt yet."
    public static let renderedBlockNotTypable = "This computer cannot type a message into this program from here."
    public static let renderedSending = "Sending…"
    public static let renderedWaiting = "The program is busy. This is sent when it is ready."
    public static let renderedTerminalOnly = "The computer cannot type into what the program shows now."
    public static let renderedNotRead = "The computer could not take the message just now. Send again."
    public static let renderedViewChanged = "The conversation changed. Read it, then send again."
    public static let renderedInvalid = "This message cannot be typed from here."
    public static let renderedNotTyped = "Nothing was typed. Send again."
    public static let renderedNoEnter = "Not sent. The text may be in the program's input line: open the terminal to send or clear it."
    public static let renderedInputLeft = "An earlier message may still be in the input line. Open the terminal and press Enter to send it, or erase it."
    public static let renderedUnknown = "It may not have arrived. Look at the conversation before sending again."
    public static let renderedGivenUp = "Your message was not sent."
    public static let renderedDoNotSend = "Don't send"
    public static let renderedTypeInTerminal = "Type in the terminal"
    public static let harnessSwitchTitle = "Switch agent"
    public static let harnessSwitchHandover = "This starts a new agent session. Recent messages and pending prompts are handed over as historical data."
    public static let harnessSwitchStarting = "Starting {agent}…"
    public static let harnessSwitchStartingDetail = "The conversation is being handed over. You can send a message once it has started."
    public static let harnessSwitchFailed = "The switch failed."
    public static let harnessSwitchFailedRestored = "The switch failed. The original agent is still running."
    public static let signOutQuestion = "Sign out of the agent?"
    public static let signOutDetail = "The agent restarts and asks for a sign-in again. The conversation is kept."
    public static let harnessesLoading = "Loading agents…"
    public static let harnessesNone = "No other agents"
    public static let harnessesRescan = "Check agents again"
    public static let harnessesLoadFailed = "Could not load the agent list. The engine may be busy."
    public static let harnessesNoneAvailable = "No agents available"
    public static let harnessesNoneAvailableHint = "Rescan after installing or configuring an agent."
    public static let harnessEnvironmentMissingShell = "No login shell is configured; using the app environment."
    public static let harnessEnvironmentUnsupportedShell = "The configured login shell is not supported."
    public static let harnessEnvironmentUnavailableShell = "The configured login shell could not be started."
    public static let harnessEnvironmentProbeFailed = "The login-shell environment could not be read."
    public static let harnessEnvironmentProbeTimedOut = "Reading the login-shell environment timed out."
    public static let harnessEnvironmentOutputTooLarge = "The login shell produced too much startup output."
    public static let harnessEnvironmentInvalidOutput = "The login shell returned an invalid environment."
    public static let harnessEnvironmentUnknown = "The login-shell environment has a problem this version does not know."
    public static let cancel = "Cancel"
    public static let retry = "Retry"
    public static let taskMoveReason = "Moved on the workspace board"
    public static let editorConflict = "The file changed on disk while this draft was open."
    public static let editorConflictCompare = "Compare versions"
    public static let editorConflictOnDisk = "On disk"
    public static let editorConflictLoadingDisk = "Loading disk version"
    public static let editorConflictReturn = "Return to editing"
    public static let editorConflictEarlierLines = "Earlier lines"
    public static let editorConflictLaterLines = "Later lines"
    public static let editorConflictKeepDraft = "Keep my draft"
    public static let editorConflictUseDisk = "Use the disk version"
    public static let editorConflictWaiting = "Your draft is kept here and is not saved until you choose."
    public static let editorConflictChanged = "The draft or the file on disk changed. Choose again."
    public static let editorConflictNotTaken = "Your choice was not taken. Update Soyeht on the computer that holds this file."
    public static let editorNoFile = "The engine has no file for this editor tab."
    public static let editorFileNotText = "Binary file, can't be shown."
    public static let editorFileTooLarge = "This file is too large to open in the editor."
    public static let workspaceFolderGone = "This workspace's folder is gone:"
    public static let editorSaveMissing = "Couldn't save: this file was deleted from the disk. Save again to create it."
    public static let editorSaveDenied = "Couldn't save: permission denied. Fix the permissions, then save again."
    public static let editorSaveFull = "Couldn't save: the disk is full. Free some space, then save again."
    public static let editorSaveOther = "Couldn't save this file. The engine keeps trying; save again to retry now."
    public static let editorSaveAgain = "Save again"
    public static let editorNotConnected = "Not connected. Your changes are kept here."
    public static let editorNotConnectedCaretAway = "Not connected. Your changes are kept. Click in the text to type."
    public static let editorCommandNotDone = "Not connected. That command was not done. Your changes are kept here."
    public static let editorCommandUnanswered = "The engine did not answer. It may have done that command: check the text."
    public static let editorKeysNotTyped = "Not everything you typed was added, because the text around the caret could not be loaded. Click in the text and type again."
    public static let editorFindWaiting = "The engine has not answered yet."
    public static let editorEditsStale = "The file changed before your last changes were saved."
    public static let editorEditsPaused = "Typing is paused. Copy what you need first."
    public static let editorEditsPausedRetry = "Typing is paused. Try again, or copy what you need first."
    public static let editorEditsDiscard = "Discard mine, load current text"
    public static let editorEditsHeld = "Your last changes are not in the file yet."
    public static let editorEditsLostOnClose = "Its last changes are not saved and will be lost."
    public static let editorEditsLostWithPane = "An editor tab was closed before its last changes were saved:"
    public static let editorEditsFull = "Too much text is waiting for the connection. Typing comes back by itself once your changes are sent."
    public static let editorEditsFullSending = "Too much text is waiting to be sent. Typing comes back by itself once your changes are in the file."
    public static let editorEditsFullConflict = "Too much text is waiting for your choice. Typing comes back once you choose which version to keep."
    public static let editorEditsCloseOffline = "The last changes are not in the file yet, so it stays open. Close it again when Soyeht is connected and has sent them."
    public static let editorEditsCloseHeld = "The last changes are not in the file yet, so it stays open. Close it again once they are sent, or discard them first."
    public static let editorEditsCloseAgain = "The last changes are not in the file yet, so it stays open. Close it again to close it without them."
    public static let editorEditsCloseConflict = "The last changes are not in the file yet, so it stays open. Choose which version to keep first."
    public static let editorDiscardQuestion = "Discard your last changes?"
    public static let editorDiscardNote = "They are not in the file and cannot be brought back. Copy what you need first."
    public static let editorDiscardKeep = "Keep my changes"
    public static let editorDiscardFailed = "Nothing was discarded, because the current text could not be loaded. Check the connection and discard again."
    public static let unsentEditsNamed = "The last changes to {files} are not in the file yet."
    public static let unsentEditsMore = "{files} and {count} more"
    public static let quitUnsentQuestion = "Quit without your last changes?"
    public static let quitUnsentLoss = "Only Soyeht has them: quitting loses them, and they cannot be brought back."
    public static let quitUnsentKeep = "Keep Soyeht open"
    public static let quitUnsentConfirm = "Quit and lose the last changes"
    public static let machineRemoveUnsentLoss = "Removing the machine loses them."
    public static let machineChangeUnsentLoss = "Going on with the new engine loses them."
    public static let diagnosticsTitle = "Diagnostics"
    public static let diagnosticsSummary = "Copies a report of this Soyeht and its recent logs, with paths, names, addresses and tokens removed, to paste into a support message."
    public static let diagnosticsAction = "Copy diagnostics"
    public static let diagnosticsWorking = "Collecting diagnostics"
    public static let diagnosticsCopied = "Diagnostics copied. Paste them into your message."
    public static let diagnosticsFailed = "Soyeht could not collect the diagnostics."
    public static let diagnosticsUnavailable = "This copy of Soyeht has no diagnostics program."
    public static let keepAwakeModeOff = "Off"
    public static let keepAwakeModeAlways = "Always"
    public static let keepAwakeModeWhileWorking = "While an agent works"
    public static let keepAwakeAgentWorking = "Awake: an agent is working."
    public static let keepAwakeAgentIdle = "Idle: no agent is working."
    public static let keepAwakeStaysUntil = "Stays awake until {time}."
    public static let keepAwakeTitle = "Keep awake"
    public static let keepAwakeHelp = "Keep the computer awake for agents. The screen can still turn off."
    public static let keepAwakeLidNote = "Closing the lid of the computer Soyeht runs on may still put it to sleep."
    public static let keepAwakeBatteryNote = "On battery, a closed lid drains the charge and can heat up a bag."
    public static let keepAwakePausedFloor = "Paused: battery at {percent}%."
    public static let keepAwakePausedBatteryOnly = "Paused: running on battery."
    public static let keepAwakeBatteryFloorTitle = "On battery, keep awake down to"
    public static let keepAwakeBatteryFloorOnly = "Never on battery"
    public static let keepAwakeUnsupported = "This computer cannot be kept awake from Soyeht."
    public static let keepAwakeFailed = "Soyeht could not keep the computer awake. Try again."
    public static let keepAwakeNeedsApproval = "To keep running with the lid closed, approve Soyeht once in System Settings > General > Login Items."
    public static let keepAwakeApprove = "Open System Settings"
    public static let copyCode = "Copy code"
    public static let copiedCode = "Copied"
    public static let crashNoticeTitle = "Soyeht closed unexpectedly"
    public static let crashNoticeSummary = "A crash report was saved on this computer. Nothing was sent."
    public static let crashNoticeCopy = "Copy report"
    public static let crashNoticeDismiss = "Dismiss"
    public static let loginStartQuestion = "Keep Soyeht running in the background?"
    public static let loginStartSummary = "Soyeht's engine keeps your terminals and agents running when this window is closed, and starts when you log in."
    public static let loginStartLater = "You can turn it on later from Preferences."
    public static let loginStartTurnOn = "Turn on"
    public static let loginStartNotNow = "Not now"
    public static let tryAgain = "Try again"
    public static let ok = "OK"
    public static let appMoveQuestion = "Move Soyeht to Applications?"
    public static let appMoveSummary = "Soyeht's engine needs the app in your Applications folder so macOS remembers the permissions you give it. Soyeht copies itself there and opens again. If it runs from a disk image, you can eject the image afterwards."
    public static let appMoveAction = "Move to Applications"
    public static let appMoveMenu = "Move to Applications…"
    public static let appMoveExplanation = "The engine is off. It needs Soyeht in your Applications folder so macOS remembers its permissions."
    public static let appMoveReplaceQuestion = "Replace the app in Applications?"
    public static let appMoveReplaceSummary = "Soyeht is already in Applications. The old copy goes to the Trash."
    public static let appMoveReplace = "Replace"
    public static let appMoveFailedTitle = "Soyeht could not move itself"
    public static let appMoveFailedLater = "The engine stays off until Soyeht is in Applications. You can drag it there yourself, or choose Move to Applications again."
    public static let appMoveRelaunchFailedTitle = "Soyeht is now in Applications"
    public static let appMoveRelaunchFailed = "Soyeht was moved to Applications but could not open there. Open it from Applications."
    public static let appMoveNotThisApp = "This copy is not the app Soyeht expected, so nothing was changed."
    public static let appMoveAnotherApp = "A different app with the same name is in Applications. Soyeht did not touch it."
    public static let appMoveNoWritableFolder = "Neither the Applications folder nor your own Applications folder can be written to."
    public static let appMoveChanged = "Applications changed while Soyeht was moving. Nothing was replaced."
    public static let appMoveNotFinished = "The copy did not finish. The app that was there is unchanged."
    public static let appMoveNotSigned = "The copy is not signed like this app, so it was not installed. The app that was there is unchanged."
    public static let appMoveAlreadyThere = "This is the copy that is in Applications. Open it from there."
    public static let appMoveRunning = "Soyeht is running from Applications. Quit it there, then move this copy."
    public static let appMoveCopyLocked = "A copy of Soyeht is already in Applications and cannot be replaced from this account. Remove it, or open that copy."
    public static let appMoveOldInTrash = "The old copy of Soyeht is in the Trash and could not be put back. Drag it from the Trash to Applications to restore it."
    public static let uninstallMenu = "Uninstall Soyeht…"
    public static let uninstallSectionSummary = "Removes Soyeht from this computer. You choose whether your data stays."
    public static let uninstallTitle = "Uninstall Soyeht?"
    public static let uninstallSummary = "Soyeht stops, which ends the terminals and agents running now, and it no longer starts when you log in."
    public static let uninstallKeepSummary = "Keep my data leaves your workspaces, conversations, settings and project folders on this computer."
    public static let uninstallDeleteSummary = "Delete my data removes the workspaces, transcripts, settings, logs and everything else Soyeht saved there. It cannot be undone."
    public static let uninstallProjectsKept = "Delete my data keeps the project folders Soyeht made. They are in:"
    public static let uninstallProjectsCount = "Folders there:"
    public static let uninstallSessionsCount = "Terminals and agents open now:"
    public static let uninstallDeleteProjects = "Delete my data also removes my project folders"
    public static let uninstallDeleteProjectsNote = "Those folders and every file in them are removed. It cannot be undone."
    public static let uninstallDeleteMacNote = "On this Mac it also removes the app's settings, the logins of its web panes, the saved voice provider keys, the access to your paired machines and the downloaded dictation models."
    public static let uninstallMacOldModelsNote = "Dictation models an earlier build saved in ~/Library/Caches/qwen3-speech stay there."
    public static let uninstallMacAppNote = "The app then moves to the Trash."
    public static let uninstallAppImageNote = "Afterwards, delete the AppImage file you downloaded."
    public static let uninstallPackageNote = "Afterwards, remove the soyeht package in your software app, or with: sudo apt remove soyeht"
    public static let uninstallProgramsNote = "The program files stay where they are. Delete their folder yourself afterwards."
    public static let uninstallHeading = "Uninstall"
    public static let uninstallOtherWindow = "Another Soyeht window is open, so nothing was changed. Close it and try again. Its process id:"
    public static let uninstallUnregisterHelperFlag = "--unregister-power-helper"
    public static let uninstallKeep = "Keep my data"
    public static let uninstallDelete = "Delete my data"
    public static let uninstallWorking = "Uninstalling…"
    public static let uninstallNotStarted = "Soyeht could not start the uninstall. Nothing was changed."
    public static let uninstallFailedTitle = "Soyeht was not fully uninstalled"
    public static let uninstallStillOpen = "Soyeht was still open, so nothing was changed. Quit it and try again."
    public static let uninstallFailed = "Soyeht could not finish uninstalling. Open Soyeht and try again."
    public static let uninstallPartly = "The uninstall stopped part way: Soyeht may no longer start when you log in. Open Soyeht and try again."
    public static let uninstallPartlyData = "Some of your data may already be removed."
    public static let uninstallLeftBehind = "Soyeht was uninstalled, but some of what it kept could not be removed:"
    public static let uninstallAppLeft = "Soyeht was uninstalled, but its app could not be removed. Remove it yourself."
    public static let uninstallSkipped = "Soyeht was uninstalled, but some of what the Mac app kept was not removed."
    public static let uninstallStillListed = "Soyeht was uninstalled. These computers did not answer and still list this one, until you revoke it there:"
    public static let uninstallMachinesLeft = "But these computers had already removed this one from their list, so pair them again to use them:"
    public static let uninstallLog = "Details are in this file:"
    public static let uninstallDoneTitle = "Soyeht was uninstalled"
    public static let uninstallDoneKept = "Your data stays on this computer."
    public static let uninstallDoneDeleted = "Your data was removed."
    public static let uninstallMachinesMore = "and {n} more"
    public static let uninstallMachinesMaybeLeft = "Computers paired with this one may already have removed it from their list. Pair them again if they do not connect."
    public static let pushNeedsYouTitle = "An agent needs you"
    public static let pushNeedsYouBody = "Open Soyeht to see what it asks."
    public static let projectTrustTitle = "Trust this folder?"
    public static let projectTrustSummary = "Trusting a folder lets Soyeht run what the folder contains. Language servers read its build files, which can run programs. Keep it restricted if you do not know where it came from."
    public static let projectTrustTrust = "Trust folder"
    public static let projectTrustRestrict = "Keep restricted"
    public static let projectTrustRestrictedNote = "This folder is restricted: language servers run with code execution off, or do not start."
    public static let projectTrustFailed = "Soyeht could not save this choice."
    public static let projectTrustRefusedRestricted = "Soyeht cannot record your answer here, so this folder stays restricted."
    public static let projectTrustRefusedTrusted = "Soyeht cannot record your answer here, so this folder stays trusted."
    public static let projectTrustStateTrusted = "Trusted"
    public static let projectTrustStateRestricted = "Restricted"
    public static let projectTrustTrustedNote = "This folder is trusted: language servers may run its build files."
    public static let projectTrustChipHelp = "Click to review whether this folder is trusted."
    public static let permissionChipHelp = "Permission mode: how much the agent may do without asking. Click to change it."
    public static let permissionFullAccessNote = "Full access: the agent runs every action without asking."
    public static let privacyTitle = "Privacy"
    public static let privacyNoTelemetry = "Soyeht sends no telemetry. It has no account, no analytics and no advertising."
    public static let privacyLocal = "Your workspaces, terminals and conversations stay on this computer, in Soyeht's own data folder. Each app keeps its own preferences on this computer too."
    public static let privacyListening = "By default the engine accepts connections only from this computer and from your own Tailscale network, never from your local network or the internet."
    public static let privacyNetworkHeading = "What uses the network"
    public static let privacyNetworkUpdates = "The update check: once a day Soyeht asks GitHub for a small signed file and sends no identifier. You can turn it off in Preferences."
    public static let privacyNetworkModels = "Models: voice, dictation and avatar face models are downloaded only after you ask for them, with an Install button or, for the face models, soyeht avatar models install."
    public static let privacyNetworkUsage = "Usage meters: each agent's usage page is asked with the sign-in that agent keeps on this computer. On macOS, when that sign-in is missing or is refused, your browser's sign-in to claude.ai or cursor.com may be used instead."
    public static let privacyNetworkAdapters = "Agent packages: the first time a pane starts a built-in agent, Soyeht fetches that agent's pinned adapter package from the public package registry through npm, npx or uvx, with no Install button."
    public static let privacyNetworkSpeech = "Apple speech: on the Mac, iPhone and iPad, dictation and voice use Apple's speech recognition, which works on this device when your language supports it and otherwise may send the audio to Apple's servers."
    public static let privacyNetworkSpeechDesktop = "Voice: on Windows and Linux, what you say is turned into words on this computer by the Whisper model you installed, or by a cloud provider you add yourself. Dictation is not available there."
    public static let privacyNetworkAgents = "Agents: each agent talks to its own provider under your own account. Soyeht does not relay it."
    public static let privacyNetworkProviders = "Providers you add yourself: a cloud speech or image provider gets only what you send it, under your own key. None is built in."
    public static let privacyNetworkWeb = "Web panes load the pages you open."
    public static let privacyCrashes = "Crash reports are written on this computer and are never sent. You choose whether to copy one into an issue."
    public static let privacyLicence = "Soyeht is open source under the Apache License 2.0."
    public static let privacyPlatforms = "It runs on macOS, Windows and Linux. The iPhone and iPad app is a companion to a computer that runs Soyeht."
    public static let privacyPolicyPointer = "The full policy is PRIVACY.md in github.com/soyeht/soyeht."
    public static let updateSoyeht = "This app and the computer speak different versions of Soyeht. Update Soyeht on the older one."
    public static let pairingCodeTitle = "Type this code on your computer"
    public static let pairingCodeInstruction = "Open Soyeht on your computer, choose Pair a phone and type the code there. The computer shows the same code beside the request:"
    public static let pairingCodeMismatch = "If it shows another one, or none, tap Cancel."
    public static let pairingCodeRefused = "The code was not accepted. Start again on the computer."
    public static let pairingUnavailable = "This computer cannot pair a phone yet."
    public static let deviceRevoked = "The computer no longer accepts this device."
    public static let deviceConnectionLimit = "This device has too many connections open to the computer. Soyeht keeps trying."
    public static let machineNeedsLogin = "SSH could not sign in to this machine without asking you something. Sign in once in a terminal with the command below, then try again."
    public static let machineHostKey = "SSH does not know this machine's key, or the key has changed. Connect once in a terminal with the command below and check it, then try again."
    public static let machineNotInstalled = "Soyeht is not installed on this machine."
    public static let machineNotRegistered = "Soyeht is installed on this machine but not set up to start. Run this there once:"
    public static let machineNotRegisteredCommand = "soyeht service install"
    public static let machineNotStarted = "Soyeht's engine did not start on this machine."
    public static let machineRefused = "Soyeht's engine on this machine refused the connection."
    public static let machineFailed = "Soyeht on this machine could not open the connection."
    public static let machineSshUnusable = "SSH on this computer could not start: its configuration has an error, or the program is missing."
    public static let machineVersion = "This machine runs a version of Soyeht that this app cannot speak to. Update Soyeht on both."
    public static let machineUnreachable = "This machine cannot be reached. Soyeht keeps trying."
    public static let machineAway = "Its workspaces and panes open here once it is connected."
    public static let engineConnecting = "Connecting to the engine…"
    public static let machineNotSoyeht = "This machine answered with something that is not Soyeht."
    public static let machineEngineChanged = "The Soyeht on this machine is not the one this app knew: it was set up again, or another machine answered. Nothing kept for the old one is used until you confirm."
    public static let machineEngineChangedConfirm = "Use this machine"
    public static let machineSameEngine = "This is the same Soyeht as another machine in your list."
    public static let machineLingerWarning = "Programs on this machine stop when you log out of it. To keep them running, an administrator runs this there once:"
    public static let machineLingerCommand = "sudo loginctl enable-linger \"$USER\""
    public static let machineLingerCommandFor = "sudo loginctl enable-linger --"
    public static let machineRevoked = "This computer's access to this machine was revoked there. Pair again to use it."
    public static let machineNotPairedEngine = "The engine that answered is not the one this computer paired with. Soyeht keeps trying."
    public static let machineNoTailnet = "Tailscale is not connected on this computer."
    public static let machineSignedAppOnly = "On a Mac this is done in its own Soyeht app. Do it there, or pair this computer with that Mac."
    public static let machineNoWebPane = "A web pane opens on the machine itself. This window cannot show one from another machine yet."
    public static let machineFolderNotChoosable = "A folder of another machine cannot be chosen here yet."
    public static let folderPickerTitle = "Choose a folder"
    public static let folderPickerMachine = "On {machine}"
    public static let folderPickerUp = "Up"
    public static let folderPickerChoose = "Choose"
    public static let folderPickerHint = "Enter opens a folder. {shortcut} chooses the one shown."
    public static let folderPickerHintEmpty = "{shortcut} chooses this folder."
    public static let folderPickerLoading = "Reading folders…"
    public static let folderPickerEmpty = "No folders here."
    public static let folderPickerCut = "Not every folder here is listed."
    public static let folderPickerGone = "This folder is no longer there."
    public static let folderPickerUnreadable = "This folder cannot be read."
    public static let folderPickerFailed = "The folders of this machine could not be read."
    public static let folderPickerNoAnswer = "This folder took too long to read."
    public static let folderPickerNoAnswerMacos = "The machine did not answer. It may be asking for permission on its own screen."
    public static let machineLocalAddress = "This address is on that machine, not on this computer."
    public static let machineLinkNotOpened = "This link was not opened. From another machine, only a web or mail address that can be checked opens here."
    public static let machineRemoveStillListed = "This computer stays in that machine's list of devices until it is revoked there."
    public static let machineListUnreadable = "The list of saved machines could not be read, so none is shown. The file was not changed."
    public static let machineNotSaved = "This computer could not save the machine, so it was not added."
    public static let machineRemoveWaitsADay = "After you remove it, this computer cannot pair with that machine again for 24 hours."
    public static let machineRemoveMoveOpen = "A move from this machine is not over. Finish it or cancel it first, then remove the machine."
    public static let machineRemoveMoveAway = "A move that began on this machine is still open. After you remove the machine, the move can only be finished or cancelled at that computer."
    public static let deviceKindPhone = "phone"
    public static let deviceKindTablet = "tablet"
    public static let deviceKindComputer = "computer"
    public static let pairingFullControl = "This device will be able to do everything you can do at this computer."
    public static let moveMenu = "Move to…"
    public static let moveNoComputers = "Add another computer to move a session to it."
    public static let moveThisComputer = "this computer"
    public static let moveAnotherComputer = "another computer"
    public static let moveChecking = "Checking…"
    public static let moveReady = "Ready"
    public static let moveCheckFailed = "{machine} did not answer."
    public static let moveTitle = "Move this session"
    public static let moveSheetMachine = "Computer"
    public static let moveSheetProject = "Project on {machine}"
    public static let moveDataNotice = "The conversation and the changed files go to {machine}, over the connection you already use to reach it."
    public static let moveContinueAfter = "After the move"
    public static let moveContinue = "Continue the work"
    public static let moveWait = "Wait for me"
    public static let moveStopTurn = "Stop the turn and move"
    public static let moveTrustNotice = "This copy will be trusted on {machine}, like the folder it comes from."
    public static let moveButton = "Move"
    public static let moveProgressStopping = "Stopping the agent"
    public static let moveProgressPacking = "Packing the work"
    public static let moveProgressSending = "Sending {done} of {total}"
    public static let moveProgressCloning = "Cloning the project on {machine}"
    public static let moveProgressUnpacking = "Setting it up on {machine}"
    public static let moveProgressStarting = "Starting the agent"
    public static let moveDone = "Moved to {machine}."
    public static let moveRecord = "Moved to {machine}, {time}"
    public static let moveOpenThere = "Open there"
    public static let moveBringBack = "Bring it back"
    public static let moveArrived = "Moved here from {machine}, {time}"
    public static let moveArrivedNoTime = "Moved here from {machine}"
    public static let moveAgoNow = "just now"
    public static let moveAgo = "{duration} ago"
    public static let moveUnfinished = "A move to {machine} didn't finish."
    public static let moveFinish = "Finish"
    public static let moveCancelMove = "Cancel the move"
    public static let moveClose = "Close"
    public static let moveCancelled = "The move was cancelled."
    public static let moveNothingLost = "Nothing was lost: the session is still here."
    public static let moveForced = "The session was released here. If {machine} had started it, it is still running there."
    public static let moveDifferentOrigin = "{machine} has a project with a different origin: {origin}. If it is the same project, choose it."
    public static let moveSameProject = "This is the same project"
    public static let moveFacts = "{changed} changed files, {new} new files, {size}"
    public static let moveMemoryNative = "The conversation continues with its own memory"
    public static let moveMemoryPackage = "The last {count} messages are handed over"
    public static let moveStaysIgnored = "{count} ignored files stay here"
    public static let moveStaysLarge = "{name} is too large and stays here"
    public static let moveStaysSecret = "{name} may hold a secret and stays here"
    public static let moveTryAgain = "Try again"
    public static let moveForce = "Release it here anyway"
    public static let movePausedCopying = "The move to {machine} stopped part of the way."
    public static let movePausedNowhere = "The session left {source}, but {machine} did not start it."
    public static let movePausedCannotFinish = "This move cannot be finished from here. You can cancel it."
    public static let movePausedCancelling = "{machine} did not answer the cancel, so the move is not undone there yet."
    public static let movePausedCancellingHere = "{source} did not answer the cancel, so the move is not undone yet."
    public static let movePausedCommitting = "{source} is still finishing the move to {machine}. Cancel the move again in a moment."
    public static let movePausedSourceAway = "{source} is not answering. You can close this: the move stays as it is, and it is shown here again when {source} answers."
    public static let movePausedComputerGone = "This window does not reach the Soyeht this move went to, on {machine}. You can close this: the move stays open on {source}, and this pane still offers to end it."
    public static let moveNotInWindow = "The Soyeht this session moved to, on {machine}, is not in this window. You can release the session here."
    public static let moveReleaseQuestion = "If {machine} started the session, it is still running there. Releasing it here starts it again on {source}."
    public static let moveReleaseKeep = "Keep it as it is"
    public static let moveReleaseIn = "It is too soon to release this session on {source}. You can do it in {duration}."
    public static let moveBringBackNeedsComputer = "Bring it back needs {machine}, which this window does not reach."
    public static let moveOpenThereNotYet = "A session on {machine} can't be opened from here yet."
    public static let moveWaitingSource = "Waiting for {source} to finish the move."
    public static let moveWaitingTarget = "Waiting for {machine} to finish."
    public static let moveUnreachable = "{machine} is not answering. Soyeht keeps trying."
    public static let moveSourceSilent = "{source} isn't answering. The session hasn't moved."
    public static let moveCloneIt = "Clone it there"
    public static let movePushIt = "Push the branch"
    public static let movePushing = "Pushing the branch to its origin"
    public static let movePushBusy = "The branch is still being pushed. Try again in a moment."
    public static let moveRefusalEngineTooOld = "{machine} runs a version of Soyeht that can't receive a session. Update it there."
    public static let moveRefusalRepositoryNotFound = "{machine} doesn't have this project open. Open it there first, then move."
    public static let moveRefusalNoOrigin = "This project has no origin remote, so Soyeht can't tell whether {machine} has the same one."
    public static let moveRefusalBaseMissing = "{machine} can't get the commits this branch is built on. Push the branch from {source}, then move."
    public static let moveRefusalHarnessNotInstalled = "{harness} isn't installed on {machine}. Set it up there, then move."
    public static let moveRefusalHarnessNeedsLogin = "{harness} isn't signed in on {machine}. Sign in there. Logins never travel with a session."
    public static let moveRefusalFolderNotTrusted = "You haven't trusted this folder on {machine} yet. Trust it there, then move."
    public static let moveRefusalNoSpace = "{machine} doesn't have room for this move."
    public static let moveRefusalUnsafePath = "A file in this move can't exist on {machine} ({name}): it would be written outside the project, or its name collides with another or is not allowed there. Nothing was changed."
    public static let moveRefusalTooManyMoves = "{machine} is busy with other moves. Wait for one to finish."
    public static let moveRefusalNotAnAgentPane = "In a terminal, the conversation belongs to the program that runs there."
    public static let moveRefusalNoRepository = "This agent isn't working in a git project, so there is no branch to move."
    public static let moveRefusalDetachedHead = "This project isn't on a branch. Check out a branch, then move."
    public static let moveRefusalNoCommits = "This project has no commits yet, so there is no branch to move."
    public static let moveRefusalGitBusy = "A {operation} is in progress here. Finish or abort it, then move."
    public static let moveRefusalConflicts = "Some files have unresolved conflicts. Resolve them, then move."
    public static let moveRefusalNestedRepository = "{folder} is a separate git project inside this one. Soyeht can't move its files."
    public static let moveRefusalSubmoduleUnpushed = "The submodule {name} has work that isn't pushed. Push it, then move."
    public static let moveRefusalLfsUnpushed = "Some large files managed by Git LFS aren't pushed. Push them, then move."
    public static let moveRefusalTooLarge = "This move is {size}, and a move carries up to {limit}. Push the branch and move again, or commit less."
    public static let moveRefusalTurnRunning = "The agent is working. Stop its turn and move, or wait until it finishes."
    public static let moveRefusalOwnsTask = "This agent owns a task on the board. Release the task first."
    public static let moveRefusalHasHelpers = "This agent has helpers running. Let them finish or stop them first."
    public static let moveRefusalChangedSincePrepare = "Files changed while the session was moving, so it stayed here. Try again."
    public static let moveRefusalAlreadyMoving = "This session is already being moved."
    public static let moveRefusalAlreadyMoved = "This session already moved to {machine}."
    public static let moveRefusalPushFailed = "The branch could not be pushed. Check that {source} can reach the origin with its own access, and that origin has not moved the branch elsewhere, then try again."
    public static let moveRefusalCloneFailed = "{machine} couldn't clone the project. Check that it can reach the origin with its own access, then move."
    public static let moveRefusalLeaseRunning = "It is too soon to release this session by force: {machine} may still be starting it. Try again in a few minutes."
    public static let moveRefusalOther = "This session can't be moved right now."
    public static let moveWarningFolderShared = "Another pane works in this folder. Its changes after the move starts do not travel."
    public static let moveWarningModelNotOffered = "{machine} doesn't offer the model this session used, so the agent uses its own default."
    public static let moveWarningEffortNotOffered = "{machine} doesn't offer the effort this session used, so the agent uses its own default."
    public static let moveWarningModeNotCarried = "Permissions are back to {mode} on {machine}. Change them here if you want more."
    public static let moveWarningWorktreeUntrusted = "This folder isn't trusted on {machine} yet, so its language features stay off until you trust it there."
    public static let moveWarningBranchInUse = "Arrived on the branch {branch} because {original} is in use here."
    public static let moveWarningLfsPointers = "Some files are Git LFS pointers. Check the server with git lfs env here, then run git lfs pull to fetch them."
    public static let moveWarningLfsPointersFrom = "Some files are Git LFS pointers. The moved project's .lfsconfig names {name} as their server. Check with git lfs env here before running git lfs pull."
    public static let clientNameMac = "mac"
    public static let clientNameMacDev = "mac-dev"
    public static let clientNameIphone = "iphone"
    public static let clientNameIphoneDev = "iphone-dev"
    public static let clientNameDesktop = "desktop"
    public static let clientNameDesktopDev = "desktop-dev"
    public static let clientNameAndroid = "android"
    public static let clientNameAndroidDev = "android-dev"
    public static let usageBandWarningFrom: Double = 0.5
    public static let usageBandDangerAbove: Double = 0.8
    public static let contextBandWarningAbove: Double = 0.75
    public static let contextBandDangerAbove: Double = 0.9
    public static let usageRingLastKnownArcOpacity: Double = 0.45
    public static let usageRingUnavailableOpacity: Double = 0.46
    public static let usageWindowWeeklyKeyword = "week"
    public static let windowMarksFolder = "windows"
    public static let windowMarksProgram = "soyeht-desktop"
    public static let savedMachinesFile = "machines.json"
    public static let savedMachinesLeaveMs = 5000
    public static let savedMachinesLeaveSeconds: Double = 5.0
    public static let crashReportsFolder = "crashes"
    public static let crashReportsIncomingPrefix = "incoming-"
    public static let responseAttachmentsTransfers = 4
    public static let responseAttachmentsBytes = 4194304
    public static let responseAttachmentsAgeMs = 30000
    public static let responseAttachmentsAgeSeconds: Double = 30.0
    public static let packageFetchAttempts = 4
    public static let packageFetchRetryBaseMs = 2000
    public static let packageFetchRetryBaseSeconds: Double = 2.0
    public static let editorPrefetchLines = 160
    public static let editorPageLeadDivisor = 4
    public static let editorTabWidth = 4
    public static let editorTabHistory = 64
    public static let editorSaveAttempts = 30
    public static let editorSaveRetryMs = 100
    public static let editorSaveRetrySeconds: Double = 0.1
    public static let editorIndentUnit = "    "
    public static let editorIndentOpeners = "{[("
    public static let writingCountStillMs = 240
    public static let writingCountStillSeconds: Double = 0.24
    public static let writingCountEveryMs = 1000
    public static let writingCountEverySeconds: Double = 1.0
    public static let voiceFrameMs = 32
    public static let voiceFrameSeconds: Double = 0.032
    public static let voiceSampleRate = 16000
    public static let voiceTurnWindowSeconds = 8
    public static let voiceStartThreshold: Double = 0.5
    public static let voiceEndThreshold: Double = 0.35
    public static let voiceEndOfTurnThreshold: Double = 0.5
    public static let voiceLevelWindowMs = 32
    public static let voiceLevelWindowSeconds: Double = 0.032
    public static let voiceSpeechStartMs = 96
    public static let voiceSpeechStartSeconds: Double = 0.096
    public static let voicePreRollMs = 320
    public static let voicePreRollSeconds: Double = 0.32
    public static let voiceHistoryMs = 2000
    public static let voiceHistorySeconds: Double = 2.0
    public static let voiceSilenceMs = 350
    public static let voiceSilenceSeconds: Double = 0.35
    public static let voiceIncompleteSilenceMs = 2000
    public static let voiceIncompleteSilenceSeconds: Double = 2.0
    public static let voiceFinalizeTimeoutMs = 3000
    public static let voiceFinalizeTimeoutSeconds: Double = 3.0
    public static let voiceBufferedFinalizeMsPerAudioSecond = 500
    public static let voiceBargeInMs = 350
    public static let voiceBargeInSeconds: Double = 0.35
    public static let voiceProbeTimeoutMs = 1500
    public static let voiceProbeTimeoutSeconds: Double = 1.5
    public static let voiceHalfDuplexTailMs = 300
    public static let voiceHalfDuplexTailSeconds: Double = 0.3
    public static let voiceStartDeadlineMs = 5000
    public static let voiceStartDeadlineSeconds: Double = 5.0
    public static let voiceWatchdogMs = 3000
    public static let voiceWatchdogSeconds: Double = 3.0
    public static let voiceFirstBufferMs = 10000
    public static let voiceFirstBufferSeconds: Double = 10.0
    public static let voiceOutputTickMs = 16
    public static let voiceOutputTickSeconds: Double = 0.016
    public static let voiceEnergyMarginDb: Double = 6.0
    public static let voiceEnergySpanDb: Double = 12.0
    public static let voiceEnergyRiseDb: Double = 0.05
    public static let voiceEnergySilenceDb: Double = -60.0
    public static let voiceKokoroGapSeconds: Double = 0.12
    public static let voiceSpeechSpeedMin: Double = 0.25
    public static let voiceSpeechSpeedMax: Double = 4.0
    public static let voiceCloudPromptMaxChars = 600
    public static let voiceCloudMaxResponseBytes = 16777216
    public static let voiceCloudDeadlineBaseSeconds = 120
    public static let voiceCloudUploadBytesPerSecond = 65536
    public static let voiceCloudDeadlineCeilingSeconds = 3600
    public static let voiceCloudIdleSeconds = 60
    public static let voiceCloudMaxRecordingSeconds = 600
    public static let voiceCloudDefaultLanguages = "en-US|pt-BR|es-ES|fr-FR|de-DE|it-IT|ja-JP|ko-KR|zh-CN"
    public static let voiceContinuers = "mhm|mmm|mm hmm|uh huh|hmm|aham|uhum"
    public static let voiceScriptsWithoutBlanks = "1000-109F|1780-17FF|0E00-0EFF|3040-30FF|3400-4DBF|4E00-9FFF|F900-FAFF|20000-2A6DF"
    public static let voiceSentenceMinChars = 16
    public static let voiceSentenceMaxChars = 240
    public static let voiceSentenceStops = ".!?…"
    public static let voiceSentenceWideStops = "。！？"
    public static let voiceSentenceClosers = "\"')]”’»」』）"
    public static let voiceSentenceAbbreviations = "mr.|mrs.|ms.|dr.|prof.|st.|sr.|sra.|dra.|av.|vs.|e.g.|i.e."
    public static let voicePictographs = "1F000-1FAFF|2190-21FF|2300-23FF|2600-27BF|2900-297F|2B00-2BFF|20E3|200D|FE0F"
    public static let voiceAddressPrefixes = "http://|https://|www."
    public static let voiceAddressOpeners = "([{<\"'"
    public static let voiceRepliesRemembered = 64
    public static let avatarStepsPerSecond = 30
    public static let avatarSpeakingStepsPerSecond = 60
    public static let avatarIdleStepsPerSecond = 10
    public static let avatarSettleMs = 1500
    public static let avatarSettleSeconds: Double = 1.5
    public static let watchVersion = 1
    public static let watchMinVersion = 1
    public static let watchIdChars = 128
    public static let watchSessionChars = 64
    public static let watchCodecsMax = 8
    public static let watchCodecChars = 16
    public static let watchTimingKindChars = 16
    public static let watchMessageBytes = 49152
    public static let watchSpeechChunkBytes = 32768
    public static let watchSpeechBytes = 786432
    public static let watchSpeechSampleRate = 16000
    public static let watchSpeechChunkWaitMs = 5000
    public static let watchSpeechChunkWaitSeconds: Double = 5.0
    public static let watchSentencesAhead = 2
    public static let watchTimingsMax = 64
    public static let watchReplyChars = 600
    public static let watchReplyIntervalMs = 250
    public static let watchReplyIntervalSeconds: Double = 0.25
    public static let watchPromptChars = 2000
    public static let watchNameChars = 64
    public static let watchWorkspacesMax = 64
    public static let watchNoticeChars = 160
    public static let watchAskTitleChars = 120
    public static let watchAskDetailChars = 300
    public static let watchAskOptionsMax = 4
    public static let watchAskOptionChars = 40
    public static let watchKeepAliveMs = 10000
    public static let watchKeepAliveSeconds: Double = 10.0
    public static let watchIdleMs = 30000
    public static let watchIdleSeconds: Double = 30.0
    public static let watchPeersMax = 4
    public static let watchPromptsRemembered = 16
    public static let watchFaceFilesMax = 65
    public static let watchFaceBytes = 9437184
    public static let watchFacePathBytes = 96
    public static let watchFaceMaxSide = 256
    public static let watchFaceIdleMs = 66
    public static let watchFaceIdleSeconds: Double = 0.066
    public static let watchFaceSpeakingMs = 33
    public static let watchFaceSpeakingSeconds: Double = 0.033
    public static let watchFaceHeightShare: Double = 0.6
    public static let remoteSshConnectSeconds = 10
    public static let remoteSshAliveSeconds = 15
    public static let remoteSshAliveMisses = 4
    public static let remoteBridgeGreeting = "soyeht-connect 1"
    public static let remoteBridgeCommand = "exec sh -c 'PATH=\"$PATH:$HOME/.local/bin\" exec soyeht connect --start'"
    public static let racePromptChars = 40
    public static let raceMinHarnesses = 2
    public static let raceMaxHarnesses = 4
    public static let raceLabelPrefix = "race: "
    public static let raceTitleSeparator = " · "
    public static let raceMustNotChange = "Nothing outside what the prompt asks for."
    public static let raceCancelReason = "Another harness was kept."
    public static let permissionFullAccessKind = "full_access"
    public static let movePartsInFlight = 2
    public static let movePartRetries = 3
    public static let movePartPauseMs = 500
    public static let movePartPauseSeconds: Double = 0.5
    public static let moveProgressMs = 250
    public static let moveProgressSeconds: Double = 0.25
    public static let moveForceReleaseAfterMs = 120000
    public static let moveForceReleaseAfterSeconds: Double = 120.0
    public static let moveCommitWaitMs = 30000
    public static let moveCommitWaitSeconds: Double = 30.0
    public static let moveRetryPauseMs = 1000
    public static let moveRetryPauseSeconds: Double = 1.0
    public static let moveUpdateWaitMs = 1000
    public static let moveUpdateWaitSeconds: Double = 1.0

    /// The harnesses whose question dialogs the engine reports (contract 28, section 7).
    public static let renderedDialogHarnesses = ["registry.claude-acp", "registry.codex-acp"]
    /// Image types that claude-agent-acp and codex-acp forward as model input and that both
    /// providers accept; any other image is linked.
    public static let inlineImageTypes = ["image/png", "image/jpeg", "image/gif", "image/webp"]
}

/// The palette role a pane state's dot is colored from; each client resolves the role.
public enum StateDot: String, Sendable, CaseIterable {
    case success, accent, warning, muted, secondary
}

extension PaneState {
    /// Whether an agent in this state is in the middle of a turn: it can be stopped, what
    /// is typed is queued, and the header counts the time.
    public var isTurnRunning: Bool {
        switch self {
        case .working, .waiting_for_you, .cancelling, .no_signal: true
        default: false
        }
    }

    /// The role of the state's dot.
    public var dot: StateDot {
        switch self {
        case .starting: .secondary
        case .working: .success
        case .idle: .success
        case .waiting_for_you: .accent
        case .cancelling: .secondary
        case .no_signal: .warning
        case .recovering: .secondary
        case .dead: .muted
        case .unknown: .muted
        }
    }
}

/// A pane action with a keyboard shortcut, the same on every client: Command and Shift on the
/// Mac, Control and Shift elsewhere.
public enum PaneShortcut: String, Sendable, CaseIterable {
    case splitRight, splitDown, focusLeft, focusRight, focusUp, focusDown, nextPane, previousPane, newPane, closePane, zoomPane, nextWorkspace, previousWorkspace

    /// The key with no modifier held: one character, or `left`, `right`, `up` or `down`.
    public var key: String {
        switch self {
        case .splitRight: "\\"
        case .splitDown: "-"
        case .focusLeft: "left"
        case .focusRight: "right"
        case .focusUp: "up"
        case .focusDown: "down"
        case .nextPane: "]"
        case .previousPane: "["
        case .newPane: "n"
        case .closePane: "w"
        case .zoomPane: "z"
        case .nextWorkspace: "pagedown"
        case .previousWorkspace: "pageup"
        }
    }

    /// The character the key types with Shift held (the key itself when Shift changes nothing).
    public var typed: String {
        switch self {
        case .splitRight: "|"
        case .splitDown: "_"
        case .focusLeft: "left"
        case .focusRight: "right"
        case .focusUp: "up"
        case .focusDown: "down"
        case .nextPane: "}"
        case .previousPane: "{"
        case .newPane: "n"
        case .closePane: "w"
        case .zoomPane: "z"
        case .nextWorkspace: "pagedown"
        case .previousWorkspace: "pageup"
        }
    }

    /// The key as a menu names it: `|`, `-`, `Left`, `N`.
    public var label: String {
        switch self {
        case .splitRight: "|"
        case .splitDown: "-"
        case .focusLeft: "Left"
        case .focusRight: "Right"
        case .focusUp: "Up"
        case .focusDown: "Down"
        case .nextPane: "]"
        case .previousPane: "["
        case .newPane: "N"
        case .closePane: "W"
        case .zoomPane: "Z"
        case .nextWorkspace: "Page Down"
        case .previousWorkspace: "Page Up"
        }
    }
}

extension ClientPolicy {
    /// The character an editor types after `opening` to close the pair, when it closes one
    /// (brackets and quotes).
    public static func editorClosing(_ opening: String) -> String? {
        switch opening {
        case "(": ")"
        case "[": "]"
        case "{": "}"
        case "\"": "\""
        case "'": "'"
        default: nil
        }
    }

    /// Whether `typed` is a character that closes a pair (a closing bracket or a quote), so
    /// typing it over the same character already there steps over it.
    public static func editorClosesPair(_ typed: String) -> Bool {
        switch typed {
        case ")", "]", "}", "\"", "'": true
        default: false
        }
    }
}

/// The palette role a syntax highlight is colored from; each client resolves the role.
public enum HighlightRole: String, Sendable, CaseIterable {
    case accent, syntaxType, warning, muted, success, ink
}

extension HighlightKind {
    /// The role of the highlight's color.
    public var role: HighlightRole {
        switch self {
        case .keyword: .accent
        case .string: .success
        case .comment: .muted
        case .number: .warning
        case .type: .syntaxType
        case .function: .accent
        case .property: .ink
        case .operator: .accent
        case .punctuation: .ink
        case .constant: .warning
        case .variable: .ink
        }
    }
}

extension UsageProvider {
    /// The name the clients show for the provider.
    public var displayName: String {
        switch self {
            case .claude: "Claude"
            case .codex: "Codex"
            case .cursor: "Cursor"
            case .opencode: "OpenCode"
            case .antigravity: "Antigravity"
        }
    }

    /// The provider whose meter reads a harness: the first rule of `usageHarnesses` whose text the
    /// harness id holds, whatever the case.
    public init?(harnessId: String) {
        let id = harnessId.lowercased()
        let rules: [(String, UsageProvider)] = [
            ("claude", .claude),
            ("codex", .codex),
            ("cursor", .cursor),
            ("opencode", .opencode),
            ("antigravity", .antigravity),
        ]
        guard let rule = rules.first(where: { id.contains($0.0) }) else { return nil }
        self = rule.1
    }
}

extension ConfigOption {
    // A selector has a role when its category (its id when it has none) names it.
    /// Whether this option is the agent's model selector.
    public var isModel: Bool { (category ?? id) == "model" }

    /// Whether this option is the agent's effort selector.
    public var isEffort: Bool { (category ?? id) == "thought_level" || id == "effort" }

    /// Whether this option is the agent's permission selector.
    public var isPermissionMode: Bool { (category ?? id) == "mode" || id == "mode" }
}
