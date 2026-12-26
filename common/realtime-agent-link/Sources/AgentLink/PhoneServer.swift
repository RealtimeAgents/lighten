import Foundation

/// One connection between a phone and its Mac, as either end uses it (`PhoneServer`, `MacClient`).
/// Whoever makes it has looked at the key of the other end already.
@MainActor
public protocol PhoneConnection: AnyObject {
    /// The other end's key.
    var fingerprint: Fingerprint { get }
    /// Whether it was opened to pair, and not to be used.
    var isToPair: Bool { get }
    /// What it may send, from its next record on.
    var limits: RecordLimits { get set }
    /// It ended because the other end does not let this one in.
    var wasRefused: Bool { get }
    /// Each record as it comes.
    var onRecord: ((Record) -> Void)? { get set }
    /// It is over, once, whoever ended it; also after `close`.
    var onEnd: (() -> Void)? { get set }

    func send(_ record: Record)
    /// Ends it once everything sent before has gone out.
    func close()
}

/// The Mac's side of its phones, apart from the network: pairs them, has one in control at a time,
/// and hands on what that one says.
@MainActor
public final class PhoneServer {
    /// How long a connection may take to say its first message.
    public static let greetingSeconds = 10.0

    /// The phone in control, or nil: when that changes.
    public var onPhone: ((PairedPhone?) -> Void)?
    /// What the phone in control says after its `hello`.
    public var onMessage: ((PhoneMessage) -> Void)?
    /// The sound of its microphone.
    public var onVoice: ((Data) -> Void)?
    /// A phone was paired, or was taken off the list: it must be kept.
    public var onList: (([PairedPhone]) -> Void)?
    /// The code is shown, was used or is no good any more.
    public var onCode: (() -> Void)?

    private let name: String
    private nonisolated let door: Guarded<PhoneDoor>
    private nonisolated let now: @Sendable () -> Date
    /// Connections that have not said who they are, or pair.
    private var greeting: [ObjectIdentifier: any PhoneConnection] = [:]
    private var current: (connection: any PhoneConnection, phone: PairedPhone)?
    /// The last state sent, so that only a change is.
    private var state = AgentState()

    /// `name` is what the phone calls the Mac once it is paired.
    public init(name: String, phones: [PairedPhone], now: @escaping @Sendable () -> Date = { Date() }) {
        self.name = name
        self.now = now
        door = Guarded(PhoneDoor(phones: phones))
    }

    // MARK: Who may come in

    public var phones: [PairedPhone] { door.value.phones }
    public var phone: PairedPhone? { current?.phone }
    public var code: PairingCode? { door.value.code }
    public var codeEnds: Date? { door.value.codeEnds }

    /// `PhoneDoor.admits`, from any thread.
    public nonisolated func admits(_ fingerprint: Fingerprint?, toPair: Bool) -> Bool {
        door.value.admits(fingerprint, toPair: toPair, now: now())
    }

    public func show(_ code: PairingCode) {
        door.change { $0.show(code, now: now()) }
        onCode?()
    }

    public func hideCode() {
        guard code != nil else { return }
        door.change { $0.hideCode() }
        onCode?()
    }

    /// Takes the phone off the list, and ends its connection at once.
    public func remove(_ fingerprint: Fingerprint) {
        door.change { $0.remove(fingerprint) }
        if current?.phone.fingerprint == fingerprint { end(.removed) }
        onList?(phones)
    }

    // MARK: The connections

    /// Takes over a connection that `admits` let in.
    public func take(_ connection: any PhoneConnection) {
        let id = ObjectIdentifier(connection)
        greeting[id] = connection
        connection.limits = .greeting
        connection.onRecord = { [weak self, weak connection] record in
            guard let self, let connection else { return }
            self.greet(connection, record)
        }
        connection.onEnd = { [weak self] in self?.greeting[id] = nil }
        if connection.isToPair {
            send(PairReply.ready, on: connection)
        } else {
            send(MacMessage.welcome(version: linkVersion, name: name), on: connection)
        }
        DispatchQueue.main.asyncAfter(deadline: .now() + PhoneServer.greetingSeconds) { [weak self] in
            MainActor.assumeIsolated { self?.greeting[id]?.close() }
        }
    }

    /// Ends the connection of the phone in control, saying why.
    public func end(_ why: Bye) {
        guard let (connection, _) = current else { return }
        send(MacMessage.bye(why: why), on: connection)
        drop(connection)
        current = nil
        onPhone?(nil)
    }

    /// Ends every connection: the switch was turned off, or the app quits.
    public func endAll() {
        hideCode()
        end(.off)
        for connection in greeting.values { drop(connection) }
        greeting = [:]
    }

    /// Sends the phone in control what it shows beside the picture, if that has changed.
    public func show(_ state: AgentState) {
        guard state != self.state else { return }
        self.state = state
        if let current { send(MacMessage.state(now: state), on: current.connection) }
    }

    public func send(_ frame: VideoFrame) {
        current?.connection.send(Record(.video, frame.data))
    }

    /// The first record of a connection.
    private func greet(_ connection: any PhoneConnection, _ record: Record) {
        greeting[ObjectIdentifier(connection)] = nil
        if connection.isToPair {
            if let request = record.message(PairRequest.self) { pair(connection, request) }
            return drop(connection)
        }
        // It may have been taken off the list since its handshake.
        guard case .hello? = record.message(PhoneMessage.self), let phone = door.value.phone(connection.fingerprint) else {
            return drop(connection)
        }
        // The same phone comes again when its old connection was lost without a word.
        if let current { send(MacMessage.bye(why: .replaced), on: current.connection); drop(current.connection) }
        current = (connection, phone)
        connection.limits = .fromPhone
        connection.onRecord = { [weak self] in self?.take($0) }
        connection.onEnd = { [weak self, weak connection] in
            guard let self, let connection, self.current?.connection === connection else { return }
            self.current = nil
            self.onPhone?(nil)
        }
        send(MacMessage.state(now: state), on: connection)
        onPhone?(phone)
    }

    private func take(_ record: Record) {
        if record.kind == RecordKind.voice.rawValue {
            onVoice?(record.payload)
        } else if let message = record.message(PhoneMessage.self) {
            onMessage?(message)
        }
    }

    private func pair(_ connection: any PhoneConnection, _ request: PairRequest) {
        let reply: PairReply
        let shown = code
        switch door.change({ $0.pair(request, connection.fingerprint, now: now()) }) {
        case .success:
            reply = .paired(name: name)
            onList?(phones)
        case .failure(let refused):
            reply = .refused(why: refused.why)
        }
        send(reply, on: connection)
        if code != shown { onCode?() }
    }

    private func send(_ message: some Encodable, on connection: any PhoneConnection) {
        if let record = try? Record.message(message) { connection.send(record) }
    }

    /// Lets go of a connection, which ends once it has sent what it was given.
    private func drop(_ connection: any PhoneConnection) {
        connection.onRecord = nil
        connection.onEnd = nil
        connection.close()
    }
}

/// A value that is asked for from one thread and changed on another.
final class Guarded<Value: Sendable>: @unchecked Sendable {
    private let lock = NSLock()
    private var held: Value

    init(_ value: Value) {
        held = value
    }

    var value: Value { lock.withLock { held } }

    func change<R>(_ body: (inout Value) -> R) -> R {
        lock.withLock { body(&held) }
    }
}
