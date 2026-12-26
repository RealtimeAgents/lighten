import AgentLink
import CSecIdentity
import CryptoKit
import Foundation
import Security

/// One side's key, by which the other knows it, with the certificate that carries it through TLS.
/// The key is what is kept; the certificate is made anew each time, says nothing about whose it is,
/// and nobody looks at anything in it but the key.
public struct LinkIdentity: @unchecked Sendable {
    public let key: P256.Signing.PrivateKey
    public let fingerprint: Fingerprint
    let tls: sec_identity_t

    /// Nil when the system does not take the key.
    public init?(key: P256.Signing.PrivateKey) {
        guard let der = try? LinkIdentity.certificate(key), let certificate = SecCertificateCreateWithData(nil, der as CFData),
            let secret = SecKeyCreateWithData(
                key.x963Representation as CFData,
                [
                    kSecAttrKeyType: kSecAttrKeyTypeECSECPrimeRandom, kSecAttrKeyClass: kSecAttrKeyClassPrivate,
                    kSecAttrKeySizeInBits: 256,
                ] as [CFString: Any] as CFDictionary, nil),
            let identity = RAIdentityCreate(certificate, secret), let tls = sec_identity_create(identity)
        else { return nil }
        self.key = key
        self.tls = tls
        fingerprint = LinkIdentity.fingerprint(key.publicKey)
    }

    /// The SHA-256 of the key as certificates carry it (SubjectPublicKeyInfo).
    static func fingerprint(_ key: P256.Signing.PublicKey) -> Fingerprint {
        Data(SHA256.hash(data: key.derRepresentation))
    }

    /// The same for the key of a certificate that came from the other side; nil when it is of
    /// another kind.
    static func fingerprint(_ certificate: SecCertificate) -> Fingerprint? {
        guard let key = SecCertificateCopyKey(certificate), let point = SecKeyCopyExternalRepresentation(key, nil),
            let known = try? P256.Signing.PublicKey(x963Representation: point as Data)
        else { return nil }
        return fingerprint(known)
    }

    /// A certificate signed by its own key: version 3, a random serial number and a random name,
    /// good from 2026 to the last date there is.
    private static func certificate(_ key: P256.Signing.PrivateKey) throws -> Data {
        var random = SystemRandomNumberGenerator()
        // Positive, and without a zero in front.
        let serial = [UInt8.random(in: 1...0x7F, using: &random)] + (0..<15).map { _ in UInt8.random(in: 0...0xFF, using: &random) }
        let called = String(UInt64.random(in: 0...UInt64.max, using: &random), radix: 16)
        let name = DER.sequence(
            DER.value(0x31, DER.sequence(DER.commonName, DER.value(0x0C, Array(called.utf8)))))
        let algorithm = DER.sequence(DER.ecdsaWithSHA256)
        let signed = DER.sequence(
            DER.value(0xA0, DER.value(0x02, [2])), DER.value(0x02, serial), algorithm, name,
            DER.sequence(DER.value(0x17, Array("260101000000Z".utf8)), DER.value(0x18, Array("99991231235959Z".utf8))),
            name, Array(key.publicKey.derRepresentation))
        let signature = try key.signature(for: Data(signed)).derRepresentation
        return Data(DER.sequence(signed, algorithm, DER.value(0x03, [0] + Array(signature))))
    }
}

/// As much of the encoding of certificates as that one needs.
private enum DER {
    static let ecdsaWithSHA256 = value(0x06, [0x2A, 0x86, 0x48, 0xCE, 0x3D, 0x04, 0x03, 0x02])  // 1.2.840.10045.4.3.2
    static let commonName = value(0x06, [0x55, 0x04, 0x03])  // 2.5.4.3

    static func value(_ tag: UInt8, _ content: [UInt8]) -> [UInt8] {
        let count = content.count
        // The longest thing here is the certificate, of some 300 bytes.
        let length: [UInt8] =
            count < 0x80 ? [UInt8(count)] : count < 0x100 ? [0x81, UInt8(count)] : [0x82, UInt8(count >> 8), UInt8(count & 0xFF)]
        return [tag] + length + content
    }

    static func sequence(_ parts: [UInt8]...) -> [UInt8] { value(0x30, parts.flatMap { $0 }) }
}
