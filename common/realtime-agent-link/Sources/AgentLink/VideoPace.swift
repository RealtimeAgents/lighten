/// When the Mac encodes the next picture of its screen for the phone, and how many bits a second it
/// may take. The phone says back each frame that it has shown. While `mostOnTheWay` have not come
/// back nothing is encoded, and then it is the newest picture's turn; so a slow network shows fewer
/// pictures, but not old ones, and none is thrown away once it is encoded, which the ones after it
/// would need.
public struct VideoPace: Sendable {
    public static let mostOnTheWay = 3
    public static let bitsPerSecond = 400_000...12_000_000
    public static let firstBitsPerSecond = 4_000_000
    /// How often the bits are looked at again.
    static let window = 1.0

    /// The frames sent and not said back.
    private var onTheWay: [UInt32] = []
    private var windowStart: Double
    /// Whether a picture had to wait for one that was on its way, since `windowStart`, and whether
    /// one was sent at all.
    private var waited = false
    private var sentAny = false
    public private(set) var bitsPerSecond = VideoPace.firstBitsPerSecond

    /// Times are seconds on any clock that only goes forward.
    public init(now: Double) {
        windowStart = now
    }

    /// Whether the picture that is there now may be encoded.
    public mutating func mayEncode() -> Bool {
        guard onTheWay.count >= VideoPace.mostOnTheWay else { return true }
        waited = true
        return false
    }

    public mutating func sent(_ number: UInt32) {
        onTheWay.append(number)
        sentAny = true
    }

    /// The phone has shown this frame, so those before it too.
    public mutating func seen(_ number: UInt32) {
        onTheWay.removeAll { $0 <= number }
    }

    /// The bits a second from now on, when they change: fewer after a second in which a picture had
    /// to wait, more after one in which pictures went and none had to.
    public mutating func newRate(now: Double) -> Int? {
        guard now - windowStart >= VideoPace.window else { return nil }
        let (waited, sentAny) = (waited, sentAny)
        windowStart = now
        self.waited = false
        self.sentAny = false
        guard sentAny || waited else { return nil }
        let wanted = waited ? bitsPerSecond * 7 / 10 : bitsPerSecond * 12 / 10
        let rate = min(max(wanted, VideoPace.bitsPerSecond.lowerBound), VideoPace.bitsPerSecond.upperBound)
        guard rate != bitsPerSecond else { return nil }
        bitsPerSecond = rate
        return rate
    }
}
