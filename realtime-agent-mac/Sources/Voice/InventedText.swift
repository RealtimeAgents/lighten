// Drops what whisper writes over silence, and the prompt it repeats back. The Chinese phrases are the
// subtitle credits whisper learned from video subtitles. A text with sound marks is noise when nothing
// with a letter or a digit is left once they are taken out.

import Foundation

/// The texts whisper-like models write over silence or noise, which nobody said. The app's own are
/// in `invented-text.json` beside this file, by language; the configuration's `voice.invented`
/// adds to them.
public struct InventedText: Equatable, Sendable {
    /// Whole texts, compared without case, spaces, punctuation or symbols, and in simplified
    /// characters.
    private var phrases: Set<String>

    private static let standard: Set<String> = {
        // The file is part of the program; the tests read it.
        let file = try! JSONDecoder().decode([String: [String]].self, from: Data(PackageResources.invented_text_json))
        return Set(file.values.joined().map(plain))
    }()

    public init(adding more: [String] = []) {
        // One of signs alone would be every text of signs alone, which `isInvented` drops anyway.
        phrases = InventedText.standard.union(more.map(InventedText.plain))
    }

    /// A sound mark: what a model writes for a sound that is not speech, in brackets of either
    /// width, between stars, or as notes: "[Music]", "(coughing)", "*sounds of pain*" (with one star or several), "【音乐】", "♪".
    private static let mark = try! NSRegularExpression(
        pattern: #"\[[^\]]*\]|\([^)]*\)|\*+[^*]*\*+|（[^）]*）|【[^】]*】|[♪♫]+"#)

    /// Whether `text` is one of those, or nothing but sound marks and punctuation, or the prompt
    /// the model was given: all of it, or a sentence that leads to a script at its head
    /// (`VoicePrompt.heads`). Words beside a mark are what somebody said.
    public func isInvented(_ text: String, prompt: String?) -> Bool {
        let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        if trimmed.isEmpty { return false }
        let words = InventedText.mark.stringByReplacingMatches(
            in: trimmed, range: NSRange(trimmed.startIndex..., in: trimmed), withTemplate: " ")
        if !words.unicodeScalars.contains(where: { CharacterSet.alphanumerics.contains($0) }) { return true }
        // Without its marks: "[Music] Thank you." is the phrase written over silence too.
        let said = InventedText.plain(words)
        if phrases.contains(said) { return true }
        guard let prompt else { return false }
        return ([prompt] + VoicePrompt.heads.values).contains { said == InventedText.plain($0) }
    }

    /// Lower case, simplified characters, without spaces, punctuation or symbols.
    private static func plain(_ text: String) -> String {
        let simplified = text.applyingTransform(StringTransform("Hant-Hans"), reverse: false) ?? text
        let kept = simplified.lowercased().unicodeScalars.filter {
            !CharacterSet.whitespacesAndNewlines.contains($0) && !CharacterSet.punctuationCharacters.contains($0)
                && !CharacterSet.symbols.contains($0)
        }
        return String(String.UnicodeScalarView(kept))
    }
}
