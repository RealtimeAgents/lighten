// The displays by name: a configuration names the one to look at by it (`session.capture.display`),
// as a display's number may be another once it is plugged in again.

import AppKit
import Capture
import Overlay
import ShellProtocol

@MainActor
public enum ScreenNames {
    /// The names of the displays there are now, as System Settings has them, the main one's first.
    public static func all() -> [String] { apart(NSScreen.screens.map { $0.localizedName }) }

    /// The displays for the core, each with its name; one that AppKit does not know yet has none.
    static func named(_ displays: [DisplayInfo]) -> [Display] {
        let names = Dictionary(
            zip(NSScreen.screens.map { $0.displayNumber }, all()), uniquingKeysWith: { first, _ in first })
        return displays.map { info in
            var display = Display(info)
            display.name = names[info.id]
            return display
        }
    }

    /// No two alike: the second monitor of one kind has " (2)" after its name.
    nonisolated static func apart(_ names: [String]) -> [String] {
        var count: [String: Int] = [:]
        return names.map { name in
            count[name, default: 0] += 1
            return count[name] == 1 ? name : "\(name) (\(count[name]!))"
        }
    }
}
