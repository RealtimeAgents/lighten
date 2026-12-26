import CRaEmbed
import Foundation
import Shell

/// The library's executor (`ra_executor` in `ra_embed.h`), which asks `ExecutorSystem` for what only this
/// Mac knows and does.
public final class RustExecutor: LibraryExecutor, @unchecked Sendable {
    private let executor: OpaquePointer
    private let system: Unmanaged<ExecutorSystem>

    /// What breaks in its work ends `session`. `config` is the configuration file's bytes; one that does not
    /// read leaves the usual rules. Nil only for a fault of the library's own.
    public init?(session: OpaquePointer?, config: Data, parts: Data, system: ExecutorSystem) {
        let system = Unmanaged.passRetained(system)
        var asks = ra_executor_system(
            context: system.toOpaque(),
            now_us: { Unmanaged<ExecutorSystem>.fromOpaque($0!).takeUnretainedValue().now() },
            ask: { context, what, length, answer in
                let system = Unmanaged<ExecutorSystem>.fromOpaque(context!).takeUnretainedValue()
                // The library's threads have no pool of their own.
                autoreleasepool {
                    system.answer(Data(bytes: what!, count: length))?.withUnsafeBytes {
                        ra_executor_answer(answer, $0.bindMemory(to: UInt8.self).baseAddress, $0.count)
                    }
                }
            })
        let started = config.withUnsafeBytes { config in
            parts.withUnsafeBytes { parts in
                ra_executor_new(
                    session, config.bindMemory(to: UInt8.self).baseAddress, config.count,
                    parts.bindMemory(to: UInt8.self).baseAddress, parts.count, &asks)
            }
        }
        guard let started else {
            system.release()
            return nil
        }
        (executor, self.system) = (started, system)
    }

    deinit {
        ra_executor_free(executor)
        system.release()
    }

    public func tell(_ said: Data) {
        _ = said.withUnsafeBytes { ra_executor_tell(executor, $0.bindMemory(to: UInt8.self).baseAddress, $0.count) }
    }

    public func close() { ra_executor_close(executor) }
}
