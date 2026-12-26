import AppKit
import Input
import Overlay
import RustParts
import Shell
import ShellProtocol
import Voice

/// The app: a session once the permissions it needs are granted and the setup is done, and two
/// windows. The first-run setup (`SetupWindow`) opens by itself on the first launch, and from
/// Settings; while it is open no session runs. Settings (`SettingsPage`) shows the
/// permissions and how the session is doing on its General page, which opens by itself when
/// something needs the user and from the menu's Settings…; it opens on Models when a model has no key.
/// What needs the user is the menu's first row too (`Repair`).
@MainActor
final class AppDelegate: NSObject, NSApplicationDelegate, NSWindowDelegate {
    private var settings: SettingsPage?
    private var setup: SetupWindow?
    private var timer: Timer?
    private var session: ShellSession?
    /// Why no session is running, once starting one was tried or one ended by itself.
    private var problem: Wording? {
        didSet { if problem == nil { repair = nil } }
    }
    /// What the user can do about `problem`.
    private var repair: Repair?
    /// The menu while no session runs, which has one of its own.
    private var bar: MenuBar?
    /// Why MCP is not served though the configuration turns it on.
    private var mcpProblem: Wording?
    /// The session that starts next turns Live on: the one before could not, its configuration
    /// had no Live agent yet.
    private var liveAtStart = false
    /// The session that starts next goes on with Live, which was on in the one before it.
    private var liveLeft: LiveController.Left?
    /// What was changed in the settings since the session started, and waits for its next start.
    private var change = SettingsChange()
    /// What the configuration has that nothing reads, as the session that runs started with it.
    private var unread: Wording?
    /// How the models work together in the session that started last (`Pages.Start.inUse`).
    private var inUse: [String: Any]?
    /// The session starts again by itself, for such a change: Settings, if it is open, stays on
    /// the page the user is on, whose footer says why a session does not start.
    private var startsByItself = false
    /// Who comes in beside the setup's window once that is done.
    private var greeter: Greeter?
    /// Where the user put the avatar.
    private let avatarPlace = AppFile.avatarPlace.within(AppFile.home)
    /// The configuration, whose settings the switches in the menu, on the avatar and on the card change
    /// as Settings does.
    private let pages = Configuration.standard.pages
    /// A newer version of the app, where there is one.
    private let updater = Configuration.standard.updater()
    /// Another copy of the app opens and this one is about to end: nothing starts in it any more.
    private var isLeaving = false
    /// The user's iPhones, which may come while no session runs too.
    private let phones = PhoneHost { try Configuration.standard.secrets() }
    /// The sign that one is connected.
    private lazy var phoneSign = PhoneSign { [weak self] in self?.phones.disconnect() }
    /// Live turned on at a session's start has the microphone out, for this launch
    /// (`--live-text-only`).
    private var liveTextOnly = false
    /// What the talk key hears instead of the microphone, for this launch (`--microphone-from`).
    private var spoken: SpokenFiles?

    func applicationDidFinishLaunching(_ notification: Notification) {
        // Before the first word is on the screen.
        Language.follow(.standard)
        installMainMenu()
        // For as long as the app runs.
        _ = Words.onChange { [weak self] in
            self?.installMainMenu()
            self?.bar?.speaks()
            // Afterwards: it may be a session's start that read of the change.
            DispatchQueue.main.async { MainActor.assumeIsolated { self?.refresh() } }
        }
        // Read before anything writes the default configuration: no file yet is a first launch.
        let isNew = opensSetup
        if isNew { showSetup() }
        // The speech model loads in the background from now, so the talk key is ready when it is
        // first held; a file that does not read is the session's to say.
        if let now = try? pages.config() { LocalSpeech.standard.prepare(config: now.data, onlyChosen: isNew) }
        updater.onInstalled = { [weak self] failed in
            self?.relaunch { [weak self] error in
                failed(error)
                self?.refresh()
            }
        }
        phones.onSign = { [weak self] in self?.phoneSign.show($0) }
        phones.onChange = { [weak self] in self?.settings?.phonesChanged() }
        letPhonesIn()
        // `open -a "Lighten" --args --live`: Live turns on as the session starts, as from its
        // menu item, for scripted tests on the machine. Its consent is still the user's.
        if CommandLine.arguments.contains("--live") { liveAtStart = true }
        // `--live-text-only`: the same with the microphone out, for tests driven by the MCP tool
        // `live_say`: nothing heard in the room reaches Live.
        if CommandLine.arguments.contains("--live-text-only") {
            liveAtStart = true
            liveTextOnly = true
        }
        // `--microphone-from FOLDER`: speech from sound files, for scripted tests of the talk key's
        // whole way. Files wait while there is no session.
        if let flag = CommandLine.arguments.firstIndex(of: "--microphone-from"), CommandLine.arguments.count > flag + 1 {
            let spoken = SpokenFiles(folder: URL(fileURLWithPath: CommandLine.arguments[flag + 1]))
            spoken.press = { [weak self] down in self?.session?.talkKey(down ? .down : .up) }
            spoken.busy = { [weak self] in self?.session?.isHearing ?? true }
            spoken.watch()
            self.spoken = spoken
        }
        refresh()
        timer = Timer.scheduledTimer(withTimeInterval: 1, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated { self?.refresh() }
        }
        if setup == nil, session == nil, problem == nil { showSettings(page: "general") }
    }

    /// The app lives in the menu bar; before its setup was done the setup's window is all there is.
    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool {
        session == nil && opensSetup
    }

    /// The setup opens by itself: it was begun and never done, or nothing is there yet.
    private var opensSetup: Bool { (try? pages.state())?.opensSetup == true }

    func applicationWillTerminate(_ notification: Notification) {
        phones.stop()
        session?.stop()
        // A new version that waited for the task goes in now, and opens the next time; not when the app has
        // just opened once more, out of the files that are there.
        if !isLeaving {
            updater.onInstalled = { _ in }
            updater.tick(busy: false)
        }
        // The records are written and nothing is held any more. What still runs is work nobody waits
        // for, such as a speech model being loaded; exit() would free what it works with, and the
        // system would report a crash of an app that was only quit.
        _exit(0)
    }

    func windowWillClose(_ notification: Notification) {
        let closing = notification.object as? NSWindow
        if let setup, closing === setup.window {
            setup.closed()
            self.setup = nil
            greeter?.close()
            greeter = nil
            // Before the window is gone: with a session the app stays when no window is left.
            problem = nil
            refresh()
            // Done before, and no session: Settings says why, on the page of what is missing where the
            // start has said it (`sayProblem`). Never done: the app quits, and the setup opens again
            // where it was left at the next launch.
            if session == nil, problem == nil, !opensSetup { showSettings(page: "general") }
        }
        if let settings, closing === settings.window {
            settings.closed()
            self.settings = nil
        }
        // The Dock icon stays while another window is open.
        let others = [settings?.window, setup?.window].compactMap { $0 }
            .filter { $0 !== closing && $0.isVisible }
        if others.isEmpty { NSApp.setActivationPolicy(.accessory) }
    }

    /// Without a main menu that has them, Command-V and the other editing keys do nothing in a
    /// text field, and a key is pasted into Settings; nor does Command-W close a window. Hide is left
    /// out: it would take the panel away too, with a question on it.
    private func installMainMenu() {
        let app = NSMenu()
        app.addItem(
            withTitle: Wording.words("menu.quit_app").shown, action: #selector(NSApplication.terminate(_:)), keyEquivalent: "q")
        let edit = NSMenu(title: Wording.words("menu.edit").shown)
        edit.addItem(withTitle: Wording.words("menu.undo").shown, action: Selector(("undo:")), keyEquivalent: "z")
        edit.addItem(withTitle: Wording.words("menu.redo").shown, action: Selector(("redo:")), keyEquivalent: "Z")
        edit.addItem(withTitle: Wording.words("menu.cut").shown, action: #selector(NSText.cut(_:)), keyEquivalent: "x")
        edit.addItem(withTitle: Wording.words("menu.copy").shown, action: #selector(NSText.copy(_:)), keyEquivalent: "c")
        edit.addItem(withTitle: Wording.words("menu.paste").shown, action: #selector(NSText.paste(_:)), keyEquivalent: "v")
        edit.addItem(withTitle: Wording.words("menu.select_all").shown, action: #selector(NSText.selectAll(_:)), keyEquivalent: "a")
        let windows = NSMenu(title: Wording.words("menu.window").shown)
        windows.addItem(withTitle: Wording.words("menu.minimize").shown, action: #selector(NSWindow.performMiniaturize(_:)), keyEquivalent: "m")
        windows.addItem(withTitle: Wording.words("menu.close").shown, action: #selector(NSWindow.performClose(_:)), keyEquivalent: "w")
        let main = NSMenu()
        for menu in [app, edit, windows] {
            let item = NSMenuItem(title: menu.title, action: nil, keyEquivalent: "")
            item.submenu = menu
            main.addItem(item)
        }
        NSApp.mainMenu = main
    }

    // MARK: The session

    private func startSession() {
        // The file may have been changed by hand.
        Language.follow(.standard)
        let goesOn = liveLeft
        liveLeft = nil
        do {
            let start: Pages.Start
            do {
                start = try pages.start()
            } catch {
                problem = .words("start.not_yet", ["why": Wording(error)])
                repair = .look
                return sayProblem(page: "models")
            }
            // The library does not start without the key of each model an agent uses, or a
            // ChatGPT model an agent uses without the sign-in. Said here, it names the model, and
            // Settings, where both are made, opens.
            if let lacks = start.lacks {
                problem = lacks.words
                repair = lacks.signIn ? .signIn : .saveKey
                return sayProblem(page: "models")
            }
            let config = start.config.data
            let version = Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String
            // A session starts only with Screen Recording and Accessibility granted.
            var options = ShellSession.Options(
                shellVersion: "realtime-agent-mac \(version ?? "unbundled")",
                permissions: Permissions(
                    screenRecording: .granted, accessibility: .granted,
                    microphone: Permission.microphone.granted ? .granted : .denied),
                voiceRules: .library, overlayRules: RustOverlay.init)
            options.overlay.hotkeys = start.hotkeys
            options.privacy = .system(config: config)
            options.cardPage = SetupWindow.pageFolder
            options.appearance = Appearance.section(of: config)
            let appearance = Appearance(config: config)
            options.avatarFiles = Live2D.files(appearance.character, yes: appearance.figureYes)
            options.avatarItems = appearance.bubbles
            options.avatarPlace = avatarPlace
            options.cardExpanded = appearance.cardExpanded
            options.cardTimed = appearance.cardTimed
            options.cardText = appearance.text
            // Show Avatar in the menu, with its tick or without, changes the Appearance page's "Show the avatar".
            options.onAvatarShown = { [weak self] shown in self?.keep("avatar_shown", shown.rawValue) }
            options.persistent = start.config.persistent
            options.onPersistent = { [weak self] on in self?.keep("persistent", on) }
            options.onNeverAskToRemember = { [weak self] in self?.keep("memory_ask", false) }
            options.actsInBackground = start.config.actsInBackground
            // Live mode: what the team in use says of it, and the yes to its first-time sheet, read anew at
            // each press: Settings may have changed it since.
            options.talkMode = (try? VoiceSettings(config: config))?.talk ?? .holdOrTap
            if let spoken {
                options.audioSource = spoken
                // Each file is one hold, whatever the user's own presses do.
                options.talkMode = .hold
            }
            let (library, talks) = (pages, start.talks)
            options.live.speaksAloud = talks.speaks ?? (try? VoiceSettings(config: config))?.live.speak ?? true
            if let idleOffS = talks.idleOffS { options.live.idleMinutes = idleOffS / 60 }
            // Who Live talks with when it is turned on now: as this session has it, or, while the key for
            // that is not there, as one that starts now would.
            let now: () -> Pages.Talks = { talks.hasKey ? talks : (try? library.start())?.talks ?? talks }
            let agreed: () -> [String] = { (try? library.config())?.agreed ?? [] }
            options.live.says = { now().says }
            options.live.consented = { agreed().contains(now().who) }
            // Not kept, the sheet asks again the next time.
            options.live.keepConsent = { [weak self] in self?.keep("live_consent", agreed() + [now().who]) }
            options.live.missing = {
                let talks = now()
                return talks.hasKey ? nil : .words("live.needs_key", ["voices": talks.voices])
            }
            // A file written before Live has none of it, and so the session it started has
            // none: at the first yes it is added to the file, and a session that has it
            // starts and turns Live on.
            let hasLive = talks.idleOffS != nil
            options.live.prepare = { [weak self] in
                if hasLive, now().model == talks.model { return .ready }
                do {
                    if !hasLive { try library.addLive() }
                } catch {
                    return .failed(.words("live.not_added", ["why": Wording(error)]))
                }
                // Once the press that asked has returned.
                DispatchQueue.main.async {
                    MainActor.assumeIsolated {
                        self?.liveAtStart = true
                        self?.restartSession()
                    }
                }
                return .restarting
            }
            // The voice engine's key is in its variable by now, if there is one (`Pages.start`).
            options.voiceEngine = VoiceSettings.engine(
                config: config, environment: { getenv($0).map { String(cString: $0) } }, local: LocalSpeech.standard.engine)
            session = try ShellSession(
                options: options, sink: try LetGoHelper.sink(),
                core: { hello, nowUs, onCommand in
                    try RustCore(config: config, hello: hello, nowUs: nowUs, chatGPT: .standard, onCommand: onCommand)
                },
                onMenu: { [weak self] in self?.chose($0) },
                onEnded: { [weak self] error in self?.sessionEnded(error) })
            problem = nil
            change.applied()
            (inUse, unread) = (start.inUse, start.unread)
            session?.letTerminalAnswer(start.config.terminalAnswers)
            serveMcp(start.config.mcp)
            if let goesOn {
                session?.goOnLive(goesOn)
            } else if liveAtStart {
                liveAtStart = false
                session?.turnLive(on: true, microphone: !liveTextOnly)
            }
        } catch {
            problem = .words("start.not_yet", ["why": Wording(error)])
            repair = .look
            sayProblem(page: "general")
        }
    }

    /// What the user chose in the menu, but for what the session does itself.
    private func chose(_ choice: MenuChoice) {
        switch choice {
        case .settings: showSettings(page: "general")
        case .history: showSettings(page: "history")
        case .models: showSettings(page: "models")
        case .update: showSettings(page: "general/update")
        case .quit: NSApp.terminate(nil)
        case .background: switchBackground()
        case .repair: putRight()
        case .start, .live, .persistent, .avatar: break
        }
    }

    /// What is in the way of its working now.
    private var inTheWay: Repair? { Repair.first(state: \.stateNow, problem: repair) }

    private func putRight() {
        switch inTheWay {
        case .allow(let permission): permission.request()
        case .reopen: relaunch()
        case .signIn, .saveKey: showSettings(page: "models")
        case .look, nil: showSettings(page: "general")
        }
    }

    /// The menu's first row, and the menu itself while no session has one. While the setup is open, it
    /// is what there is to do.
    private func showMenu() {
        let words = inTheWay?.words
        session?.showRepair(words)
        session?.showUpdate(updater.version)
        guard session == nil, setup == nil else {
            bar?.remove()
            bar = nil
            return
        }
        if bar == nil {
            let bar = MenuBar { [weak self] event in
                if case .menu(let choice) = event { self?.chose(choice) }
            }
            bar.install()
            self.bar = bar
        }
        bar?.shows.repair = words
        bar?.shows.update = updater.version
    }

    /// Settings, where a session that did not start is put right.
    private func sayProblem(page: String) {
        if startsByItself, settings != nil { return }
        showSettings(page: page)
    }

    /// Keeps a setting the user changed in the menu, on the avatar or on the card. Not kept when
    /// the file cannot be changed now (an editor saved it meanwhile): what is on the screen is as
    /// the user made it all the same, and the next session starts as the file says.
    private func keep(_ name: String, _ value: Any) {
        guard (try? pages.set(name, value)) != nil else { return }
        settings?.fileChanged()
    }

    /// The menu's Work in the Background: Control's switch of that name, which reaches the gate
    /// with the next session.
    private func switchBackground() {
        guard let now = (try? pages.config())?.actsInBackground else { return }
        keep("act_in_background", !now)
        // As the file says: unchanged when it could not be.
        session?.showBackground((try? pages.config())?.actsInBackground ?? now)
        settingsChanged()
    }

    /// A setting changed that reaches a session only when one starts: `refresh` starts it.
    private func settingsChanged() {
        change.made(atS: ProcessInfo.processInfo.systemUptime)
        refresh()
    }

    /// Serves MCP from the session, or stops serving: as the configuration says when the session
    /// starts, and at once when the switch in Settings changes.
    private func serveMcp(_ on: Bool) {
        do {
            try session?.serveMcp(at: on ? AppFile.mcp.within(AppFile.home) : nil)
            mcpProblem = nil
        } catch {
            mcpProblem = .words("mcp.not_served", ["why": Wording(error)])
        }
    }

    /// Lets the user's phones in, or not: as the configuration says at launch, and at once when a
    /// switch in Settings changes.
    private func letPhonesIn() {
        guard let now = try? pages.config() else { return }
        phones.apply(PhoneSettings(config: now.data))
        phones.join(session, problem: problem)
    }

    /// The session that runs stops, with its task, and a new one starts with the configuration as
    /// it is now, in which Live goes on: for a change of the settings once nothing would be lost,
    /// and at once for Settings' Apply now and Start session.
    private func restartSession() {
        change.applied()
        liveLeft = session?.liveLeft
        // `stop` gives the hot keys back before it returns, so the new session gets them.
        session?.stop()
        session = nil
        problem = nil
        refresh()
    }

    private func sessionEnded(_ error: String?) {
        session?.stop()
        session = nil
        problem = error.map { Wording.words("start.ended_as", ["why": $0]) } ?? .words("start.ended")
        repair = .look
        showSettings(page: "general")
    }

    // MARK: The windows

    /// Settings, on `page`: made when it is not open, brought forward when it is.
    private func showSettings(page: String) {
        if let settings {
            settings.show(page: page)
        } else {
            let settings = SettingsPage(
                configuration: .standard, chatGPT: .standard, phones: phones, updater: updater, page: page)
            settings.onRestart = { [weak self] in self?.restartSession() }
            settings.onSetup = { [weak self] in self?.showSetup() }
            settings.onTask = { [weak self] text in
                guard let session = self?.session else { return false }
                session.run(text)
                return true
            }
            settings.onRelaunch = { [weak self] in self?.relaunch() }
            settings.onMcp = { [weak self] on in
                self?.serveMcp(on)
                self?.refresh()
            }
            settings.onTerminalAnswers = { [weak self] on in self?.session?.letTerminalAnswer(on) }
            settings.atWork = { [weak self] in self?.session?.busy == .task }
            settings.onPersistent = { [weak self] on in self?.session?.turnPersistent(on: on) }
            settings.onLive = { [weak self] on in self?.session?.turnLive(on: on) }
            settings.onPhone = { [weak self] in self?.letPhonesIn() }
            settings.onChange = { [weak self] in self?.settingsChanged() }
            settings.window.delegate = self
            self.settings = settings
            refresh()
        }
        bringForward(settings?.window)
    }

    /// The first-run setup. No session runs while it is open: it changes what one starts with.
    /// Finished, the app starts as the configuration now says.
    private func showSetup() {
        if setup == nil {
            session?.stop()
            session = nil
            let setup = SetupWindow(configuration: .standard, chatGPT: .standard)
            do {
                try pages.beginSetup()
            } catch {
                problem = .words("start.no_progress", ["why": Wording(error)])
            }
            setup.window.delegate = self
            setup.onFinish = { [weak self, weak setup] task in
                // As it closes the session starts (`windowWillClose`).
                setup?.window.close()
                if let task { self?.session?.begin(task) }
            }
            setup.onRelaunch = { [weak self] in self?.relaunch() }
            setup.onGreet = { [weak self, weak setup] in
                guard let self, let setup, self.greeter == nil, let config = try? self.pages.config() else { return }
                let section = Appearance.section(of: config.data)
                let appearance = Appearance(section: section)
                greeter = Greeter(
                    beside: setup.window, pages: SetupWindow.pageFolder,
                    files: Live2D.files(appearance.character, yes: appearance.figureYes), appearance: section,
                    placeFile: avatarPlace, rules: RustOverlay.init
                ) { [weak setup] in setup?.begin() }
            }
            self.setup = setup
        }
        bringForward(setup?.window)
    }

    private func bringForward(_ window: NSWindow?) {
        NSApp.setActivationPolicy(.regular)
        window?.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
    }

    /// The new copy opens and this one ends. `failed` hears that it does not open, and then this one goes on;
    /// without it, it ends all the same.
    private func relaunch(failed: ((Error) -> Void)? = nil) {
        isLeaving = true
        // The hot keys are free for the new copy only once this one has given them back.
        session?.stop()
        session = nil
        let configuration = NSWorkspace.OpenConfiguration()
        configuration.createsNewApplicationInstance = true
        NSWorkspace.shared.openApplication(at: Bundle.main.bundleURL, configuration: configuration) { _, error in
            DispatchQueue.main.async {
                MainActor.assumeIsolated {
                    guard let error, let failed else { return NSApp.terminate(nil) }
                    self.isLeaving = false
                    failed(error)
                }
            }
        }
    }

    /// Once a second: the permissions as they are now, into the status file where they are others; the session's start
    /// as soon as the ones it needs are granted; and the session's state, into Settings.
    private func refresh() {
        guard !isLeaving else { return }
        var report: [String: Any] = [
            "pid": ProcessInfo.processInfo.processIdentifier,
        ]
        for permission in Permission.allCases {
            report[permission.rawValue] = permission.granted
        }
        // Not while the setup is open: no session runs, and the one after it has every change.
        if setup == nil, change.isDue(atS: ProcessInfo.processInfo.systemUptime, busy: session?.busy) {
            startsByItself = true
            defer { startsByItself = false }
            // Which comes back here with no change waiting.
            return restartSession()
        }
        // Not while the setup is open, nor before it was done: the configuration is not ready.
        if session == nil, problem == nil, setup == nil, !opensSetup, Permission.needed.allSatisfy(\.granted) {
            startSession()
        }

        showMenu()
        phones.join(session, problem: setup == nil ? problem : .words("phone.setup_open"))
        let dead = session?.hotkeys.filter { !$0.registered } ?? []
        settings?.sessionChanged(
            running: session != nil, problem: problem ?? mcpProblem ?? (session == nil ? nil : unread), unregistered: dead.map { HotkeyText.text($0.combo) },
            waiting: change.waits(for: session?.busy), standing: session?.standing, inUse: session == nil ? nil : inUse)
        report["session"] = session != nil
        report["session_problem"] = problem?.english ?? NSNull()
        report["hotkeys_not_registered"] = dead.map(\.combo.display)
        StatusFile.write(report)
        // Last: with a new version in its place the app is about to end.
        updater.tick(busy: session?.busy != nil || setup != nil)
        settings?.updateChanged()
    }
}

/// The permissions as this process sees them, in a file: the tasks of `acceptance` read it, since only the
/// app itself can ask the system about its own grants.
@MainActor
enum StatusFile {
    static let url = AppFile.permissions.within(AppFile.home)
    private static var written: NSDictionary?

    static func write(_ report: [String: Any]) {
        guard written != report as NSDictionary else { return }
        written = report as NSDictionary
        guard let data = try? JSONSerialization.data(withJSONObject: report, options: [.sortedKeys]) else { return }
        try? FileManager.default.createDirectory(
            at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
        try? data.write(to: url, options: .atomic)
    }
}
