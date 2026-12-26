// What lets this app click and type in others, on the macOS that runs. Up to macOS 26 it is the switch
// under Accessibility. macOS 27.0 calls the list Device Control and Data Access. Since 27.3 it is
// System & App Protection Override (support.apple.com/149699): the user adds the app with +, and lets
// it control everything ("Override System Protections") or only apps of their choice ("Choose Apps").
// The new list called Accessibility there is for assistive technology with an entitlement of Apple's,
// and nothing for this app. The calls stay the same: AXIsProcessTrusted, reading other apps' controls
// and posting events all hang on the renamed list, and what was allowed before stays allowed. But
// AXIsProcessTrusted says yes as soon as one app may be controlled, and then events reach none.

import ApplicationServices
import Foundation

enum ControlAccess {
    /// What the system says of it now.
    static var state: Permission.State {
        guard AXIsProcessTrusted() else { return .notGranted }
        guard let everyApp else { return .granted }
        return AXIsProcessTrustedWithOptions(everyApp) ? .granted : .someApps
    }

    /// Asks whether every app may be controlled. The two names are new in macOS 27.3 and are looked
    /// up while the app runs: it is built with older SDKs too. Nil on a macOS that has no such choice.
    private static var everyApp: CFDictionary? {
        guard let target = constant("kAXTrustedCheckOptionTargetBundleIdentifier"),
            let all = constant("kAXTrustedCheckTargetAllApplications")
        else { return nil }
        return [target: all] as CFDictionary
    }

    private static func constant(_ name: String) -> String? {
        // RTLD_DEFAULT, which Swift does not have.
        dlsym(UnsafeMutableRawPointer(bitPattern: -2), name)?.assumingMemoryBound(to: CFString.self).pointee as String?
    }
}

/// What System Settings of this Mac calls its lists and buttons, in the language it speaks, which need
/// not be this app's: read from its own texts.
public enum SettingsWords {
    /// By the names the pages have for them (docs/code/bridge.md): the keys of the system's texts.
    private static let keys = [
        "accessibility": "ACCESSIBILITY",
        "screen_recording": "SCREENANDAUDIOCAPTURE",
        "recent": "ACCESSIBILITY_ADD_MENU_RECENTLY_REQUESTED",
        "choose_app": "ACCESSIBILITY_ADD_MENU_CHOOSE_APP",
        "whole": "ACCESSIBILITY_ADD_BYPASS",
        "some": "ACCESSIBILITY_ADD_CHOOSE_APPS",
        "ok": "BYPASS_APPROVAL_OK",
        "allow": "ACCESSIBILITY_BYPASS_ALLOW",
    ]

    /// Those this macOS has.
    public static let now: [String: String] = {
        let file = "/System/Library/ExtensionKit/Extensions/SecurityPrivacyExtension.appex/Contents/Resources/Localizable.loctable"
        let own = CFPreferencesCopyAppValue("AppleLanguages" as CFString, "com.apple.systempreferences" as CFString) as? [String]
        return FileManager.default.contents(atPath: file).map { read($0, languages: own ?? Locale.preferredLanguages) } ?? [:]
    }()

    /// Whether an app is added to the list for clicking and typing, and has no switch there.
    static var addsApps: Bool { now["whole"] != nil }

    /// The words in `table`, a property list of texts by language and key, in the first of
    /// `languages` it has.
    public static func read(_ table: Data, languages: [String]) -> [String: String] {
        guard let table = (try? PropertyListSerialization.propertyList(from: table, format: nil)) as? [String: Any],
            let language = Bundle.preferredLocalizations(
                from: table.keys.filter { table[$0] is [String: Any] }, forPreferences: languages
            ).first, let texts = table[language] as? [String: Any]
        else { return [:] }
        return keys.compactMapValues { texts[$0] as? String }
    }
}
