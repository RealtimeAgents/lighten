import Foundation
import Voice

/// While Live is on, what the user says in a few words is also written down on this Mac, by the
/// app's own speech engine, from the chunks of the microphone Live already holds: no second
/// microphone is opened. It is for what must not wait for Live's model, which answers a second
/// or more after the words: the core takes an utterance that is only "stop" as the stop key
/// (`live.heard`). An utterance that goes on for longer than `longestSamples` is not written down
/// here at all: it is no stop word, and the model hears everything anyway.
@MainActor
public final class ShortUtterances {
    /// The longest utterance written down, counted from the sound kept before it: three seconds.
    public static let longestSamples = 3 * VoiceAudio.sampleRate
    /// The sound kept from before the user is heard to begin: the detector says so some 50 ms
    /// into a voice, and a word's first consonant is no voice to it. 0.4 s.
    public static let leadSamples = 2 * VoiceAudio.sampleRate / 5

    private let engine: VoiceEngine
    private let onText: @MainActor (String) -> Void
    private var lead: [Int16] = []
    /// The utterance being taken, and how many samples of it there are.
    private var taking: (transcriber: Transcriber, samples: Int)?

    /// `engine` writes the utterances down; `onText` gets each one's text, when it has any.
    public init(engine: VoiceEngine, onText: @escaping @MainActor (String) -> Void) {
        self.engine = engine
        self.onText = onText
    }

    /// The microphone's next chunk: 16-bit little-endian samples at `VoiceAudio.sampleRate`.
    public func chunk(_ chunk: Data) {
        var samples = [Int16](repeating: 0, count: chunk.count / 2)
        // Every Mac this runs on is little-endian, as the chunk is.
        _ = samples.withUnsafeMutableBytes { chunk.copyBytes(to: $0) }
        if let (transcriber, taken) = taking {
            if taken + samples.count > ShortUtterances.longestSamples {
                transcriber.cancel()
                taking = nil
            } else {
                do {
                    try transcriber.append(samples)
                    taking = (transcriber, taken + samples.count)
                } catch {
                    // The engine gave up on the utterance, and takes nothing more of it.
                    taking = nil
                }
            }
        }
        lead.append(contentsOf: samples)
        if lead.count > ShortUtterances.leadSamples { lead.removeFirst(lead.count - ShortUtterances.leadSamples) }
    }

    /// The user started to speak, or stopped, as Live's detector tells it.
    public func speaking(_ speaking: Bool) {
        if speaking {
            taking?.transcriber.cancel()
            taking = nil
            // An engine that cannot run now (its model is still loading) writes nothing down.
            guard let transcriber = try? engine.begin(onWords: { _ in }) else { return }
            do {
                try transcriber.append(lead)
                taking = (transcriber, lead.count)
            } catch {
                transcriber.cancel()
            }
        } else if let (transcriber, _) = taking {
            taking = nil
            Task { @MainActor [onText] in
                if let text = try? await transcriber.finish(), !text.isEmpty { onText(text) }
            }
        }
    }

    /// Live went off: what was being taken is dropped.
    public func end() {
        taking?.transcriber.cancel()
        taking = nil
        lead = []
    }
}
