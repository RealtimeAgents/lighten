import AgentLink
import Foundation
import Network
import Security

/// The connection's TLS: version 1.3, both sides with a certificate, and each looks only whether
/// the other's key is the one it knows. That is asked in the middle of the handshake, so whoever is
/// refused has seen nothing of the app's.
enum LinkTLS {
    /// What a connection is for, told in its handshake: to be used, or to pair.
    static let session = "ra-link/1"
    static let pairing = "ra-pair/1"

    /// `admits` gets the other side's key, nil when it is of a kind no one here has, and whether the
    /// connection is to pair. It is asked on a queue of its own and must answer at once.
    static func parameters(
        _ identity: LinkIdentity, offers protocols: [String], dialing: Bool,
        admits: @escaping @Sendable (Fingerprint?, _ toPair: Bool) -> Bool
    ) -> NWParameters {
        let tls = NWProtocolTLS.Options()
        let options = tls.securityProtocolOptions
        sec_protocol_options_set_min_tls_protocol_version(options, .TLSv13)
        sec_protocol_options_set_max_tls_protocol_version(options, .TLSv13)
        sec_protocol_options_set_local_identity(options, identity.tls)
        // A session taken up again would skip the certificate, and with it the look at the list.
        sec_protocol_options_set_tls_tickets_enabled(options, false)
        sec_protocol_options_set_tls_resumption_enabled(options, false)
        for name in protocols { sec_protocol_options_add_tls_application_protocol(options, name) }
        if dialing {
            // The same for every Mac: the name goes over the network in the clear.
            sec_protocol_options_set_tls_server_name(options, "realtime-agent")
        } else {
            sec_protocol_options_set_peer_authentication_required(options, true)
        }
        sec_protocol_options_set_verify_block(
            options,
            { metadata, _, answer in
                // The system's own judgement of the certificate is not asked for: it might look for
                // its issuer on the network.
                answer(admits(fingerprint(metadata), applicationProtocol(metadata) == pairing))
            }, DispatchQueue(label: "io.github.realtimeagents.link.verify"))

        let tcp = NWProtocolTCP.Options()
        tcp.noDelay = true
        // A side that went away without a word is noticed after some ten seconds.
        tcp.enableKeepalive = true
        tcp.keepaliveIdle = 5
        tcp.keepaliveInterval = 2
        tcp.keepaliveCount = 3
        tcp.connectionDropTime = 15
        if dialing { tcp.connectionTimeout = 10 }
        let parameters = NWParameters(tls: tls, tcp: tcp)
        parameters.serviceClass = .interactiveVideo
        return parameters
    }

    /// Of a connection that is ready: the other side's key, and whether it is to pair.
    static func peer(_ connection: NWConnection) -> (fingerprint: Fingerprint, toPair: Bool)? {
        guard let tls = connection.metadata(definition: NWProtocolTLS.definition) as? NWProtocolTLS.Metadata,
            let fingerprint = fingerprint(tls.securityProtocolMetadata)
        else { return nil }
        return (fingerprint, applicationProtocol(tls.securityProtocolMetadata) == pairing)
    }

    private static func fingerprint(_ metadata: sec_protocol_metadata_t) -> Fingerprint? {
        var own: SecCertificate?
        _ = sec_protocol_metadata_access_peer_certificate_chain(metadata) { certificate in
            // The first is the other side's own.
            if own == nil { own = sec_certificate_copy_ref(certificate).takeRetainedValue() }
        }
        return own.flatMap { LinkIdentity.fingerprint($0) }
    }

    private static func applicationProtocol(_ metadata: sec_protocol_metadata_t) -> String? {
        sec_protocol_metadata_get_negotiated_protocol(metadata).map { String(cString: $0) }
    }
}
