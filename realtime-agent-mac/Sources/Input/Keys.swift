// Key names to key codes and flags. Arrows and function keys carry the flags a real keyboard sends
// with them.

import Carbon.HIToolbox
import CoreGraphics
import Foundation

/// One key of the keyboard, as an action names it.
public struct Key: Equatable, Sendable {
    public let name: String
    public let code: CGKeyCode
    /// The flag a modifier key puts on every event while it is down; empty for any other key.
    public let modifier: CGEventFlags
    /// Flags the key's own events carry: the layer that types a character (shift for `!`), and
    /// what a real keyboard sends with arrows and function keys.
    public let own: CGEventFlags

    public init(name: String, code: CGKeyCode, modifier: CGEventFlags, own: CGEventFlags) {
        self.name = name
        self.code = code
        self.modifier = modifier
        self.own = own
    }
}

/// A key the computer itself takes, whatever app is in front: volume, brightness and playback. It
/// is no key of the keyboard layout and has no key code.
public struct SystemKey: Equatable, Sendable {
    public let name: String
    /// Its number, `NX_KEYTYPE_...` in IOKit's `hidsystem/ev_keymap.h`.
    public let number: Int

    public init(name: String, number: Int) {
        self.name = name
        self.number = number
    }
}

/// The keys an action may name: the names of `names`, and any one character the keyboard layout
/// types with one key.
public struct KeyMap: Sendable {
    /// The keys with a name, as the core's command grammar lists them.
    public static let names: [String] = table.map(\.name)

    private let characters: [String: Key]

    /// Every key of the map: those with a name and the characters.
    public var all: [Key] { Array(KeyMap.keys.values) + characters.values }

    /// A map for a layout given as what its keys type: `typed(code, held)` is the text key `code`
    /// gives with `held` down (nothing, shift, alt, or both), nil when it gives none.
    public init(typed: (CGKeyCode, CGEventFlags) -> String?) {
        var characters: [String: Key] = [:]
        let layers: [CGEventFlags] = [[], .maskShift, .maskAlternate, [.maskShift, .maskAlternate]]
        // The main block in every layer before the keypad and the rest: `=` is the key beside
        // backspace, and `+` is that key with shift, not keys of the keypad.
        for codes in [Array(0...50) + [93, 94], Array(65...127)] as [[CGKeyCode]] {
            for layer in layers {
                for code in codes {
                    guard let text = typed(code, layer), text.count == 1, characters[text] == nil,
                        text.unicodeScalars.allSatisfy({ $0.value >= 0x20 })
                    else { continue }
                    characters[text] = Key(name: text, code: code, modifier: [], own: layer)
                }
            }
        }
        self.characters = characters
    }

    /// The map for the keyboard layout in use now. Call it on the main thread: the system's
    /// input source functions work nowhere else.
    public static func current() -> KeyMap {
        dispatchPrecondition(condition: .onQueue(.main))
        // The layout under the current input source: for an input method, the keys it reads.
        let source = TISCopyCurrentKeyboardLayoutInputSource().takeRetainedValue()
        guard let property = TISGetInputSourceProperty(source, kTISPropertyUnicodeKeyLayoutData) else {
            return KeyMap { _, _ in nil }
        }
        let data = Unmanaged<CFData>.fromOpaque(property).takeUnretainedValue() as Data
        let keyboard = UInt32(LMGetKbdType())
        return data.withUnsafeBytes { bytes in
            let layout = bytes.bindMemory(to: UCKeyboardLayout.self).baseAddress
            return KeyMap { code, held in
                // UCKeyTranslate takes the modifiers as the high byte of a Carbon event's.
                var modifiers: UInt32 = 0
                if held.contains(.maskShift) { modifiers |= UInt32(shiftKey >> 8) }
                if held.contains(.maskAlternate) { modifiers |= UInt32(optionKey >> 8) }
                var deadKeys: UInt32 = 0
                var units = [UniChar](repeating: 0, count: 4)
                var count = 0
                let status = UCKeyTranslate(
                    layout, code, UInt16(kUCKeyActionDown), modifiers, keyboard,
                    OptionBits(kUCKeyTranslateNoDeadKeysMask), &deadKeys, units.count, &count, &units)
                return status == noErr && count > 0 ? String(utf16CodeUnits: units, count: count) : nil
            }
        }
    }

    /// The key called `name`: one of `names`, or one character of the layout; nil when it is neither. One
    /// that the computer itself takes (`systemKey`) goes with no other key and is not held, so it is not
    /// among them.
    public func key(_ name: String) -> Key? { KeyMap.keys[name] ?? characters[name] }

    /// The key called `name` that the computer itself takes; nil for any other.
    public static func systemKey(_ name: String) -> SystemKey? { systemKeys[name] }

    private static let keys = Dictionary(uniqueKeysWithValues: table.compactMap(\.ordinary).map { ($0.name, $0) })
    private static let systemKeys = Dictionary(uniqueKeysWithValues: table.compactMap(\.computers).map { ($0.name, $0) })

    /// One line of the table.
    private enum Entry {
        case modifier(String, CGKeyCode, CGEventFlags)
        case key(String, CGKeyCode, CGEventFlags = [])
        case system(String, Int)

        var name: String {
            switch self {
            case .modifier(let name, _, _), .key(let name, _, _), .system(let name, _): return name
            }
        }

        var ordinary: Key? {
            switch self {
            case .modifier(let name, let code, let flag): return Key(name: name, code: code, modifier: flag, own: [])
            case .key(let name, let code, let own): return Key(name: name, code: code, modifier: [], own: own)
            case .system: return nil
            }
        }

        var computers: SystemKey? {
            guard case .system(let name, let number) = self else { return nil }
            return SystemKey(name: name, number: number)
        }
    }

    // macOS ignores its own shortcuts on these keys (Ctrl+arrow, F11) without the flags a real
    // keyboard sends with them.
    private static let arrow: CGEventFlags = [.maskSecondaryFn, .maskNumericPad]
    private static let function: CGEventFlags = .maskSecondaryFn

    /// Every key with a name, in the order of the core's table
    /// (realtime-agent-core/crates/protocol/src/keys.rs): a test there reads this one, and fails
    /// when a key is in one of them only.
    private static let table: [Entry] = [
        .modifier("cmd", 55, .maskCommand),
        .modifier("ctrl", 59, .maskControl),
        .modifier("alt", 58, .maskAlternate),
        .modifier("shift", 56, .maskShift),
        .modifier("fn", 63, .maskSecondaryFn),
        .key("enter", 36),
        .key("tab", 48),
        .key("esc", 53),
        .key("space", 49),
        // The key a Mac keyboard labels delete, which deletes backwards. Elsewhere it is called
        // backspace.
        .key("delete", 51),
        .key("backspace", 51),
        .key("forwarddelete", 117, function),
        .key("up", 126, arrow),
        .key("down", 125, arrow),
        .key("left", 123, arrow),
        .key("right", 124, arrow),
        .key("home", 115, function),
        .key("end", 119, function),
        .key("pageup", 116, function),
        .key("pagedown", 121, function),
        .key("f1", 122, function),
        .key("f2", 120, function),
        .key("f3", 99, function),
        .key("f4", 118, function),
        .key("f5", 96, function),
        .key("f6", 97, function),
        .key("f7", 98, function),
        .key("f8", 100, function),
        .key("f9", 101, function),
        .key("f10", 109, function),
        .key("f11", 103, function),
        .key("f12", 111, function),
        .system("volumeup", 0),
        .system("volumedown", 1),
        .system("mute", 7),
        .system("playpause", 16),
        .system("nexttrack", 17),
        .system("previoustrack", 18),
        .system("brightnessup", 2),
        .system("brightnessdown", 3),
    ]
}
