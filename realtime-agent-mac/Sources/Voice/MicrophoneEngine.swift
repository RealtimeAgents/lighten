import AVFoundation
import CoreAudio
import ShellProtocol
import os

/// An audio engine whose input hears the microphone that the sound settings choose now.
///
/// An engine takes the devices as they are when it is made. After the user chose another microphone it can
/// have an input without a rate though there is a microphone: for a moment, and where an engine with the
/// system's echo cancellation had run before, for as long as the app does (macOS 14.8). Its input is then told
/// which microphone that is.
public enum MicrophoneEngine {
    private static let log = Logger(subsystem: "io.github.realtimeagents.agent", category: "microphone")
    /// Before each further one, in seconds: the talk key waits on the main thread.
    private static let waits: [TimeInterval] = [0, 0.1, 0.3]

    /// Throws `VoiceError` when there is no microphone.
    public static func make() throws -> AVAudioEngine {
        for (number, wait) in waits.enumerated() {
            if wait > 0 { Thread.sleep(forTimeInterval: wait) }
            let engine = AVAudioEngine()
            if hears(engine) {
                if number > 0 { log.notice("Engine \(number + 1, privacy: .public) hears the microphone") }
                return engine
            }
            guard let device = Microphones.usual() else { break }
            if tell(engine, device), hears(engine) {
                log.notice("Engine \(number + 1, privacy: .public) hears \(device, privacy: .public), told so")
                return engine
            }
            log.error("Engine \(number + 1, privacy: .public) hears nothing, though the microphone is \(device, privacy: .public)")
        }
        throw VoiceError(.words("sound.no_microphone"))
    }

    private static func hears(_ engine: AVAudioEngine) -> Bool {
        let format = engine.inputNode.inputFormat(forBus: 0)
        return format.sampleRate > 0 && format.channelCount > 0
    }

    private static func tell(_ engine: AVAudioEngine, _ device: AudioObjectID) -> Bool {
        guard let unit = engine.inputNode.audioUnit else { return false }
        var device = device
        let size = UInt32(MemoryLayout<AudioObjectID>.size)
        return AudioUnitSetProperty(unit, kAudioOutputUnitProperty_CurrentDevice, kAudioUnitScope_Global, 0, &device, size) == noErr
    }
}
