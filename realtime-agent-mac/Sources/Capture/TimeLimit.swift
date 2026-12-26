import Foundation
import os

/// For calls that may never return. ScreenCaptureKit's do not when its service loses the connection
/// they wait on.
enum TimeLimit {
    struct Passed: Error {}

    /// What `operation` gives, or `Passed` after `seconds`, with the operation left to itself: what
    /// it gives later goes to `late`.
    static func run<T>(
        seconds: Double, late: @escaping @Sendable (T) -> Void = { _ in }, _ operation: @escaping @Sendable () async throws -> T
    ) async throws -> T {
        let isOver = OSAllocatedUnfairLock(initialState: false)
        /// True for the first that asks.
        @Sendable func ends() -> Bool {
            isOver.withLock { over in
                defer { over = true }
                return !over
            }
        }
        return try await withCheckedThrowingContinuation { continuation in
            let limit = Task {
                try await Task.sleep(nanoseconds: UInt64(seconds * 1_000_000_000))
                if ends() { continuation.resume(throwing: Passed()) }
            }
            Task {
                do {
                    let value = try await operation()
                    if ends() { continuation.resume(returning: value) } else { late(value) }
                } catch {
                    if ends() { continuation.resume(throwing: error) }
                }
                limit.cancel()
            }
        }
    }
}
