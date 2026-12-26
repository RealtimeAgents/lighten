import AgentLink
import CryptoKit
import Foundation
import Security

/// What the app keeps, all of it in this phone's keychain and in no backup: the phone's own key, and
/// the Mac it is paired with.
struct Kept: Codable {
    /// The private key (`LinkIdentity`), as CryptoKit writes it.
    var key: Data
    var mac: PairedMac?
    /// Where the Mac was when they were paired, as `TypedAddress` reads it: for a network that does
    /// not let the two find each other.
    var places: [String] = []
    /// The address the user typed, for use away from that network.
    var outside = ""

    init() {
        key = P256.Signing.PrivateKey().rawRepresentation
    }

    private static let item: [CFString: Any] = [
        kSecClass: kSecClassGenericPassword, kSecAttrService: "io.github.realtimeagents.agent.ios", kSecAttrAccount: "link",
    ]

    /// Nil when nothing was kept yet.
    static func load() throws -> Kept? {
        var found: CFTypeRef?
        let status = SecItemCopyMatching(item.merging([kSecReturnData: true]) { $1 } as CFDictionary, &found)
        if status == errSecItemNotFound { return nil }
        guard status == errSecSuccess, let data = found as? Data else { throw KeychainError(status: status) }
        return try JSONDecoder().decode(Kept.self, from: data)
    }

    func save() throws {
        let value: [CFString: Any] = [
            kSecValueData: try JSONEncoder().encode(self), kSecAttrAccessible: kSecAttrAccessibleWhenUnlockedThisDeviceOnly,
        ]
        var status = SecItemUpdate(Kept.item as CFDictionary, value as CFDictionary)
        if status == errSecItemNotFound { status = SecItemAdd(Kept.item.merging(value) { $1 } as CFDictionary, nil) }
        guard status == errSecSuccess else { throw KeychainError(status: status) }
    }
}

struct KeychainError: LocalizedError {
    let status: OSStatus

    var errorDescription: String? {
        let why = SecCopyErrorMessageString(status, nil) as String? ?? "\(status)"
        return String(localized: "This iPhone's keychain does not keep the key: \(why)")
    }
}
