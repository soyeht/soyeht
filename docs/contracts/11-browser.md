# Contract 11 · Browser (web pane)

Status: CLOSED on 2026-09-11; §11 (human mode) added the same day, gated by its spike. Design: screens 13, 13b and 13c in
`design/soyeht-desktop.pen`. Decisions taken without an explicit answer are
marked "(assumed)"; they follow the recommendation given at the time.

## 1. What it is
A fourth pane type next to terminal, agent and editor: `mode: "web"`. It
renders a real web page with the platform's native web view (WebKit on Mac;
the platform web view in the desktop app). It lives in the workspace grid
like every other pane (assumed), so it can be split, resized, moved and
opened several times per workspace (limit in §8). Opening a URL that already
has a web pane in the workspace focuses that pane instead of creating a new
one, unless the caller asks for a new pane.

## 2. How a page gets opened
- **Address bar**: a URL, or a bare host (`example.com` becomes `https://`).
  `localhost`, `127.0.0.1` and `[::1]` with a port become `http://`. There is
  no search engine fallback.
- **New pane** (screen 13c): the empty state lists the development servers
  running on this Mac, read by the engine from the system's listening TCP
  ports (`lsof` on macOS and Linux; a curated port list on Windows), each
  with port, command, working directory and the page title when the server
  answers. The list refreshes every 5 s while the empty state is visible.
- **Links in terminal and agent panes**: a clicked `http(s)` link opens in a
  web pane when the "open links in Soyeht" preference is on. Default: on for
  `localhost` and `127.0.0.1`, off for everything else (those go to the
  system browser).
- **Agent**: through the MCP tools in §5.
- **Project file**: `web.open {path}` shows a file of the workspace as a page, served by the engine
  (§5b). The agent writes the page into the project and opens it; there is no server to start.

## 3. Controls (screen 13)
Back, forward, reload (`Shift` for a reload that ignores the cache), address
bar with a lock or "not secure" mark, open in the system browser, DevTools
(the WebKit inspector), device viewport presets (iPhone SE, iPhone 15 Pro,
iPad, "responsive" with width × height and rotate), zoom, find in page,
screenshot to clipboard or file, and **Pick element** (§4). The status bar
shows the local server (port and process id) when the page is local, the
viewport size, console counts (warnings and errors) and the session state.
In the Mac's address field the local server's name shows only while the whole
address fits beside it, and an address longer than the field ends in an
ellipsis. Multiple web panes are ordinary panes; there is no tab strip inside the pane.

A click or scroll is a person's input in a pane only when it reaches that pane's own page while the
page is on screen: a page behind another tab or covered takes none. On Linux and the Mac a key is
the pane's whenever its page holds the keyboard, drawn or not, and a page that leaves the screen
gives the keyboard up, so what is typed next does not reach it; a paste or a cut is the person's
input, and on Linux so is the text an input method commits; on the Mac only its keys are counted. On
the Mac the trackpad's gestures and Paste, Cut, Delete, the emoji picker and dictation chosen in the
menu bar are a person's input too. On Windows the page's window takes the input itself and the
program hears only when the page takes the keyboard by itself and of keys held with Ctrl or Alt or
that type no character: in a page that already holds the keyboard, plain typing, a click, a scroll, a
paste from its menu and committed text are not counted yet. The pane's own back, forward, reload and
address are the person's input too. What each client counts is `contracts/vectors/person-input.json`.

A page whose process ended says so in the pane, with Reload. On the Mac a page that does not open (no
server, no network, a certificate that is not trusted) does too, and Reload asks for the address that
failed; a server that asks for a name and a password cannot get them here, and the pane says that. A
link to a new window opens in the same page, and never from a project's page. A download is refused,
and on the Mac a line says so. The dialogs of a page (`alert`, `confirm`, `prompt`) are closed at once.
A page whose address has a user name before its site (`https://name@site`) is not opened: the engine
holds no such address, and the pane would go on showing the page before.

In the Web place, which shows web panes alone, the header's split opens another web pane beside the
one it is on, private if that one is and at its address (blank for a project's file, §5b). A split
asks for the address again, so a page reached by a form post or a one-time link is fetched anew. It
is a new pane for every agent rule: no agent drives it, and it has no hand-back state.

## 4. Pick element → agent (screen 13b)
Turning "Pick element" on injects a script that highlights the element under
the pointer; `Esc` turns it off; `Shift`-click adds to a multi-selection (up
to 20 elements). The page never receives the selection click. On click the
pane builds a package:
- page URL and title; the shortest unique CSS selector; the element path
  (tag and classes from the root); an HTML snippet (outer HTML capped at
  2 KiB); computed styles (box, color, background, font, border, radius,
  display, position); accessibility role, name and state; the rectangle in
  viewport and page coordinates; a cropped PNG of the element plus a 16 px
  margin (max 640 px wide);
- **component name and source file:line, when the page exposes them**:
  React 18 (fiber debug source), React 19 (owner stack), Vue (the inspector
  attribute written by the Vite plugin, or the component file recorded on
  the element), Svelte (the location metadata Svelte attaches in dev mode).
  Production builds and other frameworks carry no source; the field is
  simply absent and the agent locates the code from the selector and HTML.
The package is attached to the composer of the agent pane the user chooses
(default: the last focused agent pane of the workspace). The user adds the
request and sends; it travels as `pane.prompt {attachments}` (ACP content
blocks: one text block with the package as Markdown, one image block).

## 5. Agent tools (MCP on the engine; contract 03 tool list)
`web_open {url | path, workspaceId?, newPane?, incognito?}` → `{paneId}` (§6 for when it answers; `path` is §5b); `web_navigate {paneId,
url | "back" | "forward" | "reload"}`; `web_snapshot {paneId, screenshot?}` →
page title, URL and the accessibility tree with refs `e1…eN` (interactive
and named elements only); `web_click {paneId, ref}`; `web_type {paneId, ref,
text, submit?}`; `web_press {paneId, key}`; `web_hover`; `web_select {ref,
value}`; `web_scroll {ref? | dx, dy}`; `web_wait {text? | selector? |
networkIdle? , timeoutMs}`; `web_evaluate {paneId, js}` (behind a permission
request; never granted by an agent permission mode; "allow once" covers only that one request —
the same caller, code and site, for one use — and shows the code in `presentation.command`); `web_screenshot {paneId, fullPage?}`;
`web_read {paneId, screens?}` (§5a);
`web_console {paneId, since?}` (level, text, source and time; never request
or response bodies); `web_network {paneId, since?}` (method, URL, status,
duration and size; never headers or bodies); `web_resize {paneId, preset |
width, height}`; `web_close {paneId}`.

### 5a. Reading a page (ADR 0109)
`web_read` reads a pane the way a person does. Its result is `{navigationGeneration, title, url,
screens, text, links, endOfPage, truncated}` plus one image. A host must:
- read from the top of the page, one screen at a time, up to `screens` (default 4, at most 12),
  scrolling the way the platform's own scrolling does and not by dispatching input events into
  the page; when the document does not scroll but the page's main scroller is an element inside
  it, scroll that element;
- return one image of the screens joined in page order, bounded by the screenshot limit and, because
  the agent receives it as base64 inside one message of its protocol (1 MiB) with the text beside
  it, and a harness may carry the result twice in it, by a quarter of that message (`webAgentImageBytes`,
  256 KiB; scale the picture down first), in which
  a bar that stays fixed on screen appears once and no row of the page is missing at a joint;
- return the visible text of the screens in reading order, each piece once, and the visible
  `http(s)` links with their text, each once;
- run no script of the app in the page's own JavaScript world, and leave no global, handler,
  node, attribute or patched function in it;
- leave the page where the person had it: it puts the scroll position back before it answers,
  also when the read fails, and does not when a person took over;
- stop with `HUMAN_TOOK_OVER` as soon as a person's input reaches the pane, and with an error if
  the pane is resized during the read.

`screens` says how many screens the image holds. `endOfPage` is false when the read stopped before
the page ended (the screen limit, the time budget, or a scroll that did not move); `truncated` is
true when a limit cut the text (64 KiB), the links (100), or what the host reads of a very large
document, or when the answer had to be trimmed to fit its byte budget. `web_screenshot` with
`fullPage` uses the same reading and adds `endOfPage` to its result: it covers at most 12 screens.

How the Mac does it (native page-down, snapshots of the view, an isolated content world) is in
ADR 0109; Linux and Windows implement the same contract with their own web view.

The app's own scripts run in a separate JavaScript world. The page's own world holds only
`web_evaluate`, the console and network capture, and the component probe of Pick element, and the
capture and the probe are used only on a development host (`localhost`, `*.localhost`, `*.local`,
loopback and private network addresses). When the pane leaves a development host the capture is
removed and its readings and counts are cleared: on any other site `web_console` and `web_network`
return nothing. `web_wait` with `networkIdle` is weaker than the page's own request counting
would be: it holds when the document is complete and no resource has finished loading for
500 ms; a request still in flight is not seen.

The pane's user agent carries the tokens of the Safari installed on the Mac
(`Version/<its version> Safari/605.1.15`, read at run time; the major version that ships with the
system when it cannot be read), because sites treat a WebKit view without them as an embedded
browser. It is the same engine and claims no other browser (ADR 0109).

Refs expire at every navigation; a stale ref returns `STALE_REFERENCE` and
the agent must snapshot again. Every agent action is performed in the
visible pane, so the user watches it happen; the pane shows an "agent
driving" badge while a tool runs (on Windows and Linux it stands in the control
band beside the address, as the page there may be a window of its own over the
pane). A client that connects while an agent drives a pane shows nothing there until
the next command starts. Once an agent has used a pane, human input
in it (click, typing, address bar) pauses agent driving and the next tool call
returns `HUMAN_TOOK_OVER` until the user hands control back from the badge
(contract 05, "your turn"). In a pane no agent has used there is nothing to
hand back: the person's input pauses nothing and no badge shows. A client
learns of an agent's use from the commands it runs and from `web.agent_driving`
(§7), so a session or page made after the use still yields to the person; the
engine keeps no record of it, so a client that has just started knows of none
until the next one. The engine's own reload (§5b) is no agent's use. Both
clients pass `contracts/vectors/web-control.json`.

### 5b. A project file as a page (ADR 0166, section 9)
`web.open` takes `path` in place of `url`: a path relative to the workspace folder. Exactly one of
`url` and `path` is given; both, or neither, is `INVALID_PARAMS`. The engine serves the file read-only on
the loopback interface for the life of the pane, and the pane shows it as it shows any `http` address. The
pane's `url` is that loopback address, so the address bar, `web_snapshot` and every other tool work on it as
on a page of a development server, and its record carries `projectPath`, the path that was opened, so that
the page can be served again (below) and a client that cannot show it can name it.

**What the page can read.** The page's script can read every file below the directory of the file that
was opened, except those with a part of the path that starts with `.` (a dotfile, `.git`): the whole
directory tree, not only the files the page names. A file opened at the workspace root therefore lets the
page read the whole project minus its dotfiles, and `path` at the root is allowed. Nothing above that
directory is served: `path` must stay inside the workspace folder, by the rule the editor uses to open a file
(one function, `resolve_in`, covered by the editor's containment fuzz test), so an absolute path, a `..`
part and a link that leads out of the folder are refused (`INVALID_PARAMS`); it must also name an existing
regular file (a missing file is `NOT_FOUND`), and no part of it may start with `.`, contain `:` or a
backslash, end with a dot or a space, or be the name of a Windows device (`CON`, `NUL`, `COM1`, ...), on
every system, so that a name means the same wherever the project is opened. Every request is checked again
on the canonical path, so a link made after the page opened does not lead out either. A file over
`webProjectFileBytes` is refused, only `GET` and `HEAD` are answered, a request names a file and never a
directory (no listing), and `Range` is answered with `206` (WebKit needs it for audio and video).

**Who can ask.** The address is `http://127.0.0.1:<port>/<token>/<path>`: a port the engine chooses at open
and a random token of 256 bits (the engine's own `auth::token`, compared in constant time). The engine
listens on the loopback interface only. The token keeps out a program or a web page that does not know the
address: another page in a pane, a script that probes local ports, another user of this machine. It does not
keep out whoever can read the address, and every client of the engine can: it is the pane's `url` on the
phone and in the other clients' lists, and in the result of `web_read` and `web_snapshot`. A request whose
`Host` is not the loopback address on the page's port is refused, so that a name that an attacker made point at
`127.0.0.1` (a rebinding) gets nothing even from someone who has learned the token. The sandboxed page has the
origin `null`, so the answers allow it to read them (`Access-Control-Allow-Origin: null`) and no other
origin. At most `webProjectPageConnections` connections are served at once.

**What the page is.** Every answer carries a content security policy that gives the page an opaque origin
(`sandbox allow-scripts`: no cookies, no storage, no windows, no forms, whatever the cookies of the other
development servers on `127.0.0.1` are) and names the page's own address, `http://127.0.0.1:<port>`, for
everything it may load or fetch (`default-src`, `script-src`, `style-src`, `connect-src`, with `data:` and
`blob:` for what the page makes itself; `'self'` is not used because a sandboxed page's own origin is opaque and
WebKit does not match it). The page cannot fetch from the agent, the engine, another local server or the
network, and cannot load a script, style, image or frame from anywhere else. The policy governs what the web
view loads for the page; it does not govern WebRTC or DNS lookups, which a Chromium-based view lets a sandboxed
page use, so where the view allows them a script could still send what it reads out through them. The page is
the work of the person's own agent and reads only the project's files, and this limit is why the reach above
is stated and not hidden. Answers are never cached (`no-store`) and carry `nosniff`.

**The page cannot navigate away.** A pane that holds `projectPath` goes only to addresses with the
scheme, host and port of the address the engine holds for it (`contracts/vectors/project-page-origin.json`,
passed by `soyeht_protocol::web::same_origin` and the Swift client). The pane is made with its
`url` already set, whoever opens it, so every host holds the limit before the first load; a host that finds a
pane with `projectPath` and no `url` lets nothing load but the page it will be given. Every host that renders a
web page refuses any other navigation of that pane: a link, `location`, a redirect, a new window and a command;
a frame of the page may also hold the addresses the page makes itself (`about:blank`, `about:srcdoc`,
`data:` and `blob:`), which the sandbox and the policy above already govern. The engine refuses
`web_navigate` to another origin with `NAVIGATION_REFUSED`, and does not believe a `web.host.navigated` of
another origin for such a pane (the same error): a host that was led away does not move the pane's address, which
the next hosts take their limit from. Without this a script could carry a file it
fetched out of the page in an address. The Mac and the desktop client implement it; a client that did not
could be navigated away by the page. Known limit: WebKitGTK reports a top-level and a frame navigation the
same way, so a top-level `data:`, `blob:` or `about:srcdoc` navigation is decided as a frame's and is put
back after it commits.

**The page follows the files, and not the build.** The engine reloads the pane's page when a file that
the page's server has served since the page last loaded changes, once a burst of changes has settled; a
change to any other file under the folder (a build output, `node_modules`, a file the page never asked
for) reloads nothing. A file the page asked for before it existed counts too: when it appears, the page is reloaded. A page that is
changed again and again is reloaded at a growing interval, from half a second to two seconds at most, so a save
after a burst of edits is on screen within two seconds, and the interval is back at its start when a change
arrives after a quiet gap. The reload is
the engine's own: the command carries `background` in its access (§7), so no host selects the pane, raises its
window or moves focus for it. A pane that has gone to another address is left where it is, and a pane with no
host connected is not reloaded.

**Same file, same pane.** Opening a file that a live pane of the workspace still shows focuses that pane,
unless `newPane` is set; a pane that has since gone to another address is not that pane. A page counts
against `webPanesPerWorkspace` like any web pane.

**When it ends, and after a restart.** Closing the pane ends the server. A pane that holds `projectPath` is
served again when the engine starts: it gets a new port and token, and its `url` is updated, so that the page
is back at every login and update with no new pane. A file that is no longer there leaves the pane as it was.

**Who can load it.** The page is served on the loopback interface of the computer that runs the engine, so
only a client on that computer loads it. A paired phone, which is remote, shows a card with the pane's title
and `projectPath` and the button "open on the Mac", and never the address with its token; it does not render
the page. The `web_open` and all agent commands on a project page ask no
question about the session of `127.0.0.1` and never probe or grant it: the sandboxed page never has one. Without a web host connected it is
`WEB_HOST_UNAVAILABLE`, as for any agent's pane.

**Not verified.** Windows: the file, the server and the watch are written for it and the path rules have
cases that run on any system, but nobody has run a project page on Windows; the link cases run only on
systems with symbolic links.

## 6. Session, cookies and privacy (assumed)
- One persistent WebKit data store per Soyeht profile on this Mac (Dev and
  Release never share). Logins persist across restarts. An "incognito pane"
  option uses a non-persistent store.
- The agent may not use a signed-in session silently. The first `web_*` call
  that would send cookies for a domain raises `pane.permission_requested
  {kind: "web_session", domain}` with the options "this task only", "always
  in this workspace", "deny". No agent permission mode answers this request.
  The call that opens a page is such a call: an agent's `web_open` of a pane
  that is not incognito makes the pane empty and sends it to the address as a
  `navigate` command, so the host says whether the address's site has cookies
  before the page loads, and the permission request is the same one
  `web_navigate` raises. The answer to `web_open` is `{paneId}` once the host
  accepts the navigation, or the error that stopped it, which can take as long
  as the person needs to answer (the MCP server waits about 70 s). When the
  open fails (a denied session, a host error, a timeout) the empty pane is
  closed and nothing is recorded under the call's idempotency key, so the same
  call made again asks again; made again while the first is still waiting, it
  joins it. A second `web_open` of the same address before the host has
  reported the first pane's address opens a second pane. A pane a person
  opens loads the address at once, and so does an incognito pane, which has no
  session to protect. An answer counts only for the site it named: if the pane
  moves to another site before the person answers, the waiting command fails
  without running and nothing is granted for the new site, while "always in
  this workspace" is still recorded for the named site only. Every agent
  command that is not a navigation names the site it was decided for
  (`_soyehtAccess.site`), and the host refuses it with `STALE_REFERENCE` when
  the page shown, or the one being loaded, is of another site: it looks before
  it runs the command, during a read or a wait, and before it returns what it
  read. The site is compared before the cookies are looked at. While the page
  of that site is on its way the host waits for it, within the command's own
  time limit. The site is the one the pane was sent to by the last `navigate`
  with an address that the host accepted, which the engine remembers until the
  host reports where the page arrived, or refuses a command that names no
  element with `STALE_REFERENCE`. An agent's back or forward goes to a page
  this pane already showed, and the address is known only on arrival: the next
  command there asks for that site.
  Answering "always in this workspace" also answers any other open session
  questions for that site in the same workspace, and a later "deny" of another
  question never removes an existing grant from what the pane shows.
- No cookie import from other browsers in v1. Only `http` and `https`
  navigations; everything else is refused with an explicit message.
- Console and network readings are kept in memory only (rings of 500 and
  300 entries) and are never written to the database.

## 7. Engine and clients (contract 08)
The page runs in the client that hosts the pane; the engine keeps the pane
record and routes agent calls to that client.
- `pane.create {mode: "web", url, incognito?}`; pane record fields
  `{url, title, viewport, incognito, projectPath?}` (persisted, contract 07; navigation
  history is not persisted in v1).
- Engine → client request `web.command {paneId, command, args, timeoutMs}` →
  result. `args._soyehtAccess` says who asks and what the session may do: `{session, evaluation,
  background?}`. `background: true` marks a command the engine sends on its own, which is no act of a
  person. It counts only on a `navigate` with `action: reload` (the reload of a project page, §5b), which a host
  does without selecting the pane, raising its window or moving focus, whatever the session says; on any other
  command a host ignores the key. A host that does not know the key reads the command as a
  person's, which is why it is a key and not a new session. A host that holds the page of a pane whose
  `projectPath` is set and whose `url` has a different origin than the page it shows (the engine served it
  again after a restart, §5b) loads the pane's `url`. When no connected client hosts the pane (the Mac app is closed)
  tools fail with `WEB_HOST_UNAVAILABLE`.
- `servers.local.list` → `[{port, pid, command, cwd, title?}]`; event
  `servers.local.changed`. The list leaves out the engine itself, any
  other program whose command starts with `soyeht`, and the process the engine
  runs as an agent's program: that of each open agent pane whose process has not
  ended (an ended agent filters nothing) and the candidate of a harness switch
  in flight. Only that process: a port held by a child of an agent's program is
  still listed, the harness's own included. None of these is a project to open,
  and the address bar still opens any address.
- Events `web.navigated {paneId, url, title}`, `web.console_counts {paneId,
  warnings, errors}`, `web.agent_driving {paneId, on}`.
- Errors: `STALE_REFERENCE`, `HUMAN_TOOK_OVER`, `WEB_HOST_UNAVAILABLE`,
  `NAVIGATION_REFUSED`.
- iPhone in v1 shows a web pane as a card with title and URL and the
  button "open on the Mac"; it does not render the page.

## 8. Limits (also added to the table in contract 08)
10 web panes per workspace; snapshot ≤ 200 KiB (truncated with a marker);
screenshot picture ≤ 256 KiB (`webAgentImageBytes`; `webScreenshotBytes`, 2 MiB, stays the largest the engine takes); `web_read` ≤ 12 screens, text ≤ 64 KiB, links ≤ 100; `web_evaluate` result ≤ 64 KiB; console ring 500,
network ring 300; `web_wait` timeout ≤ 60 s; local-server list ≤ 50 entries; a served project file ≤ 16 MiB
(`webProjectFileBytes`: the page's own pictures, fonts and short clips, and each request reads its file whole into
memory, so the limit is also the most one request holds) and 32 connections at once
(`webProjectPageConnections`: a page fetches a few dozen files in parallel when it loads, and a page that
opens connections without end must not take the engine's threads).
At most 64 web commands wait for their host at once, and at most as many callers wait for one of
them (`webCommandWaiters`); one more of either is refused with `pane_busy`.

## 9. Out of v1
Driving the user's everyday browser (Chrome or Safari) in human mode,
public preview URLs or tunnels, cookie import, extensions, recording,
PDF export, per-request interception, rendering web panes on the iPhone,
a certificate-trust UI for local HTTPS (the system trust store is used).

## 10. Changes to other contracts
- 08: methods, events, errors and limits from §7 and §8.
- 03: the MCP tool list gains the `web_*` tools; the current app's
  `open_web` becomes `web_open`.
- 05: agent web actions feed the state phrase ("testing localhost:5173").
- 07: web pane record persisted; console and network never persisted.
- 04 and 02: new permission kind `web_session`, never answered by an agent permission mode.

## 11. Human mode (computer use)
The tool mode of §5 is for the user's own pages: fast, structured, and
detectable by third-party sites, which does not matter there. Human mode is
for sites that must see a person: job boards, feeds, forms on someone
else's site. It is chosen per task (`web_open {mode: "human"}`) and shown
in the pane as a "human mode" badge. Decision (2026-09-11): human mode
runs **only in the Soyeht web pane**, with the pane's own persistent
profile (§6); the user signs in there once. Driving the user's everyday
browser is out of v1 (§9) and may become its own slice later if needed.

What the agent gets and does:
- Only screenshots of the pane (`web_screenshot`) and the actions
  `web_move {x, y}`, `web_click {x, y}`, `web_type {text}`, `web_press`,
  `web_scroll {dx, dy}`, `web_wait`. No snapshot, no `web_evaluate`, no
  script injected into the page, no console or network reading.
- The pane delivers every action to the web view through the same system
  event path a real click or keystroke takes, so the page receives trusted
  events with user activation. The visible cursor does not move and the
  user keeps the mouse and keyboard; the pane may sit on another Space,
  but it should stay visible (an occluded page is told it is in the
  background, like a background tab).
- The pane, not the agent, decides the rhythm: the pointer travels to the
  target along a curved path with varying speed, clicks have press and
  release delays, typing has per-character variation and occasional
  pauses, scrolling comes in steps. The agent asks for "click here"; it
  never controls timing.
- The web view identifies itself as the Safari of the same macOS version
  (a plain user-agent configuration; the engine is the same). It uses the
  persistent profile of §6, so logins, history and cookies look like a
  person's.

What we do not do: solve CAPTCHAs, forge fingerprints, hide the pane from
the user, or bypass two-factor prompts. When the page shows a CAPTCHA, a
login, a two-factor step or anything the agent cannot pass, the pane
pauses with "your turn", the user completes it, and the agent continues
from the next screenshot. A click by the user inside the pane also pauses
the agent. Some sites forbid automation in their terms; the choice to use
human mode on a given site is the user's, and the pane shows the domain
in the badge so the choice is visible.

**Confirmed by the spike (first item of slice 5).** Before any other work
in the slice: a web pane with fabricated system events and a local test
page that checks, in one run: the event arrives as trusted (`isTrusted`),
a pointer move precedes the click, user activation is granted (a popup
opens and a muted video plays on click), the user-agent equals the Safari
string of the running macOS, no automation flag is present, and typing
timing varies between characters. Then one real site, signed in, read-only
(scroll a feed for two minutes) without a challenge. Both green: human
mode stays as written. Any red: the failing check is recorded in
`docs/reports/` and the fallback for that point is decided before the
slice continues (system events posted to the process, or a macOS virtual
machine with its own browser).

## 12. Place in the slice plan
New slice 5, "Browser", right after the editor. Order inside the slice:
**human-mode spike (§11)** → pane, controls and local servers → link
routing → pick element to composer → MCP tools with snapshot and actions
→ console and network → session permission and incognito → human mode
(cadence, badge, hand-back).
