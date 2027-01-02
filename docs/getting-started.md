# Getting started

This guide takes you from the download to a terminal, an agent, and a paired iPhone or iPad. The
button and menu names below are the ones the apps show. For what works on each system in 0.1.0,
read "Status" in the [README](../README.md).

## What you need

- A computer to run Soyeht: a Mac with Apple silicon (macOS 15 or later), a Windows 11 PC, or a
  Linux PC. The terminals and agents run on this computer, and your phone is a window onto it.
- **Git** and **Node.js**. Soyeht lists them as required, and starts the agents' adapters through
  Node.js. The Setup list (below) shows the command that installs each one that is missing.
- At least one agent: Claude Code, Codex, Cursor, OpenCode or Antigravity. The list says "one is enough".
- To use a phone: [Tailscale](https://tailscale.com) on the computer and on the phone, signed in
  to the same tailnet, and a Mac or Linux computer (see "Pair an iPhone or iPad").

## Install

Releases are published on the
[releases page](https://github.com/soyeht/soyeht/releases); until the first one is there, build from
source ([CONTRIBUTING.md](../CONTRIBUTING.md)). Download the file for your system from a release.
Each release lists a `SHA256SUMS`
file you can check the download against.

| System | File | Install |
| --- | --- | --- |
| macOS | `soyeht-<version>-macos-aarch64.dmg` | Open it and drag the app to Applications. |
| Windows | `soyeht-<version>-windows-x86_64.exe`, or `-windows-aarch64.exe` on an Arm PC | Run it. It installs for your user and needs no administrator. A box on the installer, off by default, says "Start Soyeht when I log in". |
| Linux | `soyeht-<version>-linux-<arch>.deb` and `.AppImage` | `sudo apt install ./soyeht-<version>-linux-<arch>.deb`, or make the AppImage executable and run it. |

On Linux the machine must provide a few libraries, and web panes need GTK 3 and WebKitGTK 4.1;
[docs/platforms.md](platforms.md) lists them. The iPhone and iPad app is on the App Store at launch.

## First launch

**On the Mac**, the app may ask two questions:

- "Move Soyeht to Applications?" when it runs from somewhere else, such as the disk image. Choose
  "Move to Applications". The engine needs the app there so macOS remembers the permissions you give it.
- "Keep Soyeht running in the background?" Choose "Turn on" to keep your terminals and agents
  running when you close the window, and to start Soyeht when you log in. "Not now" asks nothing
  more; you can turn it on later from Preferences. If the engine is not running, the setup list
  shows a "Start Soyeht" button.

**On Windows and Linux**, the window starts the engine and the supervisor itself when it finds
none. It asks the same question, "Keep Soyeht running in the background?", with the answers
"Turn on" and "Not now". The setting stays in Preferences, under Setup, as "Start Soyeht at login".
Open Preferences from the Settings button in the rail. On Linux you can also run
`soyeht service install` once (for the AppImage:
`./soyeht-<version>-linux-<arch>.AppImage soyeht service install`).

## Check the setup

The setup list says what this computer has of what Soyeht needs. Its headline is one of "The
Soyeht engine is not running", "Checking this machine", "1 required item missing" (or a count of
missing required items), "Install an agent to start" or "Everything is ready". Each missing item
shows the command that installs it on your system, with a button to copy the command. After you
run it, choose "Check again".

- **Mac:** the list is on the empty workspace, and in Preferences.
- **Windows and Linux:** it is on the welcome screen, and in Preferences under Setup.

## Install and sign in to an agent

Under "Agents · one is enough" the list names the five supported agents (Claude Agent, Codex,
Cursor, OpenCode and Antigravity) with their install commands. Run the command for the one you use, in a
terminal, and choose "Check again". You can also use any other program that runs in a terminal;
open it in a terminal pane.

An agent is listed with one of these states: "Ready", "Installed", "Not checked", "Sign in", "Needs Node.js" (or "Needs uv"),
"Check setup" or "Not installed". Preferences (Agents on the Mac) says why for each one.

The first time you start an agent that is not signed in, its pane shows "Sign in to continue"
with the methods the agent offers. The sign-in runs in a terminal pane next to the agent and you
finish it in your browser ("Finish signing in"). You sign in to the agent's provider, with your
own account. The first start of some agents downloads the agent's adapter package; the picker says
so before you start it, and [PRIVACY.md](../PRIVACY.md) says what is downloaded.

## Open a workspace, a terminal and an agent

A workspace is a folder. Choosing a folder opens the workspace for it, or the one that already
exists.

**On the Mac**

1. In the empty workspace choose "New pane", or choose the "+" in the top bar ("Open a terminal
   or agent pane").
2. Choose the folder with the "Project" button or the "+" in the form ("Choose a directory"),
   then "Choose".
3. For an agent, which is the default, type the first message under "Ask anything", pick the
   agent with the chip that shows its name, and pick a permission mode if the agent
   offers one. Send with the arrow button or Shift-Command-Return.
4. For a terminal, choose "Open a terminal" ("Prefer the command line?"), pick a shell or harness
   from the selector (default "Plain shell"), and start it with the arrow button or
   Shift-Command-Return.

The rail on the left switches between the places of a workspace: Agents, Editor, Web, Tasks,
Terminal, iPhone, Texts, Presentations and Screenplays.

**On Windows and Linux**

1. On the welcome screen, "Open a folder" opens a workspace and a terminal in it. "Start with an
   agent" opens the form: choose the folder ("Choose folder"), choose the agent ("Choose agent"),
   describe what you want under "Describe what you want to make", and press Enter.
2. Later, the "+" in the top bar ("Open a terminal, editor or agent pane") lists "Start with an
   agent…", "Folder…" and, under "Open a pane", Terminal, Editor, Text, Presentation, Screenplay,
   Web (where the system has a web view) and each installed agent.

## Let your agents write to each other

An agent in one pane can send a message to an agent in another, also between two different harnesses in
terminal panes. Ask for it in your own words, for example "ask the agent in the pane Review to check this
change". The message arrives in the other pane with a first line that names the sender and the receiver.

| Harness in a terminal pane | Opened from Soyeht's form | Started by typing its name in a shell |
| --- | --- | --- |
| Claude Code | Receives and sends | Receives and answers on macOS and Linux |
| Codex | Receives and sends | Receives on macOS and Linux |
| OpenCode | Receives and answers | Receives and answers on macOS and Linux |
| Antigravity | Receives and answers on macOS and Linux | Receives and answers on macOS and Linux |
| Cursor | You paste each message | You paste each message |

Started by hand, the harness must run in `zsh` 5.9 or later or `bash` 5.3 or later. Where the table does not
say "Receives", the message waits in the pane and you paste it. "Answers" means that it replies to a message with a
command in its own shell, which it may ask you to allow.

Soyeht types a message only when the harness waits at an empty input line, so it does not mix with what you
are writing. Until then a strip in the pane shows the message and why it waits, for example "Waits for the
turn to end" or "Waits: the input line holds a draft". From the strip you can paste the message yourself, and
then press Enter in the terminal, or dismiss it.

On the Mac the messages between terminal harnesses were tried with Antigravity only; the others were tried
on Linux and, opened from the form, on Windows.
[Contract 29](contracts/29-terminal-messages.md) has every rule.

## Keyboard shortcuts for panes

The shortcuts for panes hold Command and Shift on the Mac and Control and Shift on Windows and
Linux. There is no prefix key to press first. They are also in the Pane menu (and on the
tooltips of the pane's header buttons on Windows and Linux).

| Keys (Mac / Windows and Linux) | Action |
| --- | --- |
| Shift-Command-\| / Ctrl+Shift+\| | Split the pane: the new pane opens to its right (a vertical divider) |
| Shift-Command-- / Ctrl+Shift+- | Split the pane: the new pane opens below it (a horizontal divider) |
| Shift-Command-arrow / Ctrl+Shift+arrow | Move the focus to the pane to the left, right, above or below |
| Shift-Command-] and [ / Ctrl+Shift+] and [ | Move the focus to the next or the previous pane, in the order they are drawn |
| Shift-Command-N / Ctrl+Shift+N | New pane: the menu of the "+" button (Mac: the new pane form) |
| Shift-Command-Z / Ctrl+Shift+Z | Zoom the focused pane to the whole stage; the same key brings the others back. Escape does too, unless a terminal or a text field needs it. The other panes keep running |
| Shift-Command-W / Ctrl+Shift+W | Close the pane (it asks first when it runs a process or holds unsaved text) |
| Shift-Command-Page Down and Page Up / Ctrl+Shift+Page Down and Page Up | Switch to the next or the previous workspace, in the order of the tabs on the top bar |

The bar is the key to the left of Return and the minus is the key next to 0, on a US keyboard.
In a code editor, in a text and in an agent's message box that holds text, Shift-Command-arrow
(Ctrl+Shift+arrow) keeps its meaning, which is to extend the selection; click the pane to leave it,
or use the next and previous keys (an empty message box gives the arrows to the focus). The pane
keys act in the agents' place, the one that shows every pane. On Windows and Linux, Ctrl+Shift+minus
takes Ctrl+_ (readline's undo) and Ctrl+Shift with an arrow takes the key some terminal programs
use. A terminal gets
every other key it had, Ctrl+B included: the pane keys always hold Shift together with the window
key. These keys replace the Command-D, Shift-Command-D, Option-Command-arrow and Command-[ and ]
of earlier builds on the Mac. While a pane is zoomed the arrows and the next and previous keys show the pane they reach. Shift-Command-Z is Redo in a text on the Mac, which still redoes there when there is something to redo; on Windows and Linux Ctrl+Y redoes, as Ctrl+Shift+Z is the zoom. The keys are `paneShortcuts` of `x-clientPolicy` in
`contracts/protocol.json`
([ADR 0183](adr/0183-pane-keys-are-command-shift-and-one-table.md)).

## Pair an iPhone or iPad

A phone connects to a Mac or Linux computer that runs Soyeht, and shows the same panes. Pairing
works on macOS (through the signed Mac app) and on Linux (where you type the six-digit code shown
on the new device, over Tailscale). **On Windows a phone cannot be paired yet**, because the app
cannot yet prove itself to the engine
([ADR 0162](adr/0162-pairing-is-decided-only-by-the-signed-app-on-every-system.md),
[ADR 0163](adr/0163-opening-a-pairing-window-is-the-signed-apps-alone.md)).

1. Install Soyeht on the iPhone or iPad, and keep Tailscale connected on both devices, on the
   same tailnet.
2. On the Mac, choose "iPhone" in the rail (Command-6), then "Pair iPhone or iPad". The sheet
   "Continue on iPhone or iPad" shows a QR code that is valid for 10 minutes. If it says "Not
   reachable from your devices", the line after it says why; with no Tailscale address the code
   cannot be used.
3. On the phone, choose "Scan QR code" and allow the camera. If the camera is not available, open
   "Use a pairing link", paste the link and choose "Connect".
4. The phone shows "Confirm on the computer" and a code of four groups of four characters (on
   Linux, it also shows a six-digit code to type on the computer). The Mac shows "Allow access for"
   and the phone's name, with its own code.
5. **Compare the two codes.** Choose "Allow" only if they are the same. If the Mac shows another
   code, or none, choose "Deny" on the Mac and "Cancel" on the phone.

A paired phone can type in your terminals and answer your agents, so it has the power of the
person at the computer. In the same sheet, "Revoke" ends a phone's access; on the phone, "Forget
this computer" removes the pairing.

## Talk to a workspace's avatar

A workspace can have an avatar, a face you talk to by voice or by text. On the Mac, choose "Avatar of
This Workspace…" in the View menu; on Windows and Linux, in the "+" menu of the top bar. On the iPhone
and iPad, open the workspace's menu in the sidebar and choose "Avatar…". There you add a picture,
choose the agent, how the avatar hears and its voice, and save; the avatar pane then has a microphone
button, to talk, and a speaker button, to read the replies aloud. [docs/avatar.md](avatar.md) says
what each part does, what works on each system and what each sends, and [PRIVACY.md](../PRIVACY.md)
says what leaves your devices.

## Use the Apple Watch

The Apple Watch app is a companion of the iPhone app, not a second app to pair. It shows the avatar of a
workspace on your wrist, speaks its replies in the avatar's own voice and takes your answer. It
needs watchOS 11 or later, the iPhone app installed and paired with a Mac or Linux computer (see
"Pair an iPhone or iPad"), and a workspace that has an avatar (see "Talk to a workspace's avatar"). It is installed on the
watch that is paired with the iPhone, with the iPhone app or from the Watch app on the iPhone.

1. Open Soyeht on the watch. It shows the face of the workspace you looked at last, its name under the
   face and a line of what the avatar says or is reading.
2. To change workspace, press the icon at the top right. It lists the workspaces that have an avatar.
3. To answer, press "Reply". The watch's own text input opens: dictate, scribble or use the keyboard. Your
   words go to the iPhone, which sends them to the agent as your next message, as if you had typed them.
   If it could not be sent, the text stays with a "Send again" button.
4. While the avatar speaks or the agent works, "Stop" stops it. When the agent asks you something (a
   permission request, for instance), the question shows with one button for each answer it offers.
5. A line under the face says when the conversation cannot go on: "iPhone not reachable" (the iPhone is
   out of reach: the face stays still and shows the last state), "The computer is not reachable" (the
   iPhone cannot reach your Mac), "Open Soyeht on the iPhone to pair", or "Update Soyeht on the iPhone" or
   "Update Soyeht on the watch" when the two versions do not speak the same relay.

The watch holds no key to your Mac and cannot reach it: everything it shows comes from the iPhone, and
everything you do on it goes back the same way, so the iPhone must be near and the app installed.
Anyone who can use your unlocked watch can type to your agents and answer their questions, as with an
unlocked iPhone, so the watch's passcode and wrist detection are the lock. When the watch dims (Always
On), what was said is hidden. Forgetting the Mac on the iPhone or revoking the iPhone on the Mac cuts the
watch off too. The watch app has no microphone of its own and asks for no permission; the text input is
the system's. [docs/avatar.md](avatar.md) says what the avatar does, [contract 21](contracts/21-watch-relay.md)
how the two apps talk, and [PRIVACY.md](../PRIVACY.md) what the watch keeps. How the app looks and runs
on a real watch is not yet checked.

## Work on another machine

A window can show the workspaces of an engine on another computer, such as a Linux server or another
Mac, next to the ones on this computer. The terminals and agents of such a workspace run on that
machine and keep running when your laptop sleeps. The route is your own `ssh`, so your keys, your agent,
your jump hosts and your known hosts are the ones you already use ([contract 22](contracts/22-remote-machines.md),
section 4; [SECURITY.md](../SECURITY.md) says what it means that an SSH sign-in reaches the engine).

1. Install Soyeht on the other machine. For a Linux machine with no screen, [docs/server.md](server.md)
   says how.
2. Check that `ssh` reaches it from this computer with a key.
3. On the Mac, open the list of machines at the top of the window and choose "Add machine…". On Windows and
   Linux, choose "Add a machine…" in the "+" menu.
4. Type the address as `user@host`, with `:port` when the port is not 22.

What the window runs on that machine is `soyeht connect`. It joins its standard input and output
to the engine's local endpoint of that account and prints one greeting line first, so a client can find the
start of the engine's bytes after anything a login prints. `soyeht connect --start` also starts the
engine and the supervisor through the login services (`soyeht service install` registers them) when no
engine answers. Its exit status says why it ended:

| Status | Meaning |
| --- | --- |
| 0 | The connection ended, on either side, after the greeting. |
| 1 | A failure; the log line carries its kind, never its text. A `soyeht` older than this command also answers this way. |
| 3 | No engine answered, and `--start` was not given. |
| 4 | The endpoint refused this program (its permissions, or a socket another account bound). |
| 5 | `--start`: the login services are not registered on this machine. |
| 6 | `--start`: the service manager refused, or no engine answered in time. |

A phone or tablet is paired with one machine, and a pairing cannot be approved yet on a server with no
screen.

## Logs and diagnostics

When something goes wrong, use "Copy diagnostics". It puts a report of this Soyeht and its recent
logs on the clipboard, with paths, names, addresses and tokens removed, to paste into an issue.
Read it before you paste it.

- **Mac:** Preferences, General, Diagnostics, "Copy diagnostics". If the engine is not running,
  the button is also in the setup list. Open Preferences from the gear in the rail, or with
  Command-comma.
- **Windows and Linux:** Preferences, Setup, Diagnostics, "Copy diagnostics".
- **Any system:** `soyeht diagnostics` prints the same report from the command line, and works
  when the app does not open.

The report starts with the version, the system and whether the engine and the supervisor run.
The version is also at the bottom of the Preferences sidebar. If Soyeht closes unexpectedly, the
next launch says "Soyeht closed unexpectedly" and saves a crash report on your computer. Nothing is
sent; "Copy report" puts it on the clipboard.

The logs and crash reports are files in Soyeht's data folder, in `logs/` and `crashes/`:

| System | Data folder |
| --- | --- |
| macOS | `~/Library/Application Support/Soyeht.next` |
| Windows | `%LOCALAPPDATA%\Soyeht.next` |
| Linux | `$XDG_DATA_HOME/soyeht-next`, else `~/.local/share/soyeht-next` |

They record event names and kinds of failure, never the text of your messages or terminals.

To report a problem, [open an issue](https://github.com/soyeht/soyeht/issues/new/choose) with
the version, your system and the diagnostics. Do not paste tokens or pairing codes. To report a
security problem, follow [SECURITY.md](../SECURITY.md).
