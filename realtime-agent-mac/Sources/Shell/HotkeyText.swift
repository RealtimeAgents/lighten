// Hot keys as text, the way the configuration file's `hotkeys` and the setup page write them:
// modifiers, then one key, joined by `+`, all lower case ("control+shift+space";
// docs/code/bridge.md lists the names).

import AppKit
import Carbon.HIToolbox
import Overlay
import ShellProtocol

public enum HotkeyText {
    private static let modifiers: [(name: String, modifier: HotkeyCombo.Modifiers)] = [
        ("control", .control), ("option", .option), ("shift", .shift), ("command", .command),
    ]

    /// The combination `text` names. Throws `ShellError` saying why when it is not a hot key: at
    /// least one modifier and exactly one key, each by a name this type knows.
    public static func combo(_ text: String) throws -> HotkeyCombo {
        var held: HotkeyCombo.Modifiers = []
        var key: Int?
        for part in text.split(separator: "+", omittingEmptySubsequences: false).map(String.init) {
            if let modifier = modifiers.first(where: { $0.name == part }) {
                held.insert(modifier.modifier)
            } else if let code = HotkeyCombo.keys[part], key == nil {
                key = code
            } else {
                throw ShellError(.words("hotkey.no_key", ["keys": text, "part": part]))
            }
        }
        guard let key, !held.isEmpty else {
            throw ShellError(.words("hotkey.no_modifier", ["keys": text]))
        }
        return HotkeyCombo(keyCode: UInt32(key), modifiers: held)
    }

    /// The text of `combo`, as `combo(_:)` reads it.
    public static func text(_ combo: HotkeyCombo) -> String {
        let held = modifiers.filter { combo.modifiers.contains($0.modifier) }.map(\.name)
        let key = HotkeyCombo.keys.first { $0.value == Int(combo.keyCode) }?.key ?? "\(combo.keyCode)"
        return (held + [key]).joined(separator: "+")
    }

    /// `combo` as a menu writes it beside a row; nil for a key that has no character there.
    public static func menuKey(_ combo: HotkeyCombo) -> MenuKey? {
        guard let name = HotkeyCombo.keys.first(where: { $0.value == Int(combo.keyCode) })?.key,
            let character = name.count == 1 ? name : menuCharacters[name]
        else { return nil }
        var held: NSEvent.ModifierFlags = []
        if combo.modifiers.contains(.control) { held.insert(.control) }
        if combo.modifiers.contains(.option) { held.insert(.option) }
        if combo.modifiers.contains(.shift) { held.insert(.shift) }
        if combo.modifiers.contains(.command) { held.insert(.command) }
        return MenuKey(character: character, held: held)
    }

    private static let menuCharacters: [String: String] = {
        var characters = [
            "space": " ", "return": "\r", "tab": "\t", "period": ".", "comma": ",", "slash": "/", "backslash": "\\",
            "semicolon": ";", "quote": "'", "minus": "-", "equal": "=", "bracketleft": "[", "bracketright": "]",
            "backquote": "`",
        ]
        let arrows = [
            "up": NSUpArrowFunctionKey, "down": NSDownArrowFunctionKey, "left": NSLeftArrowFunctionKey,
            "right": NSRightArrowFunctionKey,
        ]
        let functions = (1...20).map { ("f\($0)", NSF1FunctionKey + $0 - 1) }
        for (name, code) in arrows.merging(functions, uniquingKeysWith: { first, _ in first }) {
            characters[name] = UnicodeScalar(code).map { String($0) }
        }
        return characters
    }()

    /// The hot keys there are, from the keys of each by its name (`Pages.start`, which has checked them).
    /// Throws `ShellError` naming the one with a key this Mac's list has not.
    public static func bindings(_ keys: [String: String]) throws -> [HotkeyBinding] {
        try HotkeyName.allCases.compactMap { name in
            guard let text = keys[name.rawValue] else { return nil }
            do {
                return HotkeyBinding(name: name, combo: try combo(text))
            } catch {
                throw ShellError(.words("hotkey.in_file", ["name": name.rawValue, "why": Wording(error)]))
            }
        }
    }
}
