// Live mode in the shell: the controller between the microphone and the speakers (`LiveAudioIO`) and the
// core, which holds the session with Live's model. The messages are the protocol's (ShellProtocol);
// `LiveCore` is what the shell sends and `LiveCommand` what the core sends, so joining this to a session's
// core is one function for each.

import os
import Foundation
import Live
import Overlay
import ShellProtocol
import Voice

/// What the shell tells the core about Live.
@MainActor
public protocol LiveCore: AnyObject {
    /// `live.start`: the user turned Live on; with `textOnly`, with the microphone out; with
    /// `goesOn`, to go on with the talk of the session before this one; with `byClient` an MCP client
    /// turned it on.
    func liveStart(textOnly: Bool, goesOn: Bool, byClient: Bool)
    /// `live.stop`: the user turned Live off, or the microphone is gone.
    func liveStop()
    /// `live.mic`: the microphone's next samples, 16 kHz mono 16-bit little-endian.
    func liveMic(_ samples: Data)
    /// `live.speech`: this Mac hears the user start to speak, or stop.
    func liveSpeech(_ speaking: Bool)
    /// `live.muted`: the user muted the microphone, or unmuted it.
    func liveMuted(_ muted: Bool)
    /// `live.heard`: what this Mac's own speech engine wrote down of a short utterance.
    func liveHeard(_ text: String)
    /// A `status` with the code `live_stopped`, for the session's records: Live did not start, or
    /// stopped by itself, on this side (the microphone, the speakers, the configuration); why,
    /// in the words the user is shown.
    func liveFailed(_ reason: Wording)
}

/// What the core tells the shell about Live.
public enum LiveCommand: Equatable, Sendable {
    /// `live.state`, with the reason of an `error` and of an `off` the user did not ask for.
    case state(LiveMark.State, reason: Wording?)
    /// `live.audio`: the model's voice, to play behind what is queued.
    case audio(Data, rate: Int, channels: Int)
    /// `live.drop`: stop playing and throw away what is queued.
    case drop
    /// `live.words`: a piece of one side's words; the pieces with one `id` are one utterance.
    case words(who: LiveSpeaker, id: String, text: String)
    /// `live.usage`: what Live has cost since it was turned on, when the model has prices.
    case usage(costUsd: Double?)
    /// `live.action`: what became of a command of Live's, for the user to see.
    case action(LiveActionNote)
}

/// Live mode, on and off. Turning it on asks for the microphone and the speakers, and tells the
/// core once they are open; from then on the microphone's chunks and whether the user speaks go
/// to the core, and the core's voice is played, dropped on its word, and its state shown. It is off again when the
/// user turns it off, when the core says `off` or `error`, and when the microphone gives nothing.
/// Before the first time it asks (`Parts.askConsent`), and it starts only on a yes. For tests and
/// automation it can be turned on with the microphone out (`turn`): nothing it hears goes to the
/// core, and without the voice either no device is opened at all.
@MainActor
public final class LiveController {
    /// Whether the session that runs can turn Live on (`Parts.prepare`).
    public enum Prepared: Equatable, Sendable {
        /// It can: its configuration has Live's model and agent.
        case ready
        /// It cannot, and the app is starting a session that can, in which it turns Live on: the
        /// configuration lacked Live's model and agent, and has them now.
        case restarting
        /// The configuration could not be given them; why, in words for the user.
        case failed(Wording)
    }

    /// What the controller works with.
    public struct Parts {
        public var audio: LiveAudioIO
        public var core: LiveCore
        /// Whether the model's voice is played; off, its words are only shown.
        public var speaksAloud: Bool
        /// What Live lacks to start, in words for the user (no key); nil when nothing.
        public var missing: () -> Wording?
        /// Opens Settings where what is missing is given.
        public var openModels: () -> Void
        /// Whether the user said yes before to what Live sends and may cost.
        public var consented: () -> Bool
        /// Keeps the yes, so it is not asked again.
        public var keepConsent: () -> Void
        /// Asks the user, with the sheet; the answer comes once.
        public var askConsent: (@escaping (Bool) -> Void) -> Void
        /// Makes sure the configuration has Live's model and agent, once the user has said yes.
        public var prepare: () -> Prepared
        /// Why Live cannot be turned on now, as the core says; nil when it can.
        public var whyNot: () -> Wording? = { nil }
        /// A clock in microseconds.
        public var now: () -> UInt64
        /// A speech engine that runs on this Mac, which writes the user's short utterances down
        /// from Live's own microphone so that "stop" need not wait for the model
        /// (`ShortUtterances`); nil for none, and then only the model hears the user.
        public var onThisMac: VoiceEngine?

        public init(
            audio: LiveAudioIO, core: LiveCore, speaksAloud: Bool, missing: @escaping () -> Wording?,
            openModels: @escaping () -> Void, consented: @escaping () -> Bool, keepConsent: @escaping () -> Void,
            askConsent: @escaping (@escaping (Bool) -> Void) -> Void, prepare: @escaping () -> Prepared,
            now: @escaping () -> UInt64
        ) {
            self.audio = audio
            self.core = core
            self.speaksAloud = speaksAloud
            self.missing = missing
            self.openModels = openModels
            self.consented = consented
            self.keepConsent = keepConsent
            self.askConsent = askConsent
            self.prepare = prepare
            self.now = now
        }
    }

    /// A microphone that has given nothing for this long, not even silence, gives nothing, though
    /// it is open.
    public static let noAudioAfterUs: UInt64 = 3_000_000

    /// The microphone and the speakers are given this long to open, at the start and again after
    /// they changed: with echo cancellation a Mac can take four to six seconds to say that they will
    /// not. Past it the opening is given up, and the reason says so.
    public static let openWithinUs: UInt64 = 10_000_000

    /// What is shown of Live now.
    public private(set) var mark = LiveMark()
    /// The mark changed.
    public var onMark: (LiveMark) -> Void = { _ in }
    /// A piece of one side's words, with its utterance's id.
    public var onWords: (LiveSpeaker, String, String) -> Void = { _, _, _ in }
    /// Something to tell the user in words: what is missing, why Live went off, new devices.
    public var onSay: (Wording) -> Void = { _ in }
    /// What became of a command of Live's.
    public var onAction: (LiveActionNote) -> Void = { _ in }

    private let parts: Parts
    /// The times this ended Live and told the core, whose last word about each has not come yet.
    /// The core answers every `live.start` with one `off` or `error` in the end, and its
    /// commands come in order: all it says up to that word is about a Live that is over here.
    private var endedHere = 0
    /// The sheet is up.
    private var asking = false
    /// When the microphone last gave a chunk, or was opened.
    private var heardUs: UInt64 = 0
    /// Since when the microphone and the speakers are opening, or opening again; nil once they
    /// are open. Until then no chunk is due, and the core's session with the model is not begun.
    private var openingSinceUs: UInt64?
    /// The core was told `live.start` for the Live that is on.
    private var coreStarted = false
    /// Counts the times the devices were asked for and let go of: what an opening reports after
    /// it was given up, or after a newer one was asked for, is nobody's.
    private var attempt = 0
    private var watch: Timer?
    /// The user's short utterances, written down here while Live is on.
    private var utterances: ShortUtterances?
    /// What the Live that is on, or is being turned on, takes from the microphone and gives the
    /// speakers (`turn`); the menu's Live has both.
    private var microphone = true
    private var speaker = true
    /// An MCP client turned it on, and not the user.
    private var byClient = false
    /// The one of the session before, while Live is turned on to go on from it (`goOn`).
    private var before: Left?
    /// The Live that is on goes on from one before it.
    private var goesOn = false
    /// The microphone hears someone speak, muted or not.
    private var speaking = false
    /// The microphone and the speakers are opened: there is something to hear or to play.
    private var usesDevices: Bool { microphone || (speaker && parts.speaksAloud) }

    public init(_ parts: Parts) {
        self.parts = parts
    }

    /// The Live bubble, or the menus' Live: on when it is off, off when it is on.
    public func toggle() {
        if mark.isOn { return end(LiveMark(), tellCore: true) }
        turnOn(microphone: true, speaker: true, byClient: false)
    }

    /// On or off as asked (an MCP client's `live`, the launch argument `--live-text-only`); on as
    /// from the menu, its consent asked the same way. Without `microphone` nothing it hears goes
    /// to the core, and without `speaker` the voice is not played. Nothing changes when Live is
    /// already on or off as asked.
    public func turn(on: Bool, microphone: Bool = true, speaker: Bool = true, byClient: Bool = false) {
        guard on != mark.isOn else { return }
        if on {
            turnOn(microphone: microphone, speaker: speaker, byClient: byClient)
        } else {
            end(LiveMark(), tellCore: true)
        }
    }

    /// How Live is on, for the session that comes after this one to go on from.
    public struct Left: Equatable, Sendable {
        var microphone: Bool
        var speaker: Bool
        var muted: Bool
        var byClient = false
    }

    /// Nil while Live is off.
    public var left: Left? {
        mark.isOn ? Left(microphone: microphone, speaker: speaker, muted: mark.muted, byClient: byClient) : nil
    }

    /// Live on again in the session after the one that it was on in, as it was there, muted too,
    /// and with the talk going on. The user has said yes to it already.
    public func goOn(_ left: Left) {
        before = left
        turn(on: true, microphone: left.microphone, speaker: left.speaker, byClient: left.byClient)
        before = nil
    }

    /// Mutes the microphone while Live is on, or lets it hear the user again; Live goes on with the
    /// rest, and always begins unmuted. Muted, what the microphone hears is thrown away as it comes
    /// (`LiveAudioIO.mute`): it stays open for the voice, whose echo cancellation needs the pair,
    /// and to be back at once. What the user was saying ends there, as when they stop speaking.
    public func mute(_ muted: Bool) {
        guard mark.isOn, mark.muted != muted else { return }
        guard microphone else { return onSay(.words("live.no_microphone")) }
        parts.audio.mute(muted)
        if muted {
            endSpeech()
            // Nor is the sound kept from before it the beginning of what is said after.
            utterances?.end()
        }
        mark.muted = muted
        if coreStarted { parts.core.liveMuted(muted) }
        // Speech that began before the user unmuted it, as with a key pressed a moment late.
        if speaking, !muted { hear(true) }
        onMark(mark)
    }

    private func turnOn(microphone: Bool, speaker: Bool, byClient: Bool) {
        guard !asking else { return }
        self.microphone = microphone
        self.speaker = speaker
        self.byClient = byClient
        if let why = parts.whyNot() { return onSay(why) }
        if let missing = parts.missing() {
            onSay(missing)
            return parts.openModels()
        }
        guard !parts.consented() else { return prepareAndStart() }
        asking = true
        parts.askConsent { [weak self] yes in
            guard let self else { return }
            asking = false
            guard yes else { return }
            parts.keepConsent()
            prepareAndStart()
        }
    }

    private func prepareAndStart() {
        switch parts.prepare() {
        case .ready: start()
        // The session that follows turns Live on.
        case .restarting: break
        case .failed(let reason):
            liveLog.error("Live did not start: \(reason.english, privacy: .public)")
            parts.core.liveFailed(reason)
            mark = LiveMark()
            mark.state = .error
            mark.reason = reason
            onMark(mark)
        }
    }

    /// The session ends: Live goes off with it, without a word.
    public func stop() {
        if mark.isOn { end(LiveMark(), tellCore: true) }
    }

    /// What the core says about Live. What it still says of a Live that was ended here is
    /// dropped, also when the user has turned Live on again meanwhile: the new one's mark and
    /// microphone are not the old one's to end. While Live is off the rest is dropped too.
    public func take(_ command: LiveCommand) {
        if endedHere > 0 {
            if case .state(let state, _) = command, state == .off || state == .error { endedHere -= 1 }
            return
        }
        guard mark.isOn else { return }
        switch command {
        case .state(let state, let reason):
            switch state {
            case .off:
                end(LiveMark(), tellCore: false)
                if let reason { onSay(reason) }
            case .error: fail(reason ?? .words("live.gone"), tellCore: false)
            case .connecting, .listening, .speaking, .acting:
                mark.state = state
                onMark(mark)
            }
        case .audio(let pcm, let rate, let channels):
            guard rate == LiveFormat.playbackRate, channels == 1 else {
                return fail(
                    .words("live.voice_rate", ["rate": rate, "count": channels, "plays": Int(LiveFormat.playbackRate)]),
                    tellCore: true)
            }
            if parts.speaksAloud, speaker { parts.audio.play(pcm) }
        case .drop: parts.audio.drop()
        case .words(let who, let id, let text): onWords(who, id, text)
        case .usage(let costUsd):
            mark.costUsd = costUsd
            onMark(mark)
        case .action(let note): onAction(note)
        }
    }

    /// Ends Live when the devices have not opened in their time, or when the open microphone
    /// has gone quiet altogether. A timer calls it once a second while Live is on.
    public func check() {
        guard mark.isOn, usesDevices else { return }
        if let openingSinceUs {
            if parts.now() - openingSinceUs >= LiveController.openWithinUs {
                fail(
                    .words("sound.not_open_mac", ["seconds": Int(LiveController.openWithinUs / 1_000_000)]), tellCore: true)
            }
        } else if parts.now() - heardUs >= LiveController.noAudioAfterUs {
            fail(.words("sound.no_audio"), tellCore: true)
        }
    }

    /// Asks for the microphone and the speakers, which open in their own time (`LiveAudioEvent`
    /// `opened`): until then the mark says Connecting and the core hears nothing of it.
    private func start() {
        attempt += 1
        let attempt = attempt
        coreStarted = false
        speaking = false
        // Before the devices are asked for: they may be open before `start` returns.
        mark = LiveMark()
        mark.state = .connecting
        goesOn = before != nil
        // Nothing to hear and nothing to play: no device is opened, and the core starts at once.
        guard usesDevices else {
            openingSinceUs = nil
            onMark(mark)
            coreStarted = true
            return parts.core.liveStart(textOnly: true, goesOn: goesOn, byClient: byClient)
        }
        openingSinceUs = parts.now()
        do {
            try parts.audio.start { [weak self] event in
                guard let self, attempt == self.attempt else { return }
                heard(event)
            }
        } catch {
            liveLog.error("Live did not start: \(String(describing: error), privacy: .public)")
            parts.core.liveFailed(Wording(error))
            self.attempt += 1
            openingSinceUs = nil
            mark = LiveMark()
            mark.state = .error
            mark.reason = Wording(error)
            return onMark(mark)
        }
        // The devices said at once that they would not open: Live has ended, and said so.
        guard attempt == self.attempt else { return }
        // Before anything is heard: what the user muted stays so in the session after.
        if before?.muted == true {
            parts.audio.mute(true)
            mark.muted = true
        }
        onMark(mark)
        let watch = Timer(timeInterval: 1, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated { self?.check() }
        }
        // Common modes: the watch goes on while a menu is open.
        RunLoop.main.add(watch, forMode: .common)
        self.watch = watch
    }

    private func heard(_ event: LiveAudioEvent) {
        switch event {
        case .chunk(let samples):
            heardUs = parts.now()
            // With the microphone out, or muted, what it hears goes nowhere; it is open only for
            // the voice, whose echo cancellation needs the pair.
            guard microphone, !mark.muted else { return }
            parts.core.liveMic(samples)
            utterances?.chunk(samples)
        case .unheard: heardUs = parts.now()
        case .speaking(let speaking):
            self.speaking = speaking
            guard microphone, !mark.muted else { return }
            hear(speaking)
            onMark(mark)
        case .opened:
            openingSinceUs = nil
            heardUs = parts.now()
            // Open again after a change: the core's session goes on.
            guard !coreStarted else { return }
            coreStarted = true
            parts.core.liveStart(textOnly: !microphone, goesOn: goesOn, byClient: byClient)
            if mark.muted { parts.core.liveMuted(true) }
            guard microphone else { return }
            utterances = parts.onThisMac.map { engine in
                ShortUtterances(engine: engine) { [weak self] text in
                    // The text of an utterance that ended while Live was on, though it may come after.
                    guard let self, mark.isOn else { return }
                    parts.core.liveHeard(text)
                }
            }
        case .reopening:
            openingSinceUs = parts.now()
            speaking = false
            endSpeech()
        case .devicesChanged(let words):
            speaking = false
            endSpeech()
            onSay(words)
        case .failed(let reason): fail(reason, tellCore: true)
        }
    }

    /// This Mac hears the user start to speak, or stop.
    private func hear(_ speaking: Bool) {
        parts.core.liveSpeech(speaking)
        utterances?.speaking(speaking)
        mark.hearing = speaking
    }

    /// The devices changed, or the microphone is muted, while this Mac heard the user speak. The
    /// detector will not say that the speech is over (a new device's begins with nobody speaking,
    /// and a muted one's is not listened to): the core would count the user as speaking for good,
    /// and Live would never turn itself off.
    private func endSpeech() {
        guard mark.hearing else { return }
        hear(false)
        onMark(mark)
    }

    /// Live ends by itself: the reason stays on the mark until the user tries again. One that
    /// began on this side (`tellCore`) also goes into the session's records; the core keeps its
    /// own.
    private func fail(_ reason: Wording, tellCore: Bool) {
        liveLog.error("Live stopped: \(reason.english, privacy: .public)")
        if tellCore { parts.core.liveFailed(reason) }
        var stopped = LiveMark()
        stopped.state = .error
        stopped.reason = reason
        end(stopped, tellCore: tellCore)
    }

    /// Closes the microphone and the speakers, or gives their opening up, and shows `mark`; the
    /// core is told unless it was the one to end it, or was never told of a start.
    private func end(_ mark: LiveMark, tellCore: Bool) {
        watch?.invalidate()
        watch = nil
        attempt += 1
        openingSinceUs = nil
        parts.audio.stop()
        utterances?.end()
        utterances = nil
        if tellCore, coreStarted {
            parts.core.liveStop()
            endedHere += 1
        }
        coreStarted = false
        self.mark = mark
        onMark(mark)
    }
}

/// Live's own lines in the system log (`/usr/bin/log show --predicate 'subsystem ==
/// "io.github.realtimeagents.agent"'`): why it did not start or stopped.
private let liveLog = Logger(subsystem: "io.github.realtimeagents.agent", category: "live")
