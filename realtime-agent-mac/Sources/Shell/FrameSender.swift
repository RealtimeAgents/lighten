import Capture
import CoreGraphics
import Foundation
import ShellProtocol

/// Reads the controls of the window `frontmost` names, and of the windows `above` it, whose centre
/// lies in `visible` (global points), unless its app is one of `excludedApps`: `ElementReader.read`
/// in the app.
public typealias ReadControls = @Sendable (
    _ frontmost: Frontmost?, _ above: [UInt32], _ excludedApps: [String], _ visible: CGRect
) async -> Result<ElementTable, ElementSkip>

/// Reads the same windows in full, which takes longer than a frame may wait, until `stopped` says so:
/// `ElementReader.readWhole` in the app.
public typealias ReadWhole = @Sendable (
    _ frontmost: Frontmost?, _ above: [UInt32], _ excludedApps: [String], _ visible: CGRect,
    _ stopped: @escaping @Sendable () -> Bool
) async -> Result<ElementTable, ElementSkip>

/// What a frame takes from the main thread: the JPEG quality set last, the windows, and the apps
/// left out of the picture.
public struct FrameLook: Sendable {
    public var quality: Double
    /// The app in front with its topmost window, until the app says which has the keyboard.
    public var frontmost: Frontmost?
    /// The windows on the screen, every app's, front to back.
    public var onScreen: [OnScreenWindow]
    /// This app's own input box has the keyboard, and `frontmost` is what was in front before.
    public var composing: Bool
    public var excludedApps: [String]
    /// There is more than one display: the core is told where the window in front is.
    public var manyDisplays: Bool

    public init(
        quality: Double, frontmost: Frontmost?, onScreen: [OnScreenWindow] = [], composing: Bool = false,
        excludedApps: [String], manyDisplays: Bool = false
    ) {
        self.quality = quality
        self.frontmost = frontmost
        self.onScreen = onScreen
        self.composing = composing
        self.excludedApps = excludedApps
        self.manyDisplays = manyDisplays
    }

    /// Where the window in front is, in global points; nil while there is none.
    var frontPlace: CGRect? { onScreen.first { $0.id == frontmost?.window?.id }?.frame }

    /// The app in front is one the user leaves out of the picture.
    var frontLeftOut: Bool { frontmost?.bundleId.map(excludedApps.contains) == true }

    /// The ordinary windows of the app in front that are above the window in front, front to back:
    /// a question whether a page may do something, the suggestions under a field. They may have
    /// controls to click and need not have the keyboard.
    var above: [UInt32] {
        guard let front = frontmost, let place = onScreen.firstIndex(where: { $0.id == front.window?.id }) else {
            return []
        }
        return onScreen[..<place].filter { $0.pid == front.pid && $0.layer == 0 }.map(\.id)
    }

    /// The window in front as the frame tells it: without its title when its app is left out of
    /// the picture. The title names the document or the chat, and would go into the model's
    /// request and the records; the gate tells windows apart by their numbers.
    var sentFrontmost: Frontmost? {
        guard var front = frontmost, frontLeftOut else { return frontmost }
        front.window?.title = nil
        return front
    }
}

/// A frame sent to the core whose picture the shell still holds, with what was blacked out of it.
public struct HeldFrame: Sendable {
    public let pixels: FramePixels
    public let geometry: FrameGeometry
    /// The password fields of the frame, in image pixels.
    public let masks: [PixelRect]

    public init(pixels: FramePixels, geometry: FrameGeometry, masks: [PixelRect]) {
        self.pixels = pixels
        self.geometry = geometry
        self.masks = masks
    }
}

/// Sends the core every frame the store delivers: with the window in front, which is the one that has the
/// keyboard (`KeyboardWindow`), its controls and those of its app's windows above it, the pointer and the
/// times of its steps, and, when its picture changed, the picture as a JPEG with the password fields blacked
/// out. While a password is typed or a password manager is in front the whole picture is black and the title
/// and the controls are left out (`ScreenPrivacy`). How it reads the controls follows `perceive`
/// (`ElementRules.step`); until then the mode is `normal`.
///
/// A frame's own read stops short on a large window. The window is then read in full beside the
/// frames, none of which waits for it, and what that finds is sent on its own when it is done
/// (`ElementRules.wholeStep`).
public final class FrameSender: @unchecked Sendable {
    /// How many sent frames are remembered for `held`: as many as the capture history keeps.
    static let remembered = 64

    private let store: FrameStore
    private let core: Core
    private let clock: SessionClock
    private let read: ReadControls?
    private let readWhole: ReadWhole?
    private let look: @Sendable () async -> FrameLook?
    private let pointer: @Sendable () -> CGPoint
    private let controls: @Sendable (ElementTable?) -> Void
    private let probe: PrivacyProbe
    private let keyboard: KeyboardWindow
    private let lock = NSLock()
    private var state = State()

    private struct State {
        var mode = PerceiveMode.normal
        var reads = ElementsWhen.onChange
        /// Frames delivered so far, and the number of the newest whose picture changed.
        var delivered: UInt64 = 0
        var lastChange: UInt64 = 0
        /// The newest read that ended: the delivery it began at, the window it was of, and its
        /// table when it found one.
        var ended: (began: UInt64, window: WindowKey, table: ElementTable?)?
        /// The windows of the newest frame, as the main thread said them, and as the app in front
        /// did, which names the one that has the keyboard.
        var newest: (looked: WindowKey, window: WindowKey)?
        /// A read beside the frames is under way.
        var reading = false
        /// The newest read of a whole window, under way or ended; nil when what it found no longer
        /// counts.
        var whole: Whole?
        /// Such a read is at work, the newest or one that was told to stop: the next waits for it.
        var readingWhole = false
        /// The masks of the frames sent, by id, oldest first.
        var sent: [(id: FrameId, masks: [PixelRect])] = []
        var privacy = ScreenPrivacy()
        /// Where the core was told that the window in front is; nil with one display.
        var place: CGRect?
        /// The last picture sent was a hidden one: the first frame that shows the screen again
        /// carries its picture, though nothing changed.
        var pictureHidden = false
    }

    /// A read of a whole window, and the frame it goes on from.
    private struct Whole {
        /// The delivery of that frame, which tells one such read from another.
        let began: UInt64
        let frame: FrameId
        let geometry: FrameGeometry
        let look: FrameLook
        /// What the frame's own read had found.
        let quick: ElementTable
        var ended = false
        /// What it found; until it ends, what the read before it found.
        var table: ElementTable?
        /// When the next may begin though nothing but the picture changed.
        var restedUs: Micros = 0
    }

    /// - Parameters:
    ///   - read: reads the front window's controls; nil when the session reads none, and then no
    ///     frame is masked either.
    ///   - readWhole: reads the same window in full beside the frames; nil when nothing is to be
    ///     read beyond what each frame's own read reaches.
    ///   - look: what the frame takes from the main thread; nil once the session is gone.
    ///   - pointer: the pointer, in global points.
    ///   - controls: told each table a read gives, nil when it found none: the executor's.
    ///   - privacy: tells whether the screen is to be hidden from the models (`ScreenPrivacy`).
    ///   - keyboard: asks the app of a process which of its windows has the keyboard; it may take
    ///     longer than a frame waits. Nothing is asked when `read` is nil.
    public init(
        store: FrameStore, core: Core, clock: SessionClock, read: ReadControls?, readWhole: ReadWhole? = nil,
        look: @escaping @Sendable () async -> FrameLook?, pointer: @escaping @Sendable () -> CGPoint,
        controls: @escaping @Sendable (ElementTable?) -> Void, privacy: PrivacyProbe = .system,
        keyboard: @escaping @Sendable (Int64) -> KeyboardAnswer = { AccessibilityTargets.keyboardWindow(of: $0) }
    ) {
        self.store = store
        self.core = core
        self.clock = clock
        self.read = read
        self.readWhole = readWhole
        self.look = look
        self.pointer = pointer
        self.controls = controls
        self.probe = privacy
        self.keyboard = KeyboardWindow(ask: keyboard)
    }

    /// Whether the screen is hidden from the models now (`ScreenPrivacy`): no close-up is taken
    /// and no control is read for the core meanwhile.
    public var screenHidden: Bool { lock.withLock { state.privacy.isHidden } }

    /// Perceive this way from the next frame on.
    public func perceive(_ mode: PerceiveMode, elements: ElementsWhen) {
        lock.withLock {
            state.mode = mode
            state.reads = elements
        }
    }

    /// The displays are not what they were: where the window in front is has to be said again.
    public func displaysChanged() {
        lock.withLock { state.place = nil }
    }

    /// Before a frame, where its window in front is, when that is another place than the core was told.
    private func tellPlace(_ look: FrameLook) {
        // With no window in front the last one stands.
        guard let place = look.frontPlace else { return }
        let isNew = lock.withLock { () -> Bool in
            defer { state.place = place }
            return state.place != place
        }
        guard isNew else { return }
        let rect = Rect(x: place.minX, y: place.minY, w: place.width, h: place.height)
        core.send(event: .front(rect: rect), block: nil)
    }

    /// A frame this sender sent whose picture the store still has, or nil.
    public func held(_ id: FrameId) -> HeldFrame? {
        guard let masks = lock.withLock({ state.sent.last { $0.id == id }?.masks }),
            let frame = store.frame(id: id), let pixels = frame.pixels
        else { return nil }
        return HeldFrame(pixels: pixels, geometry: frame.geometry, masks: masks)
    }

    /// Where a frame this sender sent lately sits on the desktop, and what was blacked out of it
    /// in its image pixels; nil once the store no longer knows the frame.
    public func sent(_ id: FrameId) -> (geometry: FrameGeometry, masks: [PixelRect])? {
        guard let masks = lock.withLock({ state.sent.last { $0.id == id }?.masks }), let frame = store.frame(id: id)
        else { return nil }
        return (frame.geometry, masks)
    }

    /// The password fields known to be in the windows of `look`, in global points; nil while those
    /// windows are not read yet. For pictures of the screen that go another way than the frames:
    /// they are taken more often, so in a window that stays in front a field that moved is known
    /// with the next frame.
    public func passwordFields(in look: FrameLook) -> [CGRect]? {
        guard read != nil else { return [] }
        return lock.withLock {
            guard let newest = state.newest, newest.looked == WindowKey(look), let ended = state.ended,
                ended.window == newest.window
            else { return nil }
            return ended.table?.secureFields ?? []
        }
    }

    /// Sends frames until the calling task is cancelled or `look` gives nil.
    public func run() async {
        var display: UInt32?
        while let delivery = await store.nextDelivery() {
            let takenUs = clock.now()
            if let before = display, before != delivery.frame.geometry.displayID {
                // Only the controls on the display that was looked at before were read.
                lock.withLock {
                    state.ended = nil
                    state.whole = nil
                }
            }
            display = delivery.frame.geometry.displayID
            guard let looked = await self.look() else { return }
            var look = await atKeyboard(looked)
            let frontmostUs = clock.now()
            let frame = delivery.frame
            var window = WindowKey(look)
            let reason = probe.reason(look.frontmost)
            let (hidden, change) = lock.withLock {
                state.privacy.look(reason: reason, capturedUs: frame.capturedAtMicros, nowUs: clock.now())
            }
            var elementsUs: Micros?
            var skipped: [FrameStep] = []
            if read != nil {
                let (step, number, stale) = lock.withLock {
                    state.delivered += 1
                    if delivery.change != .nothing { state.lastChange = state.delivered }
                    let ended = state.ended
                    let stale = ended.map { state.lastChange > $0.began } ?? true
                    let known = ended?.window == window
                    // Read with a picture that had only just changed: a control that was on its way, as in
                    // a menu that opens by growing, may have been said to be where it was then. No picture
                    // tells when it has arrived for the app that says so, so the first frame that shows the
                    // screen at rest reads once more.
                    let early = delivery.change == .nothing && ended?.began == state.lastChange
                    let holds =
                        ended?.table.map {
                            known
                                && ElementRules.stillHolds(
                                    $0, frontmost: look.frontmost, pictureChanged: stale || early)
                        } ?? false
                    let step = ElementRules.step(
                        state.mode, state.reads, known: known, holds: holds, reading: state.reading)
                    if step == .readBeside { state.reading = true }
                    return (step, state.delivered, stale)
                }
                switch step {
                case .wait:
                    if await readControls(look, frame.geometry.desktopRect, began: number, beside: false) {
                        // The keyboard moved between windows that stayed as they were: the frame
                        // says so at once, with the controls that belong to it.
                        look = await atKeyboard(look)
                        window = WindowKey(look)
                        await readControls(look, frame.geometry.desktopRect, began: number, beside: false)
                    }
                    elementsUs = clock.now()
                case .readBeside:
                    Task { [look] in
                        await self.readControls(look, frame.geometry.desktopRect, began: number, beside: true)
                    }
                    if stale { skipped = [.elements] }
                case .keep:
                    if stale { skipped = [.elements] }
                }
            }
            let (table, reads) = lock.withLock {
                state.newest = (WindowKey(looked), window)
                return (state.ended.flatMap { $0.window == window ? $0.table : nil }, state.reads)
            }
            let size = frame.geometry.imageSize
            let masks =
                hidden
                ? [PixelRect(x: 0, y: 0, width: size.width, height: size.height)]
                : (table?.secureFields ?? []).compactMap { frame.geometry.pixelRect(coveringDesktopRect: $0) }
            let shownAgain = lock.withLock {
                state.sent.append((frame.id, masks))
                if state.sent.count > FrameSender.remembered { state.sent.removeFirst() }
                return !hidden && state.pictureHidden
            }
            // A frame that shows no change goes without its picture: the core has it already, but
            // for the first that shows the screen again, whose picture the core has only black.
            var jpeg: Data?
            var encodedUs: Micros?
            if delivery.change != .nothing || shownAgain, let pixels = frame.pixels {
                jpeg = (masks.isEmpty ? pixels : pixels.blackedOut(masks)).jpeg(quality: look.quality)
                encodedUs = clock.now()
                lock.withLock { state.pictureHidden = hidden }
            }
            // Before the frame, so that the core takes it as hidden or shown.
            switch change {
            case .hidden(let why)?: core.send(event: .status(code: .screenHidden, detail: why), block: nil)
            case .shown?: core.send(event: .status(code: .screenShown, detail: "the screen is shown again"), block: nil)
            case nil: break
            }
            if look.manyDisplays { tellPlace(look) }
            var frontmost = look.sentFrontmost
            if hidden { frontmost?.window?.title = nil }
            let pointer = frame.geometry.imagePoint(forDesktopPoint: pointer())
            core.send(
                event: .frame(
                    frameId: frame.id, capturedUs: frame.capturedAtMicros, geometry: Geometry(frame.geometry),
                    changed: shownAgain && delivery.change == .nothing ? .everything : Changed(delivery.change),
                    skipped: UInt32(delivery.skipped), frontmost: frontmost,
                    pointer: pointer.map { Point(x: $0.x, y: $0.y) },
                    elements: reads == .off || hidden ? nil : table.map { Elements($0, geometry: frame.geometry) },
                    stages: FrameStages(
                        arrivedUs: frame.arrivedAtMicros, takenUs: takenUs, frontmostUs: frontmostUs,
                        elementsUs: elementsUs, encodedUs: encodedUs, skipped: skipped)),
                block: jpeg)
            if readWhole != nil { goOn(from: frame, look, table: hidden ? nil : table) }
        }
    }

    /// `look` with the window that has the keyboard as the one in front, as far as it is known. An app
    /// the user leaves out of the picture is asked nothing, nor is any where no controls are read.
    private func atKeyboard(_ look: FrameLook) async -> FrameLook {
        guard read != nil, !look.frontLeftOut, let front = look.frontmost else { return look }
        let window = await keyboard.window(of: front, among: look.onScreen, asks: !look.composing)
        var look = look
        look.frontmost?.window = window
        return look
    }

    /// Has the window of the frame just sent read in full, beside the frames, where the frame's own
    /// read, which found `table`, stopped short and no such read serves it (`ElementRules.wholeStep`).
    /// In `motion` none is: the app has its own pictures to draw, as fast as it can.
    private func goOn(from frame: CapturedFrame, _ look: FrameLook, table: ElementTable?) {
        let starts = lock.withLock { () -> Whole? in
            let read = state.mode == .normal && state.reads != .off ? table : nil
            let last = state.whole
            switch ElementRules.wholeStep(
                read, last: last?.quick, underWay: last.map { !$0.ended } ?? false,
                changed: last.map { state.lastChange > $0.began } ?? false,
                rested: last.map { clock.now() >= $0.restedUs } ?? false)
            {
            case .keep: return nil
            case .stop: state.whole = nil
            case .start:
                // It starts only where there is a table.
                state.whole = Whole(
                    began: state.delivered, frame: frame.id, geometry: frame.geometry, look: look, quick: read!,
                    table: last?.table)
            }
            // One at work, no longer the newest, stops, and then takes up the new one.
            guard let whole = state.whole, !state.readingWhole else { return nil }
            state.readingWhole = true
            return whole
        }
        if let starts { Task { await self.readWholes(from: starts) } }
    }

    /// Reads whole windows one after another, from `first` on, as long as a newer one was asked for
    /// meanwhile, and sends the core what a read found that was not stopped.
    private func readWholes(from first: Whole) async {
        var next: Whole? = first
        while let whole = next {
            let startedUs = clock.now()
            // Only called when there is a reader.
            let found = await readWhole!(
                whole.look.frontmost, whole.look.above, whole.look.excludedApps, whole.geometry.desktopRect
            ) { [self] in lock.withLock { state.whole?.began != whole.began } }
            let endedUs = clock.now()
            let table = try? found.get()
            next = lock.withLock { () -> Whole? in
                guard var newest = state.whole, newest.began == whole.began else {
                    if state.whole == nil { state.readingWhole = false }
                    return state.whole
                }
                newest.ended = true
                newest.table = table
                newest.restedUs = endedUs + (endedUs - startedUs)
                state.whole = newest
                state.readingWhole = false
                // The executor finds a control the frames' own reads do not reach by it. Told with
                // the lock held, so that a newer table never comes before this one.
                if let table, let quick = state.ended?.table {
                    controls(ElementRules.completed(quick, by: table))
                }
                return nil
            }
            if let table, lock.withLock({ state.whole?.began == whole.began }) {
                let elements = Elements(table, geometry: whole.geometry)
                core.send(event: .elements(frameId: whole.frame, elements: elements), block: nil)
            }
        }
    }

    /// Reads the controls for the frame of delivery `began` and keeps what it found, unless a read
    /// that began later ended first. Whether the app said meanwhile that another of its windows has
    /// the keyboard than the one `look` has in front.
    @discardableResult
    private func readControls(_ look: FrameLook, _ visible: CGRect, began: UInt64, beside: Bool) async -> Bool {
        let window = WindowKey(look)
        // Only called when there is a reader.
        let found = await read!(look.frontmost, look.above, look.excludedApps, visible)
        let table = try? found.get()
        lock.withLock {
            if beside { state.reading = false }
            guard state.ended.map({ began >= $0.began }) ?? true else { return }
            state.ended = (began, window, table)
            // A click in the background lands on a control of the table the model saw last.
            controls(table.map { ElementRules.completed($0, by: state.whole?.table) })
        }
        // While this app's own input box has the keyboard, it goes back to where it was.
        guard !look.composing, let front = look.frontmost, let at = table?.keyboard else { return false }
        return keyboard.heard(at, of: front, among: look.onScreen)
    }
}

/// The windows whose controls go with a frame, the one in front and then those above it, as far as
/// they are told apart from another frame's.
private struct WindowKey: Equatable {
    let pid: Int64?
    let windows: [UInt32]

    init(_ look: FrameLook) {
        pid = look.frontmost?.pid
        windows = (look.frontmost?.window.map { [$0.id] } ?? []) + look.above
    }
}
