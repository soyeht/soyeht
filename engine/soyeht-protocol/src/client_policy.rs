// Generated from contracts/protocol.json. Do not edit.

use crate::{ConfigOption, HighlightKind, PaneState, UsageProvider};

pub const REQUEST_TIMEOUT_MS: u64 = 12000;
pub const ENGINE_DEADLINE_MARGIN_MS: u64 = 5000;
pub const GREETING_TIMEOUT_MS: u64 = 5000;
pub const RECONNECT_DELAY_MS: u64 = 1000;
pub const RECONNECT_CEILING_MS: u64 = 30000;
pub const DRAFT_BEAT_MS: u64 = 8000;
pub const AGENT_PARTIAL_FLUSH_MS: u64 = 16;
pub const APPLY_BUDGET_MS: u64 = 4;
pub const DIAGNOSTICS_MS: u64 = 30000;
pub const COPIED_FEEDBACK_MS: u64 = 1500;
pub const APPROVAL_ARMS_MS: u64 = 500;
pub const MESSAGE_FLOW_MS: u64 = 4000;
pub const SERVICE_COMMAND_MS: u64 = 60000;
pub const BRIDGE_START_MS: u64 = 20000;
pub const BRIDGE_GREETING_MS: u64 = 45000;
pub const MACHINE_PROBE_MS: u64 = 3000;
pub const WAKE_DIAL_FLOOR_MS: u64 = 5000;
pub const RENDERED_VIEW_KEEP_ALIVE_MS: u64 = 10000;
pub const RENDERED_SAY_RETRY_MS: u64 = 300;
pub const EDITOR_FIND_WAIT_MS: u32 = 1000;
pub const WEB_READ_SETTLE_POLL_MS: u64 = 80;
pub const WEB_READ_DEADLINE_SHARE: f64 = 0.8;
pub const TERMINAL_INPUT_CHUNK_BYTES: usize = 16384;
pub const TERMINAL_SIZE_SETTLE_MS: u64 = 100;
pub const TERMINAL_INPUT_QUEUE_BYTES: usize = 1048576;
pub const TERMINAL_INPUT_RETRY_DELAY_MS: u64 = 50;
pub const TERMINAL_INPUT_RETRY_CEILING_MS: u64 = 400;
pub const TERMINAL_INPUT_STALL_MS: u64 = 3000;
pub const TERMINAL_SCROLLBACK_LINES: usize = 10000;
pub const TERMINAL_OUTPUT_FLUSH_MS: u64 = 16;
pub const TERMINAL_OUTPUT_FLOOD_MS: u64 = 50;
pub const TERMINAL_OUTPUT_FLOOD_BYTES: usize = 8192;
pub const TERMINAL_INTERACTIVE_WINDOW_MS: u64 = 150;
pub const TERMINAL_OUTPUT_FLUSH_BYTES: usize = 1048576;
pub const RENDERED_INPUT_PASTE_START: &str = "\u{001b}[200~";
pub const RENDERED_INPUT_PASTE_END: &str = "\u{001b}[201~";
pub const RENDERED_INPUT_SUBMIT: &str = "\r";
pub const RENDERED_INPUT_INTERRUPT: &str = "\u{001b}";
pub const RENDERED_INPUT_INTERRUPT_REPORTED: &str = "\u{001b}[27u";
pub const CAPS_WAITING_MESSAGES: usize = 1000;
pub const CAPS_FILE_LINKS: usize = 128;
pub const CAPS_WEB_LINKS: usize = 128;
pub const CAPS_MODEL_PAGES: usize = 32;
pub const CAPS_TICKER_HISTORY: usize = 3;
pub const CAPS_TICKER_SUBJECT_CHARS: usize = 60;
pub const CAPS_INBOX_SUMMARY_CHARS: usize = 120;
pub const CAPS_HELD_MESSAGES: usize = 300;
pub const CAPS_HELD_MOVE_NOTES: usize = 32;
pub const CAPS_OFFSCREEN_MESSAGES: usize = 50;
pub const CAPS_FOLLOWED_READ_TRIES: usize = 3;
pub const CAPS_RENDERED_SAY_TRIES: usize = 3;
pub const CAPS_DIAGNOSTICS_REPORT_BYTES: usize = 4194304;
pub const CAPS_INCOMING_QUEUE_BYTES: usize = 33554432;
pub const CAPS_REQUEST_WINDOWS: usize = 2;
pub const CAPS_REQUESTS_IN_FLIGHT: usize = 2;
pub const CAPS_REQUESTS_QUEUED: usize = 128;
pub const CAPS_SERVICE_REPORT_BYTES: usize = 65536;
pub const CAPS_BRIDGE_PREAMBLE_BYTES: usize = 65536;
pub const CAPS_BRIDGE_STDERR_BYTES: usize = 16384;
pub const CAPS_EDITOR_UNSENT_BYTES: usize = 4194304;
pub const CAPS_QUIT_FILES_NAMED: usize = 3;
pub const PAGE_SIZE_QUEUE: u32 = 64;
pub const PAGE_SIZE_HARNESSES: u32 = 64;
pub const PAGE_SIZE_MODELS: u32 = 64;
pub const PAGE_SIZE_TRANSCRIPT: u32 = 100;
pub const PAGE_SIZE_TASKS: u32 = 100;
pub const PAGE_SIZE_WRITING_SECTION: u32 = 100;
pub const WEB_AGENT_DRIVING: &str = "Agent driving · {host}";
pub const WEB_AGENT_DRIVING_NO_HOST: &str = "web pane";
pub const REQUEST_NOT_ANSWERED: &str = "The engine did not respond in time.";
pub const TERMINAL_NOT_TAKING_INPUT: &str =
    "The terminal is not taking input. What was typed or pasted after that point was not sent.";
pub const RENDERED_BLOCK_DISCONNECTED: &str = "Not connected to the computer.";
pub const RENDERED_BLOCK_ENDED: &str = "The program has ended.";
pub const RENDERED_BLOCK_QUESTION: &str = "Answer the question first.";
pub const RENDERED_BLOCK_NOT_LIVE: &str =
    "This conversation is not live: a dialog could be waiting on the terminal.";
pub const RENDERED_BLOCK_READING: &str = "Still reading the conversation. Send again.";
pub const RENDERED_BLOCK_UNREPORTED_HARNESS: &str = "A dialog of this program would not show here.";
pub const RENDERED_BLOCK_TOO_LONG: &str = "Too long to type from here in one piece.";
pub const RENDERED_BLOCK_OLDER_ENGINE: &str =
    "This computer's Soyeht is older and takes no message from here.";
pub const RENDERED_BLOCK_NOT_STARTED: &str = "The program was not seen at its prompt yet.";
pub const RENDERED_BLOCK_NOT_TYPABLE: &str =
    "This computer cannot type a message into this program from here.";
pub const RENDERED_SENDING: &str = "Sending…";
pub const RENDERED_WAITING: &str = "The program is busy. This is sent when it is ready.";
pub const RENDERED_TERMINAL_ONLY: &str =
    "The computer cannot type into what the program shows now.";
pub const RENDERED_NOT_READ: &str = "The computer could not take the message just now. Send again.";
pub const RENDERED_VIEW_CHANGED: &str = "The conversation changed. Read it, then send again.";
pub const RENDERED_INVALID: &str = "This message cannot be typed from here.";
pub const RENDERED_NOT_TYPED: &str = "Nothing was typed. Send again.";
pub const RENDERED_NO_ENTER: &str =
    "Not sent. The text may be in the program's input line: open the terminal to send or clear it.";
pub const RENDERED_INPUT_LEFT: &str = "An earlier message may still be in the input line. Open the terminal and press Enter to send it, or erase it.";
pub const RENDERED_UNKNOWN: &str =
    "It may not have arrived. Look at the conversation before sending again.";
pub const RENDERED_GIVEN_UP: &str = "Your message was not sent.";
pub const RENDERED_DO_NOT_SEND: &str = "Don't send";
pub const RENDERED_TYPE_IN_TERMINAL: &str = "Type in the terminal";
pub const HARNESS_SWITCH_TITLE: &str = "Switch agent";
pub const HARNESS_SWITCH_HANDOVER: &str = "This starts a new agent session. Recent messages and pending prompts are handed over as historical data.";
pub const HARNESS_SWITCH_STARTING: &str = "Starting {agent}…";
pub const HARNESS_SWITCH_STARTING_DETAIL: &str =
    "The conversation is being handed over. You can send a message once it has started.";
pub const HARNESS_SWITCH_FAILED: &str = "The switch failed.";
pub const HARNESS_SWITCH_FAILED_RESTORED: &str =
    "The switch failed. The original agent is still running.";
pub const SIGN_OUT_QUESTION: &str = "Sign out of the agent?";
pub const SIGN_OUT_DETAIL: &str =
    "The agent restarts and asks for a sign-in again. The conversation is kept.";
pub const HARNESSES_LOADING: &str = "Loading agents…";
pub const HARNESSES_NONE: &str = "No other agents";
pub const HARNESSES_RESCAN: &str = "Check agents again";
pub const HARNESSES_LOAD_FAILED: &str = "Could not load the agent list. The engine may be busy.";
pub const HARNESSES_NONE_AVAILABLE: &str = "No agents available";
pub const HARNESSES_NONE_AVAILABLE_HINT: &str = "Rescan after installing or configuring an agent.";
pub const HARNESS_ENVIRONMENT_MISSING_SHELL: &str =
    "No login shell is configured; using the app environment.";
pub const HARNESS_ENVIRONMENT_UNSUPPORTED_SHELL: &str =
    "The configured login shell is not supported.";
pub const HARNESS_ENVIRONMENT_UNAVAILABLE_SHELL: &str =
    "The configured login shell could not be started.";
pub const HARNESS_ENVIRONMENT_PROBE_FAILED: &str = "The login-shell environment could not be read.";
pub const HARNESS_ENVIRONMENT_PROBE_TIMED_OUT: &str =
    "Reading the login-shell environment timed out.";
pub const HARNESS_ENVIRONMENT_OUTPUT_TOO_LARGE: &str =
    "The login shell produced too much startup output.";
pub const HARNESS_ENVIRONMENT_INVALID_OUTPUT: &str =
    "The login shell returned an invalid environment.";
pub const HARNESS_ENVIRONMENT_UNKNOWN: &str =
    "The login-shell environment has a problem this version does not know.";
pub const CANCEL: &str = "Cancel";
pub const RETRY: &str = "Retry";
pub const TASK_MOVE_REASON: &str = "Moved on the workspace board";
pub const EDITOR_CONFLICT: &str = "The file changed on disk while this draft was open.";
pub const EDITOR_CONFLICT_COMPARE: &str = "Compare versions";
pub const EDITOR_CONFLICT_ON_DISK: &str = "On disk";
pub const EDITOR_CONFLICT_LOADING_DISK: &str = "Loading disk version";
pub const EDITOR_CONFLICT_RETURN: &str = "Return to editing";
pub const EDITOR_CONFLICT_EARLIER_LINES: &str = "Earlier lines";
pub const EDITOR_CONFLICT_LATER_LINES: &str = "Later lines";
pub const EDITOR_CONFLICT_KEEP_DRAFT: &str = "Keep my draft";
pub const EDITOR_CONFLICT_USE_DISK: &str = "Use the disk version";
pub const EDITOR_CONFLICT_WAITING: &str =
    "Your draft is kept here and is not saved until you choose.";
pub const EDITOR_CONFLICT_CHANGED: &str = "The draft or the file on disk changed. Choose again.";
pub const EDITOR_CONFLICT_NOT_TAKEN: &str =
    "Your choice was not taken. Update Soyeht on the computer that holds this file.";
pub const EDITOR_NO_FILE: &str = "The engine has no file for this editor tab.";
pub const EDITOR_FILE_NOT_TEXT: &str = "Binary file, can't be shown.";
pub const EDITOR_FILE_TOO_LARGE: &str = "This file is too large to open in the editor.";
pub const WORKSPACE_FOLDER_GONE: &str = "This workspace's folder is gone:";
pub const EDITOR_SAVE_MISSING: &str =
    "Couldn't save: this file was deleted from the disk. Save again to create it.";
pub const EDITOR_SAVE_DENIED: &str =
    "Couldn't save: permission denied. Fix the permissions, then save again.";
pub const EDITOR_SAVE_FULL: &str =
    "Couldn't save: the disk is full. Free some space, then save again.";
pub const EDITOR_SAVE_OTHER: &str =
    "Couldn't save this file. The engine keeps trying; save again to retry now.";
pub const EDITOR_SAVE_AGAIN: &str = "Save again";
pub const EDITOR_NOT_CONNECTED: &str = "Not connected. Your changes are kept here.";
pub const EDITOR_NOT_CONNECTED_CARET_AWAY: &str =
    "Not connected. Your changes are kept. Click in the text to type.";
pub const EDITOR_COMMAND_NOT_DONE: &str =
    "Not connected. That command was not done. Your changes are kept here.";
pub const EDITOR_COMMAND_UNANSWERED: &str =
    "The engine did not answer. It may have done that command: check the text.";
pub const EDITOR_KEYS_NOT_TYPED: &str = "Not everything you typed was added, because the text around the caret could not be loaded. Click in the text and type again.";
pub const EDITOR_FIND_WAITING: &str = "The engine has not answered yet.";
pub const EDITOR_EDITS_STALE: &str = "The file changed before your last changes were saved.";
pub const EDITOR_EDITS_PAUSED: &str = "Typing is paused. Copy what you need first.";
pub const EDITOR_EDITS_PAUSED_RETRY: &str =
    "Typing is paused. Try again, or copy what you need first.";
pub const EDITOR_EDITS_DISCARD: &str = "Discard mine, load current text";
pub const EDITOR_EDITS_HELD: &str = "Your last changes are not in the file yet.";
pub const EDITOR_EDITS_LOST_ON_CLOSE: &str = "Its last changes are not saved and will be lost.";
pub const EDITOR_EDITS_LOST_WITH_PANE: &str =
    "An editor tab was closed before its last changes were saved:";
pub const EDITOR_EDITS_FULL: &str = "Too much text is waiting for the connection. Typing comes back by itself once your changes are sent.";
pub const EDITOR_EDITS_FULL_SENDING: &str = "Too much text is waiting to be sent. Typing comes back by itself once your changes are in the file.";
pub const EDITOR_EDITS_FULL_CONFLICT: &str = "Too much text is waiting for your choice. Typing comes back once you choose which version to keep.";
pub const EDITOR_EDITS_CLOSE_OFFLINE: &str = "The last changes are not in the file yet, so it stays open. Close it again when Soyeht is connected and has sent them.";
pub const EDITOR_EDITS_CLOSE_HELD: &str = "The last changes are not in the file yet, so it stays open. Close it again once they are sent, or discard them first.";
pub const EDITOR_EDITS_CLOSE_AGAIN: &str = "The last changes are not in the file yet, so it stays open. Close it again to close it without them.";
pub const EDITOR_EDITS_CLOSE_CONFLICT: &str = "The last changes are not in the file yet, so it stays open. Choose which version to keep first.";
pub const EDITOR_DISCARD_QUESTION: &str = "Discard your last changes?";
pub const EDITOR_DISCARD_NOTE: &str =
    "They are not in the file and cannot be brought back. Copy what you need first.";
pub const EDITOR_DISCARD_KEEP: &str = "Keep my changes";
pub const EDITOR_DISCARD_FAILED: &str = "Nothing was discarded, because the current text could not be loaded. Check the connection and discard again.";
pub const UNSENT_EDITS_NAMED: &str = "The last changes to {files} are not in the file yet.";
pub const UNSENT_EDITS_MORE: &str = "{files} and {count} more";
pub const QUIT_UNSENT_QUESTION: &str = "Quit without your last changes?";
pub const QUIT_UNSENT_LOSS: &str =
    "Only Soyeht has them: quitting loses them, and they cannot be brought back.";
pub const QUIT_UNSENT_KEEP: &str = "Keep Soyeht open";
pub const QUIT_UNSENT_CONFIRM: &str = "Quit and lose the last changes";
pub const MACHINE_REMOVE_UNSENT_LOSS: &str = "Removing the machine loses them.";
pub const MACHINE_CHANGE_UNSENT_LOSS: &str = "Going on with the new engine loses them.";
pub const DIAGNOSTICS_TITLE: &str = "Diagnostics";
pub const DIAGNOSTICS_SUMMARY: &str = "Copies a report of this Soyeht and its recent logs, with paths, names, addresses and tokens removed, to paste into a support message.";
pub const DIAGNOSTICS_ACTION: &str = "Copy diagnostics";
pub const DIAGNOSTICS_WORKING: &str = "Collecting diagnostics";
pub const DIAGNOSTICS_COPIED: &str = "Diagnostics copied. Paste them into your message.";
pub const DIAGNOSTICS_FAILED: &str = "Soyeht could not collect the diagnostics.";
pub const DIAGNOSTICS_UNAVAILABLE: &str = "This copy of Soyeht has no diagnostics program.";
pub const KEEP_AWAKE_MODE_OFF: &str = "Off";
pub const KEEP_AWAKE_MODE_ALWAYS: &str = "Always";
pub const KEEP_AWAKE_MODE_WHILE_WORKING: &str = "While an agent works";
pub const KEEP_AWAKE_AGENT_WORKING: &str = "Awake: an agent is working.";
pub const KEEP_AWAKE_AGENT_IDLE: &str = "Idle: no agent is working.";
pub const KEEP_AWAKE_STAYS_UNTIL: &str = "Stays awake until {time}.";
pub const KEEP_AWAKE_TITLE: &str = "Keep awake";
pub const KEEP_AWAKE_HELP: &str =
    "Keep the computer awake for agents. The screen can still turn off.";
pub const KEEP_AWAKE_LID_NOTE: &str =
    "Closing the lid of the computer Soyeht runs on may still put it to sleep.";
pub const KEEP_AWAKE_BATTERY_NOTE: &str =
    "On battery, a closed lid drains the charge and can heat up a bag.";
pub const KEEP_AWAKE_PAUSED_FLOOR: &str = "Paused: battery at {percent}%.";
pub const KEEP_AWAKE_PAUSED_BATTERY_ONLY: &str = "Paused: running on battery.";
pub const KEEP_AWAKE_BATTERY_FLOOR_TITLE: &str = "On battery, keep awake down to";
pub const KEEP_AWAKE_BATTERY_FLOOR_ONLY: &str = "Never on battery";
pub const KEEP_AWAKE_UNSUPPORTED: &str = "This computer cannot be kept awake from Soyeht.";
pub const KEEP_AWAKE_FAILED: &str = "Soyeht could not keep the computer awake. Try again.";
pub const KEEP_AWAKE_NEEDS_APPROVAL: &str = "To keep running with the lid closed, approve Soyeht once in System Settings > General > Login Items.";
pub const KEEP_AWAKE_APPROVE: &str = "Open System Settings";
pub const COPY_CODE: &str = "Copy code";
pub const COPIED_CODE: &str = "Copied";
pub const CRASH_NOTICE_TITLE: &str = "Soyeht closed unexpectedly";
pub const CRASH_NOTICE_SUMMARY: &str =
    "A crash report was saved on this computer. Nothing was sent.";
pub const CRASH_NOTICE_COPY: &str = "Copy report";
pub const CRASH_NOTICE_DISMISS: &str = "Dismiss";
pub const LOGIN_START_QUESTION: &str = "Keep Soyeht running in the background?";
pub const LOGIN_START_SUMMARY: &str = "Soyeht's engine keeps your terminals and agents running when this window is closed, and starts when you log in.";
pub const LOGIN_START_LATER: &str = "You can turn it on later from Preferences.";
pub const LOGIN_START_TURN_ON: &str = "Turn on";
pub const LOGIN_START_NOT_NOW: &str = "Not now";
pub const TRY_AGAIN: &str = "Try again";
pub const OK: &str = "OK";
pub const APP_MOVE_QUESTION: &str = "Move Soyeht to Applications?";
pub const APP_MOVE_SUMMARY: &str = "Soyeht's engine needs the app in your Applications folder so macOS remembers the permissions you give it. Soyeht copies itself there and opens again. If it runs from a disk image, you can eject the image afterwards.";
pub const APP_MOVE_ACTION: &str = "Move to Applications";
pub const APP_MOVE_MENU: &str = "Move to Applications…";
pub const APP_MOVE_EXPLANATION: &str = "The engine is off. It needs Soyeht in your Applications folder so macOS remembers its permissions.";
pub const APP_MOVE_REPLACE_QUESTION: &str = "Replace the app in Applications?";
pub const APP_MOVE_REPLACE_SUMMARY: &str =
    "Soyeht is already in Applications. The old copy goes to the Trash.";
pub const APP_MOVE_REPLACE: &str = "Replace";
pub const APP_MOVE_FAILED_TITLE: &str = "Soyeht could not move itself";
pub const APP_MOVE_FAILED_LATER: &str = "The engine stays off until Soyeht is in Applications. You can drag it there yourself, or choose Move to Applications again.";
pub const APP_MOVE_RELAUNCH_FAILED_TITLE: &str = "Soyeht is now in Applications";
pub const APP_MOVE_RELAUNCH_FAILED: &str =
    "Soyeht was moved to Applications but could not open there. Open it from Applications.";
pub const APP_MOVE_NOT_THIS_APP: &str =
    "This copy is not the app Soyeht expected, so nothing was changed.";
pub const APP_MOVE_ANOTHER_APP: &str =
    "A different app with the same name is in Applications. Soyeht did not touch it.";
pub const APP_MOVE_NO_WRITABLE_FOLDER: &str =
    "Neither the Applications folder nor your own Applications folder can be written to.";
pub const APP_MOVE_CHANGED: &str =
    "Applications changed while Soyeht was moving. Nothing was replaced.";
pub const APP_MOVE_NOT_FINISHED: &str =
    "The copy did not finish. The app that was there is unchanged.";
pub const APP_MOVE_NOT_SIGNED: &str = "The copy is not signed like this app, so it was not installed. The app that was there is unchanged.";
pub const APP_MOVE_ALREADY_THERE: &str =
    "This is the copy that is in Applications. Open it from there.";
pub const APP_MOVE_RUNNING: &str =
    "Soyeht is running from Applications. Quit it there, then move this copy.";
pub const APP_MOVE_COPY_LOCKED: &str = "A copy of Soyeht is already in Applications and cannot be replaced from this account. Remove it, or open that copy.";
pub const APP_MOVE_OLD_IN_TRASH: &str = "The old copy of Soyeht is in the Trash and could not be put back. Drag it from the Trash to Applications to restore it.";
pub const UNINSTALL_MENU: &str = "Uninstall Soyeht…";
pub const UNINSTALL_SECTION_SUMMARY: &str =
    "Removes Soyeht from this computer. You choose whether your data stays.";
pub const UNINSTALL_TITLE: &str = "Uninstall Soyeht?";
pub const UNINSTALL_SUMMARY: &str = "Soyeht stops, which ends the terminals and agents running now, and it no longer starts when you log in.";
pub const UNINSTALL_KEEP_SUMMARY: &str = "Keep my data leaves your workspaces, conversations, settings and project folders on this computer.";
pub const UNINSTALL_DELETE_SUMMARY: &str = "Delete my data removes the workspaces, transcripts, settings, logs and everything else Soyeht saved there. It cannot be undone.";
pub const UNINSTALL_PROJECTS_KEPT: &str =
    "Delete my data keeps the project folders Soyeht made. They are in:";
pub const UNINSTALL_PROJECTS_COUNT: &str = "Folders there:";
pub const UNINSTALL_SESSIONS_COUNT: &str = "Terminals and agents open now:";
pub const UNINSTALL_DELETE_PROJECTS: &str = "Delete my data also removes my project folders";
pub const UNINSTALL_DELETE_PROJECTS_NOTE: &str =
    "Those folders and every file in them are removed. It cannot be undone.";
pub const UNINSTALL_DELETE_MAC_NOTE: &str = "On this Mac it also removes the app's settings, the logins of its web panes, the saved voice provider keys, the access to your paired machines and the downloaded dictation models.";
pub const UNINSTALL_MAC_OLD_MODELS_NOTE: &str =
    "Dictation models an earlier build saved in ~/Library/Caches/qwen3-speech stay there.";
pub const UNINSTALL_MAC_APP_NOTE: &str = "The app then moves to the Trash.";
pub const UNINSTALL_APP_IMAGE_NOTE: &str = "Afterwards, delete the AppImage file you downloaded.";
pub const UNINSTALL_PACKAGE_NOTE: &str =
    "Afterwards, remove the soyeht package in your software app, or with: sudo apt remove soyeht";
pub const UNINSTALL_PROGRAMS_NOTE: &str =
    "The program files stay where they are. Delete their folder yourself afterwards.";
pub const UNINSTALL_HEADING: &str = "Uninstall";
pub const UNINSTALL_OTHER_WINDOW: &str = "Another Soyeht window is open, so nothing was changed. Close it and try again. Its process id:";
pub const UNINSTALL_UNREGISTER_HELPER_FLAG: &str = "--unregister-power-helper";
pub const UNINSTALL_KEEP: &str = "Keep my data";
pub const UNINSTALL_DELETE: &str = "Delete my data";
pub const UNINSTALL_WORKING: &str = "Uninstalling…";
pub const UNINSTALL_NOT_STARTED: &str =
    "Soyeht could not start the uninstall. Nothing was changed.";
pub const UNINSTALL_FAILED_TITLE: &str = "Soyeht was not fully uninstalled";
pub const UNINSTALL_STILL_OPEN: &str =
    "Soyeht was still open, so nothing was changed. Quit it and try again.";
pub const UNINSTALL_FAILED: &str =
    "Soyeht could not finish uninstalling. Open Soyeht and try again.";
pub const UNINSTALL_PARTLY: &str = "The uninstall stopped part way: Soyeht may no longer start when you log in. Open Soyeht and try again.";
pub const UNINSTALL_PARTLY_DATA: &str = "Some of your data may already be removed.";
pub const UNINSTALL_LEFT_BEHIND: &str =
    "Soyeht was uninstalled, but some of what it kept could not be removed:";
pub const UNINSTALL_APP_LEFT: &str =
    "Soyeht was uninstalled, but its app could not be removed. Remove it yourself.";
pub const UNINSTALL_SKIPPED: &str =
    "Soyeht was uninstalled, but some of what the Mac app kept was not removed.";
pub const UNINSTALL_STILL_LISTED: &str = "Soyeht was uninstalled. These computers did not answer and still list this one, until you revoke it there:";
pub const UNINSTALL_MACHINES_LEFT: &str = "But these computers had already removed this one from their list, so pair them again to use them:";
pub const UNINSTALL_LOG: &str = "Details are in this file:";
pub const UNINSTALL_DONE_TITLE: &str = "Soyeht was uninstalled";
pub const UNINSTALL_DONE_KEPT: &str = "Your data stays on this computer.";
pub const UNINSTALL_DONE_DELETED: &str = "Your data was removed.";
pub const UNINSTALL_MACHINES_MORE: &str = "and {n} more";
pub const UNINSTALL_MACHINES_MAYBE_LEFT: &str = "Computers paired with this one may already have removed it from their list. Pair them again if they do not connect.";
pub const PUSH_NEEDS_YOU_TITLE: &str = "An agent needs you";
pub const PUSH_NEEDS_YOU_BODY: &str = "Open Soyeht to see what it asks.";
pub const PROJECT_TRUST_TITLE: &str = "Trust this folder?";
pub const PROJECT_TRUST_SUMMARY: &str = "Trusting a folder lets Soyeht run what the folder contains. Language servers read its build files, which can run programs. Keep it restricted if you do not know where it came from.";
pub const PROJECT_TRUST_TRUST: &str = "Trust folder";
pub const PROJECT_TRUST_RESTRICT: &str = "Keep restricted";
pub const PROJECT_TRUST_RESTRICTED_NOTE: &str =
    "This folder is restricted: language servers run with code execution off, or do not start.";
pub const PROJECT_TRUST_FAILED: &str = "Soyeht could not save this choice.";
pub const PROJECT_TRUST_REFUSED_RESTRICTED: &str =
    "Soyeht cannot record your answer here, so this folder stays restricted.";
pub const PROJECT_TRUST_REFUSED_TRUSTED: &str =
    "Soyeht cannot record your answer here, so this folder stays trusted.";
pub const PROJECT_TRUST_STATE_TRUSTED: &str = "Trusted";
pub const PROJECT_TRUST_STATE_RESTRICTED: &str = "Restricted";
pub const PROJECT_TRUST_TRUSTED_NOTE: &str =
    "This folder is trusted: language servers may run its build files.";
pub const PROJECT_TRUST_CHIP_HELP: &str = "Click to review whether this folder is trusted.";
pub const PERMISSION_CHIP_HELP: &str =
    "Permission mode: how much the agent may do without asking. Click to change it.";
pub const PERMISSION_FULL_ACCESS_NOTE: &str =
    "Full access: the agent runs every action without asking.";
pub const PRIVACY_TITLE: &str = "Privacy";
pub const PRIVACY_NO_TELEMETRY: &str =
    "Soyeht sends no telemetry. It has no account, no analytics and no advertising.";
pub const PRIVACY_LOCAL: &str = "Your workspaces, terminals and conversations stay on this computer, in Soyeht's own data folder. Each app keeps its own preferences on this computer too.";
pub const PRIVACY_LISTENING: &str = "By default the engine accepts connections only from this computer and from your own Tailscale network, never from your local network or the internet.";
pub const PRIVACY_NETWORK_HEADING: &str = "What uses the network";
pub const PRIVACY_NETWORK_UPDATES: &str = "The update check: once a day Soyeht asks GitHub for a small signed file and sends no identifier. You can turn it off in Preferences.";
pub const PRIVACY_NETWORK_MODELS: &str = "Models: voice, dictation and avatar face models are downloaded only after you ask for them, with an Install button or, for the face models, soyeht avatar models install.";
pub const PRIVACY_NETWORK_USAGE: &str = "Usage meters: each agent's usage page is asked with the sign-in that agent keeps on this computer. On macOS, when that sign-in is missing or is refused, your browser's sign-in to claude.ai or cursor.com may be used instead.";
pub const PRIVACY_NETWORK_ADAPTERS: &str = "Agent packages: the first time a pane starts a built-in agent, Soyeht fetches that agent's pinned adapter package from the public package registry through npm, npx or uvx, with no Install button.";
pub const PRIVACY_NETWORK_SPEECH: &str = "Apple speech: on the Mac, iPhone and iPad, dictation and voice use Apple's speech recognition, which works on this device when your language supports it and otherwise may send the audio to Apple's servers.";
pub const PRIVACY_NETWORK_SPEECH_DESKTOP: &str = "Voice: on Windows and Linux, what you say is turned into words on this computer by the Whisper model you installed, or by a cloud provider you add yourself. Dictation is not available there.";
pub const PRIVACY_NETWORK_AGENTS: &str = "Agents: each agent talks to its own provider under your own account. Soyeht does not relay it.";
pub const PRIVACY_NETWORK_PROVIDERS: &str = "Providers you add yourself: a cloud speech or image provider gets only what you send it, under your own key. None is built in.";
pub const PRIVACY_NETWORK_WEB: &str = "Web panes load the pages you open.";
pub const PRIVACY_CRASHES: &str = "Crash reports are written on this computer and are never sent. You choose whether to copy one into an issue.";
pub const PRIVACY_LICENCE: &str = "Soyeht is open source under the Apache License 2.0.";
pub const PRIVACY_PLATFORMS: &str = "It runs on macOS, Windows and Linux. The iPhone and iPad app is a companion to a computer that runs Soyeht.";
pub const PRIVACY_POLICY_POINTER: &str =
    "The full policy is PRIVACY.md in github.com/soyeht/soyeht.";
pub const UPDATE_SOYEHT: &str =
    "This app and the computer speak different versions of Soyeht. Update Soyeht on the older one.";
pub const PAIRING_CODE_TITLE: &str = "Type this code on your computer";
pub const PAIRING_CODE_INSTRUCTION: &str = "Open Soyeht on your computer, choose Pair a phone and type the code there. The computer shows the same code beside the request:";
pub const PAIRING_CODE_MISMATCH: &str = "If it shows another one, or none, tap Cancel.";
pub const PAIRING_CODE_REFUSED: &str = "The code was not accepted. Start again on the computer.";
pub const PAIRING_UNAVAILABLE: &str = "This computer cannot pair a phone yet.";
pub const DEVICE_REVOKED: &str = "The computer no longer accepts this device.";
pub const DEVICE_CONNECTION_LIMIT: &str =
    "This device has too many connections open to the computer. Soyeht keeps trying.";
pub const MACHINE_NEEDS_LOGIN: &str = "SSH could not sign in to this machine without asking you something. Sign in once in a terminal with the command below, then try again.";
pub const MACHINE_HOST_KEY: &str = "SSH does not know this machine's key, or the key has changed. Connect once in a terminal with the command below and check it, then try again.";
pub const MACHINE_NOT_INSTALLED: &str = "Soyeht is not installed on this machine.";
pub const MACHINE_NOT_REGISTERED: &str =
    "Soyeht is installed on this machine but not set up to start. Run this there once:";
pub const MACHINE_NOT_REGISTERED_COMMAND: &str = "soyeht service install";
pub const MACHINE_NOT_STARTED: &str = "Soyeht's engine did not start on this machine.";
pub const MACHINE_REFUSED: &str = "Soyeht's engine on this machine refused the connection.";
pub const MACHINE_FAILED: &str = "Soyeht on this machine could not open the connection.";
pub const MACHINE_SSH_UNUSABLE: &str = "SSH on this computer could not start: its configuration has an error, or the program is missing.";
pub const MACHINE_VERSION: &str =
    "This machine runs a version of Soyeht that this app cannot speak to. Update Soyeht on both.";
pub const MACHINE_UNREACHABLE: &str = "This machine cannot be reached. Soyeht keeps trying.";
pub const MACHINE_AWAY: &str = "Its workspaces and panes open here once it is connected.";
pub const ENGINE_CONNECTING: &str = "Connecting to the engine…";
pub const MACHINE_NOT_SOYEHT: &str = "This machine answered with something that is not Soyeht.";
pub const MACHINE_ENGINE_CHANGED: &str = "The Soyeht on this machine is not the one this app knew: it was set up again, or another machine answered. Nothing kept for the old one is used until you confirm.";
pub const MACHINE_ENGINE_CHANGED_CONFIRM: &str = "Use this machine";
pub const MACHINE_SAME_ENGINE: &str = "This is the same Soyeht as another machine in your list.";
pub const MACHINE_LINGER_WARNING: &str = "Programs on this machine stop when you log out of it. To keep them running, an administrator runs this there once:";
pub const MACHINE_LINGER_COMMAND: &str = "sudo loginctl enable-linger \"$USER\"";
pub const MACHINE_LINGER_COMMAND_FOR: &str = "sudo loginctl enable-linger --";
pub const MACHINE_REVOKED: &str =
    "This computer's access to this machine was revoked there. Pair again to use it.";
pub const MACHINE_NOT_PAIRED_ENGINE: &str =
    "The engine that answered is not the one this computer paired with. Soyeht keeps trying.";
pub const MACHINE_NO_TAILNET: &str = "Tailscale is not connected on this computer.";
pub const MACHINE_SIGNED_APP_ONLY: &str = "On a Mac this is done in its own Soyeht app. Do it there, or pair this computer with that Mac.";
pub const MACHINE_NO_WEB_PANE: &str =
    "A web pane opens on the machine itself. This window cannot show one from another machine yet.";
pub const MACHINE_FOLDER_NOT_CHOOSABLE: &str =
    "A folder of another machine cannot be chosen here yet.";
pub const FOLDER_PICKER_TITLE: &str = "Choose a folder";
pub const FOLDER_PICKER_MACHINE: &str = "On {machine}";
pub const FOLDER_PICKER_UP: &str = "Up";
pub const FOLDER_PICKER_CHOOSE: &str = "Choose";
pub const FOLDER_PICKER_HINT: &str = "Enter opens a folder. {shortcut} chooses the one shown.";
pub const FOLDER_PICKER_HINT_EMPTY: &str = "{shortcut} chooses this folder.";
pub const FOLDER_PICKER_LOADING: &str = "Reading folders…";
pub const FOLDER_PICKER_EMPTY: &str = "No folders here.";
pub const FOLDER_PICKER_CUT: &str = "Not every folder here is listed.";
pub const FOLDER_PICKER_GONE: &str = "This folder is no longer there.";
pub const FOLDER_PICKER_UNREADABLE: &str = "This folder cannot be read.";
pub const FOLDER_PICKER_FAILED: &str = "The folders of this machine could not be read.";
pub const FOLDER_PICKER_NO_ANSWER: &str = "This folder took too long to read.";
pub const FOLDER_PICKER_NO_ANSWER_MACOS: &str =
    "The machine did not answer. It may be asking for permission on its own screen.";
pub const MACHINE_LOCAL_ADDRESS: &str = "This address is on that machine, not on this computer.";
pub const MACHINE_LINK_NOT_OPENED: &str = "This link was not opened. From another machine, only a web or mail address that can be checked opens here.";
pub const MACHINE_REMOVE_STILL_LISTED: &str =
    "This computer stays in that machine's list of devices until it is revoked there.";
pub const MACHINE_LIST_UNREADABLE: &str =
    "The list of saved machines could not be read, so none is shown. The file was not changed.";
pub const MACHINE_NOT_SAVED: &str =
    "This computer could not save the machine, so it was not added.";
pub const MACHINE_REMOVE_WAITS_A_DAY: &str =
    "After you remove it, this computer cannot pair with that machine again for 24 hours.";
pub const MACHINE_REMOVE_MOVE_OPEN: &str =
    "A move from this machine is not over. Finish it or cancel it first, then remove the machine.";
pub const MACHINE_REMOVE_MOVE_AWAY: &str = "A move that began on this machine is still open. After you remove the machine, the move can only be finished or cancelled at that computer.";
pub const DEVICE_KIND_PHONE: &str = "phone";
pub const DEVICE_KIND_TABLET: &str = "tablet";
pub const DEVICE_KIND_COMPUTER: &str = "computer";
pub const PAIRING_FULL_CONTROL: &str =
    "This device will be able to do everything you can do at this computer.";
pub const MOVE_MENU: &str = "Move to…";
pub const MOVE_NO_COMPUTERS: &str = "Add another computer to move a session to it.";
pub const MOVE_THIS_COMPUTER: &str = "this computer";
pub const MOVE_ANOTHER_COMPUTER: &str = "another computer";
pub const MOVE_CHECKING: &str = "Checking…";
pub const MOVE_READY: &str = "Ready";
pub const MOVE_CHECK_FAILED: &str = "{machine} did not answer.";
pub const MOVE_TITLE: &str = "Move this session";
pub const MOVE_SHEET_MACHINE: &str = "Computer";
pub const MOVE_SHEET_PROJECT: &str = "Project on {machine}";
pub const MOVE_DATA_NOTICE: &str = "The conversation and the changed files go to {machine}, over the connection you already use to reach it.";
pub const MOVE_CONTINUE_AFTER: &str = "After the move";
pub const MOVE_CONTINUE: &str = "Continue the work";
pub const MOVE_WAIT: &str = "Wait for me";
pub const MOVE_STOP_TURN: &str = "Stop the turn and move";
pub const MOVE_TRUST_NOTICE: &str =
    "This copy will be trusted on {machine}, like the folder it comes from.";
pub const MOVE_BUTTON: &str = "Move";
pub const MOVE_PROGRESS_STOPPING: &str = "Stopping the agent";
pub const MOVE_PROGRESS_PACKING: &str = "Packing the work";
pub const MOVE_PROGRESS_SENDING: &str = "Sending {done} of {total}";
pub const MOVE_PROGRESS_CLONING: &str = "Cloning the project on {machine}";
pub const MOVE_PROGRESS_UNPACKING: &str = "Setting it up on {machine}";
pub const MOVE_PROGRESS_STARTING: &str = "Starting the agent";
pub const MOVE_DONE: &str = "Moved to {machine}.";
pub const MOVE_RECORD: &str = "Moved to {machine}, {time}";
pub const MOVE_OPEN_THERE: &str = "Open there";
pub const MOVE_BRING_BACK: &str = "Bring it back";
pub const MOVE_ARRIVED: &str = "Moved here from {machine}, {time}";
pub const MOVE_ARRIVED_NO_TIME: &str = "Moved here from {machine}";
pub const MOVE_AGO_NOW: &str = "just now";
pub const MOVE_AGO: &str = "{duration} ago";
pub const MOVE_UNFINISHED: &str = "A move to {machine} didn't finish.";
pub const MOVE_FINISH: &str = "Finish";
pub const MOVE_CANCEL_MOVE: &str = "Cancel the move";
pub const MOVE_CLOSE: &str = "Close";
pub const MOVE_CANCELLED: &str = "The move was cancelled.";
pub const MOVE_NOTHING_LOST: &str = "Nothing was lost: the session is still here.";
pub const MOVE_FORCED: &str =
    "The session was released here. If {machine} had started it, it is still running there.";
pub const MOVE_DIFFERENT_ORIGIN: &str = "{machine} has a project with a different origin: {origin}. If it is the same project, choose it.";
pub const MOVE_SAME_PROJECT: &str = "This is the same project";
pub const MOVE_FACTS: &str = "{changed} changed files, {new} new files, {size}";
pub const MOVE_MEMORY_NATIVE: &str = "The conversation continues with its own memory";
pub const MOVE_MEMORY_PACKAGE: &str = "The last {count} messages are handed over";
pub const MOVE_STAYS_IGNORED: &str = "{count} ignored files stay here";
pub const MOVE_STAYS_LARGE: &str = "{name} is too large and stays here";
pub const MOVE_STAYS_SECRET: &str = "{name} may hold a secret and stays here";
pub const MOVE_TRY_AGAIN: &str = "Try again";
pub const MOVE_FORCE: &str = "Release it here anyway";
pub const MOVE_PAUSED_COPYING: &str = "The move to {machine} stopped part of the way.";
pub const MOVE_PAUSED_NOWHERE: &str = "The session left {source}, but {machine} did not start it.";
pub const MOVE_PAUSED_CANNOT_FINISH: &str =
    "This move cannot be finished from here. You can cancel it.";
pub const MOVE_PAUSED_CANCELLING: &str =
    "{machine} did not answer the cancel, so the move is not undone there yet.";
pub const MOVE_PAUSED_CANCELLING_HERE: &str =
    "{source} did not answer the cancel, so the move is not undone yet.";
pub const MOVE_PAUSED_COMMITTING: &str =
    "{source} is still finishing the move to {machine}. Cancel the move again in a moment.";
pub const MOVE_PAUSED_SOURCE_AWAY: &str = "{source} is not answering. You can close this: the move stays as it is, and it is shown here again when {source} answers.";
pub const MOVE_PAUSED_COMPUTER_GONE: &str = "This window does not reach the Soyeht this move went to, on {machine}. You can close this: the move stays open on {source}, and this pane still offers to end it.";
pub const MOVE_NOT_IN_WINDOW: &str = "The Soyeht this session moved to, on {machine}, is not in this window. You can release the session here.";
pub const MOVE_RELEASE_QUESTION: &str = "If {machine} started the session, it is still running there. Releasing it here starts it again on {source}.";
pub const MOVE_RELEASE_KEEP: &str = "Keep it as it is";
pub const MOVE_RELEASE_IN: &str =
    "It is too soon to release this session on {source}. You can do it in {duration}.";
pub const MOVE_BRING_BACK_NEEDS_COMPUTER: &str =
    "Bring it back needs {machine}, which this window does not reach.";
pub const MOVE_OPEN_THERE_NOT_YET: &str = "A session on {machine} can't be opened from here yet.";
pub const MOVE_WAITING_SOURCE: &str = "Waiting for {source} to finish the move.";
pub const MOVE_WAITING_TARGET: &str = "Waiting for {machine} to finish.";
pub const MOVE_UNREACHABLE: &str = "{machine} is not answering. Soyeht keeps trying.";
pub const MOVE_SOURCE_SILENT: &str = "{source} isn't answering. The session hasn't moved.";
pub const MOVE_CLONE_IT: &str = "Clone it there";
pub const MOVE_PUSH_IT: &str = "Push the branch";
pub const MOVE_PUSHING: &str = "Pushing the branch to its origin";
pub const MOVE_PUSH_BUSY: &str = "The branch is still being pushed. Try again in a moment.";
pub const MOVE_REFUSAL_ENGINE_TOO_OLD: &str =
    "{machine} runs a version of Soyeht that can't receive a session. Update it there.";
pub const MOVE_REFUSAL_REPOSITORY_NOT_FOUND: &str =
    "{machine} doesn't have this project open. Open it there first, then move.";
pub const MOVE_REFUSAL_NO_ORIGIN: &str =
    "This project has no origin remote, so Soyeht can't tell whether {machine} has the same one.";
pub const MOVE_REFUSAL_BASE_MISSING: &str = "{machine} can't get the commits this branch is built on. Push the branch from {source}, then move.";
pub const MOVE_REFUSAL_HARNESS_NOT_INSTALLED: &str =
    "{harness} isn't installed on {machine}. Set it up there, then move.";
pub const MOVE_REFUSAL_HARNESS_NEEDS_LOGIN: &str =
    "{harness} isn't signed in on {machine}. Sign in there. Logins never travel with a session.";
pub const MOVE_REFUSAL_FOLDER_NOT_TRUSTED: &str =
    "You haven't trusted this folder on {machine} yet. Trust it there, then move.";
pub const MOVE_REFUSAL_NO_SPACE: &str = "{machine} doesn't have room for this move.";
pub const MOVE_REFUSAL_UNSAFE_PATH: &str = "A file in this move can't exist on {machine} ({name}): it would be written outside the project, or its name collides with another or is not allowed there. Nothing was changed.";
pub const MOVE_REFUSAL_TOO_MANY_MOVES: &str =
    "{machine} is busy with other moves. Wait for one to finish.";
pub const MOVE_REFUSAL_NOT_AN_AGENT_PANE: &str =
    "In a terminal, the conversation belongs to the program that runs there.";
pub const MOVE_REFUSAL_NO_REPOSITORY: &str =
    "This agent isn't working in a git project, so there is no branch to move.";
pub const MOVE_REFUSAL_DETACHED_HEAD: &str =
    "This project isn't on a branch. Check out a branch, then move.";
pub const MOVE_REFUSAL_NO_COMMITS: &str =
    "This project has no commits yet, so there is no branch to move.";
pub const MOVE_REFUSAL_GIT_BUSY: &str =
    "A {operation} is in progress here. Finish or abort it, then move.";
pub const MOVE_REFUSAL_CONFLICTS: &str =
    "Some files have unresolved conflicts. Resolve them, then move.";
pub const MOVE_REFUSAL_NESTED_REPOSITORY: &str =
    "{folder} is a separate git project inside this one. Soyeht can't move its files.";
pub const MOVE_REFUSAL_SUBMODULE_UNPUSHED: &str =
    "The submodule {name} has work that isn't pushed. Push it, then move.";
pub const MOVE_REFUSAL_LFS_UNPUSHED: &str =
    "Some large files managed by Git LFS aren't pushed. Push them, then move.";
pub const MOVE_REFUSAL_TOO_LARGE: &str = "This move is {size}, and a move carries up to {limit}. Push the branch and move again, or commit less.";
pub const MOVE_REFUSAL_TURN_RUNNING: &str =
    "The agent is working. Stop its turn and move, or wait until it finishes.";
pub const MOVE_REFUSAL_OWNS_TASK: &str =
    "This agent owns a task on the board. Release the task first.";
pub const MOVE_REFUSAL_HAS_HELPERS: &str =
    "This agent has helpers running. Let them finish or stop them first.";
pub const MOVE_REFUSAL_CHANGED_SINCE_PREPARE: &str =
    "Files changed while the session was moving, so it stayed here. Try again.";
pub const MOVE_REFUSAL_ALREADY_MOVING: &str = "This session is already being moved.";
pub const MOVE_REFUSAL_ALREADY_MOVED: &str = "This session already moved to {machine}.";
pub const MOVE_REFUSAL_PUSH_FAILED: &str = "The branch could not be pushed. Check that {source} can reach the origin with its own access, and that origin has not moved the branch elsewhere, then try again.";
pub const MOVE_REFUSAL_CLONE_FAILED: &str = "{machine} couldn't clone the project. Check that it can reach the origin with its own access, then move.";
pub const MOVE_REFUSAL_LEASE_RUNNING: &str = "It is too soon to release this session by force: {machine} may still be starting it. Try again in a few minutes.";
pub const MOVE_REFUSAL_OTHER: &str = "This session can't be moved right now.";
pub const MOVE_WARNING_FOLDER_SHARED: &str =
    "Another pane works in this folder. Its changes after the move starts do not travel.";
pub const MOVE_WARNING_MODEL_NOT_OFFERED: &str =
    "{machine} doesn't offer the model this session used, so the agent uses its own default.";
pub const MOVE_WARNING_EFFORT_NOT_OFFERED: &str =
    "{machine} doesn't offer the effort this session used, so the agent uses its own default.";
pub const MOVE_WARNING_MODE_NOT_CARRIED: &str =
    "Permissions are back to {mode} on {machine}. Change them here if you want more.";
pub const MOVE_WARNING_WORKTREE_UNTRUSTED: &str = "This folder isn't trusted on {machine} yet, so its language features stay off until you trust it there.";
pub const MOVE_WARNING_BRANCH_IN_USE: &str =
    "Arrived on the branch {branch} because {original} is in use here.";
pub const MOVE_WARNING_LFS_POINTERS: &str = "Some files are Git LFS pointers. Check the server with git lfs env here, then run git lfs pull to fetch them.";
pub const MOVE_WARNING_LFS_POINTERS_FROM: &str = "Some files are Git LFS pointers. The moved project's .lfsconfig names {name} as their server. Check with git lfs env here before running git lfs pull.";
pub const CLIENT_NAME_MAC: &str = "mac";
pub const CLIENT_NAME_MAC_DEV: &str = "mac-dev";
pub const CLIENT_NAME_IPHONE: &str = "iphone";
pub const CLIENT_NAME_IPHONE_DEV: &str = "iphone-dev";
pub const CLIENT_NAME_DESKTOP: &str = "desktop";
pub const CLIENT_NAME_DESKTOP_DEV: &str = "desktop-dev";
pub const CLIENT_NAME_ANDROID: &str = "android";
pub const CLIENT_NAME_ANDROID_DEV: &str = "android-dev";
pub const USAGE_BAND_WARNING_FROM: f64 = 0.5;
pub const USAGE_BAND_DANGER_ABOVE: f64 = 0.8;
pub const CONTEXT_BAND_WARNING_ABOVE: f64 = 0.75;
pub const CONTEXT_BAND_DANGER_ABOVE: f64 = 0.9;
pub const USAGE_RING_LAST_KNOWN_ARC_OPACITY: f64 = 0.45;
pub const USAGE_RING_UNAVAILABLE_OPACITY: f64 = 0.46;
pub const USAGE_WINDOW_WEEKLY_KEYWORD: &str = "week";
pub const WINDOW_MARKS_FOLDER: &str = "windows";
pub const WINDOW_MARKS_PROGRAM: &str = "soyeht-desktop";
pub const SAVED_MACHINES_FILE: &str = "machines.json";
pub const SAVED_MACHINES_LEAVE_MS: u64 = 5000;
pub const CRASH_REPORTS_FOLDER: &str = "crashes";
pub const CRASH_REPORTS_INCOMING_PREFIX: &str = "incoming-";
pub const RESPONSE_ATTACHMENTS_TRANSFERS: u64 = 4;
pub const RESPONSE_ATTACHMENTS_BYTES: usize = 4194304;
pub const RESPONSE_ATTACHMENTS_AGE_MS: u64 = 30000;
pub const PACKAGE_FETCH_ATTEMPTS: u64 = 4;
pub const PACKAGE_FETCH_RETRY_BASE_MS: u64 = 2000;
pub const EDITOR_PREFETCH_LINES: u32 = 160;
pub const EDITOR_PAGE_LEAD_DIVISOR: u32 = 4;
pub const EDITOR_TAB_WIDTH: u32 = 4;
pub const EDITOR_TAB_HISTORY: u32 = 64;
pub const EDITOR_SAVE_ATTEMPTS: u32 = 30;
pub const EDITOR_SAVE_RETRY_MS: u32 = 100;
pub const EDITOR_INDENT_UNIT: &str = "    ";
pub const EDITOR_INDENT_OPENERS: &str = "{[(";
pub const WRITING_COUNT_STILL_MS: u64 = 240;
pub const WRITING_COUNT_EVERY_MS: u64 = 1000;
pub const VOICE_FRAME_MS: u64 = 32;
pub const VOICE_SAMPLE_RATE: u64 = 16000;
pub const VOICE_TURN_WINDOW_SECONDS: u64 = 8;
pub const VOICE_START_THRESHOLD: f64 = 0.5;
pub const VOICE_END_THRESHOLD: f64 = 0.35;
pub const VOICE_END_OF_TURN_THRESHOLD: f64 = 0.5;
pub const VOICE_LEVEL_WINDOW_MS: u64 = 32;
pub const VOICE_SPEECH_START_MS: u64 = 96;
pub const VOICE_PRE_ROLL_MS: u64 = 320;
pub const VOICE_HISTORY_MS: u64 = 2000;
pub const VOICE_SILENCE_MS: u64 = 350;
pub const VOICE_INCOMPLETE_SILENCE_MS: u64 = 2000;
pub const VOICE_FINALIZE_TIMEOUT_MS: u64 = 3000;
pub const VOICE_BUFFERED_FINALIZE_MS_PER_AUDIO_SECOND: u64 = 500;
pub const VOICE_BARGE_IN_MS: u64 = 350;
pub const VOICE_PROBE_TIMEOUT_MS: u64 = 1500;
pub const VOICE_HALF_DUPLEX_TAIL_MS: u64 = 300;
pub const VOICE_START_DEADLINE_MS: u64 = 5000;
pub const VOICE_WATCHDOG_MS: u64 = 3000;
pub const VOICE_FIRST_BUFFER_MS: u64 = 10000;
pub const VOICE_OUTPUT_TICK_MS: u64 = 16;
pub const VOICE_ENERGY_MARGIN_DB: f64 = 6.0;
pub const VOICE_ENERGY_SPAN_DB: f64 = 12.0;
pub const VOICE_ENERGY_RISE_DB: f64 = 0.05;
pub const VOICE_ENERGY_SILENCE_DB: f64 = -60.0;
pub const VOICE_KOKORO_GAP_SECONDS: f64 = 0.12;
pub const VOICE_SPEECH_SPEED_MIN: f64 = 0.25;
pub const VOICE_SPEECH_SPEED_MAX: f64 = 4.0;
pub const VOICE_CLOUD_PROMPT_MAX_CHARS: u64 = 600;
pub const VOICE_CLOUD_MAX_RESPONSE_BYTES: usize = 16777216;
pub const VOICE_CLOUD_DEADLINE_BASE_SECONDS: u64 = 120;
pub const VOICE_CLOUD_UPLOAD_BYTES_PER_SECOND: u64 = 65536;
pub const VOICE_CLOUD_DEADLINE_CEILING_SECONDS: u64 = 3600;
pub const VOICE_CLOUD_IDLE_SECONDS: u64 = 60;
pub const VOICE_CLOUD_MAX_RECORDING_SECONDS: u64 = 600;
pub const VOICE_CLOUD_DEFAULT_LANGUAGES: &str =
    "en-US|pt-BR|es-ES|fr-FR|de-DE|it-IT|ja-JP|ko-KR|zh-CN";
pub const VOICE_CONTINUERS: &str = "mhm|mmm|mm hmm|uh huh|hmm|aham|uhum";
pub const VOICE_SCRIPTS_WITHOUT_BLANKS: &str =
    "1000-109F|1780-17FF|0E00-0EFF|3040-30FF|3400-4DBF|4E00-9FFF|F900-FAFF|20000-2A6DF";
pub const VOICE_SENTENCE_MIN_CHARS: u64 = 16;
pub const VOICE_SENTENCE_MAX_CHARS: u64 = 240;
pub const VOICE_SENTENCE_STOPS: &str = ".!?…";
pub const VOICE_SENTENCE_WIDE_STOPS: &str = "。！？";
pub const VOICE_SENTENCE_CLOSERS: &str = "\"')]”’»」』）";
pub const VOICE_SENTENCE_ABBREVIATIONS: &str =
    "mr.|mrs.|ms.|dr.|prof.|st.|sr.|sra.|dra.|av.|vs.|e.g.|i.e.";
pub const VOICE_PICTOGRAPHS: &str =
    "1F000-1FAFF|2190-21FF|2300-23FF|2600-27BF|2900-297F|2B00-2BFF|20E3|200D|FE0F";
pub const VOICE_ADDRESS_PREFIXES: &str = "http://|https://|www.";
pub const VOICE_ADDRESS_OPENERS: &str = "([{<\"'";
pub const VOICE_REPLIES_REMEMBERED: u64 = 64;
pub const AVATAR_STEPS_PER_SECOND: u64 = 30;
pub const AVATAR_SPEAKING_STEPS_PER_SECOND: u64 = 60;
pub const AVATAR_IDLE_STEPS_PER_SECOND: u64 = 10;
pub const AVATAR_SETTLE_MS: u64 = 1500;
pub const WATCH_VERSION: u64 = 1;
pub const WATCH_MIN_VERSION: u64 = 1;
pub const WATCH_ID_CHARS: u64 = 128;
pub const WATCH_SESSION_CHARS: u64 = 64;
pub const WATCH_CODECS_MAX: u64 = 8;
pub const WATCH_CODEC_CHARS: u64 = 16;
pub const WATCH_TIMING_KIND_CHARS: u64 = 16;
pub const WATCH_MESSAGE_BYTES: usize = 49152;
pub const WATCH_SPEECH_CHUNK_BYTES: usize = 32768;
pub const WATCH_SPEECH_BYTES: usize = 786432;
pub const WATCH_SPEECH_SAMPLE_RATE: u64 = 16000;
pub const WATCH_SPEECH_CHUNK_WAIT_MS: u64 = 5000;
pub const WATCH_SENTENCES_AHEAD: u64 = 2;
pub const WATCH_TIMINGS_MAX: u64 = 64;
pub const WATCH_REPLY_CHARS: u64 = 600;
pub const WATCH_REPLY_INTERVAL_MS: u64 = 250;
pub const WATCH_PROMPT_CHARS: u64 = 2000;
pub const WATCH_NAME_CHARS: u64 = 64;
pub const WATCH_WORKSPACES_MAX: u64 = 64;
pub const WATCH_NOTICE_CHARS: u64 = 160;
pub const WATCH_ASK_TITLE_CHARS: u64 = 120;
pub const WATCH_ASK_DETAIL_CHARS: u64 = 300;
pub const WATCH_ASK_OPTIONS_MAX: u64 = 4;
pub const WATCH_ASK_OPTION_CHARS: u64 = 40;
pub const WATCH_KEEP_ALIVE_MS: u64 = 10000;
pub const WATCH_IDLE_MS: u64 = 30000;
pub const WATCH_PEERS_MAX: u64 = 4;
pub const WATCH_PROMPTS_REMEMBERED: u64 = 16;
pub const WATCH_FACE_FILES_MAX: u64 = 65;
pub const WATCH_FACE_BYTES: usize = 9437184;
pub const WATCH_FACE_PATH_BYTES: usize = 96;
pub const WATCH_FACE_MAX_SIDE: u64 = 256;
pub const WATCH_FACE_IDLE_MS: u64 = 66;
pub const WATCH_FACE_SPEAKING_MS: u64 = 33;
pub const WATCH_FACE_HEIGHT_SHARE: f64 = 0.6;
pub const REMOTE_SSH_CONNECT_SECONDS: u64 = 10;
pub const REMOTE_SSH_ALIVE_SECONDS: u64 = 15;
pub const REMOTE_SSH_ALIVE_MISSES: u64 = 4;
pub const REMOTE_BRIDGE_GREETING: &str = "soyeht-connect 1";
pub const REMOTE_BRIDGE_COMMAND: &str =
    "exec sh -c 'PATH=\"$PATH:$HOME/.local/bin\" exec soyeht connect --start'";
pub const RACE_PROMPT_CHARS: u64 = 40;
pub const RACE_MIN_HARNESSES: u64 = 2;
pub const RACE_MAX_HARNESSES: u64 = 4;
pub const RACE_LABEL_PREFIX: &str = "race: ";
pub const RACE_TITLE_SEPARATOR: &str = " · ";
pub const RACE_MUST_NOT_CHANGE: &str = "Nothing outside what the prompt asks for.";
pub const RACE_CANCEL_REASON: &str = "Another harness was kept.";
pub const PERMISSION_FULL_ACCESS_KIND: &str = "full_access";
pub const MOVE_PARTS_IN_FLIGHT: u64 = 2;
pub const MOVE_PART_RETRIES: u64 = 3;
pub const MOVE_PART_PAUSE_MS: u64 = 500;
pub const MOVE_PROGRESS_MS: u64 = 250;
pub const MOVE_FORCE_RELEASE_AFTER_MS: u64 = 120000;
pub const MOVE_COMMIT_WAIT_MS: u64 = 30000;
pub const MOVE_RETRY_PAUSE_MS: u64 = 1000;
pub const MOVE_UPDATE_WAIT_MS: u64 = 1000;
/// The harnesses whose question dialogs the engine reports (contract 28, section 7).
pub const RENDERED_DIALOG_HARNESSES: &[&str] = &["registry.claude-acp", "registry.codex-acp"];
/// Image types that claude-agent-acp and codex-acp forward as model input and that both
/// providers accept; any other image is linked.
pub const INLINE_IMAGE_TYPES: &[&str] = &["image/png", "image/jpeg", "image/gif", "image/webp"];
pub const MODEL_CATEGORY: &str = "model";
pub const EFFORT_CATEGORY: &str = "thought_level";
pub const PERMISSION_MODE_CATEGORY: &str = "mode";

/// The palette role a pane state's dot is colored from; each client resolves the role.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StateDot {
    Success,
    Accent,
    Warning,
    Muted,
    Secondary,
}

impl PaneState {
    /// The wire spelling of the state (`waiting_for_you`).
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Starting => "starting",
            Self::Working => "working",
            Self::Idle => "idle",
            Self::WaitingForYou => "waiting_for_you",
            Self::Cancelling => "cancelling",
            Self::NoSignal => "no_signal",
            Self::Recovering => "recovering",
            Self::Dead => "dead",
            Self::Unknown => "unknown",
        }
    }

    /// Whether an agent in this state is in the middle of a turn: it can be stopped, what
    /// is typed is queued, and the header counts the time.
    pub fn is_turn_running(&self) -> bool {
        matches!(
            self,
            Self::Working | Self::WaitingForYou | Self::Cancelling | Self::NoSignal
        )
    }

    /// The role of the state's dot.
    pub fn dot(&self) -> StateDot {
        match self {
            Self::Starting => StateDot::Secondary,
            Self::Working => StateDot::Success,
            Self::Idle => StateDot::Success,
            Self::WaitingForYou => StateDot::Accent,
            Self::Cancelling => StateDot::Secondary,
            Self::NoSignal => StateDot::Warning,
            Self::Recovering => StateDot::Secondary,
            Self::Dead => StateDot::Muted,
            Self::Unknown => StateDot::Muted,
        }
    }
}

/// A pane action with a keyboard shortcut, the same on every client: Command and Shift on the
/// Mac, Control and Shift elsewhere.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaneShortcut {
    SplitRight,
    SplitDown,
    FocusLeft,
    FocusRight,
    FocusUp,
    FocusDown,
    NextPane,
    PreviousPane,
    NewPane,
    ClosePane,
    ZoomPane,
    NextWorkspace,
    PreviousWorkspace,
}

impl PaneShortcut {
    /// Every shortcut, in the order a menu lists them.
    pub const ALL: [Self; 13] = [
        Self::SplitRight,
        Self::SplitDown,
        Self::FocusLeft,
        Self::FocusRight,
        Self::FocusUp,
        Self::FocusDown,
        Self::NextPane,
        Self::PreviousPane,
        Self::NewPane,
        Self::ClosePane,
        Self::ZoomPane,
        Self::NextWorkspace,
        Self::PreviousWorkspace,
    ];

    /// The key with no modifier held: one character, or `left`, `right`, `up` or `down`.
    pub fn key(&self) -> &'static str {
        match self {
            Self::SplitRight => "\\",
            Self::SplitDown => "-",
            Self::FocusLeft => "left",
            Self::FocusRight => "right",
            Self::FocusUp => "up",
            Self::FocusDown => "down",
            Self::NextPane => "]",
            Self::PreviousPane => "[",
            Self::NewPane => "n",
            Self::ClosePane => "w",
            Self::ZoomPane => "z",
            Self::NextWorkspace => "pagedown",
            Self::PreviousWorkspace => "pageup",
        }
    }

    /// The character the key types with Shift held (the key itself when Shift changes nothing).
    pub fn typed(&self) -> &'static str {
        match self {
            Self::SplitRight => "|",
            Self::SplitDown => "_",
            Self::FocusLeft => "left",
            Self::FocusRight => "right",
            Self::FocusUp => "up",
            Self::FocusDown => "down",
            Self::NextPane => "}",
            Self::PreviousPane => "{",
            Self::NewPane => "n",
            Self::ClosePane => "w",
            Self::ZoomPane => "z",
            Self::NextWorkspace => "pagedown",
            Self::PreviousWorkspace => "pageup",
        }
    }

    /// The key as a menu names it: `|`, `-`, `Left`, `N`.
    pub fn label(&self) -> &'static str {
        match self {
            Self::SplitRight => "|",
            Self::SplitDown => "-",
            Self::FocusLeft => "Left",
            Self::FocusRight => "Right",
            Self::FocusUp => "Up",
            Self::FocusDown => "Down",
            Self::NextPane => "]",
            Self::PreviousPane => "[",
            Self::NewPane => "N",
            Self::ClosePane => "W",
            Self::ZoomPane => "Z",
            Self::NextWorkspace => "Page Down",
            Self::PreviousWorkspace => "Page Up",
        }
    }
}

/// The character an editor types after `opening` to close the pair, when it closes one
/// (brackets and quotes).
pub fn editor_closing(opening: &str) -> Option<&'static str> {
    match opening {
        "(" => Some(")"),
        "[" => Some("]"),
        "{" => Some("}"),
        "\"" => Some("\""),
        "'" => Some("'"),
        _ => None,
    }
}

/// Whether `typed` is a character that closes a pair (a closing bracket or a quote), so
/// typing it over the same character already there steps over it.
pub fn editor_closes_pair(typed: &str) -> bool {
    matches!(typed, ")" | "]" | "}" | "\"" | "'")
}

/// The palette role a syntax highlight is colored from; each client resolves the role.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HighlightRole {
    Accent,
    SyntaxType,
    Warning,
    Muted,
    Success,
    Ink,
}

impl HighlightKind {
    /// The role of the highlight's color.
    pub fn role(&self) -> HighlightRole {
        match self {
            Self::Keyword => HighlightRole::Accent,
            Self::String => HighlightRole::Success,
            Self::Comment => HighlightRole::Muted,
            Self::Number => HighlightRole::Warning,
            Self::Type => HighlightRole::SyntaxType,
            Self::Function => HighlightRole::Accent,
            Self::Property => HighlightRole::Ink,
            Self::Operator => HighlightRole::Accent,
            Self::Punctuation => HighlightRole::Ink,
            Self::Constant => HighlightRole::Warning,
            Self::Variable => HighlightRole::Ink,
        }
    }
}

impl UsageProvider {
    /// The name the clients show for the provider.
    pub fn display_name(&self) -> &'static str {
        match self {
            Self::Claude => "Claude",
            Self::Codex => "Codex",
            Self::Cursor => "Cursor",
            Self::Opencode => "OpenCode",
            Self::Antigravity => "Antigravity",
        }
    }

    /// The provider whose meter reads a harness: the first rule of `usageHarnesses` whose text the
    /// harness id holds, whatever the case.
    pub fn for_harness(harness_id: &str) -> Option<Self> {
        let id = harness_id.to_lowercase();
        [
            ("claude", Self::Claude),
            ("codex", Self::Codex),
            ("cursor", Self::Cursor),
            ("opencode", Self::Opencode),
            ("antigravity", Self::Antigravity),
        ]
        .into_iter()
        .find(|(fragment, _)| id.contains(fragment))
        .map(|(_, provider)| provider)
    }
}

impl ConfigOption {
    // A selector has a role when its category (its id when it has none) names it.

    /// Whether this option is the agent's model selector.
    pub fn is_model(&self) -> bool {
        self.category.as_deref().unwrap_or(&self.id) == MODEL_CATEGORY
    }

    /// Whether this option is the agent's effort selector.
    pub fn is_effort(&self) -> bool {
        self.category.as_deref().unwrap_or(&self.id) == EFFORT_CATEGORY || self.id == "effort"
    }

    /// Whether this option is the agent's permission selector.
    pub fn is_permission_mode(&self) -> bool {
        self.category.as_deref().unwrap_or(&self.id) == PERMISSION_MODE_CATEGORY
            || self.id == "mode"
    }
}
