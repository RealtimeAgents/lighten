import AppKit
import ShellProtocol

/// When and where the small windows are: the library's rules (`ra_overlay` in `ra_embed.h`), the same on
/// every system. Places are global points, as the core writes them: from the main display's top-left corner,
/// y downward.
public protocol OverlayRules: AnyObject, Sendable {
    /// Something happened, as JSON, or nil when only time has passed. Gives how all of them stand then, as JSON;
    /// nil only for a fault of the program's own.
    func tell(_ happens: Data?, atUs: Micros) -> Data?
    /// The pointer is there; `pressed`: a button of the mouse is down.
    func pointer(at point: CGPoint, pressed: Bool) -> OverlayPointed
    /// The mouse went down there, on the card or on Stop; false when that is not meant for Stop.
    func press(at point: CGPoint, atUs: Micros) -> Bool
    /// Whether a click there is hers now. From any thread.
    func takes(_ point: CGPoint) -> Bool
    /// What the card's line says for a text; nil for one that a task's steps carry there already.
    func line(_ text: Data) -> String?
}

/// What the pointer's being there means for her.
public struct OverlayPointed: Equatable, Sendable {
    /// Her panel takes clicks now; else they go to what is under it.
    public var takesClicks = false
    /// What her page does not know yet: the pointer in its points, from the top-left corner of her own part, and
    /// whether it is on what takes clicks.
    public var told: Told?
    /// The user moved her: all of them stand elsewhere.
    public var moved = false
    /// They let go of her, and her place is to be kept.
    public var dropped = false

    public struct Told: Equatable, Sendable {
        public var at: CGPoint
        public var over: Bool

        public init(at: CGPoint, over: Bool) {
            self.at = at
            self.over = over
        }
    }

    public init() {}
}

/// How the small windows stand, as the rules say (`Stands` of crates/shell/src/overlay.rs, where each word is
/// explained). Places are global points: `OverlayState.frame` has them in AppKit's coordinates.
public struct OverlayStands: Equatable, Sendable, Decodable {
    public struct Card: Equatable, Sendable, Decodable {
        /// Nil while it is off the screen.
        public var at: Rect?
        public var passesClicks: Bool
        public var hasBar: Bool
        /// The last task: a step of another number is none's.
        public var task: UInt64?
        public var showsTask: Bool
        public var showsTalk: Bool
        public var showsLive: Bool
        public var questionIsSeen: Bool
        public var takesAnswers: Bool
    }

    /// The card's, each a panel of its own.
    public struct Buttons: Equatable, Sendable, Decodable {
        public var stop: Rect?
        public var arrow: Rect?
    }

    public struct Field: Equatable, Sendable, Decodable {
        public var at: Rect
        public var answers: Bool
    }

    public struct Figure: Equatable, Sendable, Decodable {
        /// `avatar_shown` of the configuration.
        public enum Shown: String, Sendable, Decodable {
            case always
            case whileRunning = "while_running"
            case never
        }

        public enum Side: String, Sendable, Decodable {
            case left, right
        }

        /// How far she is from the right and the lower edge: what is kept.
        public struct Put: Equatable, Sendable, Codable {
            public var right: Double
            public var bottom: Double
        }

        /// How large her page is: her own part of it, and the room at each side of that and over it.
        public struct Page: Equatable, Sendable, Decodable {
            public var width: Double
            public var height: Double
            public var side: Double
            public var over: Double
        }

        public var at: Rect?
        public var own: Rect?
        public var passesClicks: Bool
        public var shown: Shown
        public var side: Side
        public var put: Put
        public var page: Page
        public var looksEveryMs: Int?
    }

    public struct Cursor: Equatable, Sendable, Decodable {
        public var glow: Glow
        public var at: Rect?
        /// Where it came out and goes back to.
        public var home: CGPoint?
    }

    public var card: Card
    public var buttons: Buttons
    public var stopEndsWork: Bool
    public var field: Field?
    public var figure: Figure
    public var cursor: Cursor
    /// Where the setup's window goes, which she comes in beside.
    public var beside: Rect?
    /// When something of this changes though nothing happens.
    public var untilUs: Micros?
}

/// What happens that the small windows go by (`Happens` there), in global points.
enum OverlayHappens {
    case display(OverlayDisplay?)
    case step(ProgressStep)
    case live(LiveMark.State)
    case talk(Bool)
    /// On the card, as `driver`.
    case question(Bool)
    case driver(Bool)
    case cardSize(CGSize)
    /// What her page says of the room it takes (`avatar.balloon`).
    case room([String: Any])
    case closed, reopened
    case hidden(Bool)
    case dragged(CGPoint)
    case field(Bool)

    var json: Any {
        switch self {
        case .display(let display): return ["display": display?.json as Any? ?? NSNull()]
        case .step(let step): return ["step": step.json.foundation]
        case .live(let state): return ["live": state.rawValue]
        case .talk(let on): return ["talk": on]
        case .question(let on): return ["question": on]
        case .driver(let on): return ["driver": on]
        case .cardSize(let size): return ["card_size": [size.width, size.height]]
        case .room(let room): return ["room": room]
        case .closed: return "closed"
        case .reopened: return "reopened"
        case .hidden(let hidden): return ["hidden": hidden]
        case .dragged(let point): return ["dragged": [point.x, point.y]]
        case .field(let open): return ["field": open]
        }
    }
}

/// The display the agent works on, in AppKit's coordinates.
struct OverlayDisplay: Equatable {
    var frame: CGRect
    /// Without the menu bar and the Dock.
    var visible: CGRect
    /// The height of the display AppKit counts from, the one with the menu bar: its lower edge is 0 there, and
    /// its upper one in global points.
    var primaryHeight: CGFloat

    /// The display of this number, or the one with the menu bar while there is no such.
    @MainActor
    static func now(_ number: UInt32?) -> OverlayDisplay? {
        guard let primary = NSScreen.screens.first, let screen = NSScreen.of(number) else { return nil }
        return OverlayDisplay(frame: screen.frame, visible: screen.visibleFrame, primaryHeight: primary.frame.height)
    }

    /// A page's lengths are points: none is made larger here.
    var json: [String: Any] { ["whole": json(frame), "free": json(visible), "scale": 1] }

    /// `rect`, of AppKit's coordinates, in global points.
    func json(_ rect: CGRect) -> [String: Any] {
        ["x": rect.minX, "y": primaryHeight - rect.maxY, "w": rect.width, "h": rect.height]
    }
}

/// How the small windows of a session stand, or she beside the setup's window (`Greeter`): it tells the rules what happens, and says where each of them is
/// since. The card, she and the cursor only draw, and go where this says.
@MainActor
public final class OverlayState {
    public private(set) var stands: OverlayStands
    /// The display the agent works on, as the core's capture names it; nil until it is known, and then it is the
    /// one with the menu bar.
    public private(set) var display: UInt32?
    /// Something was told, or the time came: they may stand elsewhere now.
    var onChange: () -> Void = {}
    /// What there is of that display now.
    var look: (UInt32?) -> OverlayDisplay? = OverlayDisplay.now
    private var seen: OverlayDisplay?

    private nonisolated let rules: any OverlayRules
    /// Where her place is kept.
    private let placeFile: URL
    private var next: DispatchWorkItem?

    /// `appearance`: the configuration's section. `beside`: the frame of the setup's window, once that is done;
    /// she comes in beside it, and nothing else is there. `rules` makes the rules from their setup in JSON.
    public init(appearance: [String: Any], placeFile: URL, beside: CGRect? = nil, rules: (Data) -> any OverlayRules) {
        self.placeFile = placeFile
        let put = (try? Data(contentsOf: placeFile)).flatMap { try? JSONSerialization.jsonObject(with: $0) }
        let setup: [String: Any] = [
            "appearance": appearance, "put": put ?? NSNull(), "figure": "used", "column": true,
            "double_click_us": Int(NSEvent.doubleClickInterval * 1_000_000),
            "beside": beside.flatMap { OverlayDisplay.now(nil)?.json($0) } ?? NSNull(),
        ]
        let made = rules(OverlayState.data(setup))
        self.rules = made
        // The two halves of one program: what is asked first is always answered.
        stands = OverlayState.read(made.tell(nil, atUs: OverlayState.nowUs))!
    }

    /// What one of the places is on the screen, in AppKit's coordinates.
    public func frame(_ place: Rect) -> CGRect {
        CGRect(x: place.x, y: (seen?.primaryHeight ?? 0) - place.y - place.h, width: place.w, height: place.h)
    }

    /// The display the agent works on, by its id; nil for the one with the menu bar.
    func place(onDisplay id: UInt32?) {
        display = id
        tell(nil)
    }

    /// `happens`, or nil when the display may have changed, or the time has come.
    func tell(_ happens: OverlayHappens?) {
        // The Dock comes and goes, and nobody is told.
        let display = look(display)
        if display != seen {
            seen = display
            take(rules.tell(OverlayState.data(OverlayHappens.display(display).json), atUs: OverlayState.nowUs))
        }
        take(rules.tell(happens.map { OverlayState.data($0.json) }, atUs: OverlayState.nowUs))
        onChange()
    }

    private func take(_ told: Data?) {
        guard let stands = OverlayState.read(told) else { return }
        self.stands = stands
        next?.cancel()
        next = nil
        guard let until = stands.untilUs else { return }
        let then = DispatchWorkItem { [weak self] in MainActor.assumeIsolated { self?.tell(nil) } }
        next = then
        let left = until - min(until, OverlayState.nowUs)
        DispatchQueue.main.asyncAfter(deadline: .now() + .microseconds(Int(left)), execute: then)
    }

    /// The pointer is there, in AppKit's coordinates. When she was `moved` by it, they stand elsewhere already,
    /// and `onChange` is not called.
    func pointer(at point: CGPoint) -> OverlayPointed {
        let pointed = rules.pointer(at: global(point), pressed: NSEvent.pressedMouseButtons != 0)
        if pointed.moved || pointed.dropped { take(rules.tell(nil, atUs: OverlayState.nowUs)) }
        // One that is not kept is the corner at the next start; nothing else depends on it.
        if pointed.dropped { try? keep(stands.figure.put) }
        return pointed
    }

    private func keep(_ put: OverlayStands.Figure.Put) throws {
        let folder = placeFile.deletingLastPathComponent()
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        try JSONEncoder().encode(put).write(to: placeFile, options: .atomic)
    }

    /// The mouse went down at `point`, in AppKit's coordinates, at that time since the system's start, as events
    /// have it. False when it is not meant for Stop.
    func press(at point: CGPoint, time: TimeInterval) -> Bool {
        rules.press(at: global(point), atUs: OverlayState.us(time))
    }

    /// Whether a press where the pointer is now is hers. From any thread.
    nonisolated func takesPress() -> Bool {
        CGEvent(source: nil).map { rules.takes($0.location) } ?? false
    }

    /// What the card's line says for this text; nil when it says nothing new.
    public func line(_ text: ShowText) -> String? {
        rules.line(OverlayState.data(["id": text.id, "text": text.text, "append": text.append]))
    }

    /// Nothing changes any more.
    func close() {
        next?.cancel()
        onChange = {}
    }

    /// A point of AppKit's, in global points.
    func global(_ point: CGPoint) -> CGPoint {
        CGPoint(x: point.x, y: (seen?.primaryHeight ?? 0) - point.y)
    }

    /// The clock of events' times: since the system's start.
    private static var nowUs: Micros { us(ProcessInfo.processInfo.systemUptime) }
    private static func us(_ time: TimeInterval) -> Micros { Micros(time * 1_000_000) }

    /// Every value is made here or comes from JSON.
    private static func data(_ json: Any) -> Data {
        try! JSONSerialization.data(withJSONObject: json, options: .fragmentsAllowed)
    }

    private static func read(_ stands: Data?) -> OverlayStands? {
        let decoder = JSONDecoder()
        decoder.keyDecodingStrategy = .convertFromSnakeCase
        return stands.flatMap { try? decoder.decode(OverlayStands.self, from: $0) }
    }
}
