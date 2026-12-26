import Foundation
import NaturalLanguage

/// Chinese in the characters the user reads: a speech model writes simplified ones or traditional ones
/// from one sentence to the next. The other systems' `chinese.rs`.
public enum ChineseScript: String, Sendable {
    case simplified, traditional

    /// `told` is the language the user set (`voice.language`), `spoken` those they speak: the first that
    /// is Chinese says it, "zh-Hant" for traditional characters.
    public init(told: String?, spoken: [String]) {
        let chinese = ([told].compactMap { $0 } + spoken).first { ChineseScript.full($0).languageCode == .chinese }
        self = chinese.map(ChineseScript.full)?.script == .hanTraditional ? .traditional : .simplified
    }

    /// `text` in these characters where it is Chinese by `language`, which is the one that was heard, or by
    /// the text itself for a server that does not say; anything else, Japanese above all, stays as it is.
    /// The system's conversion goes by words, not by characters: 乾淨 becomes 干净 and 乾坤 stays.
    public func write(_ text: String, in language: String?) -> String {
        let language = language ?? NLLanguageRecognizer.dominantLanguage(for: text)?.rawValue
        guard let language, ChineseScript.full(language).languageCode == .chinese else { return text }
        let simplified = text.applyingTransform(StringTransform("Hant-Hans"), reverse: false) ?? text
        switch self {
        case .simplified: return simplified
        // In traditional ones already: a second time would make 后 of an empress 後.
        case .traditional where simplified != text: return text
        case .traditional: return text.applyingTransform(StringTransform("Hans-Hant"), reverse: false) ?? text
        }
    }

    /// The tag with the script its language and region imply: "zh" is "zh-Hans-CN", "zh-TW" is
    /// "zh-Hant-TW".
    private static func full(_ tag: String) -> Locale.Language {
        Locale.Language(identifier: Locale.Language(identifier: tag).maximalIdentifier)
    }
}
