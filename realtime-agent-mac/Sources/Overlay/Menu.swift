import AppKit
import ShellProtocol

/// What the user chose in the menu, apart from Stop, or the progress card's History link.
public enum MenuChoice: Equatable, Sendable {
    case start, settings, quit
    /// Settings where the newer version is, that there is.
    case update
    /// What makes it work again, as the first row says (`MenuBar.Shows.repair`).
    case repair
    /// Settings on its History page; the progress card's History link too.
    case history
    /// Live mode, on and off.
    case live
    /// Whether a task goes on by itself until its goal is reached, on and off.
    case persistent
    /// Whether it works without the user's mouse where it can, on and off.
    case background
    /// Settings on its Models page: Live has no key.
    case models
    /// The avatar, hidden when she is on the screen and brought back when she is hidden.
    case avatar
}

/// Something the user did on the overlay.
public enum OverlayEvent: Equatable, Sendable {
    /// Return in the input box, with its text; never empty.
    case textSubmitted(String)
    /// The stop button or the menu's Stop.
    case stop
    /// A hot key went down, or the talk key came up.
    case hotkey(Hotkey)
    case menu(MenuChoice)
}

/// A switch of the menu: whether it is on, and why it cannot be turned on now, in the user's language;
/// nil when it can.
public struct MenuSwitch: Equatable, Sendable {
    public var on: Bool
    public var whyNot: String?

    public init(on: Bool = false, whyNot: String? = nil) {
        self.on = on
        self.whyNot = whyNot
    }
}

/// A hot key as a menu writes it beside a row: a character, and the keys held with it.
public struct MenuKey: Equatable {
    public var character: String
    public var held: NSEvent.ModifierFlags

    public init(character: String, held: NSEvent.ModifierFlags) {
        self.character = character
        self.held = held
    }
}

/// The menu-bar item and its menu. The menu has only what does something now: first what makes the app
/// work again, where it does not; then what a task is given with and stopped with, and the switches,
/// where a session runs; the avatar, where there is one; the windows; a newer version, where there is one;
/// and Quit.
@MainActor
public final class MenuBar: NSObject {
    /// What the menu goes by.
    public struct Shows: Equatable {
        /// What the user can do so that it works again, or works as it should.
        public var repair: Wording?
        /// A session runs: there is somebody to give a task to.
        public var session: Bool
        /// A task is under way.
        public var atWork = false
        public var live = MenuSwitch()
        public var persistent = MenuSwitch()
        public var background = MenuSwitch()
        /// Whether the avatar is on the screen; nil in a session without her.
        public var avatar: Bool?
        /// The newer version there is.
        public var update: String?
        /// The hot keys that do the same as a row.
        public var keys: [HotkeyName: MenuKey] = [:]

        public init(session: Bool = false) { self.session = session }
    }

    /// One row.
    private struct Row {
        let event: OverlayEvent
        let title: String
        var key: MenuKey?
        var of: MenuSwitch?
    }

    /// The menu, whether or not the item is in the menu bar.
    public let menu = NSMenu()
    public var shows = Shows() {
        didSet { if shows != oldValue { fill() } }
    }
    private let onEvent: (OverlayEvent) -> Void
    private(set) var item: NSStatusItem?
    /// What each row reports, by its item's tag.
    private var events: [OverlayEvent] = []

    /// `onEvent` gets what the user chooses.
    public init(onEvent: @escaping (OverlayEvent) -> Void) {
        self.onEvent = onEvent
        super.init()
        // An item is grey when it is told so, and not by whether something takes its action.
        menu.autoenablesItems = false
        fill()
    }

    /// The rows by their groups, between which there is a line.
    private var groups: [[Row]] {
        func words(_ key: String) -> String { Wording.words(key).shown }
        func row(_ choice: MenuChoice, _ title: String, _ of: MenuSwitch) -> Row {
            Row(event: .menu(choice), title: title, of: of)
        }
        func named(_ name: String, _ about: String) -> String {
            Wording.words("menu.with_about", ["name": Wording.words(name), "about": Wording.words(about)]).shown
        }
        let command = { (character: String) in MenuKey(character: character, held: .command) }
        var task: [Row] = []
        var switches: [Row] = []
        if shows.session {
            task.append(Row(event: .menu(.start), title: words("menu.start"), key: shows.keys[.start]))
            if shows.atWork { task.append(Row(event: .stop, title: words("menu.stop"), key: shows.keys[.stop])) }
            switches = [
                row(.live, named("switch.live", "menu.live_about"), shows.live),
                row(.persistent, named("switch.persistent", "menu.persistent_about"), shows.persistent),
                row(.background, words("menu.background"), shows.background),
            ]
        }
        let repair = shows.repair.map { Row(event: .menu(.repair), title: $0.shown) }
        let avatar = shows.avatar.map { row(.avatar, words("menu.show_avatar"), MenuSwitch(on: $0)) }
        let history = Row(event: .menu(.history), title: words("menu.history"))
        let settings = Row(event: .menu(.settings), title: words("menu.settings"), key: command(","))
        let update = shows.update.map {
            Row(event: .menu(.update), title: Wording.words("menu.update", ["version": $0]).shown)
        }
        let quit = Row(event: .menu(.quit), title: words("menu.quit_app"), key: command("q"))
        let all: [[Row?]] = [[repair], task, switches, [avatar, history, settings], [update, quit]]
        return all.map { $0.compactMap { $0 } }.filter { !$0.isEmpty }
    }

    /// Writes the rows as things are now. Where the same rows stay, their items do too: the menu may be
    /// open.
    private func fill() {
        let groups = self.groups
        let rows = groups.flatMap { $0 }
        if rows.map(\.event) != events {
            events = rows.map(\.event)
            menu.removeAllItems()
            for tag in rows.indices {
                let item = NSMenuItem(title: "", action: #selector(choose(_:)), keyEquivalent: "")
                item.target = self
                item.tag = tag
                menu.addItem(item)
            }
            var end = rows.count
            for group in groups.dropFirst().reversed() {
                end -= group.count
                menu.insertItem(.separator(), at: end)
            }
        }
        for (tag, row) in rows.enumerated() {
            guard let item = menu.items.first(where: { !$0.isSeparatorItem && $0.tag == tag }) else { continue }
            item.title = row.title
            item.keyEquivalent = row.key?.character ?? ""
            item.keyEquivalentModifierMask = row.key?.held ?? []
            item.state = row.of?.on == true ? .on : .off
            // One that is on can always be turned off.
            let whyNot = row.of?.on == false ? row.of?.whyNot : nil
            item.isEnabled = whyNot == nil
            item.toolTip = whyNot
        }
    }

    /// The item's picture: the plain bolt, black on clear, a template so the system draws it to suit
    /// the menu bar. `realtime-agent-ui/src/brand` has the drawing.
    public static let icon: NSImage = {
        let image = NSImage(size: NSSize(width: 18, height: 18), flipped: true) { _ in
            guard let ctx = NSGraphicsContext.current?.cgContext else { return false }
            ctx.addPath(menuBarBolt())
            ctx.setFillColor(.black)
            ctx.fillPath()
            return true
        }
        image.isTemplate = true
        return image
    }()

    /// Puts the item in the menu bar.
    public func install() {
        let item = NSStatusBar.system.statusItem(withLength: NSStatusItem.variableLength)
        item.button?.image = Self.icon
        item.button?.setAccessibilityLabel("Lighten")
        item.menu = menu
        self.item = item
    }

    /// Takes the item out of the menu bar.
    public func remove() {
        if let item { NSStatusBar.system.removeStatusItem(item) }
        item = nil
    }

    /// The user reads another language from now on.
    public func speaks() { fill() }

    @objc private func choose(_ sender: NSMenuItem) {
        onEvent(events[sender.tag])
    }
}
