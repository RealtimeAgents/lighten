import Foundation

/// The Mac a phone is paired with.
public struct PairedMac: Codable, Equatable, Sendable {
    public let fingerprint: Fingerprint
    public let name: String

    public init(fingerprint: Fingerprint, name: String) {
        self.fingerprint = fingerprint
        self.name = name
    }
}

/// Why a phone did not get to its Mac.
public enum LinkFailure: Error, Equatable, Sendable {
    /// It is in none of the places that were tried, or does not answer there.
    case notFound
    /// The system does not let this app use the local network.
    case notAllowed
    /// What answered there is not the Mac: it has another key, or none.
    case wrongMac
    /// The Mac does not let this phone in: it is not paired there, or no code is shown.
    case refused
    /// The Mac's answer to the code.
    case code(PairRefusal)
}

/// The phone's side of its Mac, apart from the network: keeps the connection while it is wanted,
/// making it again when it was lost, and hands on what the Mac says.
@MainActor
public final class MacClient {
    public enum Status: Equatable, Sendable {
        /// Not wanted: the app is out of sight.
        case off
        /// It tries until it is there. `problem` is why the last try came to nothing.
        case connecting(problem: LinkFailure?)
        case connected
        /// The Mac ended it: another phone has it, or its user pressed Disconnect. It stays so
        /// until the user of this phone connects again.
        case ended(Bye)
        /// The Mac lets this phone in no more. Trying again by itself would change nothing.
        case unpaired
    }

    public var onStatus: ((Status) -> Void)?
    /// How the Mac calls itself.
    public var onName: ((String) -> Void)?
    public var onState: ((AgentState) -> Void)?
    /// What the app at the Mac says while this phone is there.
    public var onNotice: ((String) -> Void)?
    /// Shows a frame, and says whether it could.
    public var onFrame: ((VideoFrame) -> Bool)?

    public private(set) var status = Status.off {
        didSet { if status != oldValue { onStatus?(status) } }
    }

    /// How long the Mac may take to say its first message.
    private static let greetingSeconds = 10.0
    private static let longestWait = 8.0

    private let dial: @MainActor () async throws -> any PhoneConnection
    private let pause: @MainActor (_ seconds: Double) async -> Void
    private var attempt: Task<Void, Never>?
    private var connection: (any PhoneConnection)?
    private var nextWait = 1.0
    /// The video was asked for, from its beginning, and that has not come yet.
    private var awaitsKey = false
    private var hasState = false
    /// The number of the last notice.
    private var notice: Int?

    /// `dial` makes a connection to the Mac, or throws a `LinkFailure`.
    public init(
        dial: @escaping @MainActor () async throws -> any PhoneConnection,
        pause: @escaping @MainActor (_ seconds: Double) async -> Void = {
            try? await Task.sleep(nanoseconds: UInt64($0 * 1_000_000_000))
        }
    ) {
        self.dial = dial
        self.pause = pause
    }

    // MARK: The connection

    /// Goes to the Mac, and stays there or keeps trying until `disconnect`.
    public func connect() {
        switch status {
        case .off, .ended, .unpaired:
            nextWait = 1
            status = .connecting(problem: nil)
            attempt = Task { await tryOnce() }
        case .connecting, .connected: break
        }
    }

    public func disconnect() {
        attempt?.cancel()
        attempt = nil
        drop()
        status = .off
    }

    private func tryOnce() async {
        do {
            let connection = try await dial()
            guard !Task.isCancelled else { return connection.close() }
            greet(connection)
        } catch {
            guard !Task.isCancelled else { return }
            lost(error as? LinkFailure ?? .notFound)
        }
    }

    private func greet(_ connection: any PhoneConnection) {
        self.connection = connection
        connection.onEnd = { [weak self, weak connection] in
            guard let self, let connection, self.connection === connection else { return }
            self.connection = nil
            self.lost(connection.wasRefused ? .refused : nil)
        }
        connection.onRecord = { [weak self] in self?.take($0) }
        DispatchQueue.main.asyncAfter(deadline: .now() + MacClient.greetingSeconds) { [weak self, weak connection] in
            MainActor.assumeIsolated {
                guard let self, let connection, self.connection === connection, self.status != .connected else { return }
                self.drop()
                self.lost(.notFound)
            }
        }
    }

    /// There is no connection: it is tried again, unless that is of no use.
    private func lost(_ why: LinkFailure?) {
        guard why != .refused else { return status = .unpaired }
        status = .connecting(problem: why)
        let wait = nextWait
        nextWait = min(wait * 2, MacClient.longestWait)
        attempt = Task {
            await pause(wait)
            if !Task.isCancelled { await tryOnce() }
        }
    }

    private func drop() {
        connection?.onEnd = nil
        connection?.onRecord = nil
        connection?.close()
        connection = nil
    }

    // MARK: What the Mac says

    private func take(_ record: Record) {
        if record.kind == RecordKind.video.rawValue {
            show(record.payload)
        } else if let message = record.message(MacMessage.self) {
            take(message)
        }
    }

    private func take(_ message: MacMessage) {
        switch message {
        case .welcome(_, let name):
            nextWait = 1
            hasState = false
            awaitsKey = false
            status = .connected
            onName?(name)
            send(.hello(version: linkVersion))
            restartVideo()
        case .state(let now):
            onState?(now)
            // The one that is there when this phone comes was said to nobody here.
            if hasState, let new = now.notice, new.number != notice { onNotice?(new.text) }
            hasState = true
            notice = now.notice?.number
        case .bye(let why):
            drop()
            switch why {
            case .off: lost(nil)
            case .removed: status = .unpaired
            case .replaced, .disconnected: status = .ended(why)
            }
        }
    }

    private func show(_ data: Data) {
        guard let frame = VideoFrame(data: data) else { return restartVideo() }
        // The ones before it, still on their way, belong to the video that could not go on.
        guard frame.isKey || !awaitsKey else { return }
        guard onFrame?(frame) == true else { return restartVideo() }
        awaitsKey = false
        send(.seen(frame: frame.number))
    }

    // MARK: What the phone says

    /// Asks for the video from a frame that needs none before it: this phone cannot go on with the
    /// one it has.
    public func restartVideo() {
        guard !awaitsKey, status == .connected else { return }
        awaitsKey = true
        send(.watch(on: true))
    }

    public func send(_ message: PhoneMessage) {
        guard status == .connected, let record = try? Record.message(message) else { return }
        connection?.send(record)
    }

    /// The microphone's sound, while the talk button is held.
    public func sendVoice(_ samples: [Int16]) {
        guard status == .connected else { return }
        connection?.send(Record(.voice, VoiceSound.data(samples)))
    }
}
