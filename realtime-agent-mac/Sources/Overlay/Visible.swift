// The text of a question before an action, with nothing in it left unseen: the user agrees to
// what they can see. A line break, a tab and any other character that shows as nothing gets a
// mark. The card's page follows the same rule (realtime-agent-ui/src/visible.ts). What is typed or
// sent stays as it is.

import Foundation
import ShellProtocol

public enum VisibleText {
    /// Letters that join, or stack on, the next one unless a joiner says otherwise.
    private static let joining =
        "\\p{scx=Arab}\\p{scx=Syrc}\\p{scx=Mong}\\p{scx=Nkoo}\\p{scx=Deva}\\p{scx=Beng}\\p{scx=Guru}\\p{scx=Gujr}\\p{scx=Orya}\\p{scx=Taml}\\p{scx=Telu}\\p{scx=Knda}\\p{scx=Mlym}\\p{scx=Sinh}\\p{scx=Khmr}\\p{scx=Mymr}"
    private static let rightToLeft = "\\p{scx=Hebr}\\p{scx=Arab}\\p{scx=Syrc}\\p{scx=Thaa}\\p{scx=Nkoo}"

    /// Where a character that shows as nothing is part of ordinary writing.
    private static let ordinary = [
        // Emoji joined into one, in color, in a key cap, and a flag spelled out in tags (Scotland's).
        "(?<=\\p{Extended_Pictographic}[\u{FE0F}\\p{Emoji_Modifier}]?)\u{200D}(?=\\p{Extended_Pictographic})",
        "(?<=\\p{Extended_Pictographic})[\u{FE0E}\u{FE0F}]",
        "(?<=[0-9#*])\u{FE0F}(?=\u{20E3})",
        "(?<=\u{1F3F4})[\u{E0030}-\u{E0039}\u{E0061}-\u{E007A}]{3,6}\u{E007F}",
        // The variant of a character.
        "(?<=[\\p{scx=Hani}\\p{scx=Mymr}])[\u{FE00}-\u{FE0F}\u{E0100}-\u{E01EF}]",
        "(?<=\\p{scx=Mong})(?<!\\p{P})[\u{180B}-\u{180F}]",
        "(?<=[\(joining)])(?<!\\p{P})[\u{200C}\u{200D}]",
        // Where a line may break in writing without spaces.
        "(?<=[\\p{scx=Khmr}\\p{scx=Thai}\\p{scx=Laoo}\\p{scx=Mymr}])\u{200B}",
        // The side a mark beside right-to-left words is on.
        "(?<=[\(rightToLeft)][\\p{P}\\p{Zs}]{0,3})[\u{200E}\u{200F}\u{061C}]|[\u{200E}\u{200F}\u{061C}](?=[\(rightToLeft)])",
    ]

    /// Group 1 is a character to mark; a match without it is ordinary.
    private static let unseen = try! NSRegularExpression(
        pattern: ordinary.joined(separator: "|")
            + "|(\r\n|[\\p{Cc}\\p{Zl}\\p{Zp}\\p{Default_Ignorable_Code_Point}\u{FFF9}-\u{FFFB}])")

    private static func mark(_ unseen: String) -> String {
        let code = unseen.unicodeScalars.first!.value
        switch code {
        case 0x0A...0x0D, 0x85, 0x2028, 0x2029: return "↵ "
        case 0x09: return "⇥"
        default: return String(format: "[U+%04X]", code)
        }
    }

    /// The text as it is shown, one part for each of its characters.
    private static func parts(_ text: String) -> [String] {
        // Not as an NSString: made from a string, it lacks a mark U+FEFF at its beginning, and every
        // range is one off.
        let whole = Array(text.utf16)
        func part(_ range: Range<Int>) -> String { String(decoding: whole[range], as: UTF16.self) }
        var all: [String] = []
        var from = 0
        func plain(to end: Int) {
            all += part(from..<end).map { String($0) }
        }
        for match in unseen.matches(in: text, range: NSRange(location: 0, length: whole.count)) {
            let found = match.range(at: 1)
            guard let found = Range(found) else { continue }
            plain(to: found.lowerBound)
            all.append(mark(part(found)))
            from = found.upperBound
        }
        plain(to: whole.count)
        return all
    }

    /// How much of a question is shown, in Latin letters; a wide character, as Chinese ones are,
    /// takes two.
    private static let room = 320

    /// The question to the user: what fits, and how many characters are left out.
    public static func question(_ text: String) -> String {
        let all = parts(text)
        var taken = 0
        let end = all.firstIndex { part in
            taken += part.unicodeScalars.first!.value >= 0x1100 ? 2 : part.hasPrefix("[U+") ? part.count : 1
            return taken > room
        }
        guard let end else { return all.joined() }
        return all[..<end].joined() + Wording.words("text.not_shown", ["count": all.count - end]).shown
    }
}
