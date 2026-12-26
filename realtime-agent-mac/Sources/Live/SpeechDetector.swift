/// Whether the user is speaking, told on this Mac from the microphone's 16 kHz samples. The app has the
/// library's (`VoiceRules.library`), whose rules hold on every system.
public protocol SpeechDetector: AnyObject {
    /// Takes the microphone's next samples. `playback` is how loud the app itself has been
    /// playing since the last call, as an RMS from 0 to 1 (`LivePlayback.takeLevel`), 0 when it
    /// plays nothing. Returns each change, in order: true when the user started to speak, false
    /// when they stopped.
    func process(_ samples: [Int16], playback: Float) -> [Bool]
}
