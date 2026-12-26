// Live mode's audio: while Live is on the microphone is
// open all the time and the model answers in speech. This file is the module's interface; the
// parts behind it are the microphone's side (`LiveCapture`: the samples in chunks, and whether the
// user is speaking), the speakers' side (`LivePlayback`) and the two joined to the Mac's devices
// (`DeviceLiveAudio`).

import Foundation
import ShellProtocol
import Voice

/// The two forms audio has in Live mode, both 16-bit mono, little-endian.
public enum LiveFormat {
    /// Samples a second of what the microphone gives: 16 000, the rate the talk key's microphone
    /// has too, whose converter makes them.
    public static let captureRate = VoiceAudio.sampleRate
    /// Samples in one chunk of it: 20 ms.
    public static let chunkSamples = 320
    /// Samples a second of the model's voice, as the core sends it.
    public static let playbackRate = 24_000
}

/// Why Live's audio cannot do something, in words for the user.
public struct LiveAudioError: Worded, Equatable, CustomStringConvertible {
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

/// What Live's audio reports.
public enum LiveAudioEvent: Equatable, Sendable {
    /// The microphone and the speakers are open: after `start`, and again after `reopening`. The
    /// microphone's chunks come from now on.
    case opened
    /// The microphone or the speakers changed and are being opened again, which can take
    /// seconds: nothing comes until `opened`, or `failed`.
    case reopening
    /// The next 20 ms from the microphone: `LiveFormat.chunkSamples` samples at
    /// `LiveFormat.captureRate`, with what the app itself plays taken out by the system.
    case chunk(Data)
    /// The microphone is muted (`LiveAudioIO.mute`) and works: what it just heard was thrown away.
    case unheard
    /// The user started to speak, or stopped, as this Mac hears it (`SpeechDetector`).
    case speaking(Bool)
    /// The microphone or the speakers changed and Live goes on with the new ones, which are open;
    /// words for the user.
    case devicesChanged(Wording)
    /// The audio did not open, or has stopped by itself, and gives nothing more; why, in words
    /// for the user.
    case failed(Wording)
}

/// The microphone and the speakers while Live is on.
@MainActor
public protocol LiveAudioIO: AnyObject {
    /// Begins to open the microphone and the speakers, and returns without waiting for them:
    /// with echo cancellation a Mac can take four to six seconds over it. `onEvent` gets what
    /// happens, on the main thread, in order: `opened` once both are open, or `failed` with the
    /// reason when they do not open; it may get `opened` before this returns. The microphone begins
    /// unmuted. Throws `LiveAudioError` with the reason when it is known at once that they will not
    /// open (the microphone is not allowed); nothing is opening then.
    func start(onEvent: @escaping @MainActor (LiveAudioEvent) -> Void) throws
    /// Closes both, and gives up an opening that is under way: what that still makes is closed
    /// unused. Nothing is reported after it returns, and what was queued is not played.
    func stop()
    /// Mutes the microphone, or unmutes it. What it hears while it is muted gives no `chunk` and is
    /// in none, however late it comes from the device; it still says when the user speaks, and it
    /// stays open, so that what is said right after it is unmuted is heard from its beginning. It
    /// stays muted when the devices change.
    func mute(_ muted: Bool)
    /// Queues a piece of the model's voice behind what is queued already: 16-bit mono samples at
    /// `LiveFormat.playbackRate`, little-endian.
    func play(_ pcm: Data)
    /// Drops what is queued and not yet played: the speakers are silent within 50 ms.
    func drop()
}
