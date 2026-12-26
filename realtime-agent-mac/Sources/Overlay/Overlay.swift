import AppKit
import ShellProtocol

/// The overlay's settings: one about the pill, the rest about keys.
public struct OverlaySettings: Sendable {
    /// Keep the pill off the screen while the state is idle.
    public var hideWhenIdle: Bool
    /// The global hot keys; `HotkeyBinding.defaults` unless the user chose others.
    public var hotkeys: [HotkeyBinding]
    /// The key that says yes to a confirmation. It is a global hot key while one is open, since
    /// the prompt never has the keyboard.
    public var allowKey: HotkeyCombo
    /// The key that says no to a confirmation.
    public var denyKey: HotkeyCombo

    public init(hideWhenIdle: Bool, hotkeys: [HotkeyBinding], allowKey: HotkeyCombo, denyKey: HotkeyCombo) {
        self.hideWhenIdle = hideWhenIdle
        self.hotkeys = hotkeys
        self.allowKey = allowKey
        self.denyKey = denyKey
    }
}

/// Everything the user sees and presses: the status pill with its stop button, the reply under
/// it, the input box, the confirmation prompt, the global hot keys and the menu-bar item.
///
/// It is told what to show and reports what the user did; it decides nothing else. The parts sit
/// in one column under the top centre of the display the agent works on. Only the input box ever
/// has the keyboard, and showing a part never makes this app the active one.
///
/// With the panel under the avatar on (`panel`, the progress card), nothing of the column is on
/// the screen: the card shows the state, Stop, the app's and the core's own words, the question
/// with its Yes and No, the talk key's sign and Live's state, and the input box opens over its line.
@MainActor
public final class Overlay {
    private let settings: OverlaySettings
    private let state: OverlayState
    private let now: () -> Micros
    private let onEvent: (OverlayEvent) -> Void

    private var pill: PillModel
    private var reply = ReplyModel(lingerUs: 8_000_000, fadeUs: 1_000_000)
    private let confirmation: ConfirmationModel
    private let hotkeys = HotkeyCenter()
    private(set) var menuBar: MenuBar?
    let composer = Composer()

    private let dot = StateDot()
    let pillText = Overlay.label(.systemFont(ofSize: 13, weight: .medium), .labelColor, wrapsAt: nil)
    let pillCost = Overlay.label(.monospacedDigitSystemFont(ofSize: 12, weight: .regular), .secondaryLabelColor, wrapsAt: nil)
    let replyText = Overlay.label(.systemFont(ofSize: 13), .labelColor, wrapsAt: 400)
    let question = Overlay.label(.systemFont(ofSize: 13, weight: .medium), .labelColor, wrapsAt: 320)
    private let countdown = CountdownBar()
    let stopButton = ClickButton(title: Wording.words("menu.stop").shown, fill: NSColor.systemRed.withAlphaComponent(0.9))
    let allowButton: ClickButton
    let denyButton: ClickButton

    let pillPanel: OverlayPanel
    let stopPanel: OverlayPanel
    let replyPanel: OverlayPanel
    let confirmPanel: OverlayPanel

    /// What the system said about the settings' hot keys when they were asked for.
    private var boundKeys: [HotkeyRegistration] = []
    /// What the system said about the two confirmation keys of the open prompt; empty when none is open,
    /// and before it can be read.
    private(set) var confirmKeys: [HotkeyRegistration] = []
    /// Told each time a confirmation opens or ends: the open one, for what shows it elsewhere.
    public var onQuestion: (OpenQuestion?) -> Void = { _ in }
    /// Escape, while it is taken for the talk key (`takeEscape`).
    private var escapeKey: HotkeyRegistration?
    /// The request that was open when the mouse went down on Allow or Deny. The click answers
    /// that one: by the time the mouse comes up the prompt may show the next.
    private var pressedRequest: UInt64?
    /// Whether the mouse itself held its button down on that press.
    private var pressedByHand = false
    /// What the menus go by: the one of the menu-bar item, and the one at the pointer.
    private var menuShows = MenuBar.Shows(session: true) {
        didSet { menuBar?.shows = menuShows }
    }
    private var composerOpen = false
    /// Where the open input box goes instead of the column: over the panel's line, as large as the line, which
    /// becomes the input; or beside the avatar, who opened it.
    private var composerPlace: CGRect? { state.stands.field.map { state.frame($0.at) } }
    /// The open question is on the panel, not on the prompt.
    private var askedOnPanel = false
    private var timer: Timer?

    /// The panel under the avatar, the progress card, while it is the one place: it shows what
    /// the column under the menu bar would, and the column stays off the screen. Its question
    /// answers as the prompt does. Nil: the column shows it all.
    public weak var panel: Card? {
        didSet {
            panel?.onPress = { [weak self] byHand in
                self?.pressedRequest = self?.confirmation.requestNumber
                self?.pressedByHand = byHand
            }
            panel?.onAnswer = { [weak self] yes, forTask in
                guard let self, let request = pressedRequest else { return }
                if yes {
                    confirmation.allow(request, byHand: pressedByHand, forTask: forTask)
                } else {
                    confirmation.deny(request)
                }
            }
            panel?.onDrawn = { [weak self] in self?.takeConfirmKeys() }
            refresh()
        }
    }
    private var screenObserver: NSObjectProtocol?
    private var languageObserver: NSObjectProtocol?
    /// The display the agent works on; nil until it is known, and then the one with the menu bar.
    private var display: UInt32?

    /// `state` is that of the session's card. `now` is the session's clock in microseconds. `onEvent` gets what the user does, on the
    /// main thread. The pill is on screen from here on, unless the settings hide it while idle;
    /// no hot key is registered yet.
    public init(
        settings: OverlaySettings, state: OverlayState, now: @escaping () -> Micros, onEvent: @escaping (OverlayEvent) -> Void
    ) {
        self.settings = settings
        self.state = state
        self.now = now
        self.onEvent = onEvent
        pill = PillModel(hideWhenIdle: settings.hideWhenIdle)
        confirmation = ConfirmationModel(now: now)

        let pillRow = NSStackView(views: [dot, pillText, pillCost])
        pillRow.spacing = 7
        pillPanel = OverlayPanel(
            content: Surface(pillRow, radius: 13, padding: NSSize(width: 12, height: 5)), clickThrough: true,
            takesKeyboard: false)
        // The stop button has a panel of its own beside the pill: a window either takes clicks
        // or lets them through, as a whole.
        stopPanel = OverlayPanel(content: stopButton, clickThrough: false, takesKeyboard: false)
        stopPanel.fit()
        replyPanel = OverlayPanel(
            content: Surface(replyText, radius: 12, padding: NSSize(width: 12, height: 8)), clickThrough: true,
            takesKeyboard: false)

        allowButton = ClickButton(title: Overlay.title("prompt.allow", settings.allowKey), fill: .systemBlue)
        denyButton = ClickButton(title: Overlay.title("prompt.deny", settings.denyKey), fill: NSColor(white: 1, alpha: 0.18))
        let buttons = NSStackView(views: [denyButton, allowButton])
        buttons.spacing = 8
        let prompt = NSStackView(views: [question, countdown, buttons])
        prompt.orientation = .vertical
        prompt.alignment = .leading
        prompt.spacing = 9
        NSLayoutConstraint.activate([
            countdown.widthAnchor.constraint(equalTo: prompt.widthAnchor),
            prompt.widthAnchor.constraint(greaterThanOrEqualToConstant: 240),
        ])
        confirmPanel = OverlayPanel(
            content: Surface(prompt, radius: 12, padding: NSSize(width: 12, height: 10)), clickThrough: false,
            takesKeyboard: false)

        stopButton.onClick = { [weak self] in self?.onEvent(.stop) }
        for button in [allowButton, denyButton] {
            button.onPress = { [weak self] byHand in
                self?.pressedRequest = self?.confirmation.requestNumber
                self?.pressedByHand = byHand
            }
        }
        allowButton.onClick = { [weak self] in
            if let self, let request = pressedRequest { confirmation.allow(request, byHand: pressedByHand) }
        }
        denyButton.onClick = { [weak self] in
            if let self, let request = pressedRequest { confirmation.deny(request) }
        }
        composer.onSubmit = { [weak self] text in
            self?.closeComposer()
            if !text.isEmpty { self?.onEvent(.textSubmitted(text)) }
        }
        composer.onCancel = { [weak self] in self?.closeComposer() }
        screenObserver = NotificationCenter.default.addObserver(
            forName: NSApplication.didChangeScreenParametersNotification, object: nil, queue: .main
        ) { [weak self] _ in
            MainActor.assumeIsolated { self?.layout() }
        }
        languageObserver = Words.onChange { [weak self] in self?.speaks() }
        refresh()
    }

    /// A button's words with the key that does the same.
    private static func title(_ key: String, _ combo: HotkeyCombo) -> String {
        Wording.words(key, ["key": combo.display]).shown
    }

    /// The user reads another language from now on: what is on the screen says it anew.
    private func speaks() {
        stopButton.title = Wording.words("menu.stop").shown
        stopPanel.fit()
        allowButton.title = Overlay.title("prompt.allow", settings.allowKey)
        denyButton.title = Overlay.title("prompt.deny", settings.denyKey)
        menuBar?.speaks()
        composer.speaks()
        panel?.live(liveWords)
        askOnPanel()
        refresh()
        onQuestion(openQuestion)
    }

    /// The display the agent works on, by its number.
    public func place(onDisplay id: UInt32) {
        display = id
        layout()
    }

    // MARK: What to show

    /// Takes what a `show` message carries: a new state, a piece of a reply, a new cost. What is
    /// absent stays as it was.
    public func show(_ show: Show) {
        if let state = show.state { pill.state = state }
        if let cost = show.costUsd { pill.costUsd = cost }
        if let line = show.text.flatMap(state.line) {
            if let panel { panel.notice(line) } else { reply.show(line, atUs: now()) }
        }
        refresh()
    }

    /// The avatar is on the screen, or not: while she is, the pill stays away (`PillModel.avatar`).
    public func showAvatar(_ on: Bool) {
        pill.avatar = on
        refresh()
    }

    /// Live's state: in the menus' Live item, and on the pill when `onPill`, which is when the
    /// avatar, who wears Live's mark, is not always on the screen.
    public func showLive(_ mark: LiveMark, onPill: Bool) {
        pill.live = onPill ? mark : nil
        menuShows.live.on = mark.isOn
        // The panel's idle line, in the pill's place.
        panel?.live(liveWords)
        refresh()
    }

    /// Live's state for the panel's idle line, where she is not there to wear its mark.
    private var liveWords: String? {
        guard let mark = pill.live, mark.state != .off else { return nil }
        return mark.words.shown
    }

    /// Whether the avatar is hidden, for the menus' item that shows her; nil in a session without her,
    /// whose menus have no such item.
    public func showAvatarHidden(_ hidden: Bool?) {
        menuShows.avatar = hidden.map { !$0 }
    }

    /// How things stand as the core says, for the menus: whether a task is under way, and the two
    /// switches, Persistent on or off, and why it or Live cannot be turned on.
    public func showStanding(_ standing: Standing) {
        menuShows.atWork = !standing.idle
        menuShows.live.whyNot = standing.live.whyNot
        menuShows.persistent = MenuSwitch(on: standing.persistent.on, whyNot: standing.persistent.whyNot)
    }

    /// It works in the background or not, for the menus' item.
    public func showBackground(_ on: Bool) {
        menuShows.background.on = on
    }

    /// The hot keys that do what a row of the menus does, for the rows.
    public func showKeys(_ keys: [HotkeyName: MenuKey]) {
        menuShows.keys = keys
    }

    /// What the user must put right while the session runs, for the menus' first row.
    public func showRepair(_ words: Wording?) {
        menuShows.repair = words
    }

    /// The newer version there is, for the menus.
    public func showUpdate(_ version: String?) {
        menuShows.update = version
    }

    /// The talk key's sign: on the pill when `onPill`, which is when she is not on the screen to
    /// show it.
    public func showTalk(_ sign: TalkSign, onPill: Bool) {
        pill.talk = onPill ? sign : .off
        panel?.talk(pill.talk)
        refresh()
    }

    /// Takes Escape as a hot key of the app's, for cancelling the talk key's listening: from here
    /// to `giveEscapeBack` no other app gets the key. False, with nothing taken, when the system
    /// does not give it (another app holds it).
    public func takeEscape(_ onPress: @escaping () -> Void) -> Bool {
        guard escapeKey == nil else { return true }
        let taken = hotkeys.register(.escape) { phase in
            if phase == .down { onPress() }
        }
        if taken.registered { escapeKey = taken }
        return taken.registered
    }

    /// Escape is the other apps' again.
    public func giveEscapeBack() {
        if let escapeKey { _ = hotkeys.unregister([escapeKey]) }
        escapeKey = nil
    }

    /// Whether Escape is the app's hot key now. The self-test reads it.
    public var holdsEscape: Bool { escapeKey != nil }

    /// Names the MCP client that holds the right to act in the pill, or nobody with nil.
    public func showDriver(_ name: String?) {
        pill.driver = name
        panel?.driver(name)
        refresh()
    }

    /// Asks the user to allow something, with the buttons and with the two confirmation keys, once it can
    /// be read.
    /// `answer` is called once, when the user answers or the time is up; then the prompt hides.
    /// False when a prompt is open already: the new one is refused, its `answer` is never
    /// called, and the open one stays.
    public func confirm(_ confirm: Confirm, answer: @escaping (ConfirmAnswer) -> Void) -> Bool {
        let opened = confirmation.open(confirm) { [weak self] result in
            self?.confirmationEnded()
            answer(result)
        }
        guard opened else { return false }
        if panel != nil {
            askedOnPanel = true
            askOnPanel()
        }
        takeConfirmKeys()
        refresh()
        onQuestion(openQuestion)
        return true
    }

    /// Takes the two confirmation keys for the open question, from when it can be read: nobody can answer
    /// what is not on the screen. On the panel that is once its page has drawn it.
    private func takeConfirmKeys() {
        guard confirmation.question != nil, confirmKeys.isEmpty, !askedOnPanel || state.stands.card.questionIsSeen else { return }
        confirmKeys = [
            hotkeys.register(settings.allowKey) { [weak self, allowKey = settings.allowKey] phase in
                // The system gives the key to this app whoever pressed it, and modifiers that an action of the
                // agent's holds down would make the combination out of a plain Return.
                if phase == .down { self?.confirmation.allow(byHand: Overlay.keyboardHolds(allowKey.modifiers)) }
            },
            hotkeys.register(settings.denyKey) { [weak self] phase in
                if phase == .down { self?.confirmation.deny() }
            },
        ]
    }

    /// The open question on the panel, when it is asked there, with the time it still has.
    private func askOnPanel() {
        guard askedOnPanel, let text = confirmation.question, let left = confirmation.secondsLeft else { return }
        panel?.ask(
            text.shown, about: confirmation.about, folder: confirmation.folder,
            timeoutMs: UInt32((left * 1000).rounded()), allowKey: settings.allowKey.display,
            denyKey: settings.denyKey.display)
    }

    /// The confirmation that is open, with the words it shows; nil while none is.
    public var openQuestion: OpenQuestion? {
        guard let number = confirmation.requestNumber, let text = confirmation.question,
            let secondsLeft = confirmation.secondsLeft
        else { return nil }
        return OpenQuestion(number: number, text: OpenQuestion.words(text.shown, confirmation.about), secondsLeft: secondsLeft)
    }

    /// Where the work the open question is about would be done.
    public var folder: String? { confirmation.folder }

    /// The user answered the confirmation with this number away from this Mac, on a phone that was
    /// paired with it: as a click on its buttons, which counts for that one only, and a yes not in
    /// its first half second.
    public func answer(_ number: UInt64, yes: Bool) {
        if yes { confirmation.allow(number, byHand: true) } else { confirmation.deny(number) }
    }

    /// Takes the open question off the screen, as a no: what it asks about will not happen, or the
    /// user has answered it somewhere else, and nobody waits for this answer.
    public func endConfirm() { confirmation.deny() }

    /// Whether these modifiers are down, and not one of them by an event of this app's own.
    private static func keyboardHolds(_ modifiers: HotkeyCombo.Modifiers) -> Bool {
        let flags = CGEventSource.flagsState(.hidSystemState).subtracting(OwnModifiers.shared.held())
        let known: [(CGEventFlags, HotkeyCombo.Modifiers)] = [
            (.maskControl, .control), (.maskAlternate, .option), (.maskShift, .shift), (.maskCommand, .command),
        ]
        return known.allSatisfy { flag, modifier in !modifiers.contains(modifier) || flags.contains(flag) }
    }

    /// The window number of where the open question is, the prompt's panel or the card's; nil
    /// while none is open.
    public var promptWindowNumber: Int? {
        guard confirmation.question != nil else { return nil }
        return askedOnPanel ? panel?.windowNumber : confirmPanel.windowNumber
    }

    /// Which parts of the column under the menu bar are on the screen now. The self-test reads it.
    public var columnOnScreen: ColumnParts {
        ColumnParts(
            pill: pillPanel.isVisible, stop: stopPanel.isVisible, input: composer.panel.isVisible && composerPlace == nil,
            confirmation: confirmPanel.isVisible, reply: replyPanel.isVisible)
    }

    /// Whether the user is writing in the input box.
    public var inputIsOpen: Bool { composerOpen }
    /// The input box opened, or closed.
    public var onInput: (Bool) -> Void = { _ in }

    /// Opens the input box and gives it the keyboard: over the panel's line while the panel is
    /// on; otherwise in the column, or beside the avatar when
    /// she opens it (`byHer`). The app that was frontmost stays frontmost; it gets the keyboard back when the
    /// box closes: on Return, which reports the text, on Escape, or when the user clicks elsewhere.
    public func openComposer(byHer: Bool = false) {
        guard !composerOpen else { return }
        composerOpen = true
        onInput(true)
        if panel != nil || byHer { state.tell(.field(true)) }
        composer.answers = state.stands.field?.answers == true
        composer.fit(over: panel == nil ? nil : composerPlace)
        layout()
        composer.focus()
    }

    /// The panel may have moved: the input box that is open over its line goes with it.
    public func placeInput() {
        if composerOpen, composerPlace != nil { layout() }
    }

    /// The menu-bar item's menu, at the pointer: the avatar's right click.
    public func popUpMenu() {
        let menu = MenuBar { [weak self] in self?.chose($0) }
        menu.shows = menuShows
        menu.menu.popUp(positioning: nil, at: NSEvent.mouseLocation, in: nil)
    }

    /// Closes the input box without sending anything.
    public func closeComposer() {
        // Closing takes the keyboard from the box, which asks for it to be closed again.
        guard composerOpen else { return }
        composerOpen = false
        onInput(false)
        state.tell(.field(false))
        layout()
    }

    // MARK: Keys and the menu

    /// Asks the system for the settings' hot keys and returns what it said for each, in their
    /// order. One that is not registered stays dead until the app starts again with another key.
    public func registerHotkeys() -> [HotkeyRegistration] {
        boundKeys = settings.hotkeys.map { binding in
            hotkeys.register(binding.combo) { [weak self] phase in self?.pressed(binding.name, phase) }
        }
        return boundKeys
    }

    /// Puts the item with the menu in the menu bar.
    public func installMenuBarItem() {
        let bar = MenuBar { [weak self] in self?.chose($0) }
        bar.shows = menuShows
        bar.install()
        menuBar = bar
    }

    /// Takes everything off the screen and gives the hot keys back. Call nothing after it.
    public func close() {
        timer?.invalidate()
        timer = nil
        _ = unregisterHotkeys()
        _ = hotkeys.unregister(confirmKeys)
        giveEscapeBack()
        menuBar?.remove()
        for panel in [pillPanel, stopPanel, replyPanel, confirmPanel, composer.panel] { panel.orderOut(nil) }
        for observer in [screenObserver, languageObserver].compactMap({ $0 }) {
            NotificationCenter.default.removeObserver(observer)
        }
    }

    /// Gives back the settings' hot keys; the system's status for each that was registered.
    func unregisterHotkeys() -> [Int32] {
        hotkeys.unregister(boundKeys)
    }

    private func pressed(_ name: HotkeyName, _ phase: KeyPhase) {
        let atUs = now()
        // Only talk is held: for the others the release says nothing.
        guard phase == .down || name == .talk else { return }
        if name == .start { openComposer() }
        onEvent(.hotkey(Hotkey(key: name, phase: phase, atUs: atUs)))
    }

    private func chose(_ event: OverlayEvent) {
        if event == .menu(.start) { openComposer() }
        onEvent(event)
    }

    private func confirmationEnded() {
        // Only what this prompt registered: a combination the system refused it, because another
        // of the app's keys has it, stays with that key.
        _ = hotkeys.unregister(confirmKeys)
        confirmKeys = []
        if askedOnPanel {
            askedOnPanel = false
            panel?.endQuestion()
        }
        refresh()
        onQuestion(nil)
    }

    // MARK: Drawing

    private static func label(_ font: NSFont, _ color: NSColor, wrapsAt width: CGFloat?) -> NSTextField {
        guard let width else {
            let label = NSTextField(labelWithString: "")
            label.font = font
            label.textColor = color
            return label
        }
        let label = NSTextField(wrappingLabelWithString: "")
        label.font = font
        label.textColor = color
        // A wrapping label is selectable as made; these panels take no keyboard to copy with.
        label.isSelectable = false
        label.preferredMaxLayoutWidth = width
        return label
    }

    /// Puts the models' values into the views, then the panels where they belong.
    private func refresh() {
        let content = pill.content
        switch pill.state {
        case _ where pill.driver != nil: dot.color = .systemPurple
        case .idle where pill.live?.state == .error: dot.color = .systemRed
        case .idle where pill.live?.state == .connecting: dot.color = .systemYellow
        case .idle where pill.live?.state == .speaking || pill.live?.state == .acting: dot.color = .systemBlue
        case .idle where pill.live?.state == .listening: dot.color = .systemGreen
        case .idle: dot.color = .systemGray
        case .listening: dot.color = .systemGreen
        case .thinking: dot.color = .systemYellow
        case .acting: dot.color = .systemBlue
        case .waitingUser: dot.color = .systemOrange
        case .stopped: dot.color = .systemRed
        }
        pillText.stringValue = content.text
        pillCost.stringValue = content.cost ?? ""
        pillCost.isHidden = content.cost == nil
        replyText.stringValue = reply.shown ?? ""
        if let text = confirmation.question { question.stringValue = VisibleText.question(text.shown) }
        for panel in [pillPanel, replyPanel, confirmPanel] { panel.fit() }
        layout()
        animate()
    }

    /// Orders in the parts that have something to show, in one column, and the others out.
    private func layout() {
        guard let screen = NSScreen.of(display) else { return }
        let content = pill.content
        let column = OverlayLayout.column(
            panel: panel != nil, pill: content, input: composerOpen && composerPlace == nil,
            question: confirmation.question != nil && !askedOnPanel, reply: reply.opacity(atUs: now()) > 0)
        let parts: [(panel: OverlayPanel, shown: Bool)] = [
            (pillPanel, column.pill), (composer.panel, column.input), (confirmPanel, column.confirmation),
            (replyPanel, column.reply),
        ]
        let shown = parts.filter(\.shown).map(\.panel)
        for (panel, frame) in zip(shown, OverlayLayout.column(shown.map(\.frame.size), in: screen.visibleFrame)) {
            panel.setFrame(frame, display: true)
            panel.orderFrontRegardless()
        }
        // The input box that is open elsewhere stays: off the screen for a moment only, it would lose the
        // keyboard, which closes it.
        for part in parts where !part.shown && !(composerOpen && part.panel === composer.panel) { part.panel.orderOut(nil) }
        if composerOpen, let place = composerPlace {
            composer.panel.setFrame(place, display: true)
            composer.panel.orderFrontRegardless()
        }
        if column.stop {
            let beside = pillPanel.frame
            stopPanel.setFrameOrigin(
                NSPoint(x: beside.maxX + 6, y: (beside.midY - stopPanel.frame.height / 2).rounded()))
            stopPanel.orderFrontRegardless()
        } else {
            stopPanel.orderOut(nil)
        }
    }

    /// What changes with time alone: the reply's fading and the countdown.
    private func animate() {
        let opacity = reply.opacity(atUs: now())
        replyPanel.alphaValue = opacity
        if opacity == 0, replyPanel.isVisible { layout() }
        if let remaining = confirmation.remaining { countdown.remaining = remaining }
        if opacity == 0, confirmation.question == nil {
            timer?.invalidate()
            timer = nil
        } else if timer == nil {
            let timer = Timer(timeInterval: 1.0 / 30, repeats: true) { [weak self] _ in
                MainActor.assumeIsolated {
                    self?.confirmation.tick()
                    self?.animate()
                }
            }
            // Common modes: a countdown must not stand still while a menu is open.
            RunLoop.main.add(timer, forMode: .common)
            self.timer = timer
        }
    }
}

/// The input box: one line that has the keyboard while it is open.
@MainActor
final class Composer: NSObject, NSTextFieldDelegate, NSWindowDelegate {
    let panel: OverlayPanel
    private let field: NSTextField
    private let width: NSLayoutConstraint
    /// It is over the progress card's idle line, whose words it has.
    private var overBar = false
    /// What is typed is an answer to a question that is on the card.
    var answers = false
    /// Left and right of the field, top and bottom.
    private static let padding = NSSize(width: 14, height: 10)
    /// Return was pressed; the field's text.
    var onSubmit: (String) -> Void = { _ in }
    /// Escape was pressed, or the keyboard went to another window.
    var onCancel: () -> Void = {}

    override init() {
        let field = NSTextField()
        field.font = .systemFont(ofSize: 15)
        field.isBezeled = false
        field.drawsBackground = false
        field.focusRingType = .none
        width = field.widthAnchor.constraint(equalToConstant: 0)
        width.isActive = true
        panel = OverlayPanel(
            content: Surface(field, radius: 12, padding: Composer.padding, clear: false), clickThrough: false, takesKeyboard: true)
        // Above the overlay's other panels: over the card's idle line it stays in front when the
        // card is ordered in again, as it is each time the avatar's panel changes.
        panel.level = NSWindow.Level(rawValue: NSWindow.Level.statusBar.rawValue + 1)
        self.field = field
        super.init()
        fit(over: nil)
        field.delegate = self
        panel.delegate = self
    }

    var text: String { field.stringValue }

    /// Makes the box as wide as `bar`, the progress card's idle line it opens over, with the
    /// line's own words; or, without one, its own width and words, for the column and beside her.
    func fit(over bar: CGRect?) {
        overBar = bar != nil
        speaks()
        width.constant = (bar?.width ?? 408) - 2 * Composer.padding.width
        panel.fit()
    }

    /// The words the empty field has, in the language the user reads now.
    func speaks() {
        let words = Wording.words(answers ? "field.answer" : overBar ? "field.empty" : "field.empty_alone").shown
        field.placeholderString = words
        // What stands in it while it is empty is gone with the first letter.
        field.setAccessibilityLabel(words)
    }

    /// Empties the field and gives it the keyboard. The panel is on screen already.
    func focus() {
        field.stringValue = ""
        panel.makeKey()
        panel.makeFirstResponder(field)
    }

    func control(_ control: NSControl, textView: NSTextView, doCommandBy selector: Selector) -> Bool {
        switch selector {
        case #selector(NSResponder.insertNewline(_:)): onSubmit(field.stringValue)
        case #selector(NSResponder.cancelOperation(_:)): onCancel()
        default: return false
        }
        return true
    }

    func windowDidResignKey(_ notification: Notification) {
        onCancel()
    }
}
