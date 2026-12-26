# Lighten for iPhone

Shows the screen of your Mac live and gives the agent on it its tasks: type one, or hold the button and talk. It shows what the agent does, asks you what the Mac asks, and has Stop always in reach. The agent itself runs in the [Mac app](mac.md); this app does nothing without it.

It needs an iPhone with iOS 17 or later. The two talk to each other directly, encrypted, with no server in between. At home they find each other. From another place both must be in a private network of yours (a VPN); type the Mac's address there into the app's settings.

## Pair it

1. On the Mac, open the app's settings, General, and turn on **Control it from an iPhone**. Press **Show a code**.
2. In the iPhone app press **Scan the code**, or type the 24 characters. Allow the local network when iOS asks.

The code is good for five minutes and one phone. **Remove** in the same place on the Mac sends a phone away at once.

## Build it

With Xcode 16.2 or later open `RealtimeAgent.xcodeproj` in the folder `realtime-agent-ios` and run it, or in that folder:

```sh
xcodebuild -project RealtimeAgent.xcodeproj -scheme RealtimeAgent \
  -destination 'platform=iOS Simulator,name=iPhone 16' -derivedDataPath build build
```

A simulator has no camera: pair it with the typed code, and with `127.0.0.1` as the address when the Mac app runs on the same Mac.

The project is made from `project.yml` there with [XcodeGen](https://github.com/yonaskolb/XcodeGen). After a change there, or a file added or taken away, run `xcodegen generate` and commit both. The texts are in the strings catalogs `App/Localizable.xcstrings` and `App/InfoPlist.xcstrings`; the app speaks the ten languages of the Mac's pages, as the phone is set, and a new language is added there. What both apps share is in `common/realtime-agent-link`.

## Put it on your iPhone

This needs an Apple account in Xcode. Nothing of it is in the project: the team is chosen on your Mac and does not belong in a commit.

1. Xcode, Settings, Accounts: sign in.
2. Connect the iPhone by cable and trust the Mac. On the iPhone turn on Settings, Privacy & Security, **Developer Mode**.
3. In Xcode choose the target RealtimeAgent, Signing & Capabilities, and your team. Give it a bundle identifier of your own there, such as `org.example.realtime-agent`: one can belong to one team only. Choose the iPhone as the destination and press Run.
4. The first time, with a free account, allow the app on the iPhone under Settings, General, VPN & Device Management.

A free account works for this, but the app stops opening after 7 days and has to be installed again. A team of the paid Developer Program does not have that limit.

## TestFlight

This is how you give a build of your own to others. It needs the paid Developer Program. Since April 28, 2026 Apple takes only uploads made with Xcode 26 or later, which needs macOS 15.6 or later.

1. Register an id of your own under Certificates, Identifiers & Profiles. It needs no extra capability.
2. In App Store Connect make a new app with that id.
3. Raise `CURRENT_PROJECT_VERSION` in `project.yml` with each upload and generate the project again.
4. In Xcode: Product, Archive, then Distribute App, TestFlight.
5. In App Store Connect add testers. Members of your team get a build at once; for others Apple looks at the first build.

`ITSAppUsesNonExemptEncryption` is set to false in `project.yml` because the app encrypts only with what iOS provides. Whoever uploads answers for that to Apple.
