import AVFoundation
import CoreAudio
import ShellProtocol
import Voice
import os

/// What Live's audio did, in the system log: `/usr/bin/log show --predicate 'subsystem ==
/// "io.github.realtimeagents.agent"'`. Her balloon says why Live failed, but only for a few seconds.
let liveAudioLog = Logger(subsystem: "io.github.realtimeagents.agent", category: "live-audio")

/// Live's audio on the Mac's own devices: the system's default microphone and speakers in one
/// audio engine with the system's voice processing on, which takes what the engine plays out of
/// what the microphone gives (echo cancellation), so the model does not hear itself and the user
/// can speak over it. What the microphone captures exists only in memory, on its way to
/// `onEvent`.
///
/// The devices are opened and closed off the main thread, one after another: turning the voice
/// processing on and starting the engine can stand still for four to six seconds, and the app
/// would with them.
@MainActor
public final class DeviceLiveAudio: LiveAudioIO {
    /// The devices' work, in the order it was asked for.
    private static let work = DispatchQueue(label: "io.github.realtimeagents.agent.live-audio", qos: .userInitiated)

    /// What is open.
    private var open: Open?
    private var observer: NSObjectProtocol?
    private var onEvent: (@MainActor (LiveAudioEvent) -> Void)?
    /// What `mute` said last: the devices that open after a change begin so.
    private var muted = false
    /// Counts the openings asked for and the stops: an opening that ends after a stop, or after a
    /// newer opening was asked for, finds another number here, and what it made is closed unused.
    private var asked = 0

    private let detector: @Sendable () -> any SpeechDetector

    /// `detector` makes one for each time the devices are opened.
    public init(detector: @escaping @Sendable () -> any SpeechDetector) {
        self.detector = detector
    }

    public func start(onEvent: @escaping @MainActor (LiveAudioEvent) -> Void) throws {
        // Read, never asked for here: without the grant the system would hand over silence.
        guard AVCaptureDevice.authorizationStatus(for: .audio) == .authorized else {
            throw LiveAudioError(.words("sound.not_allowed"))
        }
        self.onEvent = onEvent
        muted = false
        begin(again: false)
    }

    public func stop() {
        onEvent = nil
        asked += 1
        close()
    }

    public func mute(_ muted: Bool) {
        self.muted = muted
        open?.relay.mute(muted)
    }

    public func play(_ pcm: Data) {
        open?.playback.enqueue(pcm)
    }

    public func drop() {
        open?.playback.drop()
    }

    /// Opens the devices as they are now, off the main thread; `again` after they changed.
    private func begin(again: Bool) {
        asked += 1
        let asked = asked
        let muted = muted
        // What the microphone of this opening reports, on the main thread.
        let deliver: @MainActor (LiveAudioEvent) -> Void = { [weak self] event in
            guard let self, asked == self.asked, let onEvent = self.onEvent else { return }
            // What cannot be converted ends the stream: the devices close with it.
            if case .failed = event { stop() }
            onEvent(event)
        }
        DeviceLiveAudio.work.async { [detector] in
            let made = Result { try DeviceLiveAudio.opened(deliver, detector, muted: muted) }
            DispatchQueue.main.async { MainActor.assumeIsolated { self.opened(made, asked: asked, again: again) } }
        }
    }

    /// An opening has ended, well or not.
    private func opened(_ made: Result<Open, Error>, asked: Int, again: Bool) {
        guard asked == self.asked, let onEvent else {
            // Stopped, or asked for again, meanwhile.
            if case .success(let open) = made {
                liveAudioLog.notice("Opened too late to be used: closed again")
                open.relay.end()
                DeviceLiveAudio.work.async { open.shut() }
            }
            return
        }
        switch made {
        case .success(let open):
            // Muted or unmuted while they opened.
            open.relay.mute(muted)
            self.open = open
            // The engine stops by itself when a device comes, goes or changes its format.
            observer = NotificationCenter.default.addObserver(
                forName: .AVAudioEngineConfigurationChange, object: open.engine, queue: .main
            ) { [weak self] _ in
                MainActor.assumeIsolated { self?.devicesChanged() }
            }
            onEvent(.opened)
            if again {
                onEvent(.devicesChanged(.words("sound.changed_live")))
            }
        case .failure(let error):
            self.onEvent = nil
            let why = Wording(error)
            onEvent(.failed(again ? .words("sound.changed_and_failed", ["why": why]) : why))
        }
    }

    private func close() {
        if let observer { NotificationCenter.default.removeObserver(observer) }
        observer = nil
        guard let open else { return }
        self.open = nil
        open.relay.end()
        DeviceLiveAudio.work.async { open.shut() }
    }

    /// Goes on with the devices there are now, and says so once they are open; without a
    /// microphone, or when they do not start, it ends with the reason. What was queued to play is
    /// lost with the old engine.
    private func devicesChanged() {
        guard let onEvent else { return }
        close()
        onEvent(.reopening)
        begin(again: true)
    }

    /// A new engine each time: it takes the devices and their formats as they are now. With the
    /// system's echo cancellation first; when that does not start and the microphone and the
    /// speakers are one device (a headset, which does not hear what it plays), without it. On
    /// the devices' own queue.
    private nonisolated static func opened(
        _ deliver: @escaping @MainActor (LiveAudioEvent) -> Void, _ detector: () -> any SpeechDetector, muted: Bool
    ) throws -> Open {
        let devices = DefaultDevices.now()
        liveAudioLog.notice("Opening: input \(devices.input, privacy: .public), output \(devices.output, privacy: .public)")
        let withEcho: Error
        do {
            return try opened(deliver, detector, muted: muted, echoCancelled: true)
        } catch {
            withEcho = error
            liveAudioLog.error("With echo cancellation: \(String(describing: error), privacy: .public)")
        }
        guard devices.oneDevice else { throw withEcho }
        do {
            let open = try opened(deliver, detector, muted: muted, echoCancelled: false)
            liveAudioLog.notice("Opened without echo cancellation: the microphone and the speakers are one device")
            return open
        } catch {
            liveAudioLog.error("Without echo cancellation: \(String(describing: error), privacy: .public)")
            throw withEcho
        }
    }

    private nonisolated static func opened(
        _ deliver: @escaping @MainActor (LiveAudioEvent) -> Void, _ detector: () -> any SpeechDetector, muted: Bool,
        echoCancelled: Bool
    ) throws -> Open {
        let began = Date()
        let engine = try MicrophoneEngine.make()
        let input = engine.inputNode
        if echoCancelled {
            do {
                // On for the microphone, it is on for the speakers too: what they play is what is
                // taken out.
                try input.setVoiceProcessingEnabled(true)
            } catch {
                throw LiveAudioError(.words("sound.no_echo_cancellation", ["why": error.localizedDescription]))
            }
            // Voice processing turns other apps' sound down while it runs: as little as the system lets it.
            if #available(macOS 14.0, *) {
                input.voiceProcessingOtherAudioDuckingConfiguration = AVAudioVoiceProcessingOtherAudioDuckingConfiguration(
                    enableAdvancedDucking: false, duckingLevel: .min)
            }
        }
        let playback = LivePlayback()
        engine.attach(playback.node)
        engine.connect(playback.node, to: engine.mainMixerNode, format: LivePlayback.format)
        let recorded = input.outputFormat(forBus: 0)
        if echoCancelled, recorded.sampleRate > 0 {
            // The system's echo cancellation takes on the side the app plays the format of the
            // side the app records, or it does not start: "client-side input and output formats
            // do not match" (-10875), with a USB headset's microphone and either the Mac's
            // speakers or the headset's own.
            engine.connect(engine.mainMixerNode, to: engine.outputNode, format: recorded)
        }
        let relay = Relay(capture: LiveCapture(playback: playback, detector: detector(), muted: muted), deliver: deliver)
        // No format named: the node's own, whatever voice processing made it (a tap in another
        // raises an Objective-C exception that ends the app). `LiveCapture` converts what comes.
        input.installTap(onBus: 0, bufferSize: 512, format: nil) { buffer, when in
            // The input's times are the host's; one that is not counts as heard now, or nothing
            // would be heard again after the microphone was muted.
            relay.captured(buffer, at: when.isHostTimeValid ? when.hostTime : mach_absolute_time())
        }
        do {
            try engine.start()
        } catch {
            input.removeTap(onBus: 0)
            relay.cut()
            liveAudioLog.error(
                "The engine did not start (echo cancellation \(echoCancelled ? "on" : "off", privacy: .public); recorded \(recorded, privacy: .public), played \(engine.outputNode.inputFormat(forBus: 0), privacy: .public)): \(String(describing: error), privacy: .public)")
            throw LiveAudioError(.words("sound.both_not_started", ["why": error.localizedDescription]))
        }
        liveAudioLog.notice(
            "Started in \(Int(Date().timeIntervalSince(began) * 1000)) ms, echo cancellation \(echoCancelled ? "on" : "off", privacy: .public); recorded \(recorded, privacy: .public), played \(engine.outputNode.inputFormat(forBus: 0), privacy: .public)")
        return Open(engine: engine, playback: playback, relay: relay)
    }
}

/// An engine that runs, with what plays into it and what its microphone reports through. Made
/// and shut on the devices' queue, used from the main thread in between.
private final class Open: @unchecked Sendable {
    let engine: AVAudioEngine
    let playback: LivePlayback
    let relay: Relay

    init(engine: AVAudioEngine, playback: LivePlayback, relay: Relay) {
        self.engine = engine
        self.playback = playback
        self.relay = relay
    }

    /// Stops the engine. On the devices' queue: it waits for the devices too.
    func shut() {
        engine.inputNode.removeTap(onBus: 0)
        engine.stop()
    }
}

/// From the microphone's thread, which converts and listens, to the main thread, which reports,
/// in order.
private final class Relay: @unchecked Sendable {
    private let deliver: @MainActor (LiveAudioEvent) -> Void
    private let lock = NSLock()
    /// Nil once the stream has ended.
    private var capture: LiveCapture?
    private var pending: [LiveAudioEvent] = []

    init(capture: LiveCapture, deliver: @escaping @MainActor (LiveAudioEvent) -> Void) {
        self.capture = capture
        self.deliver = deliver
    }

    /// On the microphone's thread; `hostTime` is when the buffer's first sample was heard.
    func captured(_ buffer: AVAudioPCMBuffer, at hostTime: UInt64) {
        lock.withLock {
            guard let capture else { return }
            do {
                let heard = try capture.captured(buffer, at: hostTime)
                if capture.muted { pending.append(.unheard) }
                pending += heard.speaking.map { .speaking($0) } + heard.chunks.map { .chunk($0) }
            } catch {
                // A format the system cannot convert: nothing more can come of this stream.
                self.capture = nil
                pending.append(.failed(Wording(error)))
            }
        }
        DispatchQueue.main.async { MainActor.assumeIsolated { self.flush() } }
    }

    /// The chunks still on their way to the main thread do not arrive when it is muted.
    @MainActor
    func mute(_ muted: Bool) {
        lock.withLock {
            capture?.mute(muted)
            guard muted else { return }
            pending.removeAll { event in
                if case .chunk = event { return true }
                return false
            }
        }
    }

    /// Nothing is delivered after it returns.
    @MainActor
    func end() {
        cut()
    }

    /// Nothing more is taken from the microphone, and what waited is not delivered. From any
    /// thread: after it, a delivery that was already on its way to the main thread finds nothing.
    func cut() {
        lock.withLock {
            capture = nil
            pending = []
        }
    }

    @MainActor
    private func flush() {
        let events = lock.withLock {
            defer { pending = [] }
            return pending
        }
        for event in events { deliver(event) }
    }
}

/// The system's default microphone and speakers, which the engine opens.
private struct DefaultDevices: CustomStringConvertible {
    let input: AudioDeviceID
    let output: AudioDeviceID

    /// One device for both: a headset (or a speakerphone, which may hear itself).
    var oneDevice: Bool { input != 0 && input == output }

    var description: String { "input \(input), output \(output)" }

    static func now() -> DefaultDevices {
        DefaultDevices(
            input: device(kAudioHardwarePropertyDefaultInputDevice),
            output: device(kAudioHardwarePropertyDefaultOutputDevice))
    }

    private static func device(_ selector: AudioObjectPropertySelector) -> AudioDeviceID {
        var address = AudioObjectPropertyAddress(
            mSelector: selector, mScope: kAudioObjectPropertyScopeGlobal, mElement: kAudioObjectPropertyElementMain)
        var id = AudioDeviceID(0)
        var size = UInt32(MemoryLayout<AudioDeviceID>.size)
        let status = AudioObjectGetPropertyData(AudioObjectID(kAudioObjectSystemObject), &address, 0, nil, &size, &id)
        return status == noErr ? id : 0
    }
}
