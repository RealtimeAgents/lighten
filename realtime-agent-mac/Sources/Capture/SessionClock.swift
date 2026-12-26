import Darwin

/// The one clock of a session: microseconds since the session started, never going back. It counts
/// the machine's host time (`mach_absolute_time`), which is what ScreenCaptureKit stamps frames
/// with, so a frame's time and "now" are on the same scale.
public struct SessionClock: Sendable {
    private let start: UInt64
    private let numer: UInt64
    private let denom: UInt64

    /// A clock that starts now.
    public init() {
        self.init(startHostTicks: mach_absolute_time())
    }

    /// A clock that started at `startHostTicks`, an instant of `mach_absolute_time` that has passed.
    /// Every part of the app that stamps times builds its clock from the same instant.
    public init(startHostTicks: UInt64) {
        var timebase = mach_timebase_info_data_t()
        mach_timebase_info(&timebase)
        start = startHostTicks
        numer = UInt64(timebase.numer)
        denom = UInt64(timebase.denom)
    }

    public func now() -> UInt64 {
        micros(ticks: mach_absolute_time() - start)
    }

    /// Where an instant of host time is on this clock, or nil when it is before the clock started.
    public func micros(hostTicks: UInt64) -> UInt64? {
        hostTicks >= start ? micros(ticks: hostTicks - start) : nil
    }

    private func micros(ticks: UInt64) -> UInt64 {
        // ticks * numer / denom is nanoseconds; the product is kept at full width so it cannot wrap.
        (denom * 1000).dividingFullWidth(ticks.multipliedFullWidth(by: numer)).quotient
    }
}
