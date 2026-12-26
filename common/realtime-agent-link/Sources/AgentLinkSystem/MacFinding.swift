import AgentLink
import Foundation
import Network

/// One way for a phone to find its Mac. It only says where to try: whether what answers there is
/// the Mac shows in the connection's handshake (LinkTLS.swift). A way through a server or a cloud
/// would be one more of these.
public protocol MacFinding: Sendable {
    /// Where the Mac with this `Fingerprint.shortID` may be, each place once it is found, until the
    /// reader has enough; and `LinkFailure.notAllowed` when the system does not let this app look.
    /// Places may follow that: the system says it too while it asks the user for the first time.
    func places(of mac: String) -> AsyncStream<Result<NWEndpoint, LinkFailure>>
}

/// Looks on the network the phone is on, with Bonjour. The Mac calls itself by its short id there;
/// its own name does not go out.
public struct OnThisNetwork: MacFinding {
    /// As the apps' Info.plist files name it too (`NSBonjourServices`).
    public static let service = "_realtime-agent._tcp"

    public init() {}

    /// What the Mac's side announces.
    static func announcement(of mac: String) -> NWListener.Service {
        NWListener.Service(name: mac, type: service)
    }

    public func places(of mac: String) -> AsyncStream<Result<NWEndpoint, LinkFailure>> {
        AsyncStream { found in
            let browser = NWBrowser(for: .bonjour(type: OnThisNetwork.service, domain: nil), using: .tcp)
            browser.browseResultsChangedHandler = { _, changes in
                for case .added(let result) in changes {
                    if case .service(let name, _, _, _) = result.endpoint, name == mac { found.yield(.success(result.endpoint)) }
                }
            }
            browser.stateUpdateHandler = { state in
                switch state {
                case .waiting(.dns(let code)), .failed(.dns(let code)):
                    // The user has not allowed this app to use the local network
                    // (kDNSServiceErr_PolicyDenied, and kDNSServiceErr_NoAuth of older systems).
                    if code == -65570 || code == -65555 { found.yield(.failure(.notAllowed)) }
                default: break
                }
            }
            found.onTermination = { _ in browser.cancel() }
            browser.start(queue: DispatchQueue(label: "io.github.realtimeagents.link.browse"))
        }
    }
}

/// Goes to addresses that are known: those in the QR code, or one the user typed.
public struct AtAddresses: MacFinding {
    private let addresses: [TypedAddress]

    public init(_ addresses: [TypedAddress]) {
        self.addresses = addresses
    }

    public func places(of mac: String) -> AsyncStream<Result<NWEndpoint, LinkFailure>> {
        AsyncStream { found in
            for address in addresses {
                guard let port = NWEndpoint.Port(rawValue: address.port) else { continue }
                found.yield(.success(.hostPort(host: NWEndpoint.Host(address.host), port: port)))
            }
            found.finish()
        }
    }
}
