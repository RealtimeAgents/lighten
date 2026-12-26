import AVFoundation
import os

/// The speakers' side of Live: the model's voice comes in pieces, faster than it is spoken and
/// not evenly, and goes out as one stream. It is a source node for an audio engine, which pulls
/// from it on its own thread; the pieces are queued from any thread.
///
/// A little is kept waiting before the first sound (`leadFrames`), so that the next piece being
/// late does not make a gap; when the queue runs dry it waits for as much again. `drop` cuts what
/// is queued down to a few milliseconds, faded out, so the stop does not click.
public final class LivePlayback: @unchecked Sendable {
    /// What `node` gives: mono at the rate the model's voice comes in.
    public static let format = AVAudioFormat(
        standardFormatWithSampleRate: Double(LiveFormat.playbackRate), channels: 1)!
    /// How much is queued before the first sound: 60 ms.
    static let leadFrames = 1440
    /// A piece that never fills the lead is played once it has waited this long: 100 ms.
    static let longestWaitFrames = 2400
    /// How much of the queue is still played, fading, after `drop`: 4 ms.
    static let fadeFrames = 96

    private struct State {
        var queue: [Float] = []
        /// The next sample of `queue` to play.
        var head = 0
        var playing = false
        /// The frames of silence given since the queue last had something and was not yet played.
        var waited = 0
        /// The loudest block given since `takeLevel` was last asked.
        var loudest: Float = 0

        /// Fills one block for the engine: on its thread, so nothing here waits for memory.
        mutating func give(_ out: UnsafeMutableBufferPointer<Float>) {
            var given = 0
            if !playing {
                let queued = queue.count - head
                if queued == 0 {
                    waited = 0
                } else if queued >= LivePlayback.leadFrames || waited >= LivePlayback.longestWaitFrames {
                    playing = true
                } else {
                    waited += out.count
                }
            }
            if playing {
                given = min(out.count, queue.count - head)
                var sum: Float = 0
                for index in 0..<given {
                    let value = queue[head + index]
                    out[index] = value
                    sum += value * value
                }
                head += given
                if given > 0 { loudest = max(loudest, (sum / Float(given)).squareRoot()) }
                if head == queue.count {
                    // Ran dry: the next piece waits for its lead again.
                    playing = false
                    waited = 0
                    queue.removeAll(keepingCapacity: true)
                    head = 0
                }
            }
            for index in given..<out.count { out[index] = 0 }
        }
    }

    private let state = OSAllocatedUnfairLock(initialState: State())

    /// The node to attach to an engine and connect with `format`.
    public private(set) lazy var node = AVAudioSourceNode(format: LivePlayback.format) {
        [state] _, _, frameCount, buffers -> OSStatus in
        let out = UnsafeMutableAudioBufferListPointer(buffers)[0]
        let frames = UnsafeMutableBufferPointer<Float>(
            start: out.mData?.assumingMemoryBound(to: Float.self), count: Int(frameCount))
        state.withLockUnchecked { $0.give(frames) }
        return noErr
    }

    public init() {}

    /// Queues a piece of 16-bit little-endian samples behind what is queued.
    public func enqueue(_ pcm: Data) {
        let samples = pcm.withUnsafeBytes { bytes in
            bytes.bindMemory(to: Int16.self).map { Float(Int16(littleEndian: $0)) / 32768 }
        }
        state.withLock { state in
            // Here, not on the engine's thread, which must not wait for memory.
            if state.head > 0 {
                state.queue.removeFirst(state.head)
                state.head = 0
            }
            state.queue += samples
        }
    }

    /// Drops what is queued: all of it before the first sound, else all but a few milliseconds
    /// that fade out.
    public func drop() {
        state.withLock { state in
            let keep = state.playing ? min(LivePlayback.fadeFrames, state.queue.count - state.head) : 0
            state.queue.removeSubrange((state.head + keep)...)
            for index in 0..<keep { state.queue[state.head + index] *= Float(keep - index) / Float(keep) }
        }
    }

    /// Forgets everything queued, at once: for when the engine it plays through has stopped.
    func reset() {
        state.withLock { $0 = State() }
    }

    /// The loudest block given to the engine since this was last asked, as its RMS from 0 to 1;
    /// 0 when nothing was played.
    public func takeLevel() -> Float {
        state.withLock { state in
            defer { state.loudest = 0 }
            return state.loudest
        }
    }
}
