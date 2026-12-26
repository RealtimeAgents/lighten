import AgentLink
import AgentLinkSystem
import CoreImage
import CryptoKit
import Darwin
import Foundation
import ShellProtocol
import SystemConfiguration

/// The configuration's `phone`: whether an iPhone that was paired may watch this Mac and give the
/// agent its tasks. Off unless the file says so.
public struct PhoneSettings: Equatable, Sendable {
    public var on = false
    public var port = TypedAddress.usualPort
    /// The display does not sleep, and so the Mac does not lock itself, while a phone shows it.
    public var keepsAwake = true

    public init() {}

    /// From the configuration's bytes.
    public init(config: Data) {
        let root = (try? JSONSerialization.jsonObject(with: config)) as? [String: Any]
        let phone = root?["phone"] as? [String: Any] ?? [:]
        on = phone["on"] as? Bool ?? on
        port = (phone["port"] as? Int).flatMap(UInt16.init(exactly:)) ?? port
        keepsAwake = phone["keep_awake"] as? Bool ?? keepsAwake
    }
}

/// This Mac's side of the user's phones, for as long as the app runs, whichever session does: it
/// keeps the Mac's key and the list of phones, listens on the network while the switch in Settings
/// is on, and joins the phone in control to the session. While the switch is off nothing here is
/// read, made or listened to.
@MainActor
public final class PhoneHost {
    /// Settings' methods about the phones (docs/code/bridge.md, "Phones").
    public static let methods: Set<String> = ["phone.get", "phone.showCode", "phone.hideCode", "phone.remove"]
    /// Where the key and the list are among the app's secrets.
    static let secretName = "PHONE_LINK"

    /// What `phone.get` answers changed.
    public var onChange: () -> Void = {}
    /// The words for the sign on this Mac that a phone is connected; nil when none is.
    public var onSign: (Wording?) -> Void = { _ in }

    private struct Kept: Codable {
        /// The Mac's private key, P-256.
        var key: Data
        var phones: [PairedPhone]
    }

    private let name: String
    private let announces: Bool
    private let secrets: () throws -> any SecretStore
    private var settings = PhoneSettings()
    private var identity: LinkIdentity?
    private var server: PhoneServer?
    private var listener: LinkListener?
    /// Why no phone can come though the switch is on, in words for the user.
    private var problem: Wording?
    private weak var session: ShellSession?
    private var desk: PhoneSession?
    /// The phone in control shows the picture.
    private var watching = false
    private var sign: Wording?
    /// Keeps the display awake; the system ends it with the app, whatever becomes of this.
    private var awake: (any NSObjectProtocol)?

    /// - Parameters:
    ///   - name: what a paired phone calls this Mac.
    ///   - announces: whether it says on the local network where it is.
    ///   - secrets: where the key and the list are kept; asked only while the switch is on.
    public init(
        name: String = SCDynamicStoreCopyComputerName(nil, nil) as String? ?? "Mac", announces: Bool = true,
        secrets: @escaping () throws -> any SecretStore
    ) {
        self.name = name
        self.announces = announces
        self.secrets = secrets
    }

    // MARK: The switch

    /// Listens or not, as the settings say now.
    public func apply(_ settings: PhoneSettings) {
        let before = self.settings
        self.settings = settings
        if settings.on != before.on || settings.port != before.port {
            close()
            if settings.on { open() }
        }
        changed()
    }

    /// The app quits.
    public func stop() {
        close()
        changed()
    }

    private func open() {
        do {
            let store = try secrets()
            var kept = try store.find(PhoneHost.secretName).map { try JSONDecoder().decode(Kept.self, from: Data($0.utf8)) }
            if kept == nil {
                let new = Kept(key: P256.Signing.PrivateKey().rawRepresentation, phones: [])
                try PhoneHost.save(new, to: store)
                kept = new
            }
            guard let kept, let identity = LinkIdentity(key: try P256.Signing.PrivateKey(rawRepresentation: kept.key)) else {
                problem = .words("phone.no_key")
                return
            }
            let server = PhoneServer(name: name, phones: kept.phones)
            server.onPhone = { [weak self] _ in self?.phoneChanged() }
            server.onMessage = { [weak self] in self?.take($0) }
            server.onVoice = { [weak self] in self?.desk?.takeSound($0) }
            server.onCode = { [weak self] in self?.changed() }
            server.onList = { [weak self] phones in
                guard let self else { return }
                do {
                    try PhoneHost.save(Kept(key: kept.key, phones: phones), to: store)
                } catch {
                    problem = .words("phone.not_kept", ["why": Wording(error)])
                }
                changed()
            }
            let listener = LinkListener(identity: identity, port: settings.port, announces: announces) { [server] in
                server.admits($0, toPair: $1)
            }
            listener.onConnection = { [server] in server.take($0) }
            listener.onProblem = { [weak self] why in
                self?.problem = why.map { Wording.words("phone.cannot_connect", ["why": $0]) }
                self?.changed()
            }
            (self.identity, self.server, self.listener) = (identity, server, listener)
            listener.start()
        } catch {
            problem = .words("phone.cannot_connect", ["why": Wording(error)])
        }
    }

    private func close() {
        server?.endAll()
        listener?.stop()
        session?.closeToPhone()
        (identity, server, listener, session, desk, problem) = (nil, nil, nil, nil, nil, nil)
        watching = false
    }

    private static func save(_ kept: Kept, to store: any SecretStore) throws {
        try store.save(String(decoding: try JSONEncoder().encode(kept), as: UTF8.self), as: secretName)
    }

    // MARK: The session

    /// The session that runs now, or none and why: asked for after every change of either, and as
    /// often besides as the caller likes.
    public func join(_ session: ShellSession?, problem: Wording?) {
        guard let server else { return }
        guard let session else {
            desk = nil
            return server.show(AgentState(problem: (problem ?? .words("phone.not_running")).shown))
        }
        if session === self.session, desk != nil { return }
        self.session = session
        desk = session.openToPhone(onState: { [weak server] in server?.show($0) }, onFrame: { [weak server] in server?.send($0) })
        if watching { desk?.take(.watch(on: true)) }
    }

    private func take(_ message: PhoneMessage) {
        if case .watch(let on) = message {
            watching = on
            changed()
        }
        desk?.take(message)
    }

    /// A phone came, went, or took over from another.
    private func phoneChanged() {
        watching = false
        desk?.left()
        // The state the phone was greeted with may be old: how long a question is open, say.
        desk?.tell()
        changed()
    }

    /// The user pressed Disconnect.
    public func disconnect() {
        server?.end(.disconnected)
    }

    /// No code is good any more: the window that shows it is closed.
    public func hideCode() {
        server?.hideCode()
    }

    // MARK: What shows it

    private func changed() {
        let phone = server?.phone
        let words = phone.map { Wording.words(watching ? "phone.sees" : "phone.connected", ["name": $0.name]) }
        if words != sign {
            sign = words
            onSign(words)
        }
        let keeps = phone != nil && watching && settings.keepsAwake
        if keeps, awake == nil {
            awake = ProcessInfo.processInfo.beginActivity(
                options: [.userInitiated, .idleDisplaySleepDisabled], reason: "A phone shows this Mac's screen")
        } else if !keeps, let activity = awake {
            ProcessInfo.processInfo.endActivity(activity)
            awake = nil
        }
        onChange()
    }

    /// Answers one of Settings' `methods`.
    public func answer(_ method: String, _ params: [String: Any]) throws -> Any {
        switch method {
        case "phone.showCode":
            guard let server, let identity else {
                throw SetupError(code: "failed", message: problem ?? .words("phone.turn_on"))
            }
            server.show(PairingCode(mac: identity.fingerprint))
        case "phone.hideCode": hideCode()
        case "phone.remove":
            guard let phone = server?.phones.first(where: { PhoneHost.id($0) == params["id"] as? String }) else {
                throw SetupError.invalid(.words("phone.none_such"))
            }
            server?.remove(phone.fingerprint)
        default: break  // `phone.get`
        }
        return view
    }

    /// What `phone.get` answers.
    var view: [String: Any] {
        let phones = (server?.phones ?? []).map { phone -> [String: Any] in
            [
                "id": PhoneHost.id(phone), "name": phone.name, "paired": phone.paired.timeIntervalSince1970,
                "connected": server?.phone?.fingerprint == phone.fingerprint,
            ]
        }
        var code: Any = NSNull()
        if let shown = server?.code, let ends = server?.codeEnds, let port = listener?.port {
            let link = PairingLink(code: shown, addresses: PhoneHost.addresses(), port: port)
            code = ["text": shown.text, "picture": PhoneHost.qr(link.url), "ends": ends.timeIntervalSince1970]
        }
        // To be typed as they stand: with the port when it is not the one the phone takes by itself.
        let port = listener?.port ?? settings.port
        let addresses = PhoneHost.addresses().map { port == TypedAddress.usualPort ? $0 : "\($0):\(port)" }
        return [
            "problem": problem?.shown ?? NSNull(), "phones": phones, "code": code, "addresses": addresses,
            "port": Int(settings.port),
        ]
    }

    /// The port it listens on; nil while it does not.
    var port: UInt16? { listener?.port }

    private static func id(_ phone: PairedPhone) -> String {
        phone.fingerprint.map { String(format: "%02x", $0) }.joined()
    }

    /// This Mac's IPv4 addresses on the networks it is in, but for the ones only it can use.
    private static func addresses() -> [String] {
        var first: UnsafeMutablePointer<ifaddrs>?
        guard getifaddrs(&first) == 0, let start = first else { return [] }
        defer { freeifaddrs(first) }
        var found: [String] = []
        for each in sequence(first: start, next: { $0.pointee.ifa_next }) {
            let interface = each.pointee
            guard let address = interface.ifa_addr, address.pointee.sa_family == UInt8(AF_INET),
                interface.ifa_flags & UInt32(IFF_UP | IFF_LOOPBACK) == UInt32(IFF_UP)
            else { continue }
            var text = [CChar](repeating: 0, count: Int(NI_MAXHOST))
            guard getnameinfo(address, socklen_t(address.pointee.sa_len), &text, socklen_t(text.count), nil, 0, NI_NUMERICHOST) == 0
            else { continue }
            let written = String(cString: text)
            // An interface without a network gives itself one of these.
            if !written.hasPrefix("169.254.") { found.append(written) }
        }
        return found
    }

    /// The text as a QR code, a PNG in a data URL: one pixel to a module, for the page to enlarge.
    private static func qr(_ text: String) -> String {
        guard let filter = CIFilter(name: "CIQRCodeGenerator") else { return "" }
        filter.setValue(Data(text.utf8), forKey: "inputMessage")
        filter.setValue("M", forKey: "inputCorrectionLevel")
        guard let image = filter.outputImage, let colours = CGColorSpace(name: CGColorSpace.sRGB),
            let png = CIContext().pngRepresentation(of: image, format: .RGBA8, colorSpace: colours)
        else { return "" }
        return "data:image/png;base64,\(png.base64EncodedString())"
    }
}
