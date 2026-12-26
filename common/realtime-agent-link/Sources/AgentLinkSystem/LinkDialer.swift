import AgentLink
import Foundation
import Network

/// The phone's side of making a connection.
public enum LinkDialer {
    /// Tries every place where the Mac may be, all at once, and gives the first connection to one
    /// that has the right key; `isMac` says which that is.
    @MainActor
    public static func dial(
        _ mac: String, as identity: LinkIdentity, ways: [any MacFinding], toPair: Bool, seconds: Double = 12,
        isMac: @escaping @Sendable (Fingerprint) -> Bool
    ) async throws -> LinkConnection {
        let parameters = LinkTLS.parameters(
            identity, offers: [toPair ? LinkTLS.pairing : LinkTLS.session], dialing: true
        ) { fingerprint, _ in fingerprint.map(isMac) ?? false }
        let race = DialRace(parameters: parameters)
        return try await withTaskCancellationHandler {
            try await withCheckedThrowingContinuation { race.start($0, mac: mac, ways: ways, seconds: seconds) }
        } onCancel: {
            Task { @MainActor in race.finish(.failure(CancellationError())) }
        }
    }

    /// Pairs this phone with the Mac that shows `code`: afterwards each knows the other's key.
    @MainActor
    public static func pair(
        _ code: PairingCode, as identity: LinkIdentity, name: String, ways: [any MacFinding], seconds: Double = 12
    ) async throws -> PairedMac {
        let connection = try await dial(code.mac, as: identity, ways: ways, toPair: true, seconds: seconds) { $0.shortID == code.mac }
        defer { connection.close() }
        return try await withCheckedThrowingContinuation { answer in
            var waiting: CheckedContinuation<PairedMac, Error>? = answer
            let finish = { (result: Result<PairedMac, LinkFailure>) in
                waiting?.resume(with: result)
                waiting = nil
            }
            connection.onEnd = { [weak connection] in finish(.failure(connection?.wasRefused == true ? .refused : .notFound)) }
            connection.onRecord = { [weak connection] record in
                guard let connection, let reply = record.message(PairReply.self) else { return finish(.failure(.notFound)) }
                switch reply {
                case .ready:
                    if let request = try? Record.message(PairRequest(secret: code.secret, name: name)) { connection.send(request) }
                case .paired(let name): finish(.success(PairedMac(fingerprint: connection.fingerprint, name: name)))
                case .refused(let why): finish(.failure(.code(why)))
                }
            }
            DispatchQueue.main.asyncAfter(deadline: .now() + seconds) { finish(.failure(.notFound)) }
        }
    }
}

/// The attempts of one `dial`, of which the first to succeed ends the others.
@MainActor
private final class DialRace {
    private static let moment = 2.0

    private let parameters: NWParameters
    private var answer: CheckedContinuation<LinkConnection, Error>?
    private var isOver = false
    private var attempts: [NWConnection] = []
    private var searches: [Task<Void, Never>] = []
    /// What is said when none succeeds: the first reason that says more than that nothing answered.
    private var reason = LinkFailure.notFound

    init(parameters: NWParameters) {
        self.parameters = parameters
    }

    func start(_ answer: CheckedContinuation<LinkConnection, Error>, mac: String, ways: [any MacFinding], seconds: Double) {
        guard !isOver else { return answer.resume(throwing: CancellationError()) }
        self.answer = answer
        searches = ways.map { way in
            Task { [weak self] in
                for await place in way.places(of: mac) {
                    switch place {
                    case .success(let endpoint): self?.attempt(endpoint)
                    case .failure(let why): self?.note(why)
                    }
                }
            }
        }
        end(after: seconds)
    }

    func finish(_ result: Result<LinkConnection, Error>) {
        guard !isOver else { return }
        isOver = true
        searches.forEach { $0.cancel() }
        for attempt in attempts {
            attempt.stateUpdateHandler = nil
            attempt.cancel()
        }
        attempts = []
        answer?.resume(with: result)
        answer = nil
    }

    private func attempt(_ place: NWEndpoint) {
        guard !isOver else { return }
        let connection = NWConnection(to: place, using: parameters)
        attempts.append(connection)
        connection.stateUpdateHandler = { [weak self, weak connection] state in
            MainActor.assumeIsolated {
                guard let self, let connection else { return }
                switch state {
                case .ready:
                    guard let peer = LinkTLS.peer(connection) else { return connection.cancel() }
                    self.attempts.removeAll { $0 === connection }
                    self.finish(.success(LinkConnection(connection, peer, limits: .fromMac)))
                case .waiting(.tls), .failed(.tls):
                    // Of a connection that was handed on already: its new owner sees the refusal when
                    // it reads, and would take a cancelled one for a network that broke.
                    guard self.attempts.contains(where: { $0 === connection }) else { return }
                    // This side did not take the key, or what is there speaks something else; it
                    // would try the same again for ever. The Mac's own refusal comes later, on a
                    // connection that is ready (`LinkConnection.wasRefused`).
                    connection.cancel()
                    self.failed(.wrongMac)
                default: break
                }
            }
        }
        connection.start(queue: .main)
    }

    /// One attempt came to nothing for a reason that trying longer does not change. The others get a
    /// moment more.
    private func failed(_ why: LinkFailure) {
        note(why)
        end(after: DialRace.moment)
    }

    private func note(_ why: LinkFailure) {
        if reason == .notFound || reason == .notAllowed { reason = why }
    }

    private func end(after seconds: Double) {
        DispatchQueue.main.asyncAfter(deadline: .now() + seconds) { [weak self] in
            MainActor.assumeIsolated {
                guard let self else { return }
                self.finish(.failure(self.reason))
            }
        }
    }
}
