import Input
import Live
import Overlay
import ShellProtocol
import Voice

/// Tells the presses of a hot key of the app's own from the user taking the machine back: the talk
/// key and the card key. Holding the talk key pauses the agent (`ShellEvent.utteranceStarted`);
/// the keys that make it up, the modifiers on the way to it included, must not also take the
/// right to act away, or the actions the pause holds back would be dropped. The card key only
/// switches the progress card's view, which is no reason to stop the agent. Whether the system
/// shows the user-input monitor the hot key's own press is not documented, so the rule does not
/// depend on it.
///
/// The monitor says what kind of input came, not which key: each question is asked with the
/// keyboard as it is after that input, as `AnswerInput` does.
public struct OwnHotkey: Sendable {
    private let combo: HotkeyCombo

    public init(combo: HotkeyCombo) {
        self.combo = combo
    }

    /// Whether an input of this kind is the hot key's: its modifiers going down or up with no
    /// other modifier held, its key going down (or repeating) with exactly its modifiers held,
    /// and a key coming up when its key is up and no other modifier is held. Any other key or
    /// modifier, a click, a scroll or the pointer moving is not.
    ///
    /// - Parameters:
    ///   - held: the modifier keys down after the input.
    ///   - isDown: whether the key with this code is down after the input.
    public func isOwn(_ kind: UserInput.Kind, held: HotkeyCombo.Modifiers, isDown: (UInt32) -> Bool) -> Bool {
        switch kind {
        case .modifiers: return held.isSubset(of: combo.modifiers)
        // With its key down, another key going down is the user's: which key came is not
        // known, so every other key is asked about.
        case .keyDown:
            return held == combo.modifiers && isDown(combo.keyCode)
                && !OwnHotkey.otherKeys.contains { $0 != combo.keyCode && isDown($0) }
        // Which key came up is not known; the press of any other key was reported when it went down.
        case .keyUp: return held.isSubset(of: combo.modifiers) && !isDown(combo.keyCode)
        case .pointerMove, .buttonDown, .buttonUp, .drag, .scroll: return false
        }
    }
}

extension OwnHotkey {
    /// The keys of a keyboard that are no modifier keys, by their virtual key codes
    /// (HIToolbox/Events.h: 54 to 63 are the command, shift, caps lock, option, control and fn keys).
    fileprivate static let otherKeys: [UInt32] = (0..<128).filter { !(54...63).contains($0) }
}

/// What the shell tells the gate of the talk key's utterances: when one begins, the words heard so
/// far while it is under way, and once, how it ended. Words go as the utterance's text and not as
/// typed text, so that the gate can drop them when the user stopped, took over or typed something
/// meanwhile.
public struct UtteranceReport: Sendable {
    private var open = false

    public init() {}

    /// Talk was pressed and listening is about to begin: what to send the core now, before the
    /// microphone is opened, so that the agent pauses at the press. Nil while an utterance is
    /// still under way. A press that then cannot listen ends it with its `failed`.
    public mutating func pressed() -> ShellEvent? {
        guard !open else { return nil }
        open = true
        return .utteranceStarted
    }

    /// What to send the core for this voice event, or nil. `busy` is whether an utterance is
    /// still under way after it: a press refused while the last utterance's text is being made
    /// reports `failed` and ends nothing.
    public mutating func event(for voice: VoiceEvent, busy: Bool) -> ShellEvent? {
        switch voice {
        case .listening:
            // Said at the press already (`pressed`).
            guard !open else { return nil }
            open = true
            return .utteranceStarted
        case .text(let text):
            open = false
            return .utteranceEnded(text: text)
        case .nothingHeard, .failed, .cancelled:
            guard open, !busy else { return nil }
            open = false
            return .utteranceEnded(text: nil)
        case .words(let words):
            return open ? .userWords(text: words) : nil
        case .level, .devicesChanged: return nil
        }
    }
}

/// What the presses of Talk do, the same for her Talk bubble, the talk hot key and the phone: a press
/// begins listening when it goes down; let go after `holdUs` or more, it ends listening, and let go
/// sooner, listening goes on until the next press, of any of them. The app has the library's
/// (`VoiceRules.library`), whose rules hold on every system.
public protocol TalkPresses: AnyObject {
    /// Talk went down. While it listens any press ends it. `liveMuted` is nil while Live mode is off,
    /// else whether its microphone is muted: a press mutes it then and the next unmutes it.
    func down(_ source: TalkSource, atUs: UInt64, liveMuted: Bool?) -> TalkChange?
    /// Talk came up. The release of a press that began nothing does nothing.
    func up(_ source: TalkSource, atUs: UInt64) -> TalkChange?
    /// Listening ended by another way: Escape, a failure, or a press that was refused.
    func ended()
    /// Whether letting go now would end listening: the sign then says "Release to send".
    func holding(atUs: UInt64) -> Bool
}

/// What a press of Talk, or its release, does.
public enum TalkChange: UInt8, Sendable {
    /// Open the microphone.
    case begin = 1
    /// Close it and write down what was said.
    case end
    /// Live is on and hears the user: its microphone is muted. A recording beside it would
    /// have one sentence written down twice.
    case mute
    /// Live is on and muted: it hears the user again.
    case unmute

    /// A press held at least this long is a hold.
    public static let holdUs: UInt64 = 300_000
}

/// How the user is heard, by rules that are the library's.
public struct VoiceRules: Sendable {
    public var detector: @Sendable () -> any SpeechDetector
    public var presses: @Sendable (TalkMode) -> any TalkPresses

    public init(
        detector: @escaping @Sendable () -> any SpeechDetector, presses: @escaping @Sendable (TalkMode) -> any TalkPresses
    ) {
        self.detector = detector
        self.presses = presses
    }
}

/// Tells a press on her while she listens, or Live does, from the user taking the machine back:
/// the click on her Talk bubble that sends what was said, or mutes Live after it, is the talk's
/// own, as the talk key's keys are, or what was asked for would be dropped with it (the gate's
/// `void_talk`; what Live's model calls after an input of the user's).
public enum TalkClick {
    /// Whether an input of this kind is such a press. `onHer` says whether her panel takes a
    /// press where the pointer is; asked only for a button going down or its slip while down.
    public static func isOwn(_ kind: UserInput.Kind, listening: Bool, onHer: () -> Bool) -> Bool {
        listening && (kind == .buttonDown || kind == .drag) && onHer()
    }
}
