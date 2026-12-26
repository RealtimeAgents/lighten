import Foundation

/// The frames of a session: gives each an id, keeps the most recent ones, and hands the newest to
/// one consumer at the pace set. Safe to use from any thread. The frame source calls `recordImage`
/// and `recordUnchanged`; neither waits for the consumer.
public final class FrameStore: @unchecked Sendable {
    private let lock = NSLock()
    private let clock: SessionClock
    private let historyCapacity: Int
    private let pixelHistoryCapacity: Int
    private let onGap: @Sendable (Bool) -> Void

    /// The most recent frames, oldest first; their ids are consecutive.
    private var history: [CapturedFrame] = []
    private var lastID: UInt64 = 0
    /// Set from a sample without a picture until the next picture: the last frame of the history
    /// is then not known to show the screen.
    private var gap = false

    private var minGapMicros: UInt64 = 0
    private var heartbeatMicros: UInt64 = 0
    private let restMicros: UInt64
    /// The newest frame not delivered yet, what changed since the last delivery, and how many
    /// frames that is.
    private var waiting: CapturedFrame?
    private var waitingChange = FrameChange.nothing
    private var waitingCount = 0
    private var lastDeliveryMicros: UInt64?
    /// The last delivery showed a change: the next that shows none says that the screen came to rest.
    private var lastDeliveryChanged = false
    /// The next delivery does not wait for the heartbeat (`hurry`).
    private var hurried = false
    private var consumer: CheckedContinuation<FrameDelivery?, Never>?
    /// When a look at the waiting frame is already scheduled.
    private var wakeAtMicros: UInt64?

    /// - Parameters:
    ///   - clock: tells `nextDelivery` the time.
    ///   - historyCapacity: how many of the most recent frames can be looked up by id.
    ///   - pixelHistoryCapacity: how many of the most recent pictures keep their pixels. Unchanged
    ///     frames share the picture of the frame before them and do not count.
    ///   - maxDeliveriesPerSecond: the most deliveries a second.
    ///   - heartbeatSeconds: while nothing changes, a frame is still delivered this often.
    ///   - restSeconds: the first of those comes this soon after a change, so that what was read
    ///     while things moved is read again soon after they came to rest.
    ///   - onGap: told true when a gap begins (`recordGap`) and false when the first picture
    ///     after it is recorded, on the thread that records.
    public init(
        clock: SessionClock, historyCapacity: Int = 64, pixelHistoryCapacity: Int = 8,
        maxDeliveriesPerSecond: Double = 4, heartbeatSeconds: Double = 1, restSeconds: Double = 0.3,
        onGap: @escaping @Sendable (Bool) -> Void = { _ in }
    ) {
        restMicros = UInt64(restSeconds * 1_000_000)
        self.clock = clock
        self.historyCapacity = historyCapacity
        self.pixelHistoryCapacity = pixelHistoryCapacity
        self.onGap = onGap
        setPace(maxDeliveriesPerSecond: maxDeliveriesPerSecond, heartbeatSeconds: heartbeatSeconds)
    }

    // MARK: Recording

    /// Records a frame with new pixels and returns it. `changed` is what differs from the previous
    /// frame; the first frame, the first under a new geometry and the first after a gap is
    /// recorded as everything.
    @discardableResult
    public func recordImage(
        _ pixels: FramePixels, geometry: FrameGeometry, changed: FrameChange, capturedAtMicros: UInt64,
        arrivedAtMicros: UInt64
    ) -> CapturedFrame {
        lock.lock()
        let afterGap = gap
        gap = false
        let frame = CapturedFrame(
            id: lastID + 1, capturedAtMicros: capturedAtMicros, arrivedAtMicros: arrivedAtMicros, geometry: geometry,
            change: !afterGap && history.last?.geometry == geometry ? changed : .everything, pixels: pixels)
        let handOver = append(frame)
        lock.unlock()
        if afterGap { onGap(false) }
        handOver?()
        return frame
    }

    /// Records that the screen is still as the previous frame showed it: a frame with that frame's
    /// picture and nothing changed. Returns nil, and records nothing, when there is no frame yet.
    @discardableResult
    public func recordUnchanged(capturedAtMicros: UInt64, arrivedAtMicros: UInt64) -> CapturedFrame? {
        lock.lock()
        guard let previous = history.last else {
            lock.unlock()
            return nil
        }
        let frame = CapturedFrame(
            id: lastID + 1, capturedAtMicros: capturedAtMicros, arrivedAtMicros: arrivedAtMicros,
            geometry: previous.geometry, change: .nothing, pixels: previous.pixels)
        let handOver = append(frame)
        lock.unlock()
        handOver?()
        return frame
    }

    /// Records that a gap begins: the source got a sample without a picture, so the frames on
    /// record no longer say what the screen shows. Until the next picture there is no newest
    /// frame and nothing is delivered; that picture is recorded as everything. The source calls
    /// this once for a gap.
    public func recordGap() {
        lock.lock()
        gap = true
        // The frame that was waiting may show a screen that is gone. What it changed still counts
        // toward the next delivery.
        waiting = nil
        lock.unlock()
        onGap(true)
    }

    // MARK: History

    /// The frame with this id, or nil when it is older than the history or was never recorded.
    public func frame(id: UInt64) -> CapturedFrame? {
        lock.withLock {
            guard let oldest = history.first, id >= oldest.id, id <= lastID else { return nil }
            return history[Int(id - oldest.id)]
        }
    }

    /// The most recent frame; nil before the first one and during a gap.
    public var newest: CapturedFrame? {
        lock.withLock { gap ? nil : history.last }
    }

    // MARK: Delivery

    /// Changes the pace of delivery from the next delivery on.
    public func setPace(maxDeliveriesPerSecond: Double, heartbeatSeconds: Double) {
        lock.lock()
        minGapMicros = UInt64(1_000_000 / maxDeliveriesPerSecond)
        heartbeatMicros = UInt64(heartbeatSeconds * 1_000_000)
        // A consumer already waiting may now be due sooner than its scheduled look.
        let handOver = serve()
        lock.unlock()
        handOver?()
    }

    /// The next frame is due as soon as the pace allows, though it shows no change: what goes with it
    /// is news, such as another window in front, on a display that is not captured.
    public func hurry() {
        lock.lock()
        hurried = true
        let handOver = serve()
        lock.unlock()
        handOver?()
    }

    /// The waiting frame, if one is due at `nowMicros`: the first frame at once, a changed frame
    /// once the pace allows, the first unchanged one after it once the screen has rested a moment,
    /// any other once the heartbeat interval has passed. Taking it empties the slot.
    public func takeDelivery(nowMicros: UInt64) -> FrameDelivery? {
        lock.withLock { take(now: nowMicros) }
    }

    /// Waits until a frame is due and takes it. Returns nil when the calling task is cancelled.
    /// For one consumer: a second call while one is waiting is a programming error.
    public func nextDelivery() async -> FrameDelivery? {
        await withTaskCancellationHandler {
            await withCheckedContinuation { continuation in
                lock.lock()
                precondition(consumer == nil, "FrameStore delivers to one consumer")
                // Checked with the lock held, so a cancellation is seen either here or by the
                // handler below once the continuation is in place.
                if Task.isCancelled {
                    lock.unlock()
                    continuation.resume(returning: nil)
                    return
                }
                consumer = continuation
                let handOver = serve()
                lock.unlock()
                handOver?()
            }
        } onCancel: {
            lock.lock()
            let waiter = consumer
            consumer = nil
            lock.unlock()
            waiter?.resume(returning: nil)
        }
    }

    // The functions below are called with the lock held. Those that return a closure have taken
    // the consumer's continuation; the caller runs the closure after it unlocks.

    private func append(_ frame: CapturedFrame) -> (() -> Void)? {
        lastID = frame.id
        history.append(frame)
        if history.count > historyCapacity { history.removeFirst() }
        // Let go of the pixels of all but the newest pictures. Frames that share a picture are
        // next to each other, so the walk back ends at the first frame already without pixels.
        var pictures = 0
        var picture: FramePixels?
        for index in history.indices.reversed() {
            guard let pixels = history[index].pixels else { break }
            if pixels !== picture {
                pictures += 1
                picture = pixels
            }
            if pictures > pixelHistoryCapacity { history[index] = history[index].withoutPixels }
        }
        waiting = frame
        waitingChange = waitingChange.merged(with: frame.change)
        waitingCount += 1
        return serve()
    }

    /// When the waiting frame may be taken.
    private func dueMicros() -> UInt64? {
        guard waiting != nil else { return nil }
        guard let last = lastDeliveryMicros else { return 0 }
        guard waitingChange == .nothing, !hurried else { return last + minGapMicros }
        return last + (lastDeliveryChanged ? min(restMicros, heartbeatMicros) : heartbeatMicros)
    }

    private func take(now: UInt64) -> FrameDelivery? {
        guard let frame = waiting, let due = dueMicros(), now >= due else { return nil }
        let delivery = FrameDelivery(frame: frame, change: waitingChange, skipped: waitingCount - 1)
        lastDeliveryChanged = waitingChange != .nothing
        hurried = false
        waiting = nil
        waitingChange = .nothing
        waitingCount = 0
        lastDeliveryMicros = now
        return delivery
    }

    /// Gives a waiting consumer the waiting frame if it is due; if it is not, schedules another
    /// look for when it will be, so a frame waiting for the pace or the heartbeat is delivered
    /// even if no further frame is recorded.
    private func serve() -> (() -> Void)? {
        guard let waiter = consumer else { return nil }
        let now = clock.now()
        if let delivery = take(now: now) {
            consumer = nil
            return { waiter.resume(returning: delivery) }
        }
        if let due = dueMicros(), wakeAtMicros.map({ due < $0 }) ?? true {
            wakeAtMicros = due
            DispatchQueue.global().asyncAfter(deadline: .now() + .microseconds(Int(due - now))) { [self] in
                lock.lock()
                if wakeAtMicros == due { wakeAtMicros = nil }
                let handOver = serve()
                lock.unlock()
                handOver?()
            }
        }
        return nil
    }
}
