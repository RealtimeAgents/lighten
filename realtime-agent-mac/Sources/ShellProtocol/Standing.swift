/// How things stand in the session, as the core says it at the session's start and each time it
/// changes: the task under way with who works on it, and the user's two switches, Live and
/// Persistent. The shell reads what its menus and a waiting change of the settings need; the card,
/// the avatar and Settings get the whole as it came (docs/code/bridge.md, "How things
/// stand").
public struct Standing: Codable, Equatable, Sendable {
    /// One of the two switches.
    public struct Switch: Equatable, Sendable {
        public var on: Bool
        /// Why it cannot be turned on now, in a sentence for the user; nil when it can.
        public var whyNot: String?

        fileprivate init?(_ json: JSONValue?) {
            guard case .object(let fields)? = json, case .bool(let on)? = fields["on"] else { return nil }
            self.on = on
            if case .string(let why)? = fields["why_not"] { whyNot = why }
        }
    }

    public var live: Switch
    public var persistent: Switch
    /// No task is under way and none is being said; Live may be on.
    public var idle: Bool
    /// The whole as the core wrote it.
    public var json: JSONValue

    /// Nil when `json` lacks one of these.
    public init?(json: JSONValue) {
        guard case .object(let fields) = json, let live = Switch(fields["live"]),
            let persistent = Switch(fields["persistent"]), case .bool(let idle)? = fields["idle"]
        else { return nil }
        self.live = live
        self.persistent = persistent
        self.idle = idle
        self.json = json
    }
    public init(from decoder: Decoder) throws {
        guard let standing = Standing(json: try JSONValue(from: decoder)) else {
            throw malformed("how things stand without its two switches", in: decoder)
        }
        self = standing
    }

    public func encode(to encoder: Encoder) throws { try json.encode(to: encoder) }
}
