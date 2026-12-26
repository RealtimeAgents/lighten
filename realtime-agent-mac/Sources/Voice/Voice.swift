import Foundation
import ShellProtocol

/// The one form audio has in this module: 16-bit mono samples at this rate.
public enum VoiceAudio {
    /// Samples a second. What speech recognizers work at, so nothing is resampled twice.
    public static let sampleRate = 16_000
}

/// Why voice input cannot do something, in words for the user. It never holds a key.
public struct VoiceError: Worded, Equatable, CustomStringConvertible {
    public let wording: Wording

    public init(_ wording: Wording) {
        self.wording = wording
    }

    /// The same in every language: what is not for the user, or not in words of ours.
    public init(_ reason: String) {
        self.init(Wording(reason))
    }

    /// In English.
    public var reason: String { wording.english }
    public var description: String { reason }
}

/// One engine's work on one utterance: the audio goes in piece by piece, one text comes out.
@MainActor
public protocol Transcriber: AnyObject {
    /// Takes the next piece of the recording. Throws `VoiceError` with the reason when the engine
    /// has given up on the utterance while the key is down: it takes nothing more then, and
    /// `finish` is not called.
    func append(_ samples: [Int16]) throws
    /// The recording is over. Returns the text of all of it, empty when nothing was said; throws
    /// `VoiceError` with the reason when there is no text to give. Called once.
    func finish() async throws -> String
    /// Ends it with nothing: no more words are reported, and a `finish` under way ends by throwing.
    func cancel()
}

/// A way of turning speech into text.
@MainActor
public protocol VoiceEngine {
    /// Begins an utterance. `onWords` gets the words so far, all of them each time, from an
    /// engine that has them before the end. Throws `VoiceError` with the reason when the engine
    /// cannot run now; nothing was started then.
    func begin(onWords: @escaping @MainActor (String) -> Void) throws -> Transcriber
}

/// Where the audio comes from: the microphone in the app.
@MainActor
public protocol AudioSource: AnyObject {
    /// Starts capturing. `onSamples` gets each piece on the main thread, in order. Throws
    /// `VoiceError` with the reason when it cannot start.
    func start(onSamples: @escaping @MainActor ([Int16]) -> Void) throws
    /// Stops capturing. What was captured and not yet delivered is delivered before it returns,
    /// and nothing after.
    func stop()
    /// What to tell the user when it was started and no audio came, in words for them.
    var whenSilent: Wording { get }
    /// Told when the devices change while it captures (`AudioChange`). For a source that has none
    /// there is nothing to tell.
    var onChange: (@MainActor (AudioChange) -> Void)? { get set }
}

/// What a source does when the microphone it captures from comes, goes or changes its format.
public enum AudioChange: Equatable, Sendable {
    /// It goes on with the one in use now. What was said in between is lost.
    case goesOn
    /// It could not, and captures nothing more; why, in words for the user.
    case ended(Wording)
}

extension AudioSource {
    public var onChange: (@MainActor (AudioChange) -> Void)? {
        get { nil }
        set {}
    }

    public var whenSilent: Wording {
        .words("sound.no_audio")
    }
}

/// What `VoiceInput` reports.
public enum VoiceEvent: Equatable, Sendable {
    /// `start` worked: the microphone is open.
    case listening
    /// How loud the last piece was, from 0 for silence to 1 for full scale.
    case level(Double)
    /// The words so far.
    case words(String)
    /// The microphone changed and the utterance goes on; what to tell the user.
    case devicesChanged(Wording)
    /// The final text, never empty. With it the utterance is over.
    case text(String)
    /// The utterance is over and held no words.
    case nothingHeard
    /// The utterance was cancelled: by `cancel`, or because the key came up at once.
    case cancelled
    /// Listening did not start, or the utterance gave no text; why, in words.
    case failed(Wording)
}

/// An engine that cannot run, and says why when it is asked to begin.
public struct UnavailableEngine: VoiceEngine {
    public let reason: Wording

    public init(reason: Wording) {
        self.reason = reason
    }

    public func begin(onWords: @escaping @MainActor (String) -> Void) throws -> Transcriber {
        throw VoiceError(reason)
    }
}
