# App Store submission: iPhone, iPad and Apple Watch

This document holds everything the App Store Connect record of the iPhone and iPad app, and of the
Apple Watch app inside it, needs, so that the owner's part is to paste text and click. It was written
against the code at the commit that added it and brought up to date on 2026-12-14 for the avatar of a
workspace, the voice conversation, the optional on-device models and the watch app (ADR 0176,
contract 21); every claim about what the app does cites the file it comes from, and a line number is
only a place to start looking. Apple's limits and screenshot sizes change, so the sizes and form
wording below are the ones this document knew on 2026-12-14: App Store Connect shows the current ones
next to each field, and where it disagrees, it wins. The build itself is made by `scripts/package_ios.py`
([docs/apps-iphone.md](apps-iphone.md), "Store build"; [docs/release.md](release.md)); nothing here
uploads anything.

## 0. The record in one table

| Field | Value | Where it comes from |
| --- | --- | --- |
| Bundle ID | `com.soyeht.next.ios` | `APP_ID` in `scripts/package_ios.py` and the profile of `apps/ios/ExportOptions.plist`. It is in `contracts/profiles.json` (`profiles.prod.appIds.ios`), and the Xcode project builds the Dev identifier `com.soyeht.next.dev.ios` unless the packager overrides it (ADR 0112). |
| Name under the icon and name of the record | Soyeht Next | `docs/apps-iphone.md`, "Store build"; the production Mac app is also "Soyeht Next". |
| Version | 0.1.0 | `contracts/release.json`; `MARKETING_VERSION` of the project. |
| Build number | the one `package_ios.py` writes from `contracts/release.json` | The Xcode project carries a development number; the packager sets the real one. A second upload of one version needs a new build number (`release.py bump revision`). |
| Devices | iPhone and iPad, one binary, with the Apple Watch app inside it | `TARGETED_DEVICE_FAMILY = 1,2` for the phone app, so iPad screenshots are required; the watch target is `TARGETED_DEVICE_FAMILY = 4` and is embedded in the phone app (`Embed Watch Content`), so there is one App Store record and one `.ipa`. |
| Watch app | Bundle ID `com.soyeht.next.ios.watchkitapp`, a dependent app | `WATCH_APP_ID` in `scripts/package_ios.py`; `apps/ios/WatchInfo.plist` has `WKApplication`, `WKCompanionAppBundleIdentifier` (the phone app) and `WKRunsIndependentlyOfCompanionApp` false: it works with the iPhone app and with nothing else (contract 21). Its App Store profile is `Soyeht Next iOS Watch App Store` (`apps/ios/ExportOptions.plist`, or `SOYEHT_IOS_WATCH_PROFILE`). |
| Minimum watchOS | 11.0 | `WATCHOS_DEPLOYMENT_TARGET` of the watch target in `apps/ios/SoyehtPhone.xcodeproj/project.pbxproj`. The binary holds the two slices a watch runs (`arm64` and `arm64_32`), which `package_ios.py` checks. |
| Minimum system | iOS 18.0 | `IPHONEOS_DEPLOYMENT_TARGET` in `apps/ios/SoyehtPhone.xcodeproj/project.pbxproj`. |
| Price | Free, no in-app purchases | The code imports no StoreKit; there is nothing to sell. |
| Account or sign-in | None | There is no account in the app or the engine (PRIVACY.md, "In short"). |
| Push notifications | Off in 0.1.0 | `PhonePush.connected` asks for nothing unless the engine offers push, and the release engine never does (`apps/ios/Sources/PhoneNotifications.swift:86-88`, `docs/push-notifications.md`). |

## 1. Listing

Apple's limits are in characters except the keywords, which count bytes. The counts below were
measured, not estimated (all text here is plain ASCII, so characters and bytes are equal).

| Field | Limit | Used |
| --- | --- | --- |
| Name | 30 | 11 |
| Subtitle | 30 | 26 |
| Promotional text | 170 | 156 |
| Description | 4000 | 3321 |
| Keywords | 100 bytes | 95 |
| What's new | 4000 | 14 |
| App Review notes | 4000 | 3940 |

### Name

```text
Soyeht Next
```

If App Store Connect says the name is taken (the name "Soyeht" belongs to an older record, and
names are unique in the store), use "Soyeht Next for iPhone" or "Soyeht Next Companion". Keep the
Mac app's display name and this one equal: the Mac's pairing sheet tells the person to open the
app by its name (`apps/shared/Sources/SoyehtClient/AppName.swift`, `PairingCopy.swift:16`).

### Subtitle

```text
Your Mac's agents, in hand
```

### Promotional text

Editable at any time without a new review.

```text
Pick up your coding agents and terminals from your iPhone or iPad. Pair with your Mac over your private network, then type, answer and review from anywhere.
```

### Description

```text
Soyeht Next is the iPhone and iPad companion of Soyeht for Mac. It needs Soyeht running on your own Mac (a free download from github.com/soyeht/soyeht) and Tailscale on both devices, signed in to the same tailnet. Without them the app only shows how to pair.

Soyeht runs your coding agents as a team, each in its own pane on your Mac. This app puts the same workspaces, terminals and agents in your hand, so a conversation you started at your desk can keep going when you step away.

WHAT YOU CAN DO

- Pair once. Scan the QR code the Mac shows, compare the short code on both screens and allow access on the Mac. The pairing can be revoked from the Mac at any time, or removed from the phone with "Forget this computer".
- Open any pane of your Mac: an agent conversation, a terminal, or a writing document.
- Drive agents: send prompts, answer permission requests, switch the agent's permission mode, model and effort.
- Type in real terminals. The software keyboard has Esc, Ctrl, Tab and arrow keys; a hardware keyboard works like the one on your Mac, with shortcuts in the iPad menu bar.
- Start new panes and workspaces in the folders your Mac works in, and close the ones you no longer need.
- Watch your usage: rings show how much of each agent subscription you have used.
- Dictate messages with the microphone in the composer. Dictation uses Apple's speech recognition, on the device when your language supports it. An optional on-device model can be installed from Settings.
- Give a workspace an avatar, a face you talk to. It thinks with the agent you chose. Press its microphone to talk by voice, with the microphone open until you press it again, or press the speaker to hear the replies read aloud. Voices and turn-taking models that run on the device are optional and download only when you press Install.
- Take the avatar to your wrist. The Apple Watch app shows the avatar of a workspace, speaks its replies in the avatar's own voice and takes your answer by dictation, scribble or a tap. It works through your iPhone, which must be nearby, and the watch never holds the key to your Mac.
- Write with Apple Pencil in any text field, including the terminal.
- Use the whole iPad: every orientation, Split View, Stage Manager, and a board that shows a workspace's panes side by side.

PRIVATE BY DESIGN

Soyeht has no account, no server of its own, no analytics and no advertising. Your terminals, prompts and files stay on your Mac. The app talks only to your own Mac, over your private network, and refuses any other address. The pairing key is stored in the iOS Keychain on this device only. Voice is off until you turn it on: where your language cannot be recognised on the device, Apple's own speech service may process the audio, and Soyeht never receives it.

GOOD TO KNOW

- A paired iPhone or iPad can do what you can do at the Mac, including typing in your terminals. Pair only devices you own, and compare the codes every time.
- The agents run on your Mac, under your own accounts with their providers. Soyeht does not provide them or their models.
- Pairing works with Soyeht for Mac. The Apple Watch app needs the iPhone app, paired.
- Push notifications are not part of this version.
- Soyeht is open source (Apache-2.0). Source, issues and the privacy policy are at github.com/soyeht/soyeht.
```

The first paragraph says what the app needs before it says what it does. That is deliberate: an
app that does nothing without another product must say so on its page (Guideline 2.1, and
Guideline 2.3 on metadata that matches the app). Two choices to know about:

- The description names Tailscale once, as a requirement, because the person cannot pair
  without it. It is a third party's name, used only to say what the app works with. Take it out
  if you would rather not rely on that, and keep "your private network".
- It does not name Claude Code, Codex, Cursor or OpenCode. Their names are other companies'
  marks, and metadata that uses them invites a Guideline 2.3.7 or 5.2 question. The app does
  show the providers' logos in its composer (finding F8), but the listing does not need to.

### Keywords

Comma-separated, no space after a comma, no repeat of the name or the category (Apple already
indexes those), and no other company's mark (so no "tailscale", "claude", "ssh" or "apple watch":
the app does not use SSH, and a keyword that does not describe the app is a rejection reason).
"watch" alone is a plain word and describes the watch app.

```text
terminal,developer,coding,agents,remote,mac,companion,workspace,dictation,ai,avatar,voice,watch
```

### What's new in 0.1.0

The first version of an app has no "What's New" field in App Store Connect; it appears from the
second version. Keep this text for then, and for the TestFlight "What to Test" field.

```text
First release.
```

### URLs and other fields

| Field | Value |
| --- | --- |
| Support URL | `https://github.com/soyeht/soyeht/issues` (the place PRIVACY.md and README.md give for help) |
| Marketing URL | `https://github.com/soyeht/soyeht` (no other website exists; do not invent one) |
| Privacy Policy URL (required) | `https://github.com/soyeht/soyeht/blob/main/PRIVACY.md` |
| Privacy Choices URL | leave empty; there is nothing to opt out of |
| Copyright | `2026 <the legal name of the publisher>`; only the owner knows it |
| SKU | any private string, for example `soyeht-next-ios` |
| Primary language | English (U.S.) |
| Version release | Manually release (see the checklist: the Mac download must be public first) |
| Price and availability | Free, all territories |

The privacy policy is a Markdown file that GitHub renders; it is public, dated and versioned in the
repository, which is acceptable as a URL. If the repository is ever renamed or made private, the
URL must change in the same pull request that does it.

### Categories

- Primary: **Developer Tools**. The app is a companion for people who run coding agents and
  terminals.
- Secondary: **Productivity**.

### Age rating

Apple's questionnaire was rebuilt in 2025 (ratings of 4+, 9+, 13+, 16+ and 18+, with new
questions). The answers below are by topic, so they hold whichever way the form words them. Expected
result: **4+**. Answer each form question by the topic it asks about; if the form has a question
this table does not cover, answer it truthfully and keep the reason as a note here.

| Topic | Answer | Reason |
| --- | --- | --- |
| Violence (cartoon, realistic, graphic) | None | The app makes no content of its own. |
| Sexual content or nudity | None | Same. |
| Profanity or crude humour | None | Same. |
| Horror or fear themes | None | Same. |
| Alcohol, tobacco or drug references | None | Same. |
| Medical or wellness information | None | Not a health or wellness app. |
| Gambling, contests, loot boxes | None | Nothing is sold or won (no StoreKit). |
| Unrestricted web access | No | There is no browser in the app. A link in a terminal opens in Safari or in a web pane on the Mac (`apps/shared/Sources/SoyehtClient/PhoneTerminalLinks.swift:12-24`). Only HTTP and HTTPS links open at all. |
| User-generated content | No | Nothing the person writes, says or uploads is shared with other people. The picture of an avatar goes to the person's own computer; the voice is turned into text and sent to the person's own agent. |
| Generated or AI content, chatbots | Yes, in the sense below | The agents the person runs on their own Mac write the replies, under the person's own accounts; the avatar reads those replies aloud and relays what the person says. Soyeht provides, hosts and filters no model. The app itself makes no text, image or voice with a model of its own, except the optional on-device voice and recognition models (Kokoro, Nemotron, Silero VAD, Smart Turn), which turn text into speech and speech into text on the device. |
| Microphone or camera recordings that are stored or shared | No | The microphone is read on the device, turned into words by Apple's speech recognition or the optional on-device model, and not recorded to disk; the camera reads a pairing QR code and drops the picture. The Apple Watch app has no microphone access. |
| Messaging and chat between users | No | The person talks to agents on their own computer; the app has no way to reach another person. |
| Advertising | No | No advertising or analytics code. |
| Parental controls, age assurance | No | None are built. |

One thing to say if the form asks about generated text: the agents the person runs on their own
Mac write text (code, prose) under the person's own accounts with the providers; Soyeht does not
provide, host or filter them (README.md, "Status"). The avatar adds a face and a voice to the same
text and nothing else: it does not write a character of its own, though the person can write a
persona for it in plain text. If Apple raises the rating because of that, accept the higher rating
rather than argue it; a 13+ or 16+ would not block the release. The Apple Watch app is rated with the
iPhone app; the record has one age rating.

## 2. App Privacy ("nutrition label")

**Answer: "Data Not Collected"**, and the app does **not** track. This is what PRIVACY.md says
("App Store privacy answers") and what `apps/ios/Resources/PrivacyInfo.xcprivacy` declares, and
the code supports it. Apple's definition of "collect" is data sent off the device in a way that lets
the developer or a third-party partner read it for longer than needed to serve the request. The
developer runs no server and receives nothing, so no category applies.

### Where the data goes, from the code

| Data the app handles | Where it goes | Why it is not "collected" | Evidence |
| --- | --- | --- | --- |
| Terminal input, prompts, answers to permission requests, attached photos and files | The person's own Mac, over a WebSocket on the tailnet or loopback | The developer has no access; the Mac is the person's own. | `Wire.swift:78-80` opens the socket; `DeviceIdentity.swift:41,96-107` accepts only loopback and `100.64.0.0/10` or the tailnet IPv6 range; attachments in `AgentComposerAttachmentViews.swift:97-125` |
| Pairing credential: a private key made on the device, the access token, the Mac's public key and address | The iOS Keychain, `AfterFirstUnlockThisDeviceOnly` (ADR 0177: readable after the first unlock so the iPhone app can answer the watch while locked), so not in a backup or iCloud Keychain | Stays on the device. | `CredentialVault.swift:23`, `DeviceIdentity.swift:219` |
| The device's name | The person's Mac, once, in the pairing request, so the Mac can show "Allow access for ...". | Goes to the person's own computer, not to the developer. | `PhoneModel.swift:66` |
| Camera image | Read on the device for a QR code, then dropped | Never stored or sent. | `QRScanner.swift:41`, `PhoneHome.swift:193` |
| Voice for dictation and for the avatar's voice conversation | Apple's speech recognition, on the device when the language supports it | Apple's own framework; the developer never receives the audio. If the language cannot be recognised on the device, Apple's service may process it under Apple's terms, and that includes the short recognition that listens to the person talk over the avatar. | `AppleSpeechRecognizer.swift:37` (`requiresOnDeviceRecognition` is set whenever the recognizer supports it), `MicrophoneCapture.swift:17-55` |
| The words of a voice conversation | The person's own Mac, as the next message to the avatar's agent, exactly as if typed | The Mac is the person's own; from there the agent's provider receives it, under the person's own account (PRIVACY.md, "The agents you run"). | `AvatarPaneSession.swift`, contract 20 |
| The reply text read aloud | The device's speaker, through the system's voice or the optional on-device Kokoro voice (or a cloud voice the person adds under "Cloud providers" on the avatar screen) | Nothing leaves the device for the built-in or on-device voices. A cloud voice the person adds receives the text of each sentence it reads. | `AvatarVoiceKit.swift`, `KokoroVoices.swift`, `CloudSpeechConfiguration.swift`, `AvatarSettingsModels.swift` |
| Avatar picture, name, persona text and settings | The picture and name go to the person's own Mac, once, when the person chooses "Add to library"; a small copy of the picture stays in the device's own data folder; the persona and the settings go to the Mac when the person chooses "Save" | The Mac is the person's own computer; nothing is sent before the person chooses. | `AvatarReplicaCalls.swift`, `AvatarPictureCache.swift`, `AvatarSettingsScreen.swift`; contract 19 sections 1 to 3 |
| The avatar's face (a package of pictures the Mac built from the person's picture) | From the person's own Mac to the device, over the same private connection, kept in the device's own data folder (`avatar-faces/`) and checked by size and SHA-256 before it is kept | Comes from the person's own computer; leaves the device only for the watch (below). | `AvatarPackageStore.swift`, contract 19 section 8 |
| Models that run on the device (Nemotron about 642 MB, Kokoro about 333 MB, Silero VAD about 1 MB, Smart Turn about 17 MB) | Downloaded from the model host (Hugging Face) after the person presses Install, then run on the device | Nothing about the person is sent beyond what any download shows (the IP address, which is not one of Apple's data types unless it is used for a location or an identifier, and it is not). Each can be installed or removed under "On-device models" on the avatar screen. | `NemotronModel.swift:41-52`, `VoiceModelStores.swift`, `AvatarSettingsModels.swift`, PRIVACY.md "Model downloads" and "The avatar and voice conversations" |
| Apple Watch relay: workspace names, the avatar's reply text, the speech of each sentence, a question with its answers, the avatar's picture files; and from the watch the text typed, dictated or scribbled, a stop and an answer | Between the person's own iPhone and the person's own Apple Watch, over WatchConnectivity (the system's link) | Both devices are the person's. The watch holds no credential for the Mac and cannot reach it; it keeps no history of replies or of what was typed. The text input on the watch is the system's (dictation and handwriting recognition there are Apple's, under Apple's terms); the app has no microphone code on the watch. | `apps/ios/Sources/PhoneWatchLink.swift`, `apps/ios/Sources/Watch/`, contract 21 sections 1 and 14; PRIVACY.md "Apple Watch" |
| What the watch keeps | The app's own storage on the watch: the avatar pictures of the listed workspaces, a random identifier it made for itself (so the phone knows the same watch again), the workspace shown last, the list of workspace names the system keeps as the application context | Never leaves the watch except to the iPhone. | `apps/ios/Sources/Watch/SoyehtWatchApp.swift`, `apps/ios/Resources/Watch/PrivacyInfo.xcprivacy` |
| Settings (theme, text size, clipboard switch, dictation vocabulary, read-aloud switch of a workspace) | `UserDefaults` on the device | Never leaves it. | `PrivacyInfo.xcprivacy` reason `CA92.1`; `DictationVocabulary.swift:39` |
| Clipboard | A program in a terminal may copy to the clipboard only if the person turned that on, and the app can never read it | Off by default; write-only. | `SystemClipboard.swift:17`, `TerminalClipboardPreferences.swift:13-18` |
| Push token | Not requested in 0.1.0 | The release engine never offers push, so the app never asks Apple for a token. | `PhoneNotifications.swift:86-100` |
| Crash logs | None from the app itself; Apple may pass crash logs of people who chose "Share with App Developers" through App Store Connect | That is Apple's service. | PRIVACY.md "Crash reports and diagnostics" |

### The avatar and the voice: what the strings and the answers keep saying

The avatar pane (ADR 0166, slice 11) opens the voice conversation when the person presses its microphone
button, and `PRIVACY.md` ("The avatar and voice conversations") and the usage strings of both apps were
written for it. The answers here must keep saying what they say:

- The microphone is open from the moment the person starts the conversation until they stop it, not
  while a button is held: the usage string says so.
- Where the language cannot be recognised on the device, a probe (the recognizer that listens to someone
  talking over the avatar) sends audio to Apple's recognition service even though the person did not tap
  anything for it; the speech-recognition usage string and the privacy answers say that audio may be
  processed by Apple while a conversation runs.
- A cloud voice or recognizer is chosen by name and shows what it receives before its first use. None is
  built in; the avatar screen has a "Cloud providers" section where the person can add one and enter its
  key (`AvatarSettingsModels.swift`), so nothing is sent to a cloud speech provider unless the person
  adds one.
- The models are downloaded from the model host after the person presses Install, like the dictation model:
  nothing about the person is sent.
- The avatar is made on the person's computer: it downloads the face models and may send the picture to an
  image provider the person added there (PRIVACY.md, "An image provider you add"). None of that is the
  phone's, and no image key is held by the iPhone or iPad app.
- The credential for the Mac is kept with the Keychain class `AfterFirstUnlockThisDeviceOnly`, so the phone
  can answer the watch while it is locked (ADR 0177); it still never leaves the device, and the keys of a
  cloud voice keep `WhenUnlockedThisDeviceOnly`.

### Data types to tick: none

The form asks by Apple's data type. Each answer below is "Not collected", for the reason in the last
column; the source of the statement is PRIVACY.md, and the code it depends on is in the table above.
"Collected" in Apple's sense means data sent off the device in a way that lets the developer or a
third-party partner read it for longer than needed to serve the request.

| Apple's data type | Answer | Where the app handles something like it | Why it is not collected |
| --- | --- | --- | --- |
| Contact info (name, email, phone, address) | Not collected | The device's name is sent to the person's own Mac when pairing. | The Mac is the person's own computer, not the developer's or a partner's (PRIVACY.md, "What stays on your devices"). |
| Health and fitness | Not collected | None. | None. |
| Financial info | Not collected | None; no purchases. | None. |
| Location | Not collected | None; no location or Bluetooth framework is used. | None. |
| Sensitive info | Not collected | None. | None. |
| Contacts | Not collected | None. | None. |
| User content: emails or text messages | Not collected | What the person types or says goes to their own Mac as messages to their own agents. | The Mac is the person's own; the agent's provider is reached from the Mac under the person's own account, not by the app. |
| User content: photos or videos | Not collected | The picture of an avatar (chosen from Photos or Files) goes to the person's own Mac. The camera reads a QR code and drops the image. | Same: the person's own computer; nothing is stored or sent by the developer. |
| User content: audio data | Not collected | The microphone, for dictation and the avatar's voice conversation. | Read on the device by Apple's speech recognition (on the device when the language allows; otherwise Apple's service under Apple's own terms) or by the optional on-device model; no recording is kept and the developer never receives audio. Apple's speech service is a system service, not a partner of the developer. **See owner decision 1.** |
| User content: gameplay content, customer support, other user content | Not collected | Terminal input and output, files, the persona text of an avatar. | They go to the person's own Mac only. |
| Browsing history, search history | Not collected | None; there is no browser. | None. |
| Identifiers (user ID, device ID) | Not collected | The device's pairing key is made on the device and kept in its Keychain; the watch makes a random identifier of its own, kept on the watch and sent to the iPhone. | Neither is sent to the developer or to a partner; there is no advertising identifier. |
| Purchases | Not collected | None; no StoreKit. | None. |
| Usage data (product interaction, advertising data) | Not collected | None; there is no analytics code. | None. |
| Diagnostics (crash data, performance data) | Not collected | No crash reporter of its own. | Apple's own crash logs, for people who chose to share them, are Apple's service. |
| Other data types | Not collected | None. | None. |

Tracking: **No**; there is no advertising identifier, no `AppTrackingTransparency`, no `AdSupport` and no
tracking domain (`NSPrivacyTracking` is false and `NSPrivacyTrackingDomains` is empty in
`PrivacyInfo.xcprivacy:8-11`, and in the watch's manifest). The app has no `NSUserTrackingUsageDescription`,
and must not get one. One privacy label covers the iPhone and iPad app and the watch app inside it.

### PRIVACY.md and the privacy manifest agree

| Statement | PRIVACY.md | `PrivacyInfo.xcprivacy` | Code |
| --- | --- | --- | --- |
| No tracking | "declares ... that it does not track you" | `NSPrivacyTracking` false, no domains | no tracking frameworks |
| No data collected | "Data Not Collected" | `NSPrivacyCollectedDataTypes` empty | see the table above |
| Required-reason APIs | not listed (not a privacy claim) | the phone app's `apps/ios/Resources/PrivacyInfo.xcprivacy` and the watch app's `apps/ios/Resources/Watch/PrivacyInfo.xcprivacy` each declare `UserDefaults` CA92.1, file timestamp C617.1 and boot time 35F9.1 | checked by the authors against `nm -u` (each file's own comment) |
| Watch | "The Apple Watch app is a companion of the iPhone app and works only through it" | the watch manifest: no tracking, no collected data | `apps/ios/Sources/Watch/` has no network, microphone or location code; its only link is WatchConnectivity (`WatchPhoneChannel.swift`) |
| Update check | "The iPhone and iPad app has no update check" | no network API declared for it | `UpdateChecker` exists in `apps/shared` but nothing in `apps/ios` or the shared views starts it; it is a Mac and desktop feature |

No contradiction was found. Two small gaps in PRIVACY.md are listed as findings F7 and F8 below; two statements in it that the avatar's face package and ADR 0177 had made out of date were corrected in the pull request that brought this document up to date (finding F13).

Each manifest covers its bundle's own code and the Swift packages it builds from source (SwiftTerm,
the dictation package and what it pulls in for the phone app; the avatar and relay packages for the watch). `scripts/package_ios.py --validate` asks App Store
Connect whether it would accept the file; after the real upload Apple emails about any
required-reason API the build uses that the manifest lacks (ITMS-91053). Treat such an email as a
manifest edit, not a policy question.

## 3. Export compliance

`ITSAppUsesNonExemptEncryption` is `false` in `apps/ios/Info.plist:26-28` and in the watch app's
`apps/ios/WatchInfo.plist`. With the key present, App Store Connect does not ask the export-compliance
questions again for each build.

The basis, stated conservatively:

1. **The wire to the Mac is not encrypted by the app.** It is a plain `ws://` WebSocket
   (`Wire.swift:78-80`), and the network protects it: Tailscale encrypts the tailnet (WireGuard),
   which is another app's feature, not this one's. Contract 06, section 1, records this.
2. **The only TLS the app can start is the operating system's.** The downloads of the optional
   on-device models (dictation, voices, turn-taking) and the requests to a cloud speech service the
   person adds are HTTPS through the system's networking, and
   the Keychain and Apple's speech service are the system's too. The watch app opens no network
   connection: it talks to the iPhone app through WatchConnectivity, which is the system's link. Encryption done by the operating system's own APIs, with no
   algorithm of the app's own, is the case Apple's flow calls exempt.
3. **The app's own cryptography is authentication only.** It uses CryptoKit for Ed25519
   signatures (`DeviceIdentity.swift:151,191,219`), SHA-256 fingerprints (`:222`) and an HMAC for
   the pairing challenge (`:229`), and SHA-256 to check that a downloaded model, an avatar package
   or the face bundle sent to the watch is the file it was listed as (`AvatarPackageFetch.swift`,
   `WatchFaceBundle.swift`, `PinnedModelDownload.swift`). It encrypts no user data with them. Signing, verifying and
   hashing for authentication, and not for the confidentiality of data, is outside the controlled
   encryption of Category 5 Part 2 (the exclusion for authentication and digital signature).
   There is no AES, ChaCha or other cipher call in `apps/ios`, `apps/shared` or `apps/dictation`
   (a grep for them found none).

If App Store Connect asks anyway (it does when the key is missing from a build):

| Question | Answer |
| --- | --- |
| Does your app use encryption? | Yes (HTTPS and the Keychain count, even through the system) |
| Is your app exempt, or does it qualify for an exemption? | Yes: the encryption is limited to the operating system's own, and the app's own cryptography is for authentication and digital signatures only |
| Does it use proprietary or non-standard algorithms? | No |
| Is it available in France? | Yes. An exempt app needs no declaration |
| Upload a document or self-classification | Not needed |

This is a statement of the facts in the code and how the exemptions read; it is not legal advice.
It should be re-read when the app changes: a cipher of the app's own (for example the app
encrypting its connection itself instead of the system doing it) or a dependency that does one
would change the answer. Before the upload, run `nm -u` on the built app and look for `CCCrypt`, `SecKeyEncrypt`
or a cipher symbol; the packager does not do this check.

## 4. App Review notes

### The companion problem

Without a paired Mac, the app shows only its pairing screen (`PhoneHome.swift:137-170`). It has no
sample data and no demo mode. A reviewer cannot pair on their own: the app accepts only a loopback or
Tailscale address (`DeviceIdentity.swift:96-107`), so a Mac on the reviewer's desk, a hosted engine on the
internet or a LAN address will not work, and a reviewer who has no Tailscale sign-in cannot reach
a tailnet at all. This is the biggest risk to the review (Guideline 2.1, "App Completeness": a
reviewer who cannot reach the features may reject; and 4.2, "Minimum Functionality").

The avatar, the voice and the watch make it worse in three ways, and the notes must not hide them:

- **Everything sits behind the same pairing.** The avatar screen is offered only when the engine
  supports avatars (`docs/avatar.md`), and the watch app shows "Open Soyeht on the iPhone to pair" until
  the iPhone is paired (`WatchWording.unpaired`). A reviewer with no Mac sees none of it.
- **A reviewer with a Mac still needs a provider account for the avatar.** An avatar is saved only with an
  agent that is ready (`docs/avatar.md`, "Give a workspace an avatar"), and an agent is ready only when
  it is installed and signed in on the Mac under the person's own account with its provider (Claude Code,
  Codex, Cursor or OpenCode). Terminals need no account, so a reviewer can pair and type in a terminal; the
  agent conversation, the avatar and the voice conversation need an account that Soyeht cannot lend.
- **The face is made on the Mac, not on the phone.** The engine builds the face from the person's picture
  (the face models, an image provider, and a build the `soyeht avatar` commands or the "Face" section of
  the avatar screen run: `docs/avatar-build.md`, `docs/avatar-image-catalogue.md`). The Apple clients
  include the "Face" section (`AvatarFaceSection.swift`), where the person can install the face models,
  choose an image service and give its key, start the build ("Make the face" or "Try again"), see
  progress and fetch the result when it is ready (contract 19 sections 8 to 11). On a Mac where nobody
  made a face, the avatar pane says "This avatar has no face yet." and the voice and the conversation
  work the same. The watch has nothing to draw until a face is on the phone.

What to provide, in this order of effect:

1. **A demo video (required).** Screen recordings of the real flow on an iPhone and an iPad: the
   Mac's "Pair iPhone or iPad" sheet, "Scan QR code", the two codes compared, "Allow" on the Mac,
   then a terminal with typing (software keyboard row of Esc, Ctrl, Tab and arrows), an agent
   pane with a permission request answered from the phone, dictation, a new pane from the "+",
   the avatar settings sheet, a voice conversation with the avatar (the microphone permission
   prompts, "Talk by voice", talking over a reply, "Read replies aloud"), Settings with the usage
   rings, and the iPad board in landscape. The avatar must have a built face in the recording, or the
   video shows the "no face yet" line and says why. Add the watch: the face, a reply spoken, the "Reply"
   text input and an answer to a permission question. A watch cannot be screen-recorded on the device;
   record it in the watchOS simulator paired with the iPhone simulator (`xcrun simctl io <device> recordVideo`,
   `scripts/check_watchos.sh` builds for it), or film the wrist. Three to five minutes, no voiceover
   needed, captions on. Host it unlisted on a link that needs no login and attach the same file to App
   Review Information (App Store Connect takes common video files as attachments; the field names the
   allowed types). The notes below have a `<DEMO_VIDEO_URL>` to fill.
2. **A real Mac, offered as an option, not a dependency.** The notes give the reviewer the steps and
   the public download, and say plainly what needs a provider account (above). Few reviewers will do
   it; those who do will see the pairing, the terminals and the permission prompts work.
3. **TestFlight, external group, first.** Beta App Review applies the same guidelines with a lighter
   touch, and it asks the companion question (and the watch's) before the real submission does. Put
   the video link in "Test Information".
4. **A demo mode in the app (the only way to put the avatar and the watch in front of a reviewer
   who has no computer; a product change).** It is not built, and this pull request does not build it:
   it is the owner's decision and needs its own ADR (the apps hold no state rules of their own, and a
   second source of state beside the engine is a boundary). What it would take:
   - **A stand-in for the engine inside `apps/shared`**, behind the seam the real client uses, so the
     views stay thin and nothing in the Mac, the iPhone or the watch learns that it is a demo. Today the only
     stand-in is `EngineClientStub`, which exists only in debug builds for tests and which production
     builds deliberately do not carry (`EngineClientStub.swift`); the demo would be a real, small
     implementation, with fixtures in `contracts/vectors/` that the other clients can pass too.
   - **Fixtures that need no network and no account**: a workspace with a terminal that replays a fixed
     scrollback and echoes typing; an agent conversation with a scripted permission request and its answers;
     an avatar with a built face package that the project has the right to ship (an illustrated
     character, never a photograph of a real person; the size of a package is bounded by
     `avatarPictureDimension` and the format's total) and scripted replies, read aloud by the system's
     voice; a usage ring with fixed values.
   - **The voice in the demo**: the microphone and speech-recognition prompts can be real, with the
     recognised words answered by the script, or the demo can offer only the speaker button. The first
     shows the permission flow honestly; it is the owner's choice.
   - **The watch comes nearly for free**: the relay serves the watch from the phone's own replica
     (`WatchRelay` over `WatchFaceSource` and `WatchSpeechSource`), so a demo replica that reports the
     computer as online is served to the watch with the same code.
   - **An entry and an exit**: a "See a sample workspace" button on the pairing screen, a visible
     "Leave the sample" control, a line that says the content is a sample, and no credential, no network
     connection and no Keychain item while it is on. The rule that the app talks only to a loopback or
     tailnet address stays untouched, because the demo connects to nothing.
   - **Tests and screenshots**: client tests that run the fixtures, and the store screenshots taken from
     the demo, which also makes them reproducible without a tailnet (section 5).
   It is a feature of its own, not a patch: the owner decides it, an agent implements it, and the gate
   reviews it as a change to the shared client.
5. **Not recommended: a hosted engine for the reviewer.** The app refuses a non-tailnet address,
   and putting an engine on the open internet to satisfy the review would contradict the product's
   design: the engine listens only on loopback and tailnet addresses ([PRIVACY.md](../PRIVACY.md),
   "How your devices talk to each other"). Tailscale signs people in through an identity provider,
   so giving the reviewer access would mean sharing a login of the owner's, and an auth key must
   never be put in review notes. A shared provider account for the agent is the same problem. Do not do
   any of these.

### Text for the "Notes" field

The notes field holds 4000 characters; this text uses 3321. Fill the two placeholders. Sign-in
required: **off** (there is no account, so no demo account either).

```text
Soyeht Next is the iPhone and iPad companion of Soyeht, a Mac app that runs the person's coding agents in terminal panes. The app has no account, no sign-in and no content of its own. It shows and controls the workspaces, terminals and agent conversations of the person's own Mac, over the person's own private Tailscale network. An Apple Watch app inside it works only through the iPhone app. Without a paired Mac the app shows only its pairing screen, so please use the demo video.

DEMO VIDEO (no sign-in needed): <DEMO_VIDEO_URL>
It shows, in about <N> minutes: pairing ("Pair iPhone or iPad" on the Mac, "Scan QR code", the two codes compared, "Allow"), then a terminal, an agent conversation with a permission request, dictation, the avatar (voice conversation, replies read aloud), the iPad board and the Apple Watch app.

TO TRY IT YOURSELF you need an Apple silicon Mac with macOS 15 or later and Tailscale on both devices (free account), signed in to the same tailnet:
1. Download and open the Mac app from https://github.com/soyeht/soyeht/releases/latest (signed and notarized).
2. On the Mac choose iPhone in the sidebar, then "Pair iPhone or iPad". A QR code appears (valid for 10 minutes).
3. On the phone choose "Scan QR code" and allow the camera. If the camera is not available, open "Use a pairing link" and paste the link.
4. Compare the code on the phone with the code on the Mac. Choose "Allow" on the Mac only if they match.
5. Open a pane from the list. Tap a terminal to type.
Terminals need no other account. An agent conversation, and so the avatar, needs an agent (Claude Code, Codex, Cursor or OpenCode) signed in on the Mac under your own account; we cannot lend one.

THE AVATAR AND THE WATCH
A workspace can have an avatar ("Avatar..." in its menu): its agent with a face and a voice. What you say goes to your own Mac as the next message, as if typed. The microphone stays open from "Talk by voice" until you press it again. The face is built on the Mac from a picture; the app shows progress and fetches it. The watch app is a dependent app of the iPhone app: it shows the avatar, plays its replies and takes text through the system's own text input. It has no microphone code, no network code and no key to the Mac; everything goes through the iPhone.

WHY THESE PERMISSIONS
- Camera: only to read the pairing QR code. The picture is not stored or sent.
- Microphone and Speech Recognition: for dictation and the avatar's voice conversation, through Apple's speech recognition, on the device when the language supports it; otherwise Apple's service may process the audio and Soyeht never receives it. Off until the person taps a microphone.
- Local Network: the Mac is reached by an address on the person's Tailscale network (or loopback). The app refuses any other address.
- No notifications: push is not part of this version.

NETWORK AND APP TRANSPORT SECURITY
The connection to the Mac is a WebSocket to a Tailscale address, which Tailscale encrypts (WireGuard). Only a loopback or Tailscale address is accepted, and the phone and the Mac verify each other's signatures on every connection. The app therefore carries the NSAllowsArbitraryLoads exception for these non-TLS connections. Its only HTTPS requests are optional model downloads (data, never code) the person starts with Install, from huggingface.co, checked by size and SHA-256, and requests to a cloud speech service, only when the person adds one with their own key in the avatar settings.

ABOUT GUIDELINE 4.2.7
The app is not a remote desktop that mirrors the Mac's screen. It draws native views of terminals and agent conversations from structured data, and connects only to a computer the person owns, after approving the pairing on it. It has no store and no account creation.

OTHER
No purchases, no ads, no tracking, no analytics, no data collected (see the privacy policy URL). The agents run on the person's Mac under the person's own accounts; the app itself sends nothing to any provider, except to a cloud speech service when the person adds one with their own key in the avatar settings. A demo account is not needed because the app has no accounts.
```

### Rejection risks and mitigations

| # | Risk | Why | Mitigation |
| --- | --- | --- | --- |
| R1 | **2.1 App Completeness: the reviewer cannot get past the pairing screen** | The app needs a Mac with Soyeht and Tailscale; there is no demo mode. The avatar and the watch need, besides, an agent signed in under a provider account and a face built on the Mac. | The video and the notes above; TestFlight first; the demo mode (item 4), which is the only mitigation that does not depend on the reviewer's effort. Make the Mac app public before submitting, so the link in the notes works. |
| R2 | **4.2 Minimum Functionality: "a thin web view or a remote control"** | Reviewers may see a companion with nothing of its own. | The app is a native client: its own terminal emulator, agent conversation view, writing editors, Pencil handwriting, dictation, the avatar and its voice conversation, usage rings, iPad board and the Apple Watch app. Say so in the notes (done) and show it in the video. |
| R3 | **4.2.7 Remote Desktop Clients** | Apple's rule for apps that mirror a host asks that the client connect only to a computer the user owns, over a local and LAN-based network, with software fully rendered on the host and no store. This app connects over Tailscale, which is not a LAN, to a computer the user owns, and it draws native views from structured data instead of mirroring a screen. A reviewer may classify it as a remote desktop client anyway. | The notes answer the clause directly (done). Read the current 4.2.7 text in the live guidelines before submitting and adjust the wording. If Apple insists on "local network" only, there is no code fix that keeps the product: the answer is the argument that the tailnet is the person's own private network and that the app is not a mirror. |
| R4 | **ATS exception `NSAllowsArbitraryLoads`** (`Info.plist`, the `NSAppTransportSecurity` key) | A blanket exemption asks for a justification, and a review may ask for it. | The notes carry the justification. The file's own comment records why it is still needed: ATS exempts loopback and the `fd7a:` tailnet addresses but not the `100.64.0.0/10` addresses Tailscale gives a device, which a simulator test showed (finding F3 is closed). |
| R5 | **5.1.1 and 5.1.2 data and permissions** | The app asks for camera, microphone, speech recognition and local network. Speech may reach Apple's service while a conversation runs. | Each string says what for and says Apple may process the audio (section 7); the notes repeat the reason; the app asks only when the person uses the feature (`PhoneHome.swift:193`, `AppleSpeechRecognizer.swift:16`). |
| R6 | **5.1.2(i) sharing personal data with third-party AI** | A reviewer may ask whether prompts, speech or a face picture go to an AI service. | They do not go through the app or to the developer. The agents run on the person's Mac under the person's own accounts; the app sends the prompts, the words of a conversation and the picture of an avatar to the person's own computer. No cloud voice, recognizer or image provider is built in. When the person adds a cloud voice or recognizer on the phone, the app sends it the text or the recordings, after the screen said so; PRIVACY.md lists what each provider receives. The notes say so. Re-read the live text of 5.1.2(i) before submitting. |
| R7 | **5.2 third-party marks** | The composer shows provider logos (Lobe Icons, MIT) for the harnesses (finding F8). | The listing names no provider. The logos identify the person's own installed tools; keep a line in the notes if asked. |
| R8 | **2.3.10 and 2.3 metadata about other platforms** | Mentioning another store or platform in metadata. | The listing says "Soyeht for Mac" and nothing else; the Windows and Linux apps are not mentioned. |
| R9 | **2.5.2 code execution** | A terminal can look like running code on the device. | The terminal shows a process on the Mac; the app runs and downloads no code (only the optional model weights, which are data checked by size and SHA-256). |
| R10 | **Metadata mismatch: Mac app not yet public** | The notes link the Mac app; a dead link looks like an incomplete submission. | Publish the GitHub release (the `release_flow.py` "make it public" step) before pressing "Submit for Review". |
| R11 | **2.3 accurate metadata: the avatar's face** | The listing and the watch speak of an avatar; the face is not drawn until the Mac builds it (from the "Face" section of the avatar screen, which needs the face models and an image service). A reviewer who expects a speaking face sees "no face yet". | The description says the avatar is voice and a face "built on your Mac from a picture", not that it works out of the box (section 1). Show a built face in the video. Owner decision 3. |
| R12 | **Content and IP guidelines: a face made from a picture of a real person** | The person can choose any picture, including one of someone else, and an image provider the person added may receive it. | The picture stays on the person's computers and, with a cloud provider added there, goes to that provider under its terms (PRIVACY.md). The sample avatar of a demo mode should be an illustrated character. Read the live guidelines on impersonation and on content generated with a person's likeness before submitting. |

## 5. Screenshot plan

The agent that wrote this document may not take the screenshots; the owner or a device session
will. The app has no demo mode (section 4, item 4), so every screenshot is of a real pairing with a Mac
that has a harmless workspace open (a throwaway folder; no real prompts, paths, names or tokens in
view). The avatar and the watch screenshots need, besides, an agent signed in on that Mac, an avatar
whose face was built there (`docs/avatar-build.md`) and an illustrated character as its picture, not a
photograph of a real person. Take the watch ones from a real watch or from the watchOS simulator
paired with the iPhone simulator; the screenshots of a built face have to come from a build that has
fetched the package (the pane shows "This avatar has no face yet." until then).
Use the Dev or the production build with the production name "Soyeht Next" under the icon, so
text that names the app matches the store.

### Sizes (as of 2026)

| Device | Required size (portrait, pixels) | Notes |
| --- | --- | --- |
| iPhone 6.9" (iPhone 16 Pro Max, 17 Pro Max class) | 1320 x 2868 (also accepted: 1290 x 2796, 1260 x 2736) | Required. A set at this size is scaled down for the other iPhone sizes. |
| iPhone 6.5" (iPhone 11 Pro Max, XS Max) | 1284 x 2778 or 1242 x 2688 | Only if you do not upload the 6.9" set. |
| iPad 13" (iPad Pro M4, Air M2 class) | 2064 x 2752 (also accepted: 2048 x 2732) | Required, because the app runs on iPad. |
| iPad 11" | 1488 x 2266, 1668 x 2420, 1668 x 2388 or 1640 x 2360 | Optional; scaled from the 13" set. |

Landscape screenshots are the same sizes with width and height swapped, and for an app like this
the iPad ones should be landscape. One to ten screenshots per size, PNG or JPEG, no transparency.
Apple adds sizes over time; confirm in App Store Connect's "Screenshots" box, which names the size
it wants.

### Apple Watch sizes (as of 2026)

A watch app needs a set of watch screenshots in the same version page. App Store Connect asks for one of
the sizes below and scales it for the others. Take them in portrait of the watch, PNG or JPEG, no
transparency, one to ten.

| Watch | Size (pixels) |
| --- | --- |
| Apple Watch Ultra (49 mm and the latest Ultra) | 422 x 514 or 410 x 502 |
| Apple Watch Series 10 and 11 (46 mm) | 416 x 496 |
| Apple Watch Series 9 (45 mm) | 396 x 484 |
| Apple Watch Series 6, 7 and 8 | 368 x 448 |

The app runs on the watches watchOS 11 runs on, and its screen is laid out for every size (the face
takes a share of the height, `watchFaceHeightShare`, so the line under it and the reply button are there
without scrolling). One set in the largest size is
enough; take a second in the smallest size (368 x 448) once, to see that nothing is cut. What a watch
shows when dimmed (Always On) hides what was said, so take screenshots with the watch awake.

An app preview (a video, 15 to 30 seconds per size) is optional; the demo video of section 4
is longer and goes to App Review, not to the page.

### Which screens, in order

First three screenshots decide the page; show the product working, not the pairing screen.

| # | iPhone | iPad (landscape) | Shows |
| --- | --- | --- | --- |
| 1 | An agent conversation mid-work, with a permission request and its answer buttons | The board: three panes side by side (an agent, a terminal, another agent) with the sidebar | "Your agents, in your hand" |
| 2 | A terminal with the software keyboard and its Esc, Ctrl, Tab and arrow row | A terminal with a hardware keyboard attached, shortcuts menu showing | Real terminals |
| 3 | The workspace list with several panes and their states | Split View with another app beside Soyeht | Many panes |
| 4 | The composer with dictation on | Apple Pencil writing in a terminal or the prompt | Dictation and Pencil |
| 5 | Settings: the usage rings | The new-pane sheet (agent, model, effort, permission mode) | Control |
| 6 | The avatar pane of a workspace, with its face, the line under the stage ("Listening") and the microphone and speaker buttons | The avatar settings sheet (picture, agent, hearing, voice, persona) | An avatar you talk to |
| 7 | The pairing screen with "Scan QR code" and "Use a pairing link" | The same | Private by design: pairing with your own Mac |

Watch, in this order (up to ten, three is enough): 1 the avatar's face with a reply on the screen, 2 the
agent's question with its answer buttons (a permission request), 3 the "Reply" input open, 4 the workspace
list. Show no real prompt or reply text of a project; use the throwaway workspace.

Each screenshot may carry a one-line caption added outside the app (plain text on the palette
colours, no extra branding). Do not show: real folder paths, a real tailnet address, a real pairing
code, a provider's login screen, any token, a notification (there are none in 0.1.0), or a device
status bar with a carrier name.

## 6. The owner's checklist, in order

The one thing the owner must have before starting: the Apple Developer Program membership active,
the Apple Distribution certificate in the Mac's keychain, and an App Store Connect API key
(`docs/release.md`, "What you must have").

1. **Certificates, Identifiers and Profiles.** Register two App IDs, with no capability on: the phone
   app `com.soyeht.next.ios` and the watch app `com.soyeht.next.ios.watchkitapp` (the store build
   declares no capability, because push is off: `apps/ios/SoyehtPhone.Release.entitlements`, finding
   F5). Make two App Store profiles: `Soyeht Next iOS App Store` for the phone app (or set
   `SOYEHT_IOS_PROFILE`) and `Soyeht Next iOS Watch App Store` for the watch app (or set
   `SOYEHT_IOS_WATCH_PROFILE`). A missing watch profile fails the export.
2. **Build.** On the release Mac, `uv run python scripts/package_ios.py --validate` (the environment
   variables are in `docs/release.md`). It stops with a validated `.ipa` and does not upload.
3. **App Store Connect, Apps, "+", New App.** Platform iOS; Name (section 1); English (U.S.);
   Bundle ID `com.soyeht.next.ios`; SKU; User access Full. Create. The watch app is part of this
   record: there is no second record, and the watch screenshots go in the version page.
4. **App Information.** Subtitle; Category Developer Tools, secondary Productivity; Content
   Rights: say the app does not contain or show third-party content (the person's own agents'
   output is not content the developer licenses); the age-rating questionnaire (section 1);
   Privacy Policy URL.
5. **Pricing and Availability.** Free; all territories.
6. **App Privacy.** Get Started, then "No, we do not collect data from this app", then Publish. Section 2
   has the answer for each of Apple's data types; read owner decision 1 first.
7. **Upload the build.** Transporter, or `xcrun altool --upload-app` with the file the script checked.
   Wait for "Processing" to finish (a few minutes) and for the email.
8. **TestFlight.** Add an internal tester, install on a real iPhone and an iPad, pair with a Mac,
   and an Apple Watch paired with that iPhone, pair with a Mac, and take the section 5 screenshots from
   these builds. Then add an external group with the demo
   video link in "Test Information" and submit it for Beta App Review (section 4).
9. **Version page, 0.1.0 (Prepare for Submission).** Upload the iPhone, iPad and Apple Watch screenshots; paste Promotional text,
   Description, Keywords; Support URL and Marketing URL; Copyright; select the build. The
   export-compliance question does not appear, because the key is in the build.
10. **App Review Information.** Contact name, phone and email (the owner's own); Sign-in required
    off; paste the Notes with the two placeholders filled; attach the demo video.
11. **Version Release.** Choose "Manually release this version".
12. **Publish the Mac app first.** The GitHub release must be public (`docs/release.md`, "make it
    public"), so the link in the notes and the "free download" in the description are true.
13. **Add for Review, then Submit for Review.** When approved, press "Release This Version" the same
    day the Mac release goes out.
14. After release, run the checks in `docs/release.md` ("When something goes wrong") and answer any
    review message the same day; a "Metadata Rejected" for a text is fixed in the page and resubmitted
    without a new build.

## 7. Usage-description check

Every permission the code asks for, checked against `apps/ios/Info.plist` (the phone app) and
`apps/ios/WatchInfo.plist` (the watch app), on 2026-12-14. **No key is missing**, so no plist was
changed by the pull request that wrote this section.

| Permission | Code that asks | Key | Present | Specific enough |
| --- | --- | --- | --- | --- |
| Camera | `AVCaptureDevice.requestAccess(for: .video)` at `PhoneHome.swift:193`; `DataScannerViewController` at `QRScanner.swift:41` | `NSCameraUsageDescription`, `apps/ios/Info.plist:30` | yes | **Yes.** "Scan the QR shown by Soyeht on the computer to pair this iPhone or iPad." says the purpose and the object. |
| Microphone | `AVAudioApplication.requestRecordPermission` at `MicrophoneCapture.swift:55`, on the first tap of a microphone | `NSMicrophoneUsageDescription`, `:32` | yes | **Yes.** "Dictate messages to your agents, or talk with the avatar of a workspace: Soyeht listens while the composer's mic is on, and from the moment you start a voice conversation until you end it." It names both uses and says how long the microphone is open. |
| Speech recognition | `SFSpeechRecognizer.requestAuthorization` at `AppleSpeechRecognizer.swift:16` | `NSSpeechRecognitionUsageDescription`, `:34` | yes | **Yes.** "Turn what you say into text in the agent composer and in a voice conversation with the avatar. Soyeht asks Apple's speech recognition to work on this device when your language supports it; otherwise Apple may process the audio, also while the avatar speaks and you talk over it." It names the voice conversation and Apple's possible server processing. |
| Local network | the tailnet connection through `URLSessionWebSocketTask` at `Wire.swift:78-80` (the system shows the prompt for local addresses; a tailnet address usually does not) | `NSLocalNetworkUsageDescription`, `:36` | yes | **Yes.** "Connect to your own computer that runs Soyeht, to show and control its terminals and agents." It says what is reached and that the app also controls it. |
| Apple Watch: microphone, speech recognition | none: the watch app opens no microphone and runs no recognizer; the text comes from the system's own `TextFieldLink`, whose dictation and scribble are Apple's (`apps/ios/Sources/Watch/WatchRootView.swift`) | none, and none is to be added | n/a | Do not add `NSMicrophoneUsageDescription` to `WatchInfo.plist`: a key for a permission the app never asks invites a question and promises a capability it does not have (ADR 0176). Its sound is playback only (`WatchSpeaker.swift`, `AVAudioSession` category `.playback`). |
| Apple Watch: other | the relay uses WatchConnectivity only | none needed (no usage string exists for it) | n/a | `WatchInfo.plist` holds the companion keys (`WKApplication`, `WKCompanionAppBundleIdentifier`, `WKRunsIndependentlyOfCompanionApp`) and the export-compliance answer. |
| Notifications | `requestAuthorization` at `PhoneNotifications.swift:92`, only if the engine offers push | none needed (notification permission has no usage string) | n/a | The release engine never offers push; no prompt in 0.1.0. |
| Photos | `PhotosPicker` in the composer (`AgentComposerAttachmentViews.swift:105`) and in the avatar sheet (`AvatarSettingsSections.swift:149`) | none needed (the system picker runs out of process) | n/a | Nothing is read before the person picks. |
| Files | `fileImporter` in the composer (`AgentComposerAttachmentViews.swift:110`) and in the avatar sheet (`AvatarSettingsSections.swift:178`) | none needed | n/a | Same. |
| Tracking, location, contacts, Bluetooth, Face ID, Bonjour | not used (no `AdSupport`, `AppTrackingTransparency`, `CoreLocation`, `Contacts`, `CoreBluetooth`, `LocalAuthentication` import; no `NWBrowser`) | none present | n/a | Do not add keys the code does not use. |

The Mac app carries the same two microphone and speech strings (`apps/mac/Resources/Info.plist`); they
are not part of the iPhone record. Whenever a feature of the avatar changes what is heard, when, or by
whom, the strings, section 2 and PRIVACY.md change in the same pull request: the review reads the strings
against what the app does.

## 8. Findings

| # | Severity | Finding | Where | Proposed action |
| --- | --- | --- | --- | --- |
| F1 | High | The app has no demo mode and nothing to see without a paired Mac and a tailnet, so a reviewer cannot reach any feature; the avatar, the voice and the watch need, besides, an agent signed in under a provider account and a face built on the Mac. | `PhoneHome.swift:137-170` | The video and the notes (section 4); TestFlight first; decide on a sample-workspace mode (section 4, item 4, says what it takes). |
| F2 | High | Guideline 4.2.7 (remote desktop clients) may be applied: the app connects over Tailscale rather than a LAN. | `DeviceIdentity.swift:96-107`, `PhoneHome.swift:137-170` | The argument in the notes; re-read the live clause; Beta App Review as an early signal. |
| F3 | Closed | `NSAllowsArbitraryLoads` was thought removable. It is not: ATS exempts loopback and the `fd7a:` tailnet addresses but not the `100.64.0.0/10` ones Tailscale gives a device (a simulator test, recorded in the plist's own comment). | `apps/ios/Info.plist` | Keep the exception and the justification in the notes. |
| F4 | Closed | Two usage strings were weak (speech recognition did not disclose Apple's possible server processing, local network understated the use). Both were rewritten, with the microphone's, for the avatar's voice conversation. | `apps/ios/Info.plist:32-36` | None; section 7 judges them. |
| F5 | Closed | The store build declares no capability, so the App IDs need none and the check refuses an `aps-environment` in the exported app; the Debug build keeps the development push entitlement. When push ships, the Release file gets it and the App IDs get the capability. | `apps/ios/SoyehtPhone.Release.entitlements`, `scripts/package_ios.py` | None for 0.1.0. |
| F6 | Low | `docs/apps-iphone.md` says the app "has no encryption of its own". Accurate for confidentiality, but the code uses CryptoKit signatures, hashes and an HMAC for authentication. | `docs/apps-iphone.md`, `DeviceIdentity.swift:151-229` | The wording of section 3 is the precise one; align the sentence when the doc is next touched. |
| F7 | Low | PRIVACY.md does not say that the device's name is sent to the person's Mac at pairing. It stays on the person's own computer and is not "collected", but the policy lists everything that leaves the device. | `PhoneModel.swift:66`, PRIVACY.md | Add one sentence to "What stays on your devices". |
| F8 | Low | The composer shows the logos of five providers (Lobe Icons, MIT licence; the marks belong to their owners). It is a possible 5.2 question. README.md and THIRD-PARTY-NOTICES.txt already credit the icons. | `apps/shared/Sources/SoyehtClient/AgentComposerControlViews.swift:118`, `THIRD-PARTY-NOTICES.txt` | Keep out of the listing (done); answer in the notes if asked. |
| F9 | Info | A fresh checkout builds the Dev bundle identifier; the store identifier is in `contracts/profiles.json` (`profiles.prod.appIds.ios`) and the export options, and `package_ios.py` overrides the Xcode project with it. A hand-made build in Xcode would not be the store app. | `scripts/package_ios.py` (`APP_ID`), `contracts/profiles.json`, `apps/ios/SoyehtPhone.xcodeproj/project.pbxproj` | Always build the store file with `package_ios.py`. |
| F10 | Info | The Keychain service name of the credential is the Dev one in every build, on purpose (so already paired devices do not have to pair again). | `CredentialVault.swift:8-12` | None; a store build still keeps its credential on that device only. |
| F11 | Medium | The avatar's face is made on the Mac, and the Apple clients include the "Face" section (`AvatarFaceSection.swift`) to install the face models, choose an image service and start the build ("Make the face" / "Try again"); until a face is built, the avatar pane shows "This avatar has no face yet." and the watch has nothing to draw. | `apps/shared/Sources/SoyehtClient/AvatarFaceSection.swift`, `AvatarBuildText.swift`, contract 19 sections 8 to 11 | Owner decision 3: keep the description as written (the face is "built on your Mac from a picture") and show a built face in the video. |
| F12 | Medium | Apple's speech service may process audio while a voice conversation runs, even for the short recognizer that listens to the person talking over the avatar. The strings and PRIVACY.md say so, and the label answer "audio data: not collected" rests on Apple's service being a system service, not a partner of the developer. | `AppleSpeechRecognizer.swift:37`, PRIVACY.md "The avatar and voice conversations" | Owner decision 1: keep the answer, or declare "Audio Data" (User Content, not linked, not tracking, App Functionality) to be conservative. |
| F13 | Low | Two statements of PRIVACY.md had become out of date: that no picture crosses from the engine to a phone (the built face package does, since contract 19 section 8), and that the credential is readable only while the device is unlocked (ADR 0177 makes it readable after the first unlock). | PRIVACY.md "What stays on your devices" | Corrected in the pull request that brought this document up to date. |
| F14 | Low | `docs/apps-iphone.md` and section 3 said the only downloads are the dictation models. The avatar's voice and turn-taking models are downloaded the same way. | `docs/apps-iphone.md` | Worded in this pull request as "the optional models". |
| F15 | Info | The watch app declares its own privacy manifest and export-compliance answer, and `package_ios.py` checks its identifier, companion, signature, entitlements, profile and slices. A watch screenshot set and an App ID with a profile of its own are the owner's part (section 6, items 1 and 9). | `apps/ios/Resources/Watch/PrivacyInfo.xcprivacy`, `apps/ios/WatchInfo.plist`, `scripts/package_ios.py` | None. |

## 9. Decisions only the owner can take

The rest of this document can be followed without them; these change what is submitted.

1. **The "audio data" answer (F12).** Keep "Data Not Collected" and the reasoning of section 2 (the audio is
   read by Apple's system speech recognition, on the device when the language allows, and the developer
   and its partners never receive it), or declare "Audio Data" as user content that is not linked to the
   person, not used for tracking and used for app functionality, to be conservative. The first matches
   PRIVACY.md word for word; the second costs nothing in review and ends the question. The avatar
   screen of the iPhone and iPad app also lets the person add a cloud voice or recognizer with their own
   key, and the app then sends recordings or text to that service. Read Apple's definition of "collect"
   again with that in mind before you answer.
2. **A demo mode (section 4, item 4).** Without one, the review of the avatar, the voice and the watch
   depends on a video and on a reviewer willing to set up a Mac and a provider account. Build it before the
   first submission, or submit with the video and accept the risk of one rejected review.
3. **The face (F11).** Whether the store text should keep saying the face is "built on your Mac from a
   picture" and show a built face in the video, since building a face still needs face models and an
   image service on the Mac.
4. **Shipping the watch app in 0.1.0.** It is embedded in the iPhone app, so it is reviewed with it and
   cannot be left out of a build without removing the target. `docs/avatar.md` says how it looks and runs on
   a real watch is not yet checked. Ship it, or take the target out of the store build until a real watch
   has been tried.
5. **The publisher's legal name** for the copyright line, the contact for App Review and the support
   address, which only the owner knows (section 1, "URLs and other fields").
