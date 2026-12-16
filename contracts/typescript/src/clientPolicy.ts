// Generated from contracts/protocol.json. Do not edit.
export const clientPolicy = {
  "timeouts": {
    "requestTimeoutMs": 12000,
    "engineDeadlineMarginMs": 5000,
    "greetingTimeoutMs": 5000,
    "reconnectDelayMs": 1000,
    "reconnectCeilingMs": 30000,
    "draftBeatMs": 8000,
    "agentPartialFlushMs": 16,
    "applyBudgetMs": 4,
    "diagnosticsMs": 30000,
    "copiedFeedbackMs": 1500,
    "serviceCommandMs": 60000,
    "bridgeStartMs": 20000,
    "bridgeGreetingMs": 45000,
    "machineProbeMs": 3000
  },
  "webRead": {
    "settlePollMs": 80,
    "deadlineShare": 0.8
  },
  "terminal": {
    "inputChunkBytes": 16384,
    "inputQueueBytes": 1048576,
    "scrollbackLines": 10000,
    "outputFlushMs": 16,
    "outputFloodMs": 50,
    "outputFloodBytes": 8192,
    "interactiveWindowMs": 150,
    "outputFlushBytes": 1048576
  },
  "caps": {
    "waitingMessages": 1000,
    "fileLinks": 128,
    "webLinks": 128,
    "modelPages": 32,
    "tickerHistory": 3,
    "inboxSummaryChars": 120,
    "heldMessages": 300,
    "offscreenMessages": 50,
    "followedReadTries": 3,
    "diagnosticsReportBytes": 4194304,
    "incomingQueueBytes": 33554432,
    "requestWindows": 2,
    "requestsInFlight": 2,
    "requestsQueued": 128,
    "serviceReportBytes": 65536,
    "bridgePreambleBytes": 65536,
    "bridgeStderrBytes": 16384
  },
  "pageSize": {
    "queue": 64,
    "harnesses": 64,
    "models": 64,
    "transcript": 100,
    "tasks": 100,
    "writingSection": 100
  },
  "usageBand": {
    "warningFrom": 0.5,
    "dangerAbove": 0.8
  },
  "contextBand": {
    "warningAbove": 0.75,
    "dangerAbove": 0.9
  },
  "usageRing": {
    "lastKnownArcOpacity": 0.45,
    "unavailableOpacity": 0.46
  },
  "usageWindow": {
    "weeklyKeyword": "week"
  },
  "crashReports": {
    "folder": "crashes",
    "incomingPrefix": "incoming-"
  },
  "race": {
    "promptChars": 40,
    "minHarnesses": 2,
    "maxHarnesses": 4,
    "labelPrefix": "race: ",
    "titleSeparator": " \u00b7 ",
    "mustNotChange": "Nothing outside what the prompt asks for.",
    "cancelReason": "Another harness was kept."
  },
  "responseAttachments": {
    "transfers": 4,
    "bytes": 4194304,
    "ageMs": 30000
  },
  "packageFetch": {
    "attempts": 4,
    "retryBaseMs": 2000
  },
  "editor": {
    "prefetchLines": 160,
    "pageLeadDivisor": 4,
    "tabWidth": 4,
    "tabHistory": 64,
    "saveAttempts": 30,
    "saveRetryMs": 100,
    "indentUnit": "    ",
    "indentOpeners": "{[("
  },
  "voice": {
    "frameMs": 32,
    "sampleRate": 16000,
    "turnWindowSeconds": 8,
    "startThreshold": 0.5,
    "endThreshold": 0.35,
    "endOfTurnThreshold": 0.5,
    "levelWindowMs": 32,
    "speechStartMs": 96,
    "preRollMs": 320,
    "historyMs": 2000,
    "silenceMs": 350,
    "incompleteSilenceMs": 2000,
    "finalizeTimeoutMs": 3000,
    "bufferedFinalizeMsPerAudioSecond": 500,
    "bargeInMs": 350,
    "probeTimeoutMs": 1500,
    "halfDuplexTailMs": 300,
    "watchdogMs": 3000,
    "firstBufferMs": 10000,
    "outputTickMs": 16,
    "energyMarginDb": 6.0,
    "energySpanDb": 12.0,
    "energyRiseDb": 0.05,
    "energySilenceDb": -60.0,
    "kokoroGapSeconds": 0.12,
    "speechSpeedMin": 0.25,
    "speechSpeedMax": 4.0,
    "cloudPromptMaxChars": 600,
    "cloudMaxResponseBytes": 16777216,
    "cloudDeadlineBaseSeconds": 120,
    "cloudUploadBytesPerSecond": 65536,
    "cloudDeadlineCeilingSeconds": 3600,
    "cloudIdleSeconds": 60,
    "cloudMaxRecordingSeconds": 600,
    "cloudDefaultLanguages": "en-US|pt-BR|es-ES|fr-FR|de-DE|it-IT|ja-JP|ko-KR|zh-CN",
    "continuers": "mhm|mmm|mm hmm|uh huh|hmm|aham|uhum",
    "scriptsWithoutBlanks": "1000-109F|1780-17FF|0E00-0EFF|3040-30FF|3400-4DBF|4E00-9FFF|F900-FAFF|20000-2A6DF",
    "sentenceMinChars": 16,
    "sentenceMaxChars": 240,
    "sentenceStops": ".!?\u2026",
    "sentenceWideStops": "\u3002\uff01\uff1f",
    "sentenceClosers": "\"')]\u201d\u2019\u00bb\u300d\u300f\uff09",
    "sentenceAbbreviations": "mr.|mrs.|ms.|dr.|prof.|st.|sr.|sra.|dra.|av.|vs.|e.g.|i.e.",
    "pictographs": "1F000-1FAFF|2190-21FF|2300-23FF|2600-27BF|2900-297F|2B00-2BFF|20E3|200D|FE0F",
    "addressPrefixes": "http://|https://|www.",
    "addressOpeners": "([{<\"'",
    "repliesRemembered": 64
  },
  "watch": {
    "version": 1,
    "minVersion": 1,
    "idChars": 128,
    "sessionChars": 64,
    "codecsMax": 8,
    "codecChars": 16,
    "timingKindChars": 16,
    "messageBytes": 49152,
    "speechChunkBytes": 32768,
    "speechBytes": 786432,
    "speechSampleRate": 16000,
    "speechChunkWaitMs": 5000,
    "sentencesAhead": 2,
    "timingsMax": 64,
    "replyChars": 600,
    "replyIntervalMs": 250,
    "promptChars": 2000,
    "nameChars": 64,
    "workspacesMax": 64,
    "noticeChars": 160,
    "askTitleChars": 120,
    "askDetailChars": 300,
    "askOptionsMax": 4,
    "askOptionChars": 40,
    "keepAliveMs": 10000,
    "idleMs": 30000,
    "peersMax": 4,
    "promptsRemembered": 16,
    "faceFilesMax": 65,
    "faceBytes": 9437184,
    "facePathBytes": 96,
    "faceMaxSide": 256,
    "faceIdleMs": 66,
    "faceSpeakingMs": 33,
    "faceHeightShare": 0.6
  },
  "clientName": {
    "mac": "mac",
    "macDev": "mac-dev",
    "iphone": "iphone",
    "iphoneDev": "iphone-dev",
    "desktop": "desktop",
    "desktopDev": "desktop-dev",
    "android": "android",
    "androidDev": "android-dev"
  },
  "remote": {
    "sshConnectSeconds": 10,
    "sshAliveSeconds": 15,
    "sshAliveMisses": 4,
    "bridgeGreeting": "soyeht-connect 1",
    "bridgeCommand": "exec sh -c 'PATH=\"$PATH:$HOME/.local/bin\" exec soyeht connect --start'"
  },
  "permission": {
    "fullAccessKind": "full_access"
  },
  "texts": {
    "harnessSwitchTitle": "Switch agent",
    "harnessSwitchHandover": "This starts a new agent session. Recent messages and pending prompts are handed over as historical data.",
    "harnessesLoading": "Loading agents\u2026",
    "harnessesNone": "No other agents",
    "harnessesRescan": "Check agents again",
    "cancel": "Cancel",
    "taskMoveReason": "Moved on the workspace board",
    "editorNoFile": "The engine has no file for this editor tab.",
    "editorFileNotText": "Binary file, can't be shown.",
    "editorFileTooLarge": "This file is too large to open in the editor.",
    "workspaceFolderGone": "This workspace's folder is gone:",
    "editorSaveMissing": "Couldn't save: this file was deleted from the disk. Save again to create it.",
    "editorSaveDenied": "Couldn't save: permission denied. Fix the permissions, then save again.",
    "editorSaveFull": "Couldn't save: the disk is full. Free some space, then save again.",
    "editorSaveOther": "Couldn't save this file. The engine keeps trying; save again to retry now.",
    "editorSaveAgain": "Save again",
    "diagnosticsTitle": "Diagnostics",
    "diagnosticsSummary": "Copies a report of this Soyeht and its recent logs, with paths, names, addresses and tokens removed, to paste into a support message.",
    "diagnosticsAction": "Copy diagnostics",
    "diagnosticsWorking": "Collecting diagnostics",
    "diagnosticsCopied": "Diagnostics copied. Paste them into your message.",
    "diagnosticsFailed": "Soyeht could not collect the diagnostics.",
    "diagnosticsUnavailable": "This copy of Soyeht has no diagnostics program.",
    "copyCode": "Copy code",
    "copiedCode": "Copied",
    "crashNoticeTitle": "Soyeht closed unexpectedly",
    "crashNoticeSummary": "A crash report was saved on this computer. Nothing was sent.",
    "crashNoticeCopy": "Copy report",
    "crashNoticeDismiss": "Dismiss",
    "loginStartQuestion": "Keep Soyeht running in the background?",
    "loginStartSummary": "Soyeht's engine keeps your terminals and agents running when this window is closed, and starts when you log in.",
    "loginStartLater": "You can turn it on later from Preferences.",
    "loginStartTurnOn": "Turn on",
    "loginStartNotNow": "Not now",
    "tryAgain": "Try again",
    "ok": "OK",
    "appMoveQuestion": "Move Soyeht to Applications?",
    "appMoveSummary": "Soyeht's engine needs the app in your Applications folder so macOS remembers the permissions you give it. Soyeht copies itself there and opens again. If it runs from a disk image, you can eject the image afterwards.",
    "appMoveAction": "Move to Applications",
    "appMoveMenu": "Move to Applications\u2026",
    "appMoveExplanation": "The engine is off. It needs Soyeht in your Applications folder so macOS remembers its permissions.",
    "appMoveReplaceQuestion": "Replace the app in Applications?",
    "appMoveReplaceSummary": "Soyeht is already in Applications. The old copy goes to the Trash.",
    "appMoveReplace": "Replace",
    "appMoveFailedTitle": "Soyeht could not move itself",
    "appMoveFailedLater": "The engine stays off until Soyeht is in Applications. You can drag it there yourself, or choose Move to Applications again.",
    "appMoveRelaunchFailedTitle": "Soyeht is now in Applications",
    "appMoveRelaunchFailed": "Soyeht was moved to Applications but could not open there. Open it from Applications.",
    "appMoveNotThisApp": "This copy is not the app Soyeht expected, so nothing was changed.",
    "appMoveAnotherApp": "A different app with the same name is in Applications. Soyeht did not touch it.",
    "appMoveNoWritableFolder": "Neither the Applications folder nor your own Applications folder can be written to.",
    "appMoveChanged": "Applications changed while Soyeht was moving. Nothing was replaced.",
    "appMoveNotFinished": "The copy did not finish. The app that was there is unchanged.",
    "appMoveNotSigned": "The copy is not signed like this app, so it was not installed. The app that was there is unchanged.",
    "appMoveAlreadyThere": "This is the copy that is in Applications. Open it from there.",
    "appMoveRunning": "Soyeht is running from Applications. Quit it there, then move this copy.",
    "appMoveCopyLocked": "A copy of Soyeht is already in Applications and cannot be replaced from this account. Remove it, or open that copy.",
    "appMoveOldInTrash": "The old copy of Soyeht is in the Trash and could not be put back. Drag it from the Trash to Applications to restore it.",
    "pushNeedsYouTitle": "An agent needs you",
    "pushNeedsYouBody": "Open Soyeht to see what it asks.",
    "projectTrustTitle": "Trust this folder?",
    "projectTrustSummary": "Trusting a folder lets Soyeht run what the folder contains. Language servers read its build files, which can run programs. Keep it restricted if you do not know where it came from.",
    "projectTrustTrust": "Trust folder",
    "projectTrustRestrict": "Keep restricted",
    "projectTrustRestrictedNote": "This folder is restricted: language servers run with code execution off, or do not start.",
    "projectTrustFailed": "Soyeht could not save this choice.",
    "projectTrustStateTrusted": "Trusted",
    "projectTrustStateRestricted": "Restricted",
    "projectTrustTrustedNote": "This folder is trusted: language servers may run its build files.",
    "projectTrustChipHelp": "Click to review whether this folder is trusted.",
    "permissionChipHelp": "Permission mode: how much the agent may do without asking. Click to change it.",
    "permissionFullAccessNote": "Full access: the agent runs every action without asking.",
    "privacyTitle": "Privacy",
    "privacyNoTelemetry": "Soyeht sends no telemetry. It has no account, no analytics and no advertising.",
    "privacyLocal": "Your workspaces, terminals and conversations stay on this computer, in Soyeht's own data folder. Each app keeps its own preferences on this computer too.",
    "privacyListening": "By default the engine accepts connections only from this computer and from your own Tailscale network, never from your local network or the internet.",
    "privacyNetworkHeading": "What uses the network",
    "privacyNetworkUpdates": "The update check: once a day Soyeht asks GitHub for a small signed file and sends no identifier. You can turn it off in Preferences.",
    "privacyNetworkModels": "Models: voice, dictation and avatar face models are downloaded only after you ask for them, with an Install button or, for the face models, soyeht avatar models install.",
    "privacyNetworkUsage": "Usage meters: each agent's usage page is asked with the sign-in that agent keeps on this computer. On macOS, when that sign-in is missing or is refused, your browser's sign-in to claude.ai or cursor.com may be used instead.",
    "privacyNetworkAdapters": "Agent packages: the first time a pane starts a built-in agent, Soyeht fetches that agent's pinned adapter package from the public package registry through npm, npx or uvx, with no Install button.",
    "privacyNetworkSpeech": "Apple speech: on the Mac, iPhone and iPad, dictation and voice use Apple's speech recognition, which works on this device when your language supports it and otherwise may send the audio to Apple's servers.",
    "privacyNetworkSpeechDesktop": "Voice: on Windows and Linux, what you say is turned into words on this computer by the Whisper model you installed, or by a cloud provider you add yourself. Dictation is not available there.",
    "privacyNetworkAgents": "Agents: each agent talks to its own provider under your own account. Soyeht does not relay it.",
    "privacyNetworkProviders": "Providers you add yourself: a cloud speech or image provider gets only what you send it, under your own key. None is built in.",
    "privacyNetworkWeb": "Web panes load the pages you open.",
    "privacyCrashes": "Crash reports are written on this computer and are never sent. You choose whether to copy one into an issue.",
    "privacyLicence": "Soyeht is open source under the Apache License 2.0.",
    "privacyPlatforms": "It runs on macOS, Windows and Linux. The iPhone and iPad app is a companion to a computer that runs Soyeht.",
    "privacyPolicyPointer": "The full policy is PRIVACY.md in github.com/soyeht/soyeht.",
    "updateSoyeht": "This app and the computer speak different versions of Soyeht. Update Soyeht on the older one.",
    "pairingCodeTitle": "Type this code on your computer",
    "pairingCodeInstruction": "Open Soyeht on your computer, choose Pair a phone and type the code there. The computer shows the same code beside the request:",
    "pairingCodeMismatch": "If it shows another one, or none, tap Cancel.",
    "pairingCodeRefused": "The code was not accepted. Start again on the computer.",
    "machineNeedsLogin": "SSH could not sign in to this machine without asking you something. Sign in once in a terminal with the command below, then try again.",
    "machineHostKey": "SSH does not know this machine's key, or the key has changed. Connect once in a terminal with the command below and check it, then try again.",
    "machineNotInstalled": "Soyeht is not installed on this machine.",
    "machineNotRegistered": "Soyeht is installed on this machine but not set up to start. Run this there once:",
    "machineNotRegisteredCommand": "soyeht service install",
    "machineNotStarted": "Soyeht's engine did not start on this machine.",
    "machineRefused": "Soyeht's engine on this machine refused the connection.",
    "machineFailed": "Soyeht on this machine could not open the connection.",
    "machineSshUnusable": "SSH on this computer could not start: its configuration has an error, or the program is missing.",
    "machineVersion": "This machine runs a version of Soyeht that this app cannot speak to. Update Soyeht on both.",
    "machineUnreachable": "This machine cannot be reached. Soyeht keeps trying.",
    "machineNotSoyeht": "This machine answered with something that is not Soyeht.",
    "machineEngineChanged": "The Soyeht on this machine is not the one this app knew: it was set up again, or another machine answered. Nothing kept for the old one is used until you confirm.",
    "machineEngineChangedConfirm": "Use this machine",
    "machineSameEngine": "This is the same Soyeht as another machine in your list.",
    "machineLingerWarning": "Programs on this machine stop when you log out of it. To keep them running, an administrator runs this there once:",
    "machineLingerCommand": "sudo loginctl enable-linger \"$USER\"",
    "machineLingerCommandFor": "sudo loginctl enable-linger --",
    "machineRevoked": "This computer's access to this machine was revoked there. Pair again to use it.",
    "machineNotPairedEngine": "The engine that answered is not the one this computer paired with. Soyeht keeps trying.",
    "machineNoTailnet": "Tailscale is not connected on this computer.",
    "machineSignedAppOnly": "On a Mac this is done in its own Soyeht app. Do it there, or pair this computer with that Mac.",
    "machineNoWebPane": "A web pane opens on the machine itself. This window cannot show one from another machine yet.",
    "machineLocalAddress": "This address is on that machine, not on this computer.",
    "machineRemoveStillListed": "This computer stays in that machine's list of devices until it is revoked there.",
    "machineRemoveWaitsADay": "After you remove it, this computer cannot pair with that machine again for 24 hours.",
    "deviceKindPhone": "phone",
    "deviceKindTablet": "tablet",
    "deviceKindComputer": "computer",
    "pairingFullControl": "This device will be able to do everything you can do at this computer."
  },
  "inlineImageTypes": [
    "image/png",
    "image/jpeg",
    "image/gif",
    "image/webp"
  ],
  "paneStates": {
    "starting": {
      "turnRunning": false,
      "dot": "secondary"
    },
    "working": {
      "turnRunning": true,
      "dot": "success"
    },
    "idle": {
      "turnRunning": false,
      "dot": "success"
    },
    "waiting_for_you": {
      "turnRunning": true,
      "dot": "accent"
    },
    "cancelling": {
      "turnRunning": true,
      "dot": "secondary"
    },
    "no_signal": {
      "turnRunning": true,
      "dot": "warning"
    },
    "recovering": {
      "turnRunning": false,
      "dot": "secondary"
    },
    "dead": {
      "turnRunning": false,
      "dot": "muted"
    },
    "unknown": {
      "turnRunning": false,
      "dot": "muted"
    }
  },
  "usageProviderNames": {
    "claude": "Claude",
    "codex": "Codex",
    "cursor": "Cursor",
    "opencode": "OpenCode",
    "antigravity": "Antigravity"
  },
  "usageHarnesses": {
    "claude": "claude",
    "codex": "codex",
    "cursor": "cursor",
    "opencode": "opencode",
    "antigravity": "antigravity"
  },
  "configRoles": {
    "model": {
      "category": "model"
    },
    "effort": {
      "category": "thought_level",
      "legacyId": "effort"
    },
    "permission": {
      "category": "mode",
      "legacyId": "mode"
    }
  },
  "editorPairs": {
    "(": ")",
    "[": "]",
    "{": "}",
    "\"": "\"",
    "'": "'"
  },
  "highlightRoles": {
    "keyword": "accent",
    "string": "success",
    "comment": "muted",
    "number": "warning",
    "type": "syntaxType",
    "function": "accent",
    "property": "ink",
    "operator": "accent",
    "punctuation": "ink",
    "constant": "warning",
    "variable": "ink"
  },
  "paneShortcuts": {
    "splitRight": {
      "key": "\\",
      "typed": "|",
      "label": "|"
    },
    "splitDown": {
      "key": "-",
      "typed": "_",
      "label": "-"
    },
    "focusLeft": {
      "key": "left",
      "label": "Left"
    },
    "focusRight": {
      "key": "right",
      "label": "Right"
    },
    "focusUp": {
      "key": "up",
      "label": "Up"
    },
    "focusDown": {
      "key": "down",
      "label": "Down"
    },
    "nextPane": {
      "key": "]",
      "typed": "}",
      "label": "]"
    },
    "previousPane": {
      "key": "[",
      "typed": "{",
      "label": "["
    },
    "newPane": {
      "key": "n",
      "label": "N"
    },
    "closePane": {
      "key": "w",
      "label": "W"
    }
  }
} as const;
