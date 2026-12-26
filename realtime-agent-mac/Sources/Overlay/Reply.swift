import ShellProtocol

/// How long the reply under the pill is there: until a while after its last piece. What it says is the rules'
/// (`OverlayState.line`). Times are on the session's clock.
public struct ReplyModel: Sendable {
    private let lingerUs: Micros
    private let fadeUs: Micros
    private var lastPieceUs: Micros = 0

    /// What it says now; nil before the first reply.
    public private(set) var shown: String?

    /// A reply stays for `lingerUs` after its last piece and then fades over `fadeUs`.
    public init(lingerUs: Micros, fadeUs: Micros) {
        self.lingerUs = lingerUs
        self.fadeUs = fadeUs
    }

    /// A reply came, or a piece of the one on show; this is all it says now.
    public mutating func show(_ line: String, atUs: Micros) {
        shown = line
        lastPieceUs = atUs
    }

    /// How visible the reply is at `atUs`: 1 while it stays, falling to 0 over the fade, 0 after
    /// that and when there is none.
    public func opacity(atUs: Micros) -> Double {
        guard shown != nil else { return 0 }
        let fadeStart = lastPieceUs + lingerUs
        if atUs <= fadeStart { return 1 }
        if atUs >= fadeStart + fadeUs { return 0 }
        return 1 - Double(atUs - fadeStart) / Double(fadeUs)
    }
}
