import AgentLink
import Foundation
import Network

/// A connection whose other end is known: records both ways, on the main queue. The Mac and the
/// phone use the same.
@MainActor
public final class LinkConnection: PhoneConnection {
    public let fingerprint: Fingerprint
    public let isToPair: Bool
    /// Reading begins once this is set, so that nothing that comes early is lost.
    public var onRecord: ((Record) -> Void)? {
        didSet {
            guard !isReading, onRecord != nil else { return }
            isReading = true
            read()
        }
    }
    /// Told too when the end came before this was set: whoever dialed gets the connection a moment
    /// after it was made, and a refusal may be faster.
    public var onEnd: (() -> Void)? {
        didSet {
            guard isOver, onEnd != nil else { return }
            DispatchQueue.main.async { MainActor.assumeIsolated { self.tellEnd() } }
        }
    }
    /// The other side did not let this one in: it ends the connection only after this side's
    /// handshake is over, so it looks like one that was made and then broke.
    public private(set) var wasRefused = false
    /// What it broke with, if it did.
    public private(set) var error: NWError?

    private let connection: NWConnection
    private var reader: RecordReader
    private var isReading = false
    private var isOver = false

    public var limits: RecordLimits {
        get { reader.limits }
        set { reader.limits = newValue }
    }

    /// How long what was sent before `close` has to go out.
    private static let lastWords = 2.0

    /// `connection` is ready and runs on the main queue.
    init(_ connection: NWConnection, _ peer: (fingerprint: Fingerprint, toPair: Bool), limits: RecordLimits) {
        self.connection = connection
        fingerprint = peer.fingerprint
        isToPair = peer.toPair
        reader = RecordReader(limits: limits)
        connection.stateUpdateHandler = { [weak self] state in
            MainActor.assumeIsolated {
                switch state {
                case .failed(let error), .waiting(let error): self?.end(error)
                case .cancelled: self?.end(nil)
                default: break
                }
            }
        }
    }

    public func send(_ record: Record) {
        connection.send(content: record.data, completion: .contentProcessed { _ in })
    }

    /// It goes on reading, for nobody, until the other side has closed too: closed with something
    /// unread it would be reset, and the last words might be lost with it.
    public func close() {
        connection.send(content: nil, contentContext: .finalMessage, isComplete: true, completion: .contentProcessed { _ in })
        DispatchQueue.main.asyncAfter(deadline: .now() + LinkConnection.lastWords) { [self] in connection.forceCancel() }
    }

    private func read() {
        connection.receive(minimumIncompleteLength: 1, maximumLength: 256 << 10) { [weak self] data, _, isComplete, error in
            MainActor.assumeIsolated { self?.took(data, isComplete, error) }
        }
    }

    private func took(_ data: Data?, _ isComplete: Bool, _ error: NWError?) {
        if let data {
            reader.add(data)
            do {
                while let record = try reader.next() { onRecord?(record) }
            } catch {
                return end(nil)
            }
        }
        if isComplete || error != nil { end(error) } else if !isOver { read() }
    }

    private func end(_ error: NWError?) {
        guard !isOver else { return }
        isOver = true
        self.error = error
        if case .tls(errSSLPeerCertUnknown)? = error { wasRefused = true }
        if case .tls(errSSLPeerBadCert)? = error { wasRefused = true }
        connection.stateUpdateHandler = nil
        connection.cancel()
        tellEnd()
    }

    private func tellEnd() {
        let onEnd = onEnd
        self.onEnd = nil
        onEnd?()
    }
}
