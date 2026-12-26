import Foundation

/// The prompt that goes to a whisper-like model with a recording.
public enum VoicePrompt {
    /// By language tag, a sentence at the head of the prompt that leads whisper to that language's
    /// script: with Chinese, to simplified characters instead of traditional ones. They are in
    /// `prompt-heads.json` beside this file.
    static let heads: [String: String] = {
        // The file is part of the program; the tests read it.
        try! JSONDecoder().decode([String: String].self, from: Data(PackageResources.prompt_heads_json))
    }()

    /// whisper keeps the last 223 tokens of a prompt and drops the rest from its head, where that
    /// sentence is. A token is at least one byte, so a prompt of this many bytes is kept whole
    /// whatever the tokenizer.
    static let limitBytes = 223

    /// The sentence for `language`, where there is one, then `words` joined by commas: as many as
    /// fit in 223 bytes, whole and in their order, from the first. Nil when that is nothing.
    public static func text(language: String?, words: [String]) -> String? {
        let head = language.flatMap(sentence) ?? ""
        var prompt = head
        for word in words {
            let longer = prompt + (prompt == head ? "" : ", ") + word
            if longer.utf8.count > limitBytes { break }
            prompt = longer
        }
        return prompt.isEmpty ? nil : prompt
    }

    /// The sentence for a language tag such as "zh-CN", which means what "zh-Hans" does.
    private static func sentence(for language: String) -> String? {
        let asked = full(language)
        return heads.first { tag, _ in
            let its = full(tag)
            return its.languageCode == asked.languageCode && its.script == asked.script
        }?.value
    }

    /// The tag with the script its language and region imply: "zh-CN" is "zh-Hans-CN".
    private static func full(_ tag: String) -> Locale.Language {
        Locale.Language(identifier: Locale.Language(identifier: tag).maximalIdentifier)
    }
}
