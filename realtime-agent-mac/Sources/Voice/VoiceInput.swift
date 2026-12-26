import Foundation
import ShellProtocol

/// When the end of one utterance happened, on the clock `VoiceInput` was given, for the records:
/// times and the length of the audio, never the audio or its words.
public struct UtteranceTimes: Equatable, Sendable {
    /// The key came up: the microphone was closed.
    public var keyUpUs: UInt64
    /// The engine was asked for the text.
    public var askedUs: UInt64
    /// It answered, with a text, with nothing or with a failure.
    public var answeredUs: UInt64
    /// How much audio the microphone gave, in milliseconds.
    public var audioMs: Int

    /// As a line of the records.
    public var words: String {
        "key_up_us=\(keyUpUs) asked_us=\(askedUs) answered_us=\(answeredUs) audio_ms=\(audioMs)"
    }
}

/// Holding the talk key: `start` when it goes down, `finish` when it comes up, `cancel` to drop
/// what was said. One utterance at a time. The microphone is open from a `start` that worked to
/// the `finish` or `cancel` after it and at no other time, and what it gives goes to the engine
/// and nowhere else.
@MainActor
public final class VoiceInput {
    /// A key that comes up sooner than this after it went down was not held to speak.
    public static let shortestHoldUs: UInt64 = 200_000
    /// A microphone that has given no audio this long after it opened, not even silence, gives
    /// none, though it started.
    public static let noAudioAfterNs: UInt64 = 2_000_000_000

    private enum State {
        case idle
        case listening(Transcriber, sinceUs: UInt64)
        /// The key is up and the engine is making the text.
        case finishing(Transcriber)
    }

    private let engine: VoiceEngine
    private let source: AudioSource
    private let now: () -> UInt64
    private let onEvent: (VoiceEvent) -> Void
    private var state = State.idle
    /// Counts the utterances: what arrives late from an earlier one is told apart by it.
    private var utterance = 0
    /// Whether the microphone has given any audio, silence included, in this utterance and since it
    /// changed last.
    private var audioCame = false
    /// The microphone changed in this utterance.
    private var changed = false
    /// Counts the times audio was waited for: only the latest wait ends an utterance.
    private var wait = 0
    /// How many samples the microphone has given in this utterance.
    private var samples = 0
    /// Whether the microphone is being closed by `finish`, which hands over what it still held.
    private var closing = false
    /// The times of the last utterance whose text the engine was asked for and answered; nil
    /// before the first, and after one that was cancelled or given up on.
    public private(set) var lastTimes: UtteranceTimes?

    /// `now` is a clock in microseconds. `onEvent` gets what happens, on the main thread.
    public init(
        engine: VoiceEngine, source: AudioSource, now: @escaping () -> UInt64,
        onEvent: @escaping (VoiceEvent) -> Void
    ) {
        self.engine = engine
        self.source = source
        self.now = now
        self.onEvent = onEvent
    }

    /// Whether an utterance is under way: the microphone is open, or its text is being made.
    public var isBusy: Bool {
        if case .idle = state { return false }
        return true
    }

    /// Whether the microphone is open.
    public var isListening: Bool {
        if case .listening = state { return true }
        return false
    }

    /// Begins an utterance and reports `listening`, or `failed` with the reason when the engine
    /// or the microphone cannot run; nothing is open then. While it listens already nothing
    /// changes; while the last utterance's text is still being made it is refused with `failed`.
    /// The utterance ends with `failed` while the key is still down when the microphone gives no
    /// audio within `noAudioAfterNs`, or when the engine gives up on it.
    public func start() {
        switch state {
        case .idle: break
        case .listening: return
        case .finishing: return onEvent(.failed(.words("voice.still_writing")))
        }
        utterance += 1
        let utterance = utterance
        source.onChange = { [weak self] in self?.microphoneChanged($0, in: utterance) }
        do {
            let transcriber = try engine.begin { [weak self] words in
                // Not those of an utterance that is over, should its engine still send some.
                if let self, utterance == self.utterance, isBusy { onEvent(.words(words)) }
            }
            state = .listening(transcriber, sinceUs: now())
            changed = false
            samples = 0
            lastTimes = nil
            do {
                try source.start { [weak self] samples in self?.heard(samples, in: utterance) }
            } catch {
                state = .idle
                transcriber.cancel()
                throw error
            }
            onEvent(.listening)
            waitForAudio()
        } catch {
            onEvent(.failed(Wording(error)))
        }
    }

    private func waitForAudio() {
        audioCame = false
        wait += 1
        let wait = wait
        Task { [weak self] in
            try? await Task.sleep(nanoseconds: VoiceInput.noAudioAfterNs)
            guard let self, wait == self.wait, case .listening = state, !audioCame else { return }
            giveUp(source.whenSilent)
        }
    }

    /// The utterance goes on with the microphone there is now, or it is over: what was said before
    /// is not all that the user wanted to say.
    private func microphoneChanged(_ change: AudioChange, in utterance: Int) {
        guard utterance == self.utterance, isListening else { return }
        switch change {
        case .goesOn:
            // Nothing had come of the one before, so nothing is lost: headphones change as their
            // microphone is opened. The wait for audio goes on.
            guard audioCame else { return }
            changed = true
            waitForAudio()
            onEvent(.devicesChanged(.words("sound.changed_talk")))
        case .ended(let why): giveUp(why)
        }
    }

    /// Ends the utterance: the microphone closes and the engine makes the text, which is reported
    /// once as `text`, as `nothingHeard`, or as `failed` with the reason. An utterance shorter
    /// than `shortestHoldUs` is cancelled. Does nothing when it is not listening. When `cancel`
    /// comes before the engine has begun on the text, it never begins.
    public func finish() {
        guard case .listening(let transcriber, let sinceUs) = state else { return }
        if now() - sinceUs < VoiceInput.shortestHoldUs { return cancel() }
        // What the microphone still holds comes through `heard` before this returns.
        closing = true
        source.stop()
        if changed, !audioCame {
            giveUp(.words("sound.changed_nothing_came"))
        }
        closing = false
        // The engine gave up on what the microphone still held, or its end was not heard: the
        // utterance is over, and `giveUp` has said why.
        guard case .listening = state else { return }
        state = .finishing(transcriber)
        let utterance = utterance
        let keyUpUs = now()
        let audioMs = samples * 1000 / VoiceAudio.sampleRate
        Task {
            // Cancelled before this task ran: the engine is not asked for the text at all.
            guard utterance == self.utterance, case .finishing = state else { return }
            let askedUs = now()
            let event: VoiceEvent
            do {
                let text = try await transcriber.finish().trimmingCharacters(in: .whitespacesAndNewlines)
                event = text.isEmpty ? .nothingHeard : .text(text)
            } catch {
                event = .failed(Wording(error))
            }
            // Cancelled meanwhile: `cancel` has reported it.
            guard utterance == self.utterance, case .finishing = state else { return }
            state = .idle
            lastTimes = UtteranceTimes(keyUpUs: keyUpUs, askedUs: askedUs, answeredUs: now(), audioMs: audioMs)
            onEvent(event)
        }
    }

    /// Drops the utterance, listening or with its text under way, and reports `cancelled`. No
    /// text of it is reported afterwards. Does nothing when there is none.
    public func cancel() {
        switch state {
        case .idle: return
        case .listening(let transcriber, _):
            // Idle first: what the microphone still delivers as it stops is dropped.
            state = .idle
            source.stop()
            transcriber.cancel()
        case .finishing(let transcriber):
            state = .idle
            transcriber.cancel()
        }
        utterance += 1
        onEvent(.cancelled)
    }

    private func heard(_ samples: [Int16], in utterance: Int) {
        guard utterance == self.utterance, case .listening(let transcriber, _) = state else { return }
        audioCame = true
        self.samples += samples.count
        do {
            try transcriber.append(samples)
        } catch {
            return giveUp(Wording(error))
        }
        onEvent(.level(SoundLevel.of(samples)))
    }

    /// Ends the utterance while the key is down, with `failed` and the reason: the microphone
    /// closes and nothing of it is reported after.
    private func giveUp(_ reason: Wording) {
        guard case .listening(let transcriber, _) = state else { return }
        // Idle first: what the microphone still delivers as it stops is dropped.
        state = .idle
        // Not a second time, when it is `finish` closing the microphone that brought this.
        if !closing { source.stop() }
        transcriber.cancel()
        utterance += 1
        onEvent(.failed(reason))
    }
}
