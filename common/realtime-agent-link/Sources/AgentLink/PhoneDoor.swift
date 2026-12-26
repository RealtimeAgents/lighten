import Foundation

/// A phone the Mac lets in.
public struct PairedPhone: Codable, Equatable, Sendable {
    public let fingerprint: Fingerprint
    /// As the Mac lists it: what the phone calls itself, with a number when another is called so.
    public let name: String
    public let paired: Date

    public init(fingerprint: Fingerprint, name: String, paired: Date) {
        self.fingerprint = fingerprint
        self.name = name
        self.paired = paired
    }
}

/// Who may come in: the phones that are paired, always, and while a code is shown one more, to be
/// paired. Plain values: whoever holds it keeps the list and asks from one thread at a time.
public struct PhoneDoor: Sendable {
    /// A code is good for this long, and for this many wrong tries.
    public static let codeSeconds = 300.0
    public static let tries = 5

    public private(set) var phones: [PairedPhone]
    public private(set) var code: PairingCode?
    private var codeUntil = Date.distantPast
    private var triesLeft = 0

    public init(phones: [PairedPhone]) {
        self.phones = phones
    }

    public func phone(_ fingerprint: Fingerprint?) -> PairedPhone? {
        phones.first { $0.fingerprint == fingerprint }
    }

    /// Whether to go on with a connection whose key is this, asked in the middle of its handshake:
    /// one refused here has been told nothing.
    public func admits(_ fingerprint: Fingerprint?, toPair: Bool, now: Date) -> Bool {
        guard let fingerprint else { return false }
        return toPair ? code != nil && now < codeUntil : phone(fingerprint) != nil
    }

    /// Shows a new code; the one before it is no good any more.
    public mutating func show(_ code: PairingCode, now: Date) {
        self.code = code
        codeUntil = now + PhoneDoor.codeSeconds
        triesLeft = PhoneDoor.tries
    }

    public mutating func hideCode() {
        code = nil
    }

    /// When the code shown is no good any more.
    public var codeEnds: Date? { code == nil ? nil : codeUntil }

    /// A phone with this key says the code's secret. The right one makes it a paired phone and
    /// ends the code; a phone that was paired already keeps one place in the list.
    public mutating func pair(_ request: PairRequest, _ fingerprint: Fingerprint, now: Date) -> Result<PairedPhone, PairRefused> {
        guard let code, now < codeUntil else {
            hideCode()
            return .failure(PairRefused(why: .over))
        }
        guard Base32.cleaned(request.secret) == code.secret else {
            triesLeft -= 1
            if triesLeft == 0 { hideCode() }
            return .failure(PairRefused(why: .wrong))
        }
        hideCode()
        phones.removeAll { $0.fingerprint == fingerprint }
        let phone = PairedPhone(fingerprint: fingerprint, name: freeName(request.name), paired: now)
        phones.append(phone)
        return .success(phone)
    }

    public mutating func remove(_ fingerprint: Fingerprint) {
        phones.removeAll { $0.fingerprint == fingerprint }
    }

    /// The name on one line and not long, since the phone chose it, and one no other phone has.
    private func freeName(_ asked: String) -> String {
        let line = String(asked.unicodeScalars.filter { !$0.properties.isDefaultIgnorableCodePoint && $0.properties.generalCategory != .control })
        let short = String(line.trimmingCharacters(in: .whitespaces).prefix(40))
        let name = short.isEmpty ? "Phone" : short
        let taken = Set(phones.map(\.name))
        return taken.contains(name) ? (2...).lazy.map { "\(name) \($0)" }.first { !taken.contains($0) }! : name
    }
}

public struct PairRefused: Error, Equatable {
    public let why: PairRefusal
}
