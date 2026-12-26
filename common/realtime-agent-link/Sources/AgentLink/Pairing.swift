import Foundation

/// Crockford's base32, in which codes are shown and typed: no I, L, O or U, and whoever types one
/// of the first three means 1, 1 or 0.
enum Base32 {
    static let digits = Array("0123456789ABCDEFGHJKMNPQRSTVWXYZ")

    /// The bytes' bits, five to a character; the bytes must come out even.
    static func text(_ bytes: Data) -> String {
        var text = ""
        var held: UInt32 = 0
        var bits = 0
        for byte in bytes {
            held = held << 8 | UInt32(byte)
            bits += 8
            while bits >= 5 {
                bits -= 5
                text.append(digits[Int(held >> bits) & 31])
            }
            held &= (1 << bits) - 1
        }
        return text
    }

    /// What was typed as it would have been shown: spaces and dashes left out, small letters made
    /// capital. Nil when something in it is no digit of this.
    static func cleaned(_ typed: String) -> String? {
        var text = ""
        for character in typed.uppercased() where !character.isWhitespace && character != "-" {
            switch character {
            case "I", "L": text.append("1")
            case "O": text.append("0")
            default:
                guard digits.contains(character) else { return nil }
                text.append(character)
            }
        }
        return text
    }
}

/// A side's identity: the SHA-256 of its public key (`LinkIdentity`), which the other keeps when
/// they are paired and looks for in every connection.
public typealias Fingerprint = Data

extension Fingerprint {
    /// The first 80 bits as 16 characters: how a Mac is called on the network, and what a phone
    /// that only has the code goes by. Making another key with the same ones takes 2^80 tries.
    public var shortID: String { Base32.text(prefix(10)) }
}

/// What the Mac shows to pair a phone, as a QR code and as 24 characters to type: which Mac it is,
/// and a secret for one phone. The phone looks at the Mac's key before it sends the secret.
public struct PairingCode: Equatable, Sendable {
    /// The Mac's `Fingerprint.shortID`.
    public let mac: String
    /// 40 random bits as 8 characters.
    public let secret: String

    public init(mac: Fingerprint) {
        self.mac = mac.shortID
        var random = SystemRandomNumberGenerator()
        secret = Base32.text(Data((0..<5).map { _ in UInt8.random(in: .min ... .max, using: &random) }))
    }

    /// The code as it was typed; nil when it is none.
    public init?(typed: String) {
        guard let text = Base32.cleaned(typed), text.count == 24 else { return nil }
        mac = String(text.prefix(16))
        secret = String(text.suffix(8))
    }

    /// The code as it is shown: six groups of four.
    public var text: String {
        let all = Array(mac + secret)
        return stride(from: 0, to: all.count, by: 4).map { String(all[$0..<($0 + 4)]) }.joined(separator: " ")
    }
}

/// What the QR code holds: a link with the code and where the Mac can be reached, for a network
/// that does not let the two find each other.
public struct PairingLink: Equatable, Sendable {
    public static let scheme = "realtime-agent"

    public var code: PairingCode
    /// The Mac's addresses on its networks, as numbers.
    public var addresses: [String]
    public var port: UInt16

    public init(code: PairingCode, addresses: [String], port: UInt16) {
        self.code = code
        self.addresses = addresses
        self.port = port
    }

    /// The link as it was scanned; nil when it is none of these.
    public init?(url: String) {
        guard let parts = URLComponents(string: url), parts.scheme == PairingLink.scheme, parts.host == "pair",
            let items = parts.queryItems,
            let code = items.first(where: { $0.name == "code" })?.value.flatMap({ PairingCode(typed: $0) }),
            let port = items.first(where: { $0.name == "port" })?.value.flatMap({ UInt16($0) })
        else { return nil }
        self.init(code: code, addresses: items.filter { $0.name == "at" }.prefix(8).compactMap(\.value), port: port)
    }

    public var url: String {
        var parts = URLComponents()
        parts.scheme = PairingLink.scheme
        parts.host = "pair"
        parts.queryItems =
            [URLQueryItem(name: "code", value: code.mac + code.secret), URLQueryItem(name: "port", value: "\(port)")]
            + addresses.map { URLQueryItem(name: "at", value: $0) }
        return parts.string!
    }
}

/// Where a Mac is, as the user typed it: a name or an address, and a port when it is not the usual.
public struct TypedAddress: Equatable, Sendable {
    public static let usualPort: UInt16 = 47600

    public var host: String
    public var port: UInt16

    public init(host: String, port: UInt16 = TypedAddress.usualPort) {
        self.host = host
        self.port = port
    }

    /// As `init(typed:)` reads it.
    public var typed: String { host.contains(":") ? "[\(host)]:\(port)" : "\(host):\(port)" }

    /// Like "100.64.0.7", "mac.example.net:5000", "fd7a::1" or "[fd7a::1]:5000"; nil when it is none.
    public init?(typed: String) {
        var host = typed.trimmingCharacters(in: .whitespacesAndNewlines)
        var port = TypedAddress.usualPort
        // A colon before a port, and not one of an IPv6 address.
        if let colon = host.lastIndex(of: ":"), host[..<colon].last == "]" || !host[..<colon].contains(":") {
            guard let typed = UInt16(host[host.index(after: colon)...]), typed > 0 else { return nil }
            port = typed
            host = String(host[..<colon])
        }
        if host.hasPrefix("["), host.hasSuffix("]") { host = String(host.dropFirst().dropLast()) }
        guard !host.isEmpty, host.allSatisfy({ $0.isLetter || $0.isNumber || ".-:%_".contains($0) }) else { return nil }
        self.init(host: host, port: port)
    }
}
