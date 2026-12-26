import Foundation
import Shell
import ShellProtocol

/// The language the user reads, `appearance.language` of the configuration (docs/code/bridge.md,
/// "The language").
@MainActor
enum Language {
    /// Speaks what the configuration says now, or else the system's language, here and in the library.
    static func follow(_ configuration: Configuration) {
        // It writes no first file: none yet is a first launch (`Pages.State.opensSetup`).
        let setting = (try? configuration.pages.state())?.language
        Words.speak(RustCore.speaks(setting: setting, preferred: Locale.preferredLanguages), setting: setting)
    }
}
