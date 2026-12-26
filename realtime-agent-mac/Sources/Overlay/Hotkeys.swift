// Global hot keys, through Carbon: the one system interface that gives a key to an app that is not
// frontmost, with its release as well as its press.

import Carbon.HIToolbox
import ShellProtocol

/// A key with the modifiers held while it is pressed.
public struct HotkeyCombo: Hashable, Sendable {
    /// Modifier keys. The raw values are Carbon's masks, which is how the system takes them.
    public struct Modifiers: OptionSet, Hashable, Sendable {
        public let rawValue: UInt32

        public init(rawValue: UInt32) {
            self.rawValue = rawValue
        }

        public static let command = Modifiers(rawValue: UInt32(cmdKey))
        public static let shift = Modifiers(rawValue: UInt32(shiftKey))
        public static let option = Modifiers(rawValue: UInt32(optionKey))
        public static let control = Modifiers(rawValue: UInt32(controlKey))
    }

    /// The key's virtual key code: a place on the keyboard, whatever the layout prints there.
    public var keyCode: UInt32
    public var modifiers: Modifiers

    public init(keyCode: UInt32, modifiers: Modifiers) {
        self.keyCode = keyCode
        self.modifiers = modifiers
    }

    /// Return alone: says yes to a confirmation.
    public static let `return` = HotkeyCombo(keyCode: UInt32(kVK_Return), modifiers: [])
    /// Escape alone: says no to a confirmation.
    public static let escape = HotkeyCombo(keyCode: UInt32(kVK_Escape), modifiers: [])

    /// The modifiers as `RegisterEventHotKey` takes them.
    public var carbonModifiers: UInt32 { modifiers.rawValue }

    /// The combination as menus write it, "⌃⇧Space", "⌘T". A key this module has no name for is written
    /// by its code, "⌘Key 200".
    public var display: String {
        let marks: [(Modifiers, String)] = [(.control, "⌃"), (.option, "⌥"), (.shift, "⇧"), (.command, "⌘")]
        let held = marks.filter { modifiers.contains($0.0) }.map(\.1).joined()
        return held + (HotkeyCombo.printed[Int(keyCode)] ?? "Key \(keyCode)")
    }

    /// What stands on a key, by its code.
    private static let printed: [Int: String] = {
        let signs = [
            "space": "Space", "return": "Return", "tab": "Tab", "period": ".", "comma": ",", "slash": "/",
            "backslash": "\\", "semicolon": ";", "quote": "'", "minus": "-", "equal": "=", "bracketleft": "[",
            "bracketright": "]", "backquote": "`", "up": "↑", "down": "↓", "left": "←", "right": "→",
        ]
        var printed = [kVK_Escape: "Esc"]
        for (name, code) in keys { printed[code] = signs[name] ?? name.uppercased() }
        return printed
    }()

    /// Key names to the keys' places on the keyboard, as the web's `KeyboardEvent.code` also
    /// names them: the place, whatever the layout prints on it.
    public static let keys: [String: Int] = {
        var keys: [String: Int] = [
            "space": kVK_Space, "return": kVK_Return, "tab": kVK_Tab, "period": kVK_ANSI_Period,
            "comma": kVK_ANSI_Comma, "slash": kVK_ANSI_Slash, "backslash": kVK_ANSI_Backslash,
            "semicolon": kVK_ANSI_Semicolon, "quote": kVK_ANSI_Quote, "minus": kVK_ANSI_Minus,
            "equal": kVK_ANSI_Equal, "bracketleft": kVK_ANSI_LeftBracket, "bracketright": kVK_ANSI_RightBracket,
            "backquote": kVK_ANSI_Grave, "up": kVK_UpArrow, "down": kVK_DownArrow, "left": kVK_LeftArrow,
            "right": kVK_RightArrow,
        ]
        let letters = [
            kVK_ANSI_A, kVK_ANSI_B, kVK_ANSI_C, kVK_ANSI_D, kVK_ANSI_E, kVK_ANSI_F, kVK_ANSI_G, kVK_ANSI_H, kVK_ANSI_I,
            kVK_ANSI_J, kVK_ANSI_K, kVK_ANSI_L, kVK_ANSI_M, kVK_ANSI_N, kVK_ANSI_O, kVK_ANSI_P, kVK_ANSI_Q, kVK_ANSI_R,
            kVK_ANSI_S, kVK_ANSI_T, kVK_ANSI_U, kVK_ANSI_V, kVK_ANSI_W, kVK_ANSI_X, kVK_ANSI_Y, kVK_ANSI_Z,
        ]
        for (letter, code) in zip("abcdefghijklmnopqrstuvwxyz", letters) { keys[String(letter)] = code }
        let digits = [
            kVK_ANSI_0, kVK_ANSI_1, kVK_ANSI_2, kVK_ANSI_3, kVK_ANSI_4, kVK_ANSI_5, kVK_ANSI_6, kVK_ANSI_7, kVK_ANSI_8,
            kVK_ANSI_9,
        ]
        for (digit, code) in digits.enumerated() { keys["\(digit)"] = code }
        let functions = [
            kVK_F1, kVK_F2, kVK_F3, kVK_F4, kVK_F5, kVK_F6, kVK_F7, kVK_F8, kVK_F9, kVK_F10, kVK_F11, kVK_F12, kVK_F13,
            kVK_F14, kVK_F15, kVK_F16, kVK_F17, kVK_F18, kVK_F19, kVK_F20,
        ]
        for (index, code) in functions.enumerated() { keys["f\(index + 1)"] = code }
        return keys
    }()
}

/// Which combination does what.
public struct HotkeyBinding: Equatable, Sendable {
    public var name: HotkeyName
    public var combo: HotkeyCombo

    public init(name: HotkeyName, combo: HotkeyCombo) {
        self.name = name
        self.combo = combo
    }

    /// Start on ⇧⌘Space and talk on ⌃⇧Space. Space with two modifiers next to it is easy to press; other
    /// apps have ⇧⌘Space too, and ⌃Space and ⌃⇧Space are the system's for switching input sources. Stop
    /// has none until the user sets one, for Escape twice always stops; nor have the card's steps, which
    /// the arrow beside its stop button opens.
    public static let defaults = [
        HotkeyBinding(name: .start, combo: HotkeyCombo(keyCode: UInt32(kVK_Space), modifiers: [.shift, .command])),
        HotkeyBinding(name: .talk, combo: HotkeyCombo(keyCode: UInt32(kVK_Space), modifiers: [.control, .shift])),
    ]
}

/// What the system said when it was asked for a hot key.
public struct HotkeyRegistration: Equatable, Sendable {
    public var combo: HotkeyCombo
    /// The system's status: 0 when it gave the key, and for example -9878 when the key is taken.
    public var status: Int32
    /// The number of the registration at its `HotkeyCenter`, by which it is given back; nil when
    /// the system did not give the key.
    public var id: UInt32?

    public init(combo: HotkeyCombo, status: Int32, id: UInt32? = nil) {
        self.combo = combo
        self.status = status
        self.id = id
    }

    /// Whether pressing the combination now reaches this app.
    public var registered: Bool { status == noErr }
}

/// Tells the release of a hot key from the keyboard itself: the system's word of it can come
/// seconds late (another app's event tap may hold every key back), and what was held to speak
/// would go on listening. Plain values: the center looks at the key and does what comes back.
public struct ReleaseWatch: Sendable {
    public enum Told: Equatable, Sendable {
        case nothing
        /// The key was down and is up.
        case released
        /// The key was never seen down: something other than a keyboard pressed it, and only the
        /// system can say when it comes up.
        case blind
    }

    public static let everyS = 0.05
    /// Looks without seeing the key down, a second of them, before it is `blind`.
    static let looks = 20

    private var seen = false
    private var left = ReleaseWatch.looks

    public init() {}

    public mutating func look(down: Bool) -> Told {
        if down {
            seen = true
            return .nothing
        }
        if seen { return .released }
        left -= 1
        return left > 0 ? .nothing : .blind
    }
}

/// The hot keys this process holds. Presses and releases arrive on the main thread, whichever app
/// is frontmost, and the frontmost app does not get the key.
@MainActor
public final class HotkeyCenter {
    private struct Held {
        var ref: EventHotKeyRef
        var keyCode: UInt32
        var onKey: (KeyPhase) -> Void
        /// Pressed, and its release not told yet.
        var isDown = false
        var watch: ReleaseWatch?
    }

    /// "RTAG": tells this center's hot keys from any other code's in the same process.
    private static let signature: OSType = 0x5254_4147

    private var handler: EventHandlerRef?
    private var handlerStatus: OSStatus = noErr
    private var held: [UInt32: Held] = [:]
    private var lastId: UInt32 = 0
    /// Runs while a key is down.
    private var looking: Timer?

    public init() {
        let types = [
            EventTypeSpec(eventClass: OSType(kEventClassKeyboard), eventKind: UInt32(kEventHotKeyPressed)),
            EventTypeSpec(eventClass: OSType(kEventClassKeyboard), eventKind: UInt32(kEventHotKeyReleased)),
        ]
        // The handler gets this center unretained: `deinit` removes the handler first.
        handlerStatus = InstallEventHandler(
            GetApplicationEventTarget(),
            { _, event, center in
                guard let event, let center else { return OSStatus(eventNotHandledErr) }
                // Carbon calls the application target's handlers on the main thread.
                return MainActor.assumeIsolated {
                    Unmanaged<HotkeyCenter>.fromOpaque(center).takeUnretainedValue().handle(event)
                }
            }, types.count, types, Unmanaged.passUnretained(self).toOpaque(), &handler)
    }

    deinit {
        looking?.invalidate()
        if let handler { RemoveEventHandler(handler) }
        for key in held.values { UnregisterEventHotKey(key.ref) }
    }

    /// Asks the system for `combo`. Once it is registered, `onKey` gets each press and release.
    public func register(_ combo: HotkeyCombo, onKey: @escaping (KeyPhase) -> Void) -> HotkeyRegistration {
        // Without the handler a registered key would be taken from the frontmost app and go nowhere.
        guard handlerStatus == noErr else { return HotkeyRegistration(combo: combo, status: handlerStatus) }
        lastId += 1
        var ref: EventHotKeyRef?
        let status = RegisterEventHotKey(
            combo.keyCode, combo.carbonModifiers, EventHotKeyID(signature: HotkeyCenter.signature, id: lastId),
            GetApplicationEventTarget(), 0, &ref)
        guard status == noErr, let ref else { return HotkeyRegistration(combo: combo, status: status) }
        held[lastId] = Held(ref: ref, keyCode: combo.keyCode, onKey: onKey)
        return HotkeyRegistration(combo: combo, status: status, id: lastId)
    }

    /// Gives back those of `registrations` that the system gave here and that are still held,
    /// each by its own number: another registration of the same combination is not touched.
    /// Returns the system's status for each one given back, in their order: 0 when the key is
    /// free again.
    public func unregister(_ registrations: [HotkeyRegistration]) -> [Int32] {
        registrations.compactMap { registration in
            guard let id = registration.id, let key = held.removeValue(forKey: id) else { return nil }
            return UnregisterEventHotKey(key.ref)
        }
    }

    private func handle(_ event: EventRef) -> OSStatus {
        var id = EventHotKeyID()
        let status = GetEventParameter(
            event, EventParamName(kEventParamDirectObject), EventParamType(typeEventHotKeyID), nil,
            MemoryLayout<EventHotKeyID>.size, nil, &id)
        guard status == noErr, id.signature == HotkeyCenter.signature, held[id.id] != nil else {
            return OSStatus(eventNotHandledErr)
        }
        if GetEventKind(event) == UInt32(kEventHotKeyPressed) {
            held[id.id]?.isDown = true
            held[id.id]?.watch = ReleaseWatch()
            held[id.id]?.onKey(.down)
            look()
        } else {
            cameUp(id.id)
        }
        return noErr
    }

    /// Tells a release once, whoever saw it first: the system or the look at the keyboard.
    private func cameUp(_ id: UInt32) {
        guard held[id]?.isDown == true else { return }
        held[id]?.isDown = false
        held[id]?.watch = nil
        held[id]?.onKey(.up)
    }

    /// Looks at the keys that are down, and again in a moment while there are any.
    private func look() {
        for (id, key) in held {
            guard var watch = key.watch else { continue }
            let told = watch.look(down: CGEventSource.keyState(.hidSystemState, key: CGKeyCode(key.keyCode)))
            held[id]?.watch = told == .blind ? nil : watch
            if told == .released { cameUp(id) }
        }
        guard held.values.contains(where: { $0.watch != nil }) else {
            looking?.invalidate()
            looking = nil
            return
        }
        guard looking == nil else { return }
        let timer = Timer(timeInterval: ReleaseWatch.everyS, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated { self?.look() }
        }
        // Also while a menu is open or a window is dragged.
        RunLoop.main.add(timer, forMode: .common)
        looking = timer
    }
}
