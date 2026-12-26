import AgentLink
import AppKit
import Capture
import Carbon.HIToolbox
import Input
import Live
import Overlay
import ShellProtocol
import Voice

/// A running session on this Mac: capture, input and the overlay joined to a core. It tells the
/// core what happens on the machine and does what the core's commands say; it decides nothing
/// about who may act or which action is posted, which is the gate's work inside the core.
///
/// Threads: AppKit and this class's own state on the main thread; commands arrive on a thread of
/// the core's and go through one serial queue; actions are posted on the executor's thread; frames
/// are encoded and sent from a task of their own.
@MainActor
public final class ShellSession {
    /// What differs between the app and its self-tests.
    public struct Options {
        /// The shell's own version, for the hello.
        public var shellVersion: String
        /// The three grants as the system reports them for this process.
        public var permissions: Permissions
        /// The apps actions may land on.
        public var allowedApps = AllowedApps.all
        /// A confirmation is answered with control-option-Return and control-option-Escape, or
        /// by clicking its buttons. The keys are global while a prompt is open, and plain Return
        /// would allow an action whenever the user presses Return in the app they are typing in.
        public var overlay = OverlaySettings(
            hideWhenIdle: false, hotkeys: HotkeyBinding.defaults,
            allowKey: HotkeyCombo(keyCode: UInt32(kVK_Return), modifiers: [.control, .option]),
            denyKey: HotkeyCombo(keyCode: UInt32(kVK_Escape), modifiers: [.control, .option]))
        /// Whether the user speaks, and what a press to talk does.
        public var voiceRules: VoiceRules
        /// When and where the small windows are: the library's rules for a session, made from its setup.
        public var overlayRules: (Data) -> any OverlayRules
        /// Ask the system for the overlay settings' hot keys.
        public var registersHotkeys = true
        public var installsMenuBarItem = true
        /// Whether this app's own windows are in the frames. They are left out unless a self-test
        /// has the model work on a window of the app's own.
        public var includesOwnWindows = false
        /// Whether the front window's controls go with the frames, read through the accessibility
        /// API, and its password fields are blacked out. A self-test on the user's screen turns it
        /// off: it must not ask the user's apps anything.
        public var readsElements = true
        /// What tells whether the screen is to be hidden from the models: while a password is
        /// typed or a password manager is in front (`ScreenPrivacy`).
        public var privacy = PrivacyProbe.system
        /// How speech becomes text while the talk key is held (`VoiceSettings.engine`). Nil: the
        /// talk key says that voice input is not set up.
        public var voiceEngine: VoiceEngine?
        /// What a press of Talk does (`VoiceSettings.talk`).
        public var talkMode = TalkMode.holdOrTap
        /// Where the talk key's audio comes from. Nil: the microphone.
        public var audioSource: AudioSource?
        /// The built pages of realtime-agent-ui, whose card.html is the progress card. Nil: the
        /// session shows no card, and so no avatar and no blue cursor.
        public var cardPage: URL?
        /// The configuration's section of that name, which says when the card, the avatar and the blue cursor
        /// are there and how large she is (`OverlayState`). With `card_idle` the card stays on the
        /// screen when no task runs, on its idle line, and is the one place: it shows what the column under the
        /// menu bar would, and the task input opens over its line. Off, it is on the screen only
        /// from a task's start until its result is closed, and the column shows the rest.
        public var appearance: [String: Any] = ["avatar_shown": "never", "card_idle": false, "cursor": false]
        /// The user hid the avatar, or brought her back: the app keeps this as `avatar_shown`.
        public var onAvatarShown: (OverlayStands.Figure.Shown) -> Void = { _ in }
        /// What her page loads: a figure's folder, and Live2D's runtime for a model; nil for Bolt.
        public var avatarFiles: AvatarFiles?
        /// The bubbles of her menu, in order.
        public var avatarItems: [AvatarItem] = []
        /// The file that keeps where the user puts her.
        public var avatarPlace = FileManager.default.temporaryDirectory.appendingPathComponent("avatar-place.json")
        /// Whether a task's progress card begins with its steps under its head.
        public var cardExpanded = false
        public var cardTimed = false
        /// How large the letters of the card are.
        public var cardText = TextSize.medium
        /// Whether a task goes on by itself until its goal is reached, as the core's configuration
        /// says when the session starts.
        public var persistent = false
        /// The user turned Persistent on or off, in the menu or on its bubble: the app remembers it.
        public var onPersistent: (Bool) -> Void = { _ in }
        /// The user wants to be asked no more what is to be remembered: the app keeps it. The core has it
        /// from the answer itself.
        public var onNeverAskToRemember: () -> Void = {}
        /// Whether it works without the user's mouse where it can, for the menu: the gate reads
        /// it from the configuration, and the app changes it there.
        public var actsInBackground = true
        /// What Live mode takes from the app.
        public var live = LiveOptions()

        public init(
            shellVersion: String, permissions: Permissions, voiceRules: VoiceRules,
            overlayRules: @escaping (Data) -> any OverlayRules
        ) {
            self.voiceRules = voiceRules
            self.overlayRules = overlayRules
            self.shellVersion = shellVersion
            self.permissions = permissions
        }
    }

    /// What Live mode takes from the app: its settings, and where its yes and its key are kept
    /// (`voice.live` in the configuration, the keys' place).
    public struct LiveOptions {
        /// Whether the model's voice is played; off, its words are only shown.
        public var speaksAloud = true
        /// How long Live stays on with nothing said and nothing done, which its sheet names.
        public var idleMinutes = 5.0
        /// What its sheet says of the model it talks with (`Pages.Talks`).
        public var says: () -> [String: Any] = { [:] }
        /// Whether the user said yes to who hears them in Live now.
        public var consented: () -> Bool = { false }
        /// The user said yes: it is kept, and not asked again.
        public var keepConsent: () -> Void = {}
        /// What Live lacks to start, in words for the user (no key); nil when nothing.
        public var missing: () -> Wording? = { nil }
        /// Makes sure the configuration has Live's model and agent, once the user said yes; when
        /// it had to add them, the app starts a session that has them and turns Live on there.
        public var prepare: () -> LiveController.Prepared = { .ready }

        public init() {}
    }

    /// What the system said for each hot key asked for, in the settings' order; empty when none
    /// was asked for. One that is not registered does nothing until the next session, which asks for it again.
    public private(set) var hotkeys: [HotkeyRegistration] = []
    /// The progress card, when the options give its page.
    public private(set) var card: Card?
    /// The blue cursor, with the card.
    public private(set) var cursor: Cursor?
    /// How things stand, as the core said last; nil until it has.
    public private(set) var standing: Standing?
    /// Whether a task goes on by itself until its goal is reached.
    public var persistent: Bool { standing?.persistent.on ?? options.persistent }

    private let options: Options
    private let onMenu: (MenuChoice) -> Void
    private let onEnded: (String?) -> Void
    private let clock = SessionClock()
    private let capture: CaptureSession
    private let commands = DispatchQueue(label: "io.github.realtimeagents.agent.commands", qos: .userInteractive)
    // These are set in `init` while the command queue is held back, and never again, so every
    // reader on any thread comes after.
    private nonisolated(unsafe) var core: Core!
    private nonisolated(unsafe) var executor: Executor!
    private nonisolated(unsafe) var sender: FrameSender!
    private nonisolated(unsafe) var textReader: TextReader!
    /// What reads the front window's controls, for the frames and for the core's `locate`; nil
    /// when the session reads none (`Options.readsElements`).
    private nonisolated(unsafe) var elementReader: ElementReader?
    private var overlay: Overlay!
    private var confirmations: Confirmations!
    /// Nil when the system gave no event tap.
    private var monitor: UserInputMonitor?
    private var frontmost = FrontmostWatch()
    private var jpegQuality = 0.6
    /// The apps the user leaves out of the picture, as the core's configuration says.
    private var excludedApps: [String] = []
    /// Hears of apps that start: a password manager among them is left out of the picture.
    private var launchWatch: NSObjectProtocol?
    private var screenLock: ScreenLock?
    /// What the core's last `configure` asked to capture, as changed by `perceive` since.
    /// The phone's picture leaves out what this leaves out, whatever changed it.
    private var captureSettings: CaptureSettings? { didSet { phone?.follow() } }
    /// How the core's last `perceive` asked to perceive; nil before the first.
    private var perceived: Perceive?
    /// Asks Chrome and Electron apps for their accessibility tree, for the element table and the
    /// risky-click check alike; set back when the session stops.
    private let optIn = AccessibilityOptIn()
    private var frames: Task<Void, Never>?
    private var captureEvents: Task<Void, Never>?
    /// With more than one display: looks whether the window in front is somewhere else (`glance`).
    private var glances: Timer?
    private var glanced: CGRect?
    private var voice: VoiceInput!
    /// What `voice` hears.
    private let sound: TalkSound
    /// The session as a paired phone sees and works it; nil while none may come.
    private var phone: PhoneSession?
    /// Live mode: its bubble and its menu item turn it on and off.
    private var live: LiveController!
    /// Live's first-time sheet, when the session has the app's pages.
    private var liveSheet: LiveConsentSheet?
    /// The state the core showed last. The pill is the talk key's while an utterance is under
    /// way, and goes back to this one after it.
    private var coreState = ShowState.idle
    /// Watch for Escape while an utterance is under way, when the key is not taken as a hot key:
    /// one for keys that go to other apps, one for keys that go to ours.
    private var escapeWatches: [Any] = []
    /// Escape cancels the utterance under way: taken as a hot key, or watched.
    private var escapeCancels = false
    /// The presses of Talk, of her bubble and of the hot key.
    private let presses: any TalkPresses
    /// When her Talk bubble's bars were last told how loud it is.
    private var levelAtUs: UInt64 = 0
    /// The utterance whose times the records have, so that each is written once.
    private var recordedTimes: UtteranceTimes?
    /// Whether the talk key or Live listens, for the thread that watches the user's input.
    private let listeningNow = Flag()
    /// Whether the input box is open, for the same thread.
    private let ownBox = Flag()
    /// The card while the task on it is paused, for the user-input monitor.
    private let pausedCard = OwnWindow()
    /// The arrow beside Stop, while it is on the screen.
    private let arrowThere = OwnWindow()
    private var utterances = UtteranceReport()
    private var stopped = false
    /// The session's capture was told to stop for good: a `configure` still under way starts none.
    private var captureEnded = false
    /// The MCP socket, while other apps may control this Mac through it. The command queue writes
    /// the core's answers to it.
    private let mcp = McpHolder()

    /// Starts a session: says hello to a core started with `start`, shows the overlay, watches
    /// the user's input, and from the core's first `configure` on captures the screen. Throws
    /// `ShellError` when the core does not start; nothing is on the screen then.
    ///
    /// - Parameters:
    ///   - sink: where posted events go (`SystemEventSink` in the app).
    ///   - onMenu: the user chose Background Control, History…, Settings…, Quit or the
    ///     first row, which puts something right, in the menu.
    ///   - onEnded: the core's session is over by itself, with the error if it broke.
    public init(
        options: Options, sink: EventSink, core start: CoreStart, onMenu: @escaping (MenuChoice) -> Void,
        onEnded: @escaping (String?) -> Void
    ) throws {
        self.options = options
        presses = options.voiceRules.presses(options.talkMode)
        sound = TalkSound(microphone: options.audioSource ?? MicrophoneSource())
        self.onMenu = onMenu
        self.onEnded = onEnded
        // The display is the core's to choose, with `configure`; until then nothing is captured.
        capture = CaptureSession(settings: CaptureSettings(displayID: CGMainDisplayID()), clock: clock)
        let hello = Hello(
            protocol: protocolName, platform: .macos, shell: options.shellVersion,
            displays: ScreenNames.named(capture.layout.displays), layout: capture.layout.counter,
            // It answers `locate` only where it reads the user's apps' controls at all.
            capabilities: options.readsElements
                ? [.capture, .input, .overlay, .hotkeys, .typeMore, .judge, .locate]
                : [.capture, .input, .overlay, .hotkeys, .typeMore, .judge],
            permissions: options.permissions,
            allowedApps: options.allowedApps)

        // The core sends its first commands before `start` returns. They wait on the queue until
        // what carries them out is in place.
        commands.suspend()
        do {
            core = try start(hello, clock.now()) { [weak self, commands] command in
                // An abort does not wait its turn behind the queue: the thread that told the core
                // of the user's input stops the action at work before it returns, so nothing more
                // of it is posted for as long as a hop between threads takes. It is carried out
                // in its turn too, for an action whose post is still on the queue before it.
                if case .abort = command { self?.executor?.carryOut(command) }
                commands.async { self?.carryOut(command) }
            }
        } catch {
            commands.resume()
            throw error
        }
        let core: Core = self.core
        // The agent's own key presses must not work the app's hot keys: the system cannot tell
        // who pressed one.
        let answerKeys = [options.overlay.allowKey, options.overlay.denyKey]
        executor = Executor(
            core: core, sink: sink, keys: KeyMap.current(),
            hotkeys: (options.registersHotkeys ? options.overlay.hotkeys.map(\.combo) : []) + answerKeys,
            now: clock.now, targets: AccessibilityTargets(optIn: optIn))
        var read: ReadControls?
        var readWhole: ReadWhole?
        if options.readsElements {
            let reader = ElementReader(optIn: optIn)
            read = { await reader.read($0, above: $1, excludedApps: $2, visible: $3) }
            readWhole = { await reader.readWhole($0, above: $1, excludedApps: $2, visible: $3, stopped: $4) }
            elementReader = reader
        }
        sender = FrameSender(
            store: capture.frames, core: core, clock: clock, read: read, readWhole: readWhole,
            look: { [weak self] in await self?.forFrame() }, pointer: { [executor = executor!] in executor.pointer },
            controls: { [executor = executor!] in executor.frontControls($0) }, privacy: options.privacy)
        textReader = TextReader(clock: clock) { core.send(event: $0, block: nil) }
        launchWatch = NSWorkspace.shared.notificationCenter.addObserver(
            forName: NSWorkspace.didLaunchApplicationNotification, object: nil, queue: .main
        ) { [weak self] _ in MainActor.assumeIsolated { self?.appLaunched() } }
        commands.resume()

        let state = OverlayState(appearance: options.appearance, placeFile: options.avatarPlace, rules: options.overlayRules)
        let overlay = Overlay(settings: options.overlay, state: state, now: clock.now) { [weak self] event in self?.overlayDid(event) }
        self.overlay = overlay
        overlay.onInput = { [ownBox] in ownBox.isSet = $0 }
        let answers = AnswerWatch()
        confirmations = Confirmations(
            open: { confirm, answer in
                let opened = overlay.confirm(confirm) { result in
                    answers.promptClosed()
                    answer(result)
                }
                if opened {
                    // The prompt's window, or the card's when the question is asked on the panel.
                    answers.promptOpened(
                        keys: answerKeys, window: overlay.promptWindowNumber.map { CGWindowID($0) }, takes: nil)
                }
                return opened
            },
            close: { overlay.endConfirm() },
            answered: { [executor = executor!] actionId, answer in
                if answer == .yes || answer == .yesForTask { executor.userSaidYes(actionId: actionId) }
                core.send(event: .confirmAnswered(actionId: actionId, answer: answer), block: nil)
            })
        overlay.onQuestion = { [weak self] _ in self?.phone?.tell() }
        voice = VoiceInput(
            engine: options.voiceEngine ?? UnavailableEngine(reason: .words("voice.not_set_up")),
            source: sound, now: clock.now
        ) { [weak self] event in self?.voiceDid(event) }
        liveSheet = options.cardPage.map { LiveConsentSheet(pages: $0, idleMinutes: options.live.idleMinutes, says: options.live.says) }
        var liveParts =
            LiveController.Parts(
                audio: DeviceLiveAudio(detector: options.voiceRules.detector), core: LiveLink(core: core),
                speaksAloud: options.live.speaksAloud, missing: options.live.missing,
                openModels: { [weak self] in self?.onMenu(.models) }, consented: options.live.consented,
                keepConsent: options.live.keepConsent,
                askConsent: { [weak self] answer in
                    // Without the app's pages there is no sheet to say yes on.
                    guard let sheet = self?.liveSheet else { return answer(false) }
                    sheet.ask(answer)
                }, prepare: options.live.prepare, now: clock.now)
        // The user's short utterances are written down here too, so that "stop" need not wait
        // for Live's model, but only by an engine that runs on this Mac: Live's microphone is not
        // sent to a second provider, and the system's own recognizer would ask for a permission.
        if let engine = options.voiceEngine, engine is LocalEngine || engine is WhisperEngine {
            liveParts.onThisMac = engine
        }
        liveParts.whyNot = { [weak self] in (self?.standing?.live.whyNot).map { Wording($0) } }
        live = LiveController(liveParts)
        live.onMark = { [weak self] in self?.showLive($0) }
        live.onWords = { [weak self] in self?.showLiveWords(who: $0, id: $1, text: $2) }
        live.onSay = { [weak self] in self?.say($0) }
        live.onAction = { [weak self] in self?.showLiveAction($0) }
        overlay.showBackground(options.actsInBackground)
        if options.registersHotkeys { hotkeys = overlay.registerHotkeys() }
        if options.installsMenuBarItem { overlay.installMenuBarItem() }
        // A hot key is hot only when the system gave it to the app.
        let registered = zip(options.overlay.hotkeys, hotkeys).filter { $0.1.registered }.map(\.0)
        let keys = registered.compactMap { one in HotkeyText.menuKey(one.combo).map { (one.name, $0) } }
        overlay.showKeys(Dictionary(keys, uniquingKeysWith: { first, _ in first }))
        if let folder = options.cardPage {
            let viewKey = registered.first { $0.name == .card }.map { HotkeyText.text($0.combo) }
            let startKey = registered.first { $0.name == .start }.map { HotkeyText.text($0.combo) }
            let card = Card(
                folder: folder, state: state, viewKey: viewKey, expanded: options.cardExpanded, timed: options.cardTimed, startKey: startKey,
                text: options.cardText
            ) { [weak self] in
                self?.stopOnCard()
            }
            card.onHistory = { [weak self] in self?.onMenu(.history) }
            card.onModels = { [weak self] in self?.onMenu(.models) }
            // A click on the idle line is the start key; the box opens over the line, as it does
            // for the start key itself, the menu and her.
            card.onInput = { [weak self] in
                guard let self else { return }
                overlay.openComposer()
                overlayDid(.hotkey(Hotkey(key: .start, phase: .down, atUs: clock.now())))
            }
            card.onStands = { [weak overlay, weak card, pausedCard, arrowThere] in
                overlay?.placeInput()
                // Presses on the card are its buttons' while the task is paused or asks about a policy.
                guard let card else { return }
                pausedCard.window = card.stands.card.takesAnswers && card.isOnScreen ? CGWindowID(card.windowNumber) : nil
                arrowThere.window = card.arrowWindow
            }
            card.onShowAvatar = { [weak self] in self?.hideAvatar(false) }
            card.onPause = { core.send(event: .pauseAnswered(pause: $0, answer: $1), block: nil) }
            card.onFolder = { [weak self] in self?.chooseFolder() }
            // As if the user had typed it.
            card.onAgain = { [weak self] in self?.overlayDid(.textSubmitted($0)) }
            card.onPolicy = { question, answer, policy in
                core.send(event: .policyAnswered(question: question, answer: answer, policy: policy), block: nil)
                if answer == .never { options.onNeverAskToRemember() }
            }
            // The panel is the one place: the column under the menu bar stays off the screen.
            if card.stands.card.hasBar { overlay.panel = card }
            // She is made though the user hid her, so that they can bring her back.
            do {
                // The hot keys that do from anywhere what Type, Talk and Stop in her menu do.
                let key = { (name: HotkeyName) in registered.first { $0.name == name }?.combo.display }
                let avatar = Avatar(
                    pages: folder, files: options.avatarFiles, state: state, items: options.avatarItems,
                    keys: (key(.start), key(.talk), key(.stop)))
                // A click on her is the start key with the box beside her; a hold, the talk key.
                avatar.onOpen = { [weak self] in
                    guard let self else { return }
                    overlay.openComposer(byHer: true)
                    overlayDid(.hotkey(Hotkey(key: .start, phase: .down, atUs: clock.now())))
                }
                avatar.onTalk = { [weak self] source, down in
                    guard let self else { return }
                    // In the records as the talk key's presses are.
                    core.send(event: .hotkey(key: .talk, phase: down ? .down : .up), block: nil)
                    talkPress(source, down ? .down : .up)
                }
                avatar.onMenu = { [weak overlay] in overlay?.popUpMenu() }
                avatar.onItem = { [weak self, weak avatar, weak card] item in
                    guard let self else { return }
                    switch item {
                    case .type: avatar?.onOpen()
                    case .talk: break  // `onTalk`, from its presses
                    case .menu: overlay.popUpMenu()
                    case .stop: overlayDid(.stop)
                    case .settings: onMenu(.settings)
                    case .history: onMenu(.history)
                    case .card: card?.reopen()
                    case .live: live.toggle()
                    case .persistent: togglePersistent()
                    // As if the user had typed it.
                    case .task(_, let text): overlayDid(.textSubmitted(text))
                    }
                }
                card.avatar = avatar
                // While she is on the screen, she and the card show how things stand: the pill
                // stays away.
                overlay.showAvatar(!card.avatarHidden)
                overlay.showAvatarHidden(card.avatarHidden)
            }
            self.card = card
            // Where the system says the pointer is: the cursor only follows it.
            cursor = Cursor(pages: folder, state: state) { CGEvent(source: nil)?.location ?? .zero }
            card.cursor = cursor
        }

        let own = registered.filter { $0.name == .talk || $0.name == .card }.map { OwnHotkey(combo: $0.combo) }
        let (listening, her, typing) = (listeningNow, card?.avatar, ownBox)
        let buttons = [pausedCard, arrowThere]
        let monitor = UserInputMonitor(
            now: clock.now,
            onInput: { input in
                // What answers an open confirmation is no taking back of the machine.
                if answers.isAnswer(input.kind) { return }
                // Nor is the talk key: what it does to the agent is the pause it starts. Nor is the
                // card's key, which only switches the card's view.
                if own.contains(where: { $0.isOwn(input.kind, held: AnswerWatch.held, isDown: AnswerWatch.isDown) }) {
                    return
                }
                // Nor is letting go of a key or a button: what it lets go of was reported when it
                // went down. Else letting go of the talk key pauses the task its words have started.
                if input.release { return }
                // Nor is the click on her that sends what was said, or mutes Live.
                if TalkClick.isOwn(input.kind, listening: listening.isSet, onHer: { her?.takesPress() == true }) {
                    return
                }
                // Nor is the click on Continue or End of a paused task, on an answer about a policy, or on the
                // arrow that opens a task's steps.
                let onCard = buttons.contains { button in
                    CardClick.isOwn(input.kind, there: button.window != nil) { button.window.map(AnswerWatch.pointerIsOn) == true }
                }
                if onCard { return }
                // The second Escape of a pair is the user's stop, which counts as their input too.
                if input.escapeTwice { return core.send(event: .escapeTwice, block: nil) }
                let kind = InputKind(input.kind)
                core.send(event: .userInput(kind: kind == .key && typing.isSet ? .ownBox : kind), block: nil)
            },
            onFailure: { reason in
                let why = Permission.whyInputIsUnseen(reason, accessibility: Permission.accessibility.state)
                core.send(event: .status(code: .inputMonitorFailed, detail: why), block: nil)
            },
            onRecovery: { [executor = executor!] in
                // The gate took the right to act away when the input was lost, and what the agent
                // held was let go of then. A key the system would not let go of (without the
                // Accessibility permission it drops what is posted) is still down: now it goes up.
                executor.carryOut(.release(keys: []))
                core.send(
                    event: .status(code: .inputMonitorRecovered, detail: "the user's input is seen again"), block: nil)
            })
        do {
            try monitor.start()
            self.monitor = monitor
        } catch {
            core.send(event: .status(code: .inputMonitorFailed, detail: Wording(error)), block: nil)
        }

        captureEvents = Task { [weak self, events = capture.events] in
            for await event in events {
                switch event {
                case .displaysChanged(let layout):
                    core.send(
                        event: .displays(displays: ScreenNames.named(layout.displays), layout: layout.counter),
                        block: nil)
                    self?.sender.displaysChanged()
                    self?.watchFront()
                case .failed(let failure): self?.captureStopped(failure.why)
                case .gap: self?.captureStopped(.words("screen.gap"))
                case .resumed:
                    core.send(event: .status(code: .captureResumed, detail: "the screen is seen again"), block: nil)
                }
            }
        }
        screenLock = ScreenLock { [weak self] locked in
            if locked {
                self?.captureStopped(.words("screen.is_locked"))
            } else {
                core.send(event: .status(code: .captureResumed, detail: "the screen is unlocked"), block: nil)
            }
        }
        watchFront()
    }

    /// Whether there is more than one display.
    private var manyDisplays: Bool { capture.layout.displays.count > 1 }

    /// A window that comes to the front on a display that is not captured changes nothing on the one
    /// that is, whose next frame may be a second off. With more than one display it is looked for a
    /// few times a second; with one never.
    private func watchFront() {
        glances?.invalidate()
        glances = nil
        guard manyDisplays, !stopped else { return }
        glances = Timer.scheduledTimer(withTimeInterval: 0.25, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated { self?.glance() }
        }
    }

    private func glance() {
        guard let place = forFrame().frontPlace, place != glanced else { return }
        glanced = place
        // The next frame says so.
        capture.frames.hurry()
    }

    /// Ends the session: every key and button is let go, the core's records are written out, the
    /// overlay leaves the screen. It waits for the core, which can take a few seconds.
    public func stop() {
        guard !stopped else { return }
        stopped = true
        mcp.replace(with: nil)
        monitor?.stop()
        executor.close()
        textReader.cancelAll(reason: "the session ended")
        frames?.cancel()
        captureEvents?.cancel()
        glances?.invalidate()
        voice.cancel()
        live.stop()
        liveSheet?.close()
        captureEnded = true
        if let launchWatch { NSWorkspace.shared.notificationCenter.removeObserver(launchWatch) }
        screenLock?.stop()
        Task { [capture] in await capture.stop() }
        optIn.restore()
        core.stop()
        overlay.close()
        card?.close()
        closeToPhone()
    }

    /// Serves MCP on a socket at `path` from now on, for other apps' agents to control this Mac
    /// through the session (`McpSocket`); with nil, stops serving and ends every client's
    /// connection. Throws `ShellError` when the socket cannot be made; nothing is served then.
    public func serveMcp(at path: URL?) throws {
        mcp.replace(with: nil)
        guard let path, !stopped else { return }
        let core: Core = self.core
        mcp.replace(
            with: try McpSocket(
                path: path, onLine: { core.send(event: .mcpLine(connection: $0, line: $1), block: nil) },
                onClosed: { core.send(event: .mcpClosed(connection: $0), block: nil) }))
    }

    // MARK: Commands

    /// On the command queue. What touches the screen goes on to the main thread; what stops an
    /// action or lets go of keys does not wait for it.
    private nonisolated func carryOut(_ command: ShellCommand) {
        switch command {
        case .post, .judge, .typeMore, .press, .abort, .release, .allow: executor.carryOut(command)
        case .configure(let config): onMain { $0.configure(config) }
        case .showConfirm(let actionId, let confirm):
            executor.carryOut(command)
            onMain { $0.confirmations.show(actionId: actionId, confirm: confirm) }
        // Not told to the executor: a yes to it allows no action.
        case .showQuestion(let questionId, let confirm):
            onMain { $0.confirmations.show(actionId: questionId, confirm: confirm) }
        case .hideConfirm(let actionId): onMain { $0.confirmations.hide(actionId: actionId) }
        case .endConfirm(let actionId, let yes):
            if yes { executor.userSaidYes(actionId: actionId) }
            onMain { $0.confirmations.hide(actionId: actionId) }
        case .show(let show): onMain { $0.show(show) }
        case .ended(let error): onMain { $0.ended(error) }
        case .mcpReply(let connection, let line): mcp.socket?.send(connection: connection, line: line)
        case .driver(let name): onMain { $0.overlay.showDriver(name) }
        case .progress(let step):
            onMain { session in
                if session.card?.take(step) == true { session.phone?.take(step) }
            }
        case .standing(let standing): onMain { $0.stands(standing) }
        case .perceive(let perceive): onMain { $0.perceive(perceive) }
        // Looked up now: a frame held at the request's arrival is read, however long it waits.
        case .ocr(let request): textReader.read(request, in: sender.held(request.frameId))
        // Looked up now, as `ocr`'s frame is: the core names the newest frame it has.
        case .zoom(let request):
            let sent = sender.sent(request.frameId)
            onMain { $0.closeUp(request, of: sent) }
        // Looked up now, as `zoom`'s frame is.
        case .locate(let request):
            let sent = sender.sent(request.frameId)
            onMain { $0.locate(request, of: sent?.geometry) }
        case .liveState, .liveAudio, .liveDrop, .liveWords, .liveUsage, .liveAction:
            // What the core says about Live, in the order it came.
            if let live = LiveCommand(command) { onMain { $0.live.take(live) } }
        // An MCP client's `live`: what the menu's Live does.
        case .liveSwitch(let on, let microphone, let speaker, let byClient):
            onMain { $0.live.turn(on: on, microphone: microphone, speaker: speaker, byClient: byClient) }
        }
    }

    /// Runs `body` on the main thread, after the commands sent there before it; not at all once
    /// the session is stopped and the overlay closed.
    private nonisolated func onMain(_ body: @escaping @MainActor (ShellSession) -> Void) {
        DispatchQueue.main.async {
            MainActor.assumeIsolated {
                if !self.stopped { body(self) }
            }
        }
    }

    private func configure(_ config: CaptureConfig) {
        var settings: CaptureSettings
        do {
            settings = try CaptureSettings(config)
        } catch {
            return captureStopped(Wording(error))
        }
        settings.includesOwnWindows = options.includesOwnWindows
        settings.excludedApps += options.privacy.managers()
        settings.perceive(perceived?.mode ?? .normal, maxFps: config.maxFps)
        captureSettings = settings
        overlay.place(onDisplay: settings.displayID)
        card?.place(onDisplay: settings.displayID)
        jpegQuality = config.jpegQuality
        excludedApps = settings.excludedApps
        executor.mayLand(Landing(excluded: excludedApps, allowed: options.allowedApps))
        Task {
            await capture.apply(settings)
            // The session ended while the settings were applied: its stop is on its way to the
            // capture, or done, and a start after it would capture for a session that is gone.
            guard !captureEnded else { return }
            if case .failure(let failure) = await capture.start() { captureStopped(failure.why) }
        }
        if frames == nil { frames = Task.detached { [sender = sender!] in await sender.run() } }
    }

    /// A password manager that starts is left out of the picture as one that ran before.
    private func appLaunched() {
        let new = options.privacy.managers().filter { !excludedApps.contains($0) }
        guard !new.isEmpty, !captureEnded, var settings = captureSettings else { return }
        settings.excludedApps += new
        captureSettings = settings
        excludedApps = settings.excludedApps
        executor.mayLand(Landing(excluded: excludedApps, allowed: options.allowedApps))
        Task {
            if case .failure(let failure) = await capture.apply(settings) { captureStopped(failure.why) }
        }
    }

    /// The core's `zoom`: a part of a frame sent lately, taken anew at the display's own pixels,
    /// with the frame's password fields blacked out, as a JPEG of the frames' quality.
    private func closeUp(_ request: Zoom, of frame: (geometry: FrameGeometry, masks: [PixelRect])?) {
        let core: Core = self.core
        let quality = jpegQuality
        @Sendable func fail(_ reason: String) {
            core.send(event: .zoomFailed(ZoomFailed(requestId: request.requestId, reason: reason)), block: nil)
        }
        guard let frame else { return fail("frame \(request.frameId) is no longer known") }
        // Taken anew from the screen, which may show a password now.
        guard !sender.screenHidden else { return fail("the screen is hidden from the models while a password is typed") }
        let geometry = frame.geometry
        guard let display = capture.layout.displays.first(where: { $0.id == geometry.displayID }) else {
            return fail("display \(geometry.displayID) is not connected")
        }
        let rect = CGRect(x: request.rect.x, y: request.rect.y, width: request.rect.w, height: request.rect.h)
        let limit = Capture.PixelSize(width: Int(request.maxImage.width), height: Int(request.maxImage.height))
        guard
            let plan = CloseUp(
                rect: rect, of: geometry, masks: frame.masks,
                pixelsPerPoint: CGFloat(display.pixelSize.width) / display.frame.width, within: limit)
        else {
            return fail(
                "the rectangle has no pixels in the frame's \(geometry.imageSize.width) by "
                    + "\(geometry.imageSize.height) image")
        }
        Task {
            let taken = await capture.closeUp(
                of: plan.area, onDisplay: geometry.displayID, size: plan.size, layout: geometry.layout)
            Task.detached {
                switch taken {
                case .failure(let failure): fail(failure.reason)
                case .success(let pixels):
                    let shown = plan.masks.isEmpty ? pixels : pixels.blackedOut(plan.masks)
                    guard let jpeg = shown.jpeg(quality: quality) else { return fail("the close-up did not encode") }
                    let size = ShellProtocol.PixelSize(width: UInt32(pixels.width), height: UInt32(pixels.height))
                    core.send(event: .zoomResult(requestId: request.requestId, image: size), block: jpeg)
                }
            }
        }
    }

    /// The core's `locate`: the control at a point, or the controls of a window that bear a name,
    /// read now through the accessibility API, off the main thread, in the frame's image pixels.
    /// The apps left out of the picture are not read.
    private func locate(_ request: Locate, of geometry: FrameGeometry?) {
        let core: Core = self.core
        @Sendable func fail(_ reason: String) {
            core.send(event: .locateFailed(LocateFailed(requestId: request.requestId, reason: reason)), block: nil)
        }
        guard let reader = elementReader else { return fail("this session reads no controls") }
        guard let geometry else { return fail("frame \(request.frameId) is no longer known") }
        // A password manager's controls name the accounts it keeps.
        guard !sender.screenHidden else { return fail("the screen is hidden from the models while a password is typed") }
        let excluded = excludedApps
        Task.detached {
            switch await reader.locate(request.query, geometry: geometry, excludedApps: excluded) {
            case .failure(let skip): fail(skip.inWords)
            case .success(var located):
                located.requestId = request.requestId
                core.send(event: .located(located), block: nil)
            }
        }
    }

    /// The core's `perceive`: the frames' pace and the capture rate change at once, and how the
    /// controls are read from the next frame on. Before the first `configure` only the latter.
    private func perceive(_ perceive: Perceive) {
        // The first policy may read text soon, and the recognizer takes a while to load.
        if perceived == nil { textReader.warmUp() }
        perceived = perceive
        sender.perceive(perceive.mode, elements: perceive.elements)
        guard var settings = captureSettings else { return }
        settings.perceive(perceive.mode, maxFps: perceive.maxFps)
        captureSettings = settings
        Task {
            if case .failure(let failure) = await capture.apply(settings) { captureStopped(failure.why) }
        }
    }

    private func captureStopped(_ why: Wording) {
        core.send(event: .status(code: .captureStopped, detail: why), block: nil)
    }

    private func ended(_ error: String?) {
        if let error {
            put(Show(state: .stopped, text: ShowText(id: "ended", text: error, append: false)))
        }
        textReader.cancelAll(reason: "the session ended")
        frames?.cancel()
        captureEnded = true
        Task { await capture.stop() }
        onEnded(error)
    }

    // MARK: Events

    /// What a frame takes from the main thread (`FrameLook`).
    private func forFrame() -> FrameLook {
        // Of this app's windows only the overlay's panels are non-activating, and of those only
        // the input box takes the keyboard.
        let composerHasKeyboard = NSApp.keyWindow?.styleMask.contains(.nonactivatingPanel) == true
        let onScreen = Frontmost.onScreen()
        return FrameLook(
            quality: jpegQuality,
            frontmost: frontmost.report(
                system: Frontmost.current(among: onScreen), composerHasKeyboard: composerHasKeyboard),
            onScreen: onScreen, composing: composerHasKeyboard, excludedApps: excludedApps, manyDisplays: manyDisplays)
    }

    // MARK: Voice

    /// A press or a release of the talk hot key: what `TalkPresses` makes of it. While Live mode
    /// is on a press mutes Live's microphone, or unmutes it, and records nothing. When listening
    /// begins the microphone opens, her Talk bubble (or the pill, without her) says that it
    /// listens and how to send and to cancel, and the agent pauses (nothing new is posted), or
    /// the reply line says why not. While the engine has words before the end, they are shown and
    /// go to the core as the words heard so far. When it ends the microphone closes and the sign
    /// says the words are being written down; they go to the core as the user's words, which void
    /// what the agent had queued; when nothing was heard or the engine failed, the reply line
    /// says so, the core hears nothing and the agent goes on as it would have.
    public func talkKey(_ phase: KeyPhase) {
        overlayDid(.hotkey(Hotkey(key: .talk, phase: phase, atUs: clock.now())))
    }

    /// Whether it listens to the user or writes down what they said.
    public var isHearing: Bool { voice.isBusy }

    /// A press or a release of Talk: the hot key's, her Talk bubble's, or her body's held still.
    private func talkPress(_ source: TalkSource, _ phase: KeyPhase) {
        let atUs = clock.now()
        switch phase == .down
            ? presses.down(source, atUs: atUs, liveMuted: live.mark.isOn ? live.mark.muted : nil)
            : presses.up(source, atUs: atUs)
        {
        case .begin:
            // The agent pauses now, not once the microphone is open, which can take a while.
            if let report = utterances.pressed() { core.send(event: report, block: nil) }
            voice.start()
            if voice.isListening {
                // Once the press has become a hold, the sign says that letting go sends: looked at
                // a moment after it has, on the session's clock.
                DispatchQueue.main.asyncAfter(deadline: .now() + .microseconds(Int(TalkChange.holdUs) + 20_000)) { [weak self] in
                    self?.showTalk()
                }
            } else {
                // Refused: the reply line says why (the words before are still being written down,
                // the microphone or the engine cannot run).
                presses.ended()
            }
        case .end:
            if case .listening(let words)? = phone?.hearing { phone?.hears(.writing(words: words)) }
            voice.finish()
            // The microphone is closed and the engine is making the text.
            if voice.isBusy { overlay.show(Show(state: .thinking)) }
        case .mute: live.mute(true)
        case .unmute: live.mute(false)
        case nil: break
        }
        showTalk()
    }

    /// The talk key's sign as things stand: on her Talk bubble while she is on the screen, on the
    /// pill while she is not.
    private func showTalk() {
        let sign: TalkSign =
            voice.isListening
            ? .listening(held: presses.holding(atUs: clock.now())) : voice.isBusy ? .writing : .off
        watchPresses()
        card?.avatar?.talk(sign)
        overlay.showTalk(sign, onPill: card?.stands.card.showsTalk != false)
    }

    /// A press on her is no taking back of the machine while the talk key listens, nor while Live
    /// is on, whose microphone her Talk bubble mutes.
    private func watchPresses() {
        listeningNow.isSet = voice.isListening || live.mark.isOn
    }

    private func voiceDid(_ event: VoiceEvent) {
        func say(_ text: Wording) {
            put(Show(text: ShowText(id: "voice", text: text.shown, append: false)))
        }
        if let report = utterances.event(for: event, busy: voice.isBusy) { core.send(event: report, block: nil) }
        switch event {
        case .listening:
            overlay.show(Show(state: .listening))
            showTalk()
            watchEscape()
            return
        case .level(let level):
            // A few times a second: the bars need no more.
            let atUs = clock.now()
            if atUs - levelAtUs >= 120_000 {
                levelAtUs = atUs
                card?.avatar?.level(level)
            }
            return
        case .words(let words):
            switch phone?.hearing {
            // Said on the phone, its words go beside its button.
            case .listening: phone?.hears(.listening(words: words))
            case .writing: phone?.hears(.writing(words: words))
            case nil: break
            }
            return overlay.show(Show(text: ShowText(id: "voice", text: words, append: false)))
        case .devicesChanged(let words): return say(words)
        case .text(let text): say(Wording(text))
        case .nothingHeard: say(.words("voice.heard_nothing"))
        case .failed(let why): say(why)
        case .cancelled: break
        }
        // A press that was refused while the utterance before it is still on its way.
        if voice.isBusy { return }
        // For the records, so that a slow one or a lost one can be read from them: when the key
        // came up, when the engine was asked for the text and when it answered; and why there is
        // no text.
        var told: [String] = []
        if let times = voice.lastTimes, times != recordedTimes {
            recordedTimes = times
            told.append(times.words)
        }
        switch event {
        case .nothingHeard: told.append("no_text=nothing heard")
        case .failed(let why): told.append("no_text=\(why.english)")
        case .cancelled: told.append("no_text=cancelled")
        default: break
        }
        if !told.isEmpty { core.send(event: .status(code: .utteranceTimes, detail: Wording(told.joined(separator: " "))), block: nil) }
        // The utterance is over, or never began.
        if phone?.hearing != nil { phone?.hears(nil) }
        presses.ended()
        unwatchEscape()
        overlay.show(Show(state: coreState))
        showTalk()
    }

    /// Escape drops the utterance: what was recorded goes nowhere, nothing is written down, no
    /// task starts, and she says so. The key is the app's only while there is an utterance: it
    /// is taken as a hot key, so no other app gets that press. A session that registers no hot
    /// keys, or one the system does not give Escape (another app holds it), watches the key
    /// instead and reads only its code; an Escape the agent types itself does not count. A global
    /// monitor sees only the keys that go to other apps, so a second one watches those that go
    /// to ours (the Settings window, the input box); it hands each key on to where it was going.
    /// Either way the press is no input of the user's and no part of the two Escapes that stop
    /// the agent (`UserInputMonitor.escapeTaken`).
    private func watchEscape() {
        guard !escapeCancels else { return }
        escapeCancels = true
        monitor?.escapeTaken = true
        if options.registersHotkeys, overlay.takeEscape({ [weak self] in self?.cancelTalk() }) { return }
        let escape = { [weak self] (event: NSEvent) in
            guard event.keyCode == UInt16(kVK_Escape),
                !EventTag.isOn(event.cgEvent)
            else { return }
            self?.cancelTalk()
        }
        escapeWatches = [
            NSEvent.addGlobalMonitorForEvents(matching: .keyDown, handler: escape),
            NSEvent.addLocalMonitorForEvents(matching: .keyDown) { event in
                escape(event)
                return event
            },
        ].compactMap { $0 }
    }

    private func unwatchEscape() {
        guard escapeCancels else { return }
        escapeCancels = false
        overlay.giveEscapeBack()
        for watch in escapeWatches { NSEvent.removeMonitor(watch) }
        escapeWatches = []
        monitor?.escapeTaken = false
    }

    /// Begins `text` as a task, as if the user had typed it.
    public func run(_ text: String) { overlayDid(.textSubmitted(text)) }

    /// The Stop button on the card: the user's words that are being recorded go nowhere, and where they
    /// are all there is to stop, nothing else is stopped.
    private func stopOnCard() {
        let endsWork = card?.stands.stopEndsWork != false
        cancelTalk()
        if endsWork { core.send(event: .stopButton, block: nil) }
    }

    /// Escape while an utterance is under way: it is dropped, and she says so.
    public func cancelTalk() {
        guard voice.isBusy else { return }
        voice.cancel()
        say(.words("voice.cancelled"))
    }

    /// Her, when this session shows her. The self-test scripts her pointer and reads her page.
    public var avatar: Avatar? { card?.avatar }

    /// Puts the card, and her, on the display with this id, as the core's first `configure`
    /// does: for the self-test, whose core says nothing.
    public func place(onDisplay id: UInt32) {
        card?.place(onDisplay: id)
    }

    /// Whether Escape cancels now, and whether it is taken from the other apps for that. The
    /// self-test reads them.
    public var escapeState: (cancels: Bool, taken: Bool) { (escapeCancels, overlay.holdsEscape) }

    // MARK: How things stand, Persistent, and what a new session would end

    private func stands(_ standing: Standing) {
        self.standing = standing
        overlay.showStanding(standing)
        card?.stands(standing)
        phone?.tell()
    }

    /// A task the user picked elsewhere than in the task box, as if it had been typed there.
    public func begin(_ task: String) {
        core.send(event: .userText(text: task), block: nil)
    }

    /// Whether what is typed into a terminal counts as the user's own word, from now on: as the
    /// configuration says, which only the user changes, in Settings.
    public func letTerminalAnswer(_ on: Bool) {
        core.send(event: .terminalAnswers(on: on), block: nil)
    }

    /// Persistent on or off as asked: at once, with the session and Live going on. The core says
    /// what came of it (`standing`), and that is what is shown. What is written in the
    /// configuration is the caller's.
    public func turnPersistent(on: Bool) {
        guard on != persistent else { return }
        core.send(event: .persistent(on: on), block: nil)
    }

    /// What its bubble and its menu item do.
    private func togglePersistent() {
        let on = !persistent
        turnPersistent(on: on)
        options.onPersistent(on)
    }

    /// What the user must put right while the session runs, for the menu's first row.
    public func showRepair(_ words: Wording?) {
        overlay.showRepair(words)
    }

    /// The newer version there is, for the menu.
    public func showUpdate(_ version: String?) {
        overlay.showUpdate(version)
    }

    /// It works in the background or not from the next session on: for the menu.
    public func showBackground(_ on: Bool) {
        overlay.showBackground(on)
    }

    /// What a new session would end now: a task under way, as the core says, also one the user is
    /// saying or typing; or what is being said in Live. Nil when nothing.
    public var busy: SettingsChange.Busy? {
        if standing?.idle == false || voice.isBusy || overlay.inputIsOpen { return .task }
        return liveHoldsAChange ? .live : nil
    }

    /// A change of the settings waits for a pause in the talk: the session that starts with it opens
    /// Live anew, which takes a moment, and goes on with the talk there (`goOnLive`).
    private var liveHoldsAChange: Bool {
        guard live.mark.isOn else { return false }
        let quietS = ProcessInfo.processInfo.systemUptime - liveMovedS
        return live.mark.hearing || live.mark.state != .listening || quietS < ShellSession.pauseInLiveS
    }

    /// How long nobody has spoken and nothing was done in Live before it counts as a pause: longer
    /// than the model takes to answer.
    private static let pauseInLiveS: TimeInterval = 5

    // MARK: Live

    /// When something last happened in Live: somebody spoke, or it did something.
    private var liveMovedS: TimeInterval = 0

    /// Whether the avatar wears Live's mark and says its words: while she is always on the screen.
    /// Hidden, or there only with a task, the panel's line does, or the pill and the reply line
    /// under it without the panel.
    private var avatarShowsLive: Bool { card?.stands.card.showsLive == false }

    /// Hides the avatar, or brings her back, as the menus' Show Avatar and the
    /// small whale, or bolt, on the card do: hidden, the panel stays where it is, and what she showed of Live and
    /// of the talk key goes to the panel; the app keeps the choice.
    public func hideAvatar(_ hidden: Bool) {
        guard let card, card.avatar != nil, card.avatarHidden != hidden else { return }
        card.hideAvatar(hidden)
        overlay.showAvatar(!hidden)
        overlay.showAvatarHidden(hidden)
        showLive(live.mark)
        showTalk()
        options.onAvatarShown(card.stands.figure.shown)
    }

    /// Which parts of the column under the menu bar are on the screen now. The self-test reads it.
    public var columnOnScreen: ColumnParts { overlay.columnOnScreen }

    private func showLive(_ mark: LiveMark) {
        liveMovedS = ProcessInfo.processInfo.systemUptime
        watchPresses()
        card?.avatar?.live(mark)
        cursor?.live(mark.isOn)
        overlay.showLive(mark, onPill: !avatarShowsLive)
        // Her mark says why Live stopped; without her the reply line does.
        if mark.state == .error, let reason = mark.reason, !avatarShowsLive { say(reason) }
    }

    private func showLiveWords(who: LiveSpeaker, id: String, text: String) {
        card?.avatar?.liveWords(who: who, id: id, text: text)
        if !avatarShowsLive, who == .agent {
            put(Show(text: ShowText(id: "live-\(id)", text: text, append: true)))
        }
    }

    /// What Live did, or would not do: she moves with it, and the card has its steps. Without a card it is
    /// said on the reply line.
    private func showLiveAction(_ note: LiveActionNote) {
        if let card {
            card.avatar?.liveAction(note)
        } else {
            put(Show(text: ShowText(id: "live-action", text: note.words.shown, append: false)))
        }
    }

    /// Live mode on when it is off, off when it is on: what its bubble and its menu item do.
    public func toggleLive() {
        live.toggle()
    }

    /// Live mode on or off as asked, on as from its menu item; without `microphone` nothing it
    /// hears goes to the core, and without `speaker` its voice is not played
    /// (`LiveController.turn`).
    public func turnLive(on: Bool, microphone: Bool = true, speaker: Bool = true) {
        live.turn(on: on, microphone: microphone, speaker: speaker)
    }

    /// How Live is on, for the session after this one (`goOnLive`); nil while it is off.
    public var liveLeft: LiveController.Left? { live.left }

    /// Live on as it was in the session before this one, with the talk going on.
    public func goOnLive(_ left: LiveController.Left) {
        live.goOn(left)
    }

    /// What is shown of Live now.
    public var liveMark: LiveMark { live.mark }

    /// Words of the app's own, about Live or the talk key: on the panel's line, or on the reply
    /// line without the panel.
    private func say(_ text: Wording) {
        put(Show(text: ShowText(id: "live", text: text.shown, append: false)))
    }

    /// The core's `show`. While an utterance is under way the pill stays the talk key's.
    private func show(_ show: Show) {
        var show = show
        if let state = show.state {
            coreState = state
            if voice.isBusy { show.state = nil }
        }
        put(show)
    }

    /// Shows words, here and on the phone.
    private func put(_ show: Show) {
        overlay.show(show)
        if let text = show.text { phone?.take(text) }
    }

    // MARK: A phone

    /// From now on a paired phone may watch this session and work it, through what is given back:
    /// `onState` gets what it shows beside the picture each time that changes, `onFrame` the video.
    public func openToPhone(
        onState: @escaping (AgentState) -> Void, onFrame: @escaping (VideoFrame) -> Void
    ) -> PhoneSession {
        closeToPhone()
        let core: Core = self.core
        // Beside this Mac's own, and with the bar whether or not it is there: a phone has no other place for words.
        let line = OverlayState(appearance: [:], placeFile: options.avatarPlace, rules: options.overlayRules)
        let phone = PhoneSession(
            clock: clock,
            work: PhoneSession.Work(
                say: { [weak self] in self?.overlayDid(.textSubmitted($0)) }, stop: { [weak self] in self?.overlayDid(.stop) },
                talk: { [weak self] in self?.phoneTalk($0) }, sound: { [sound] in sound.heard($0) },
                question: { [weak self] in self?.overlay.openQuestion },
                answer: { [weak self] in self?.overlay.answer($0, yes: $1) },
                pause: { core.send(event: .pauseAnswered(pause: $0, answer: $1), block: nil) },
                persistent: { [weak self] in self?.persistent ?? false },
                captured: { [weak self] in self?.captureSettings }, line: { line.line($0) }),
            source: PhoneScreen.Source(
                look: { [weak self] in await self?.forFrame() }, passwordFields: { [sender = sender!] in sender.passwordFields(in: $0) },
                privacy: options.privacy),
            onState: onState, onFrame: onFrame)
        self.phone = phone
        phone.tell()
        return phone
    }

    /// No phone may, from now on.
    public func closeToPhone() {
        phone?.left()
        phone?.end()
        phone = nil
    }

    /// The phone's talk button: a press of Talk that is held, whose sound is the phone's.
    private func phoneTalk(_ press: TalkPress) {
        switch press {
        case .start:
            guard !voice.isBusy else { phone?.say(Wording.words("phone.still_at_it").shown); return }
            guard !live.mark.isOn else { phone?.say(Wording.words("phone.live_is_on").shown); return }
            // In the records as the talk key's presses are.
            core.send(event: .hotkey(key: .talk, phase: .down), block: nil)
            phone?.hears(.listening(words: ""))
            sound.isPhones = true
            talkPress(.phone, .down)
            sound.isPhones = false
        case .send:
            core.send(event: .hotkey(key: .talk, phase: .up), block: nil)
            talkPress(.phone, .up)
        case .cancel:
            if phone?.hearing != nil { cancelTalk() }
        }
    }

    /// The system's folder picker, for the work the open question is about. The question is off the screen
    /// for as long as the user looks, and comes again with the folder they chose, or with the one it had:
    /// choosing is no yes.
    private func chooseFolder() {
        // Only a question about work in a folder comes again.
        guard let now = overlay.folder, let question = confirmations.setAside() else { return }
        let panel = NSOpenPanel()
        panel.canChooseDirectories = true
        panel.canChooseFiles = false
        panel.canCreateDirectories = true
        panel.directoryURL = URL(fileURLWithPath: NSString(string: now).expandingTildeInPath)
        panel.prompt = Wording.words("choose.use").shown
        panel.message = Wording.words("choose.folder").shown
        let core: Core = self.core
        // The app has no window of its own in front that the picker would come up over.
        NSApp.activate(ignoringOtherApps: true)
        panel.begin { response in
            core.send(event: .questionFolder(questionId: question, folder: response == .OK ? panel.url?.path : nil), block: nil)
        }
    }

    private func overlayDid(_ event: OverlayEvent) {
        switch event {
        case .textSubmitted(let text): core.send(event: .userText(text: text), block: nil)
        case .stop: core.send(event: .stopButton, block: nil)
        case .hotkey(let hotkey):
            core.send(event: .hotkey(key: hotkey.key, phase: hotkey.phase), block: nil)
            if hotkey.key == .talk { talkPress(.key, hotkey.phase) }
            if hotkey.key == .card { card?.switchView() }
        // New Task… in the menu is the start key by another way: the overlay has opened the input box.
        case .menu(.start): core.send(event: .hotkey(key: .start, phase: .down), block: nil)
        case .menu(.live): live.toggle()
        case .menu(.persistent): togglePersistent()
        case .menu(.avatar): hideAvatar(card?.avatarHidden == false)
        case .menu(let choice): onMenu(choice)
        }
    }
}

/// A yes or a no that the main thread sets and the thread watching the user's input reads.
private final class Flag: @unchecked Sendable {
    private let lock = NSLock()
    private var value = false

    var isSet: Bool {
        get { lock.withLock { value } }
        set { lock.withLock { value = newValue } }
    }
}

/// A window of the card's while a press on it is the card's own: the main thread sets it, the thread watching
/// the user's input reads it.
private final class OwnWindow: @unchecked Sendable {
    private let lock = NSLock()
    private var number: CGWindowID?

    var window: CGWindowID? {
        get { lock.withLock { number } }
        set { lock.withLock { number = newValue } }
    }
}

/// The MCP socket, if any: the main thread opens and closes it, the command queue writes to it.
private final class McpHolder: @unchecked Sendable {
    private let lock = NSLock()
    private var current: McpSocket?

    var socket: McpSocket? { lock.withLock { current } }

    /// Closes the socket there is, if any, and keeps `socket` instead.
    func replace(with socket: McpSocket?) {
        let before = lock.withLock {
            defer { current = socket }
            return current
        }
        before?.close()
    }
}

/// `AnswerInput` with the real keyboard and pointer behind its questions. The prompt opens and
/// closes on the main thread; the input monitor asks on its own thread, for every input.
private final class AnswerWatch: @unchecked Sendable {
    private let lock = NSLock()
    private var input = AnswerInput()
    private var prompt: CGWindowID?
    private var takes: (@Sendable () -> Bool)?

    /// `takes`, for a prompt whose window is larger than what it shows: whether a press where the
    /// pointer is now lands on it. Nil: anywhere in the window.
    func promptOpened(keys: [HotkeyCombo], window: CGWindowID?, takes: (@Sendable () -> Bool)?) {
        lock.withLock {
            input.promptOpened(keys: keys)
            prompt = window
            self.takes = takes
        }
    }

    func promptClosed() {
        lock.withLock {
            input.promptClosed(held: AnswerWatch.held, isDown: AnswerWatch.isDown)
            prompt = nil
            takes = nil
        }
    }

    func isAnswer(_ kind: UserInput.Kind) -> Bool {
        lock.withLock {
            guard input.isWatching else { return false }
            return input.isAnswer(kind, held: AnswerWatch.held, isDown: AnswerWatch.isDown) { [prompt, takes] in
                if let takes { return takes() }
                return prompt.map(AnswerWatch.pointerIsOn) == true
            }
        }
    }

    /// Whether the pointer is on this window: the window server's own word on where it is now, as
    /// its panel moves when the parts above it come and go.
    static func pointerIsOn(_ window: CGWindowID) -> Bool {
        guard let pointer = CGEvent(source: nil)?.location,
            let listed = CGWindowListCopyWindowInfo([.optionIncludingWindow], window) as? [[CFString: Any]],
            let bounds = listed.first?[kCGWindowBounds] as? NSDictionary,
            let frame = CGRect(dictionaryRepresentation: bounds)
        else { return false }
        return frame.contains(pointer)
    }

    /// But for what an action of the app's own holds down.
    static var held: HotkeyCombo.Modifiers {
        let flags = CGEventSource.flagsState(.hidSystemState).subtracting(OwnModifiers.shared.held())
        let known: [(CGEventFlags, HotkeyCombo.Modifiers)] = [
            (.maskControl, .control), (.maskAlternate, .option), (.maskShift, .shift), (.maskCommand, .command),
        ]
        return known.reduce(into: []) { held, pair in
            if flags.contains(pair.0) { held.insert(pair.1) }
        }
    }

    static func isDown(_ keyCode: UInt32) -> Bool {
        CGEventSource.keyState(.hidSystemState, key: CGKeyCode(keyCode))
    }
}
