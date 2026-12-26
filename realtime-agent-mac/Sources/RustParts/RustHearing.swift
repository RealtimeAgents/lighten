import CRaEmbed
import Live
import Overlay
import Shell
import Voice

extension VoiceRules {
    /// The library's (`ra_detector` and `ra_presses` of ra_embed.h).
    public static let library = VoiceRules(detector: { RustDetector() }, presses: { RustPresses(mode: $0) })
}

private final class RustDetector: SpeechDetector {
    /// Nil only for a fault of the library's own. The system takes the app's voice out of what is heard.
    private let detector = ra_detector_new(false)

    deinit { if let detector { ra_detector_free(detector) } }

    func process(_ samples: [Int16], playback: Float) -> [Bool] {
        guard let detector else { return [] }
        // It decides once in 10 ms.
        var changes = [Bool](repeating: false, count: samples.count / 160 + 1)
        let count = ra_detector_process(detector, samples, samples.count, playback, &changes, changes.count)
        return Array(changes[..<count])
    }
}

private final class RustPresses: TalkPresses {
    private let presses: OpaquePointer?

    init(mode: TalkMode) {
        let number: UInt8 =
            switch mode {
            case .hold: 0
            case .tap: 1
            case .holdOrTap: 2
            }
        presses = ra_presses_new(number)
    }

    deinit { if let presses { ra_presses_free(presses) } }

    func down(_ source: TalkSource, atUs: UInt64, liveMuted: Bool?) -> TalkChange? {
        presses.flatMap { TalkChange(rawValue: ra_presses_down($0, number(source), atUs, liveMuted.map { $0 ? 2 : 1 } ?? 0)) }
    }

    func up(_ source: TalkSource, atUs: UInt64) -> TalkChange? {
        presses.flatMap { TalkChange(rawValue: ra_presses_up($0, number(source), atUs)) }
    }

    func ended() {
        if let presses { ra_presses_ended(presses) }
    }

    func holding(atUs: UInt64) -> Bool {
        presses.map { ra_presses_holding($0, atUs) } ?? false
    }

    private func number(_ source: TalkSource) -> UInt8 {
        switch source {
        case .key: 0
        case .bubble: 1
        case .her: 2
        case .phone: 3
        }
    }
}
