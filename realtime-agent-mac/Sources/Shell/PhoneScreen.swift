import AgentLink
import AgentLinkSystem
import Capture
import CoreGraphics
import Foundation
import ShellProtocol

/// Makes video of pictures of the screen: `ScreenEncoder` in the app.
protocol PictureEncoder: Sendable {
    func encode(_ picture: ScreenEncoder.Picture) async throws -> VideoFrame?
    func setRate(_ bitsPerSecond: Int)
}

extension ScreenEncoder: PictureEncoder {}

/// Turns the pictures that a store delivers into video for a phone, from a key frame on, and hides
/// what is hidden from the models: the whole picture while a password is typed or a password
/// manager is in front (`ScreenPrivacy`), and the password fields of the window in front. While
/// nothing changes nothing is sent, but for one more frame after the last change: the encoder
/// draws the picture sharp then, which it had no bits for in the midst of motion. It runs once.
final class PhonePictures: @unchecked Sendable {
    struct Parts: Sendable {
        var clock: SessionClock
        /// What the picture is hidden by comes from the main thread; nil once the session is gone.
        var look: @Sendable () async -> FrameLook?
        /// `FrameSender.passwordFields`.
        var passwordFields: @Sendable (FrameLook) -> [CGRect]?
        var privacy: PrivacyProbe
        var encoder: any PictureEncoder
        var send: @Sendable (VideoFrame) async -> Void
        /// Why the phone does not see the screen, nil when it does: with each picture, and when the
        /// first one is not there after `patienceNs`.
        var hidden: @Sendable (Hidden?) async -> Void
        /// The system gives no picture, and says nothing, while the Mac is locked or its display off.
        var patienceNs: UInt64 = 2_000_000_000
    }

    /// How long a picture that cannot be shown yet, or that the encoder left out, waits for the
    /// next try; and how long after the encoder failed.
    private static let retryNs: UInt64 = 50_000_000
    private static let brokenNs: UInt64 = 1_000_000_000

    private let parts: Parts
    private let lock = NSLock()
    private var pace: VideoPace

    init(_ parts: Parts) {
        self.parts = parts
        pace = VideoPace(now: Double(parts.clock.now()) / 1_000_000)
    }

    /// The phone has shown this frame.
    func seen(_ number: UInt32) {
        lock.withLock { pace.seen(number) }
    }

    /// Until the calling task is cancelled.
    func run(_ frames: FrameStore) async {
        var privacy = ScreenPrivacy()
        /// The newest picture is still to be sent, though the store handed it on already.
        var owes = true
        /// The picture sent last, and what was blacked out of it.
        var sent: (pixels: FramePixels, masks: [PixelRect])?
        /// The picture sent last was in motion, and may be sent once more to be sharp.
        var isRough = false
        let patience = Task { [parts] in
            try await Task.sleep(nanoseconds: parts.patienceNs)
            await parts.hidden(.noPicture)
        }
        defer { patience.cancel() }
        while !Task.isCancelled {
            // Only then a picture is taken: a slow network gets fewer, and none of them old.
            while !lock.withLock({ pace.mayEncode() }) {
                try? await Task.sleep(nanoseconds: 10_000_000)
                if Task.isCancelled { return }
            }
            let frame: CapturedFrame
            if owes, let newest = frames.newest {
                frame = newest
            } else {
                guard let delivery = await frames.nextDelivery() else { return }
                frame = delivery.frame
            }
            owes = false
            guard let pixels = frame.pixels else { continue }
            guard let look = await parts.look() else { return }
            let (isHidden, _) = privacy.look(
                reason: parts.privacy.reason(look.frontmost), capturedUs: frame.capturedAtMicros,
                nowUs: parts.clock.now())
            let masks: [PixelRect]
            if isHidden {
                masks = [PixelRect(x: 0, y: 0, width: pixels.width, height: pixels.height)]
            } else if let fields = parts.passwordFields(look) {
                masks = fields.compactMap { frame.geometry.pixelRect(coveringDesktopRect: $0) }
            } else {
                // Where the window's password fields are is not known yet.
                owes = true
                try? await Task.sleep(nanoseconds: PhonePictures.retryNs)
                continue
            }
            let changed = pixels !== sent?.pixels || masks != sent?.masks
            guard changed || isRough else { continue }
            let shown = masks.isEmpty ? pixels : pixels.blackedOut(masks)
            let picture = ScreenEncoder.Picture(
                width: shown.width, height: shown.height, bytesPerRow: shown.bytesPerRow, bytes: shown.bytes)
            var video: VideoFrame?
            var waitNs = PhonePictures.retryNs
            do {
                video = try await parts.encoder.encode(picture)
                // What it says, if it was at that already, comes before what is said now.
                patience.cancel()
                _ = await patience.result
                await parts.hidden(isHidden ? .secret : nil)
            } catch {
                await parts.hidden(.noPicture)
                waitNs = PhonePictures.brokenNs
            }
            guard let video else {
                owes = true
                try? await Task.sleep(nanoseconds: waitNs)
                continue
            }
            isRough = changed
            sent = (pixels, masks)
            let rate = lock.withLock { () -> Int? in
                pace.sent(video.number)
                return pace.newRate(now: Double(parts.clock.now()) / 1_000_000)
            }
            if let rate { parts.encoder.setRate(rate) }
            await parts.send(video)
        }
    }
}

/// The screen as video for a phone that shows it now, from a capture of its own: the one the models
/// see is smaller and slower, and stays as it is. It leaves out what that one leaves out.
@MainActor
final class PhoneScreen {
    /// The largest picture, and how many a second.
    static let size = Capture.PixelSize(width: 1920, height: 1200)
    static let perSecond = 20

    /// What the frames for the models are made with, as `PhonePictures.Parts` takes it.
    struct Source {
        var look: @Sendable () async -> FrameLook?
        var passwordFields: @Sendable (FrameLook) -> [CGRect]?
        var privacy: PrivacyProbe
    }

    private let clock: SessionClock
    private let source: Source
    private let onFrame: (VideoFrame) -> Void
    private let onHidden: (Hidden?) -> Void
    private let capture: CaptureSession
    private var pictures: PhonePictures?
    private var loop: Task<Void, Never>?
    private var events: Task<Void, Never>?
    /// Why there is no picture at all, and why the last one was hidden.
    private var trouble: Hidden? { didSet { onHidden(trouble ?? hidden) } }
    private var hidden: Hidden? { didSet { onHidden(trouble ?? hidden) } }

    /// `settings` is what is captured for the models.
    init(
        _ settings: CaptureSettings, clock: SessionClock, source: Source, onFrame: @escaping (VideoFrame) -> Void,
        onHidden: @escaping (Hidden?) -> Void
    ) {
        self.clock = clock
        self.source = source
        self.onFrame = onFrame
        self.onHidden = onHidden
        capture = CaptureSession(
            settings: PhoneScreen.settings(from: settings), clock: clock, historyCapacity: 2, pixelHistoryCapacity: 1)
        events = Task { [weak self, events = capture.events] in
            for await event in events {
                guard let self else { return }
                switch event {
                case .failed(let failure): self.failed(failure)
                case .gap: self.trouble = PhoneScreen.noPicture()
                case .resumed: self.trouble = nil
                case .displaysChanged: break  // The capture goes on by itself.
                }
            }
        }
        restart()
    }

    /// The same display and apps, larger, more often, and with the pointer, which shows where the
    /// agent is at work.
    static func settings(from settings: CaptureSettings) -> CaptureSettings {
        var settings = settings
        settings.maxImageSize = size
        settings.captureRate = perSecond
        settings.maxDeliveriesPerSecond = Double(perSecond)
        settings.heartbeatSeconds = 1
        settings.showsCursor = true
        return settings
    }

    /// Captures what the models are shown from now on: also when nothing was captured any more, since
    /// the display before is gone.
    func follow(_ settings: CaptureSettings) {
        let settings = PhoneScreen.settings(from: settings)
        guard settings != capture.settings else { return }
        Task {
            await capture.apply(settings)
            // Stopped meanwhile: a start now would capture for a phone that is gone.
            if loop?.isCancelled == false { await start() }
        }
    }

    /// Begins the video anew, with a frame that can be shown without those before it.
    func restart() {
        let before = loop
        before?.cancel()
        let pictures = PhonePictures(
            PhonePictures.Parts(
                clock: clock, look: source.look, passwordFields: source.passwordFields, privacy: source.privacy,
                encoder: ScreenEncoder(framesPerSecond: PhoneScreen.perSecond, bitsPerSecond: VideoPace.firstBitsPerSecond),
                send: { [weak self] in await self?.send($0) }, hidden: { [weak self] in await self?.show($0) }))
        self.pictures = pictures
        loop = Task.detached { [frames = capture.frames] in
            // The store has one consumer at a time.
            await before?.value
            await pictures.run(frames)
        }
        Task { await start() }
    }

    private func start() async {
        switch await capture.start() {
        case .success: trouble = nil
        case .failure(let failure): failed(failure)
        }
    }

    func seen(_ number: UInt32) {
        pictures?.seen(number)
    }

    func stop() {
        loop?.cancel()
        events?.cancel()
        Task { [capture] in await capture.stop() }
    }

    private func send(_ frame: VideoFrame) {
        if loop?.isCancelled == false { onFrame(frame) }
    }

    private func show(_ hidden: Hidden?) {
        let hidden = hidden == .noPicture ? PhoneScreen.noPicture() : hidden
        if hidden != self.hidden { self.hidden = hidden }
    }

    private func failed(_ failure: CaptureFailure) {
        trouble = PhoneScreen.why(failure)
    }

    static func why(_ failure: CaptureFailure) -> Hidden {
        switch failure {
        case .permissionMissing: return .notAllowed
        case .otherCopy: return .otherCopy
        default: return noPicture()
        }
    }

    /// Why no picture comes, as far as the system says.
    private static func noPicture() -> Hidden {
        ScreenLock.isOn ? .locked : .noPicture
    }
}
