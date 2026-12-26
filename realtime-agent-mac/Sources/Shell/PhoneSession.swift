import AgentLink
import Capture
import Foundation
import Overlay
import ShellProtocol
import Voice

/// A session as a paired phone sees it and works it. What the phone shows beside the picture comes
/// from what this Mac shows: the task's steps, the open confirmation, the app's own words. The
/// screen is made into video only while the phone shows it. What the phone says is done as the same
/// thing done at this Mac. The session makes one when a phone may come (`ShellSession.openToPhone`),
/// and without one nothing here happens.
@MainActor
public final class PhoneSession {
    /// The session, as the phone works it.
    struct Work {
        /// A task, or words to the one that runs, as typed into the input box.
        var say: (String) -> Void
        var stop: () -> Void
        /// `TalkPress`, for the phone's own utterance.
        var talk: (TalkPress) -> Void
        /// The talk button's sound.
        var sound: ([Int16]) -> Void
        var question: () -> OpenQuestion?
        var answer: (_ number: UInt64, _ yes: Bool) -> Void
        var pause: (_ number: UInt64, PauseAnswer) -> Void
        /// Whether Persistent is on.
        var persistent: () -> Bool
        /// What is captured for the models; nil before the core has said it.
        var captured: () -> CaptureSettings?
        /// What the card's line says for a text; nil for one that a task's steps carry.
        var line: (ShowText) -> String?
    }

    private let clock: SessionClock
    private let work: Work
    private let source: PhoneScreen.Source
    private let onState: (AgentState) -> Void
    private let onFrame: (VideoFrame) -> Void

    private var tracker = TaskTracker()
    /// When its last step came.
    private var steppedUs: UInt64 = 0
    /// The phone's utterance, while one is under way.
    private(set) var hearing: Hearing?
    private var hidden: Hidden?
    private var notice: Notice?
    /// The phone shows the picture.
    private var watches = false
    private var screen: PhoneScreen?

    init(
        clock: SessionClock, work: Work, source: PhoneScreen.Source, onState: @escaping (AgentState) -> Void,
        onFrame: @escaping (VideoFrame) -> Void
    ) {
        self.clock = clock
        self.work = work
        self.source = source
        self.onState = onState
        self.onFrame = onFrame
    }

    // MARK: From the phone

    /// The phone in control says this.
    public func take(_ message: PhoneMessage) {
        switch message {
        case .hello: break  // `PhoneServer` answers it.
        case .watch(let on):
            watches = on
            on ? show() : hide()
        case .task(let text):
            let text = text.trimmingCharacters(in: .whitespacesAndNewlines)
            if !text.isEmpty { work.say(text) }
        case .talk(let press): work.talk(press)
        case .answer(let number, let yes): work.answer(number, yes)
        case .pause(let number, let goOn): work.pause(number, goOn ? .goOn : .end)
        case .stop: work.stop()
        case .seen(let number): screen?.seen(number)
        }
    }

    /// A piece of the talk button's sound.
    public func takeSound(_ bytes: Data) {
        work.sound(VoiceSound.samples(bytes))
    }

    /// The phone's connection is over. What it was saying goes nowhere.
    public func left() {
        watches = false
        hide()
        if case .listening = hearing { work.talk(.cancel) }
    }

    // MARK: From the session

    /// Everything as it is now, for a phone that just came: the times in it are counted from when
    /// it is sent.
    public func tell() {
        let task = tracker.view?.after(Double(clock.now() - steppedUs) / 1_000_000)
        let question = work.question().map {
            AgentLink.Question(number: $0.number, text: $0.text, secondsLeft: $0.secondsLeft)
        }
        onState(
            AgentState(
                task: task, question: question, hearing: hearing, hidden: watches ? hidden : nil, notice: notice,
                persistent: work.persistent()))
    }

    /// One step of a task, as the card gets it.
    func take(_ step: ProgressStep) {
        guard let json = try? JSONEncoder().encode(step.json) else { return }
        tracker.take(json)
        steppedUs = clock.now()
        tell()
    }

    /// Words this Mac shows that no step carries, by the rule that puts them on the card's line.
    func take(_ text: ShowText) {
        if let line = work.line(text) { say(line) }
    }

    /// Words for the phone alone.
    func say(_ text: String) {
        notice = Notice(number: (notice?.number ?? 0) + 1, text: text)
        tell()
    }

    /// The phone's utterance began, has these words so far, is written down, or is over (nil).
    func hears(_ hearing: Hearing?) {
        self.hearing = hearing
        tell()
    }

    /// What is captured for the models changed: the display, or the apps left out.
    func follow() {
        guard let settings = work.captured() else { return }
        if let screen { screen.follow(settings) } else if watches { show() }
    }

    /// The session is over.
    func end() {
        hide()
    }

    // MARK: The picture

    /// Begins the video, or begins it anew for a phone that lost its place in it.
    private func show() {
        if let screen { return screen.restart() }
        // Before the core has said what to capture there is no picture; `follow` brings it.
        guard let settings = work.captured() else { return }
        screen = PhoneScreen(
            settings, clock: clock, source: source, onFrame: onFrame,
            onHidden: { [weak self] hidden in
                guard let self, hidden != self.hidden else { return }
                self.hidden = hidden
                tell()
            })
    }

    private func hide() {
        screen?.stop()
        screen = nil
        hidden = nil
    }
}

/// The talk key's sound: the microphone's, or the phone's for an utterance that began on its talk
/// button.
@MainActor
final class TalkSound: AudioSource {
    private let microphone: AudioSource
    /// The phone's sound goes there, while an utterance of its is under way.
    private var toPhones: (@MainActor ([Int16]) -> Void)?
    /// The next utterance is the phone's.
    var isPhones = false

    init(microphone: AudioSource) {
        self.microphone = microphone
    }

    func start(onSamples: @escaping @MainActor ([Int16]) -> Void) throws {
        if isPhones { toPhones = onSamples } else { try microphone.start(onSamples: onSamples) }
    }

    func stop() {
        if toPhones != nil { toPhones = nil } else { microphone.stop() }
    }

    /// Nothing between two utterances: the last of its sound may come after its end.
    func heard(_ samples: [Int16]) {
        toPhones?(samples)
    }

    var whenSilent: Wording { toPhones == nil ? microphone.whenSilent : .words("phone.no_sound") }

    var onChange: (@MainActor (AudioChange) -> Void)? {
        get { microphone.onChange }
        set { microphone.onChange = newValue }
    }
}
