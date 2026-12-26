import AVFoundation
import AppKit
import ApplicationServices
import Capture
import CoreGraphics
import ShellProtocol
import Speech

/// The grants the app asks for, as the system reports them for this process: two it needs, the
/// microphone for talking to it, and speech recognition, which only the `apple` voice engine needs.
public enum Permission: String, CaseIterable, Sendable {
    case screenRecording = "screen_recording"
    case accessibility
    case microphone
    case speechRecognition = "speech_recognition"

    /// What the system says of one grant.
    public enum State: String, Sendable {
        case granted
        /// Not granted, and asking may still bring the system's prompt.
        case notGranted = "not_granted"
        /// Given for some apps alone (`ControlAccess`): the app can click and type in none.
        case someApps = "some_apps"
        /// It is on, and this process sees it only once the app has opened again (`FreshLook`).
        case afterReopening = "after_reopening"
        /// Refused before: only System Settings can grant it now. The system tells this apart
        /// only for the microphone and speech recognition.
        case denied
    }

    /// Without these no session starts. The microphone is only for talking; without it the talk
    /// key says so.
    public static let needed: [Permission] = [.screenRecording, .accessibility]

    public var title: String {
        switch self {
        case .screenRecording: return "Screen Recording"
        case .accessibility: return "Accessibility"
        case .microphone: return "Microphone"
        case .speechRecognition: return "Speech Recognition"
        }
    }

    public var purpose: String {
        switch self {
        case .screenRecording: return "to see the screen"
        case .accessibility: return "to move the mouse and type, and to notice when you do"
        case .microphone: return "optional, to hear you while you hold the talk key"
        case .speechRecognition: return "optional, to write down what you say on this Mac"
        }
    }

    public var granted: Bool { state == .granted }

    /// Why the user's input goes unseen, in words for the user: the permission that is gone, and
    /// else what the monitor says (`reason`).
    public static func whyInputIsUnseen(_ reason: Wording, accessibility: State) -> Wording {
        accessibility == .granted ? reason : .words("input.no_accessibility")
    }

    public var state: State {
        switch self {
        case .screenRecording: return ScreenAccess.granted ? .granted : .notGranted
        case .accessibility: return ControlAccess.state
        case .microphone:
            switch AVCaptureDevice.authorizationStatus(for: .audio) {
            case .authorized: return .granted
            case .notDetermined: return .notGranted
            default: return .denied
            }
        case .speechRecognition:
            switch SFSpeechRecognizer.authorizationStatus() {
            case .authorized: return .granted
            case .notDetermined: return .notGranted
            default: return .denied
            }
        }
    }

    /// The state while the user is granting it: with a look at whether it takes the app to open again.
    public var stateNow: State {
        let state = state
        return needsLook(state) && FreshLook.at(self).granted ? .afterReopening : state
    }

    /// Whether what the system says to this process may be old: of Screen Recording, and of what was refused before.
    private func needsLook(_ state: State) -> Bool { self == .screenRecording ? state == .notGranted : state == .denied }

    /// Asks the system for the grant: it shows a question of its own. For Screen Recording and
    /// Accessibility the question's button opens the pane of System Settings where the user switches
    /// the app on. Opened from here as well, the pane left the question standing behind it. Where the
    /// user adds apps to the list for clicking, asking shows no question: it puts the app among those
    /// to add, and the pane is opened from here.
    public func request() {
        switch self {
        case .screenRecording: asksAnew("ScreenCapture") { CGRequestScreenCaptureAccess() }
        case .accessibility:
            asksAnew("Accessibility") {
                let prompt = kAXTrustedCheckOptionPrompt.takeUnretainedValue() as String
                AXIsProcessTrustedWithOptions([prompt: true] as CFDictionary)
            }
        case .microphone:
            if AVCaptureDevice.authorizationStatus(for: .audio) == .notDetermined {
                AVCaptureDevice.requestAccess(for: .audio) { _ in }
            } else {
                openSettings()
            }
        case .speechRecognition:
            if SFSpeechRecognizer.authorizationStatus() == .notDetermined {
                SFSpeechRecognizer.requestAuthorization { _ in }
            } else {
                openSettings()
            }
        }
    }

    /// What asking for a grant does, by what the system says of it now. It is made to forget only what
    /// gives this app nothing: a grant for some apps the user gave on purpose, and only they change it.
    public enum Asking { case nothing, settings, anew }
    public static func asking(_ state: State) -> Asking {
        switch state {
        case .granted: .nothing
        case .notGranted: .anew
        case .someApps, .afterReopening, .denied: .settings
        }
    }

    /// Asks with `ask` once the system has forgotten what it kept of this app for `service`. It asks
    /// for an app only once; and an entry that a build with another signature left behind looks like
    /// this app's in the list, and switched on it lets this one do nothing. Where the system cannot
    /// be made to forget, the pane is opened: there the user finds what there is.
    private func asksAnew(_ service: String, _ ask: @escaping @MainActor () -> Void) {
        DispatchQueue.global(qos: .userInitiated).async { [self] in
            // It is on already: what was switched on is not to be taken away again.
            if self == .screenRecording {
                FreshLook.at(self).begin()
                if FreshLook.at(self).now() { return }
            }
            switch Permission.asking(state) {
            case .nothing: return
            case .settings: return DispatchQueue.main.async { openSettings() }
            case .anew: break
            }
            let forgot = Bundle.main.bundleIdentifier.flatMap { app in
                FreshLook.ends(URL(fileURLWithPath: "/usr/bin/tccutil"), ["reset", service, app])
            }
            DispatchQueue.main.async {
                ask()
                if forgot != 0 || (self == .accessibility && SettingsWords.addsApps) { openSettings() }
            }
        }
    }

    /// Opens the grant's pane of System Settings.
    public func openSettings() {
        FreshLook.at(self).begin()
        let anchor =
            switch self {
            case .screenRecording: "Privacy_ScreenCapture"
            case .accessibility: "Privacy_Accessibility"
            case .microphone: "Privacy_Microphone"
            case .speechRecognition: "Privacy_SpeechRecognition"
            }
        let url = URL(string: "x-apple.systempreferences:com.apple.preference.security?\(anchor)")!
        NSWorkspace.shared.open(url)
    }
}
