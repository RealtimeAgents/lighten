import AVFAudio
import AgentLink
import AgentLinkSystem
import CryptoKit
import Observation
import UIKit

/// The one Mac this phone is paired with, how the connection to it stands and what it says.
@MainActor
@Observable
final class AppModel {
    /// The keychain was read.
    private(set) var isReady = false
    /// Nil until the phone is paired.
    private(set) var mac: PairedMac?
    /// The Mac's name as it says it now.
    private(set) var name = ""
    private(set) var status = MacClient.Status.off
    private(set) var state = AgentState()
    /// When `state` came: the times in it are counted from then.
    private(set) var stateCame = Date.now
    /// Something to say for a moment; the number tells two alike apart.
    private(set) var notice: Notice?
    /// The talk button is held and the microphone open.
    private(set) var isTalking = false
    /// The code of a link that was opened from outside the app, for the user to look at first.
    var scanned: PairingLink?

    @ObservationIgnored let screen = ScreenPlayer()
    @ObservationIgnored private let microphone = PhoneMicrophone()
    @ObservationIgnored private var kept = Kept()
    @ObservationIgnored private var identity: LinkIdentity?
    @ObservationIgnored private var client: MacClient!

    init() {
        client = MacClient { [unowned self] in try await self.dial() }
        client.onStatus = { [unowned self] in self.changed(to: $0) }
        client.onName = { [unowned self] in self.name = $0 }
        client.onState = { [unowned self] in
            self.state = $0
            self.stateCame = .now
            self.keepLit()
        }
        client.onNotice = { [unowned self] in self.say($0) }
        client.onFrame = { [screen] in screen.show($0) }
        screen.onBroken = { [unowned self] in self.client.restartVideo() }
    }

    // MARK: In sight and out of it

    func cameToFront() {
        if !isReady {
            // Not earlier: iOS may start the app before the phone was ever unlocked, when the
            // keychain does not answer.
            do {
                if let known = try Kept.load() { kept = known }
            } catch {
                say(error.localizedDescription)
            }
            mac = kept.mac
            name = mac?.name ?? ""
            isReady = true
        }
        // Not when it only was behind the notifications for a moment: a Mac that another phone took
        // is not taken back by that.
        if mac != nil, status == .off { client.connect() }
    }

    func wentAway() {
        letGo(send: false)
        client.disconnect()
        // The picture is not left standing in the app switcher.
        screen.clear()
    }

    /// The user wants the Mac back that another phone took, or that sent this one away.
    func connectAgain() { client.connect() }

    // MARK: The Mac

    /// Pairs with the Mac that shows this code, and goes to it.
    func pair(_ code: PairingCode, at places: [TypedAddress]) async throws {
        let mac = try await LinkDialer.pair(
            code, as: try ownIdentity(), name: UIDevice.current.name, ways: [OnThisNetwork(), AtAddresses(places)], seconds: 20)
        kept.mac = mac
        kept.places = places.map(\.typed)
        try kept.save()
        self.mac = mac
        name = mac.name
        scanned = nil
        client.connect()
    }

    func forget() {
        client.disconnect()
        screen.clear()
        // A new key too: whoever kept the old one knows nothing of the next pairing.
        kept = Kept()
        identity = nil
        do { try kept.save() } catch { say(error.localizedDescription) }
        state = AgentState()
        mac = nil
    }

    /// The Mac's address away from home; empty for none.
    var outside: String { kept.outside }

    func setOutside(_ address: String) {
        guard mac != nil, address != kept.outside else { return }
        kept.outside = address
        do { try kept.save() } catch { say(error.localizedDescription) }
        // The try that is under way does not know it yet.
        if status != .connected {
            client.disconnect()
            client.connect()
        }
    }

    private func ownIdentity() throws -> LinkIdentity {
        if let identity { return identity }
        let made = LinkIdentity(key: try P256.Signing.PrivateKey(rawRepresentation: kept.key))
        guard let made else { throw KeychainError(status: errSecDecode) }
        identity = made
        return made
    }

    private func dial() async throws -> any PhoneConnection {
        guard let wanted = mac?.fingerprint else { throw LinkFailure.notFound }
        let places = (kept.places + [kept.outside]).compactMap { TypedAddress(typed: $0) }
        return try await LinkDialer.dial(
            wanted.shortID, as: try ownIdentity(), ways: [OnThisNetwork(), AtAddresses(places)], toPair: false
        ) { $0 == wanted }
    }

    private func changed(to status: MacClient.Status) {
        self.status = status
        guard status != .connected else { return }
        letGo(send: false)
        // What can be answered only at the Mac now.
        state.question = nil
        state.hearing = nil
        if status != .connecting(problem: nil) { screen.clear() }
        keepLit()
    }

    /// The phone's display stays on while there is something to watch.
    private func keepLit() {
        UIApplication.shared.isIdleTimerDisabled = status == .connected && state.task?.phase.isOver == false
    }

    // MARK: What the user says

    /// Whether the agent takes a task now.
    var takesTasks: Bool { status == .connected && state.problem == nil }

    func send(task: String) { client.send(.task(text: task)) }
    func stop() { client.send(.stop) }
    func answer(_ pause: TaskPause, goOn: Bool) { client.send(.pause(number: pause.number, goOn: goOn)) }

    func answer(_ question: Question, yes: Bool) { client.send(.answer(question: question.number, yes: yes)) }

    /// The talk button is down.
    func talk() {
        guard takesTasks, !isTalking else { return }
        switch AVAudioApplication.shared.recordPermission {
        case .granted: break
        case .undetermined:
            // The question comes over the button; the next press talks.
            Task { await AVAudioApplication.requestRecordPermission() }
            return
        default: return say(String(localized: "Allow the microphone in the iPhone's Settings to talk."))
        }
        do {
            try microphone.start { [client] in client?.sendVoice($0) }
        } catch {
            return say(error.localizedDescription)
        }
        isTalking = true
        client.send(.talk(press: .start))
    }

    /// The talk button is up again; `send` is false when the finger slid off it.
    func letGo(send: Bool) {
        guard isTalking else { return }
        isTalking = false
        microphone.stop()
        client.send(.talk(press: send ? .send : .cancel))
    }

    func say(_ text: String) {
        notice = Notice(number: (notice?.number ?? 0) + 1, text: text)
    }

    func hush(_ notice: Notice) {
        if self.notice == notice { self.notice = nil }
    }
}

extension TaskState {
    /// Whether nothing comes after it.
    var isOver: Bool {
        switch self {
        case .running, .asking, .paused: return false
        case .done, .failed, .stopped: return true
        }
    }
}
