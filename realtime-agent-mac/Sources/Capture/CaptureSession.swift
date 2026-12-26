import AppKit
import ScreenCaptureKit

/// What to capture and how often to deliver it.
public struct CaptureSettings: Equatable, Sendable {
    /// The display to capture (`DisplayInfo.id`).
    public var displayID: UInt32
    /// The image is the display scaled down to fit this, keeping its shape; never scaled up.
    public var maxImageSize = PixelSize(width: 1024, height: 768)
    /// Frames a second the stream produces.
    public var captureRate = CaptureSettings.normalCaptureRate
    /// Whether this app's own windows are in the picture. They are left out unless this is set.
    public var includesOwnWindows = false
    /// Whether the pointer is drawn into the picture. It is not where an action is checked against
    /// the picture: every move of the pointer would count as a change of the pixels under it.
    public var showsCursor = false
    /// Apps whose windows are left out of the picture, by bundle identifier: the user's choice.
    public var excludedApps: [String] = []
    /// The most frames a second handed to the consumer.
    public var maxDeliveriesPerSecond = 4.0
    /// While nothing changes, a frame is still handed to the consumer this often.
    public var heartbeatSeconds = 1.0

    /// The capture rate the settings start with.
    public static let normalCaptureRate = 15

    public init(displayID: UInt32) {
        self.displayID = displayID
    }

    /// Whether the windows of the app `pid`, whose bundle identifier is `bundleID`, are left out
    /// of the picture when this process is `ownPID`.
    public func leavesOut(pid: Int32, bundleID: String?, ownPID: Int32) -> Bool {
        (pid == ownPID && !includesOwnWindows) || bundleID.map(excludedApps.contains) == true
    }
}

/// Why capture is not running.
public enum CaptureFailure: Error, Equatable, Sendable {
    /// This app does not have the Screen Recording permission.
    case permissionMissing
    /// The display to capture is not connected.
    case displayGone(UInt32)
    /// The system does not list this app, so its windows cannot be kept out of the picture.
    case ownAppNotListed
    /// Another running copy of this app has the system's capture service (`CaptureClaim`); the text
    /// is where that copy is, empty when that is not known. Capture starts by itself once it quit.
    case otherCopy(String)
    /// The system's capture service did not answer. It is asked again (`StreamRestart`).
    case noAnswer
    /// The stream did not start; the text is the system's.
    case startFailed(String)
    /// The system stopped the running stream; the text is the system's.
    case streamStopped(String)
}

/// Why a close-up was not taken, in plain words for the model.
public struct CloseUpFailure: Error, Equatable, Sendable {
    public let reason: String

    public init(_ reason: String) {
        self.reason = reason
    }
}

/// Whether a stream the system stopped is started again, and when. The system's capture service
/// restarts now and then (and with it every app's stream ends, "application connection being
/// interrupted"); a session that stayed stopped after that left the agent blind until the app was
/// started again.
public enum StreamRestart {
    /// The wait before each try, in seconds: the service takes a moment to come back.
    public static let waits: [Double] = [0.5, 2, 5, 10]

    /// False for what the user did: Stop in the system's menu (`userStopped`), or the permission
    /// taken away (`userDeclined`). `code` is the `SCStreamError`'s.
    public static func startsAgain(afterCode code: Int) -> Bool {
        code != SCStreamError.Code.userStopped.rawValue && code != SCStreamError.Code.userDeclined.rawValue
    }

    /// Whether a stream that ran and did not start again, for a change of the settings or of the
    /// displays, is worth another try. Just then the system may not answer, or not list yet what is
    /// there. Without the permission no try helps.
    static func startsAgain(after failure: CaptureFailure) -> Bool { failure != .permissionMissing }
}

/// What a session tells its owner without being asked.
public enum CaptureEvent: Sendable {
    /// The displays changed. Frames from here on carry the new layout's counter; if capture was
    /// running, or was wanted and could not run on the displays before, it starts again by
    /// itself, and a `failed` follows if it could not, and a `resumed` once it could after all.
    case displaysChanged(DisplayLayout)
    /// Capture was running and is not any more. A stream the system stopped was tried again first
    /// (`StreamRestart`); this follows only when no try worked, or when the user stopped it.
    case failed(CaptureFailure)
    /// The stream runs but gave a sample without a picture: what the screen shows is not known,
    /// and no frame counts as the newest, until `resumed`.
    case gap
    /// The first picture after a `gap` is recorded, or capture started by itself after a start that
    /// failed, or after a `failed`.
    case resumed
}

/// Captures one display continuously into `frames`, follows the display layout, and reports what
/// goes wrong as values. Start, stop and settings changes run one after another in the order
/// they were asked for.
@MainActor
public final class CaptureSession {
    /// The session's frames: the history to look frames up in and the slot the consumer takes from.
    public nonisolated let frames: FrameStore
    /// Display changes and failures, in order. For one reader.
    public nonisolated let events: AsyncStream<CaptureEvent>
    public private(set) var settings: CaptureSettings
    /// The displays as last seen, with the layout counter.
    public private(set) var layout: DisplayLayout
    public var isRunning: Bool { running != nil }

    private struct Running {
        let stream: SCStream
        let output: StreamOutput
        let geometry: FrameGeometry
        let configuration: SCStreamConfiguration
    }

    private let clock: SessionClock
    private let announce: AsyncStream<CaptureEvent>.Continuation
    private let frameQueue = DispatchQueue(label: "io.github.realtimeagents.agent.capture", qos: .userInteractive)
    private var running: Running?
    /// Capture was asked for and not stopped since: a stream the system stops is started again.
    private var wanted = false
    /// The output of a stream that is starting, so a display change can silence it too.
    private var starting: StreamOutput?
    private var lastOperation: Task<Void, Never>?
    /// Another copy of this app has the capture service, and it is seen to when that one quits.
    private var waitsForOtherCopy = false
    private var displayWatch: DisplayWatch?
    private nonisolated(unsafe) var launchWatch: NSObjectProtocol?

    /// - Parameters:
    ///   - clock: the session's clock; frames are stamped on it.
    ///   - historyCapacity: how many of the most recent frames can be looked up by id. Every
    ///     sample is a frame, changed or not, so this many frames last `historyCapacity /
    ///     captureRate` seconds.
    ///   - pixelHistoryCapacity: how many of the most recent pictures keep their pixels.
    public init(
        settings: CaptureSettings, clock: SessionClock = SessionClock(), historyCapacity: Int = 64,
        pixelHistoryCapacity: Int = 8
    ) {
        self.settings = settings
        self.clock = clock
        let (events, announce) = AsyncStream<CaptureEvent>.makeStream()
        self.events = events
        self.announce = announce
        frames = FrameStore(
            clock: clock, historyCapacity: historyCapacity, pixelHistoryCapacity: pixelHistoryCapacity,
            maxDeliveriesPerSecond: settings.maxDeliveriesPerSecond, heartbeatSeconds: settings.heartbeatSeconds,
            onGap: { gap in announce.yield(gap ? .gap : .resumed) })
        layout = DisplayLayout(displays: DisplayInfo.current())
        displayWatch = DisplayWatch { [weak self] in self?.displaysMayHaveChanged() }
        launchWatch = NSWorkspace.shared.notificationCenter.addObserver(
            forName: NSWorkspace.didLaunchApplicationNotification, object: nil, queue: .main
        ) { [weak self] note in
            let app = note.userInfo?[NSWorkspace.applicationUserInfoKey] as? NSRunningApplication
            MainActor.assumeIsolated { self?.appLaunched(app?.bundleIdentifier) }
        }
    }

    deinit {
        if let launchWatch { NSWorkspace.shared.notificationCenter.removeObserver(launchWatch) }
    }

    /// Starts capturing. On success returns the geometry the frames will have. Does nothing when
    /// already running.
    @discardableResult
    public func start() async -> Result<FrameGeometry, CaptureFailure> {
        await inOrder {
            let result = await self.startStream()
            switch result {
            case .success: self.wanted = true
            case .failure(.otherCopy):
                self.wanted = true
                self.startOnceFree()
            case .failure(.noAnswer):
                self.wanted = true
                self.startAgain(after: .noAnswer, isTold: true)
            case .failure: break
            }
            return result
        }.value
    }

    /// Stops capturing. The frames recorded so far stay in `frames`.
    public func stop() async {
        await inOrder {
            self.wanted = false
            await self.stopStream()
        }.value
    }

    /// Changes the settings. The delivery pace changes at once, and so does the capture rate of a
    /// running stream; a change to what is captured restarts a running stream, and the result is
    /// that restart's. One that failed is tried again by itself, and `resumed` says when it worked.
    @discardableResult
    public func apply(_ settings: CaptureSettings) async -> Result<Void, CaptureFailure> {
        await inOrder {
            let old = self.settings
            self.settings = settings
            self.frames.setPace(
                maxDeliveriesPerSecond: settings.maxDeliveriesPerSecond, heartbeatSeconds: settings.heartbeatSeconds)
            var paced = old
            paced.maxDeliveriesPerSecond = settings.maxDeliveriesPerSecond
            paced.heartbeatSeconds = settings.heartbeatSeconds
            paced.captureRate = settings.captureRate
            guard let running = self.running else { return .success(()) }
            if paced == settings {
                guard old.captureRate != settings.captureRate else { return .success(()) }
                // A restart would leave a gap of a few hundred milliseconds just as motion begins.
                running.configuration.minimumFrameInterval = CMTime(
                    value: 1, timescale: CMTimeScale(settings.captureRate))
                let (stream, configuration) = (running.stream, running.configuration)
                do {
                    try await TimeLimit.run(seconds: CaptureSession.answerSeconds) {
                        try await stream.updateConfiguration(configuration)
                    }
                    return .success(())
                } catch {
                    // Restarted with it below.
                }
            }
            await self.stopStream()
            let started = await self.startStream()
            if case .failure(let failure) = started { self.startLater(after: failure) }
            return started.map { _ in }
        }.value
    }

    /// Takes a picture of `area`, a part of the desktop in global points on the display
    /// `displayID`, anew and apart from the stream, `size` pixels in size, with what the stream
    /// leaves out left out: a close-up a model asked for. Fails, with why in plain words, when the
    /// displays are no longer those of the layout `counter`.
    public func closeUp(of area: CGRect, onDisplay displayID: UInt32, size: PixelSize, layout counter: UInt64) async
        -> Result<FramePixels, CloseUpFailure>
    {
        displaysMayHaveChanged()
        guard layout.counter == counter else {
            return .failure(CloseUpFailure("the displays changed since that screenshot"))
        }
        guard let display = layout.displays.first(where: { $0.id == displayID }) else {
            return .failure(CloseUpFailure("display \(displayID) is not connected"))
        }
        guard ScreenAccess.granted else {
            return .failure(CloseUpFailure("the Screen Recording permission is missing"))
        }
        guard CaptureClaim.own.takenBy() == nil else {
            return .failure(CloseUpFailure("another copy of this app has the screen"))
        }
        do {
            let content = try await CaptureSession.listed()
            guard let target = content.displays.first(where: { $0.displayID == displayID }) else {
                return .failure(CloseUpFailure("display \(displayID) is not connected"))
            }
            let configuration = SCStreamConfiguration()
            // In the display's own points, from its top-left corner.
            configuration.sourceRect = area.offsetBy(dx: -display.frame.minX, dy: -display.frame.minY)
            configuration.width = size.width
            configuration.height = size.height
            // As the stream: the picture fills the size, which keeps the area's shape to a pixel.
            configuration.fillsItsSize()
            configuration.pixelFormat = kCVPixelFormatType_32BGRA
            configuration.colorSpaceName = CGColorSpace.sRGB
            configuration.showsCursor = false
            let filter = CaptureSession.filter(target, content, settings)
            let sample = try await TimeLimit.run(seconds: CaptureSession.answerSeconds) {
                try await SinglePicture.taken(filter, configuration)
            }
            guard let buffer = sample.imageBuffer else { return .failure(CloseUpFailure("the system gave no picture")) }
            return .success(StreamOutput.copy(buffer))
        } catch is TimeLimit.Passed {
            return .failure(CloseUpFailure("the system's capture service did not answer"))
        } catch {
            return .failure(CloseUpFailure("the system did not take the picture: \(error.localizedDescription)"))
        }
    }

    /// Runs `operation` after every operation asked for before it.
    private func inOrder<T: Sendable>(_ operation: @escaping @MainActor () async -> T) -> Task<T, Never> {
        let previous = lastOperation
        let task = Task { @MainActor in
            await previous?.value
            return await operation()
        }
        lastOperation = Task { _ = await task.value }
        return task
    }

    private func startStream() async -> Result<FrameGeometry, CaptureFailure> {
        if let running { return .success(running.geometry) }
        // The display list may be older than the last change: its notification comes later.
        displaysMayHaveChanged()
        // The display's place and the layout's number are read here, together. The displays can
        // change while this function waits below, and a frame must never carry the place from
        // one layout under the number of another.
        let layout = self.layout
        guard let display = layout.displays.first(where: { $0.id == settings.displayID }) else {
            return .failure(.displayGone(settings.displayID))
        }
        guard ScreenAccess.granted else { return .failure(.permissionMissing) }
        if let copy = CaptureClaim.own.takenBy() { return .failure(.otherCopy(copy)) }

        let filter: SCContentFilter
        do {
            let content = try await CaptureSession.listed()
            guard let target = content.displays.first(where: { $0.displayID == display.id }) else {
                return .failure(.displayGone(display.id))
            }
            if !settings.includesOwnWindows, !content.applications.contains(where: { $0.processID == getpid() }) {
                return .failure(.ownAppNotListed)
            }
            filter = CaptureSession.filter(target, content, settings)
        } catch {
            return .failure(CaptureSession.failure(for: error))
        }
        // The displays changed while the system listed what can be captured: start over with them.
        guard layout.counter == self.layout.counter else { return await startStream() }

        let geometry = FrameGeometry(
            imageSize: display.pixelSize.fitted(within: settings.maxImageSize), desktopRect: display.frame,
            displayID: display.id, layout: layout.counter)
        let configuration = SCStreamConfiguration()
        configuration.width = geometry.imageSize.width
        configuration.height = geometry.imageSize.height
        // The fitted size can be off the display's shape by a fraction of a pixel. Filling it keeps
        // the image's edges on the display's edges, which the mapping to desktop points relies on.
        configuration.fillsItsSize()
        configuration.minimumFrameInterval = CMTime(value: 1, timescale: CMTimeScale(settings.captureRate))
        configuration.pixelFormat = kCVPixelFormatType_32BGRA
        configuration.colorSpaceName = CGColorSpace.sRGB
        configuration.showsCursor = settings.showsCursor

        let output = StreamOutput(geometry: geometry, clock: clock, store: frames) { [weak self] stream, error in
            Task { @MainActor in self?.streamStopped(stream, error) }
        }
        starting = output
        defer { starting = nil }
        let stream: SCStream
        do {
            stream = try await TimeLimit.run(seconds: CaptureSession.answerSeconds) {
                await StreamMaker.made(filter, configuration, output)
            }
            try stream.addStreamOutput(output, type: .screen, sampleHandlerQueue: frameQueue)
            try await TimeLimit.run(
                seconds: CaptureSession.answerSeconds,
                late: { _ in Task { try? await stream.stopCapture() } }
            ) { try await stream.startCapture() }
        } catch {
            output.end()
            return .failure(CaptureSession.failure(for: error))
        }
        guard geometry.layout == self.layout.counter else {
            // The displays changed while the stream was starting, and its output was silenced.
            await CaptureSession.end(stream)
            return await startStream()
        }
        running = Running(stream: stream, output: output, geometry: geometry, configuration: configuration)
        return .success(geometry)
    }

    /// What the system can capture now. Not only apps with windows on screen: this app may have none
    /// now and show one later.
    private static func listed() async throws -> SCShareableContent {
        try await TimeLimit.run(seconds: answerSeconds) {
            try await SCShareableContent.excludingDesktopWindows(false, onScreenWindowsOnly: false)
        }
    }

    /// What the stream shows: the display without the apps the settings leave out.
    private static func filter(
        _ display: SCDisplay, _ content: SCShareableContent, _ settings: CaptureSettings
    ) -> SCContentFilter {
        let left = content.applications.filter {
            settings.leavesOut(pid: $0.processID, bundleID: $0.bundleIdentifier, ownPID: getpid())
        }
        return SCContentFilter(display: display, excludingApplications: left, exceptingWindows: [])
    }

    /// An app the settings leave out started: the filter is made again, since it names the apps
    /// that ran when it was made.
    private func appLaunched(_ bundleID: String?) {
        guard let bundleID, settings.excludedApps.contains(bundleID) else { return }
        _ = inOrder {
            guard let current = self.running else { return }
            do {
                let content = try await CaptureSession.listed()
                guard let display = content.displays.first(where: { $0.displayID == current.geometry.displayID })
                else { return }
                let (stream, filter) = (current.stream, CaptureSession.filter(display, content, self.settings))
                try await TimeLimit.run(seconds: CaptureSession.answerSeconds) {
                    try await stream.updateContentFilter(filter)
                }
            } catch {
                // Capture stops rather than show the app; a stream made anew leaves it out.
                await self.stopStream()
                let failure = CaptureFailure.startFailed("the picture could not leave out \(bundleID): \(error)")
                self.announce.yield(.failed(failure))
                self.startLater(after: failure)
            }
        }
    }

    private func stopStream() async {
        guard let current = running else { return }
        running = nil
        current.output.end()
        await CaptureSession.end(current.stream)
    }

    /// An error here says the stream had already stopped, which is what was asked for.
    private static func end(_ stream: SCStream) async {
        try? await TimeLimit.run(seconds: answerSeconds) { try await stream.stopCapture() }
    }

    private func displaysMayHaveChanged() {
        guard layout.update(DisplayInfo.current()) else { return }
        // No frame of the old layout is recorded once the owner has been told of the new one.
        running?.output.end()
        starting?.end()
        announce.yield(.displaysChanged(layout))
        _ = inOrder {
            let wasRunning = self.running != nil
            if let current = self.running {
                guard current.geometry.layout != self.layout.counter else { return }
                await self.stopStream()
            } else if !self.wanted {
                return
            }
            // Wanted and not running: an earlier change took the captured display away and the
            // start failed. This change may have brought it back: a display that was unplugged and
            // is plugged in again.
            switch await self.startStream() {
            case .success: if !wasRunning { self.announce.yield(.resumed) }
            case .failure(let failure):
                self.announce.yield(.failed(failure))
                self.startLater(after: failure)
            }
        }
    }

    private func streamStopped(_ stream: SCStream, _ error: Error) {
        // In order with the rest, so that a stream that stops as it starts is seen once it is the
        // running one.
        _ = inOrder {
            guard let current = self.running, current.stream === stream else { return }
            self.running = nil
            current.output.end()
            let stopped = CaptureFailure.streamStopped(error.localizedDescription)
            guard self.wanted, StreamRestart.startsAgain(afterCode: (error as NSError).code) else {
                // The user's own stop holds until the owner starts capture again: a try still
                // waiting from an earlier stream's end must not start one against it.
                self.wanted = false
                self.announce.yield(.failed(stopped))
                return
            }
            self.startAgain(after: stopped, isTold: false)
        }
    }

    /// A stream that ran did not start again because of `failure`, which the owner is told of: it is
    /// tried later.
    private func startLater(after failure: CaptureFailure) {
        if case .otherCopy = failure { return startOnceFree() }
        if StreamRestart.startsAgain(after: failure) { startAgain(after: failure, isTold: true) }
    }

    /// Tries to start the stream again after each of `StreamRestart.waits`, between which other
    /// operations run; tells the owner of `stopped` only when none of the tries worked, or, when it
    /// `isTold` already, that one did. A stop, or a start by someone else, meanwhile ends the tries.
    private func startAgain(after stopped: CaptureFailure, isTold: Bool) {
        Task { @MainActor [weak self] in
            for wait in StreamRestart.waits {
                try? await Task.sleep(nanoseconds: UInt64(wait * 1_000_000_000))
                guard let self else { return }
                let started = await self.inOrder { () -> Bool? in
                    // Stopped by its owner meanwhile, or running again already: nothing to do.
                    guard self.wanted, self.running == nil else { return nil }
                    if case .success = await self.startStream() { return true }
                    return false
                }.value
                if started == true, isTold { self.announce.yield(.resumed) }
                if started != false { return }
            }
            guard let self, self.wanted, self.running == nil else { return }
            self.announce.yield(.failed(stopped))
        }
    }

    /// Starts the stream once the other copy of this app has quit, and tells the owner, who was told
    /// that there is one.
    private func startOnceFree() {
        guard !waitsForOtherCopy else { return }
        waitsForOtherCopy = true
        Task { @MainActor [weak self] in
            while true {
                try? await Task.sleep(nanoseconds: 1_000_000_000)
                guard let self else { return }
                let isOver = await self.inOrder { () -> Bool in
                    guard self.wanted, self.running == nil else { return true }
                    switch await self.startStream() {
                    case .success: self.announce.yield(.resumed)
                    case .failure(.otherCopy): return false
                    case .failure(let failure):
                        self.announce.yield(.failed(failure))
                        self.startLater(after: failure)
                    }
                    return true
                }.value
                guard isOver else { continue }
                self.waitsForOtherCopy = false
                return
            }
        }
    }

    /// How long the capture service may take for one answer; it needs a few hundred milliseconds.
    private static let answerSeconds = 10.0

    private static func failure(for error: Error) -> CaptureFailure {
        if error is TimeLimit.Passed { return .noAnswer }
        if let error = error as? SCStreamError, error.code == .userDeclined {
            ScreenAccess.refused()
            return .permissionMissing
        }
        return .startFailed(error.localizedDescription)
    }
}

/// Calls back on the main thread when the system says the displays changed, for as long as it lives.
private final class DisplayWatch {
    private let token: NSObjectProtocol

    init(changed: @escaping @MainActor () -> Void) {
        token = NotificationCenter.default.addObserver(
            forName: NSApplication.didChangeScreenParametersNotification, object: nil, queue: .main
        ) { _ in
            MainActor.assumeIsolated { changed() }
        }
    }

    deinit {
        NotificationCenter.default.removeObserver(token)
    }
}

/// Receives one stream's samples on the frame queue and records them as frames.
final class StreamOutput: NSObject, SCStreamOutput, SCStreamDelegate, @unchecked Sendable {
    private let geometry: FrameGeometry
    private let clock: SessionClock
    private let store: FrameStore
    private let stopped: (SCStream, Error) -> Void
    private let lock = NSLock()
    private var ended = false
    /// Set while what the screen showed since the last recorded frame is not accounted for: at the
    /// start, and after a sample that could not be read. The next image is then everything.
    private var gap = true

    init(
        geometry: FrameGeometry, clock: SessionClock, store: FrameStore,
        stopped: @escaping (SCStream, Error) -> Void
    ) {
        self.geometry = geometry
        self.clock = clock
        self.store = store
        self.stopped = stopped
    }

    /// Records nothing more. Returns once a sample being recorded is done.
    func end() {
        lock.withLock { ended = true }
    }

    func stream(_ stream: SCStream, didStopWithError error: Error) {
        stopped(stream, error)
    }

    func stream(_ stream: SCStream, didOutputSampleBuffer sample: CMSampleBuffer, of type: SCStreamOutputType) {
        let arrived = clock.now()
        lock.lock()
        defer { lock.unlock() }
        guard !ended else { return }
        guard
            let info = (CMSampleBufferGetSampleAttachmentsArray(sample, createIfNecessary: false)
                as? [[SCStreamFrameInfo: Any]])?.first,
            let status = (info[.status] as? Int).flatMap(SCFrameStatus.init(rawValue:)),
            // The display time is in host ticks; before the session's clock started it has no place.
            let captured = (info[.displayTime] as? UInt64).flatMap(clock.micros(hostTicks:))
        else { return lost() }
        switch status {
        case .idle:
            // Nothing changed since the last sample, which is only worth recording if that one was.
            if !gap { store.recordUnchanged(capturedAtMicros: captured, arrivedAtMicros: arrived) }
        case .complete:
            guard let buffer = sample.imageBuffer else { return lost() }
            let pixels = StreamOutput.copy(buffer)
            var geometry = self.geometry
            geometry.imageSize = PixelSize(width: pixels.width, height: pixels.height)
            let dirty = (info[.dirtyRects] as? [NSDictionary])?.compactMap {
                CGRect(dictionaryRepresentation: $0 as CFDictionary)
            }
            // The system reports rectangles where the picture did not change: a window this
            // stream leaves out, or one covered by another, was redrawn there, or the pointer,
            // which is not drawn, moved. Joined, such rectangles are bands nearly as wide as the
            // screen, which would refuse every click. So the change is where the pixels differ
            // from the previous picture.
            var changed = FrameChange.everything
            if !gap, let previous = store.newest?.pixels {
                changed = FrameChange(dirtyRects: dirty, pixels: pixels, previous: previous)
            }
            gap = false
            guard changed != .nothing else {
                store.recordUnchanged(capturedAtMicros: captured, arrivedAtMicros: arrived)
                return
            }
            store.recordImage(
                pixels, geometry: geometry, changed: changed, capturedAtMicros: captured, arrivedAtMicros: arrived)
        default:
            // Blank, suspended, started, stopped: no picture, and no word that the last one holds.
            lost()
        }
    }

    /// A sample came without a picture. Called with the lock held.
    private func lost() {
        // The store is told once, and only after a frame of this stream: before its first one the
        // stream is still starting, which its owner knows.
        if !gap { store.recordGap() }
        gap = true
    }

    /// The system reuses its buffers after a few frames, so the history keeps a copy.
    static func copy(_ buffer: CVPixelBuffer) -> FramePixels {
        CVPixelBufferLockBaseAddress(buffer, .readOnly)
        defer { CVPixelBufferUnlockBaseAddress(buffer, .readOnly) }
        let rowBytes = CVPixelBufferGetBytesPerRow(buffer), height = CVPixelBufferGetHeight(buffer)
        let base = CVPixelBufferGetBaseAddress(buffer)!  // a locked, unplanar buffer has a base address
        return FramePixels(
            width: CVPixelBufferGetWidth(buffer), height: height, bytesPerRow: rowBytes,
            bytes: Data(bytes: base, count: rowBytes * height))
    }
}
