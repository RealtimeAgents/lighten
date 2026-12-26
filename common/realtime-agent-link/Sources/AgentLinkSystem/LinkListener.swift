import AgentLink
import Foundation
import Network

/// The Mac's door on the network: takes connections from phones whose key `admits` lets in, and
/// says on the local network where it is.
@MainActor
public final class LinkListener {
    /// Handshakes that may be under way at once, and how long each may take.
    private static let mostGreeted = 8
    private static let greetingSeconds = 10.0
    /// How long until a port that is taken is tried again.
    private static let retrySeconds = 3.0

    /// Each connection whose handshake is done.
    public var onConnection: ((LinkConnection) -> Void)?
    /// Why it does not listen, in words for the user, or nil once it does.
    public var onProblem: ((String?) -> Void)?
    /// The port it listens on, once it does.
    public private(set) var port: UInt16?

    private let identity: LinkIdentity
    private let wanted: UInt16
    private let announces: Bool
    private let admits: @Sendable (Fingerprint?, _ toPair: Bool) -> Bool
    private var listener: NWListener?
    private var greeted: [ObjectIdentifier: NWConnection] = [:]
    private var isStopped = false

    /// - Parameters:
    ///   - port: 0 takes a free one.
    ///   - announces: whether it says on the local network where it is (`OnThisNetwork`).
    ///   - admits: asked in the middle of each handshake, on a queue of its own.
    public init(
        identity: LinkIdentity, port: UInt16, announces: Bool = true,
        admits: @escaping @Sendable (Fingerprint?, _ toPair: Bool) -> Bool
    ) {
        self.identity = identity
        wanted = port
        self.announces = announces
        self.admits = admits
    }

    public func start() {
        let parameters = LinkTLS.parameters(
            identity, offers: [LinkTLS.session, LinkTLS.pairing], dialing: false, admits: admits)
        parameters.allowLocalEndpointReuse = true
        guard let listener = try? NWListener(using: parameters, on: NWEndpoint.Port(rawValue: wanted) ?? .any) else {
            return failed("Port \(wanted) cannot be used.")
        }
        if announces { listener.service = OnThisNetwork.announcement(of: identity.fingerprint.shortID) }
        listener.newConnectionHandler = { [weak self] connection in
            MainActor.assumeIsolated {
                if let self { self.greet(connection) } else { connection.cancel() }
            }
        }
        listener.stateUpdateHandler = { [weak self, weak listener] state in
            MainActor.assumeIsolated {
                guard let self, let listener, listener === self.listener else { return }
                switch state {
                case .ready:
                    self.port = listener.port?.rawValue
                    self.onProblem?(nil)
                case .waiting(let error), .failed(let error):
                    listener.cancel()
                    self.listener = nil
                    self.failed(
                        error == .posix(.EADDRINUSE)
                            ? "Port \(self.wanted) is used by another app." : error.localizedDescription)
                default: break
                }
            }
        }
        self.listener = listener
        listener.start(queue: .main)
    }

    /// Listens no more. The connections that were handed on are their owner's to end.
    public func stop() {
        listener?.cancel()
        listener = nil
        port = nil
        isStopped = true
        for connection in greeted.values { connection.cancel() }
        greeted = [:]
    }

    private func failed(_ why: String) {
        port = nil
        onProblem?(why)
        DispatchQueue.main.asyncAfter(deadline: .now() + LinkListener.retrySeconds) { [weak self] in
            MainActor.assumeIsolated {
                guard let self, !self.isStopped, self.listener == nil else { return }
                self.start()
            }
        }
    }

    /// Waits for the end of the connection's handshake.
    private func greet(_ connection: NWConnection) {
        guard greeted.count < LinkListener.mostGreeted else { return connection.cancel() }
        let id = ObjectIdentifier(connection)
        greeted[id] = connection
        connection.stateUpdateHandler = { [weak self, weak connection] state in
            MainActor.assumeIsolated {
                guard let self, let connection else { return }
                switch state {
                case .ready:
                    self.greeted[id] = nil
                    guard let peer = LinkTLS.peer(connection), let onConnection = self.onConnection else { return connection.cancel() }
                    onConnection(LinkConnection(connection, peer, limits: .greeting))
                case .failed, .waiting:
                    self.greeted[id] = nil
                    connection.cancel()
                case .cancelled: self.greeted[id] = nil
                default: break
                }
            }
        }
        connection.start(queue: .main)
        DispatchQueue.main.asyncAfter(deadline: .now() + LinkListener.greetingSeconds) { [weak self] in
            MainActor.assumeIsolated { self?.greeted[id]?.cancel() }
        }
    }
}
