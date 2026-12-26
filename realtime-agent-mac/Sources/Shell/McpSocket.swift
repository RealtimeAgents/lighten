import Foundation
import ShellProtocol

/// The socket the app serves MCP on: a Unix-domain socket only its user can reach (the socket
/// 0600, in a folder 0700), where `RealtimeAgent --mcp` relays an MCP client's standard input and
/// output (`McpRelay`). Each connection is one client. Its lines go to `onLine` and its end to
/// `onClosed`, both on a queue of the socket's own; `send` writes a line back without waiting.
public final class McpSocket: @unchecked Sendable {
    /// Connections are numbered across sockets: a connection of a socket closed a moment ago may
    /// still be reported gone after a new socket's first one is open.
    private static let counter = NSLock()
    private static var lastConnection: UInt64 = 0

    private let path: URL
    private let onLine: @Sendable (UInt64, String) -> Void
    private let onClosed: @Sendable (UInt64) -> Void
    private let queue = DispatchQueue(label: "io.github.realtimeagents.agent.mcp")
    private let accepting: DispatchSourceRead
    private let lock = NSLock()
    private var connections: [UInt64: Connection] = [:]
    private var closed = false

    private final class Connection {
        let fd: Int32
        let reading: DispatchSourceRead
        /// Writes go here one after another, so a client slow to read holds up nobody else.
        let writes: DispatchQueue
        /// Read and changed on `writes` only.
        var open = true
        /// Read and changed on the socket's queue only: what came after the last line end.
        var pending = Data()

        init(fd: Int32, reading: DispatchSourceRead, writes: DispatchQueue) {
            self.fd = fd
            self.reading = reading
            self.writes = writes
        }
    }

    /// Makes the folder and the socket at `path` and serves it. A socket file nobody answers on is
    /// replaced: a run that ended without closing left it. Throws `ShellError` saying why when the
    /// folder is not this user's, the path holds something else, or another copy of the app serves
    /// MCP there already.
    public init(
        path: URL, onLine: @escaping @Sendable (UInt64, String) -> Void,
        onClosed: @escaping @Sendable (UInt64) -> Void
    ) throws {
        self.path = path
        self.onLine = onLine
        self.onClosed = onClosed
        let folder = path.deletingLastPathComponent()
        try FileManager.default.createDirectory(
            at: folder, withIntermediateDirectories: true, attributes: [.posixPermissions: 0o700])
        var info = stat()
        guard lstat(folder.path, &info) == 0, info.st_mode & S_IFMT == S_IFDIR, info.st_uid == getuid() else {
            throw ShellError(.words("mcp.not_your_folder", ["folder": folder.path]))
        }
        // One made earlier with other permissions is closed to others now.
        guard chmod(folder.path, 0o700) == 0 else {
            throw ShellError(
                .words("mcp.no_permissions", ["folder": folder.path, "why": String(cString: strerror(errno))]))
        }
        if lstat(path.path, &info) == 0 {
            guard info.st_mode & S_IFMT == S_IFSOCK else {
                throw ShellError(.words("mcp.no_socket", ["file": path.path]))
            }
            if let other = McpSocket.connect(path) {
                Darwin.close(other)
                throw ShellError(.words("mcp.other_copy", ["file": path.path]))
            }
            unlink(path.path)
        }
        var address = try McpSocket.address(path)
        let listener = socket(AF_UNIX, SOCK_STREAM, 0)
        let bound = withUnsafePointer(to: &address) {
            $0.withMemoryRebound(to: sockaddr.self, capacity: 1) {
                bind(listener, $0, socklen_t(MemoryLayout<sockaddr_un>.size))
            }
        }
        // The folder keeps others out in the moment between the bind and the chmod.
        guard listener >= 0, bound == 0, chmod(path.path, 0o600) == 0, listen(listener, 8) == 0 else {
            let reason = String(cString: strerror(errno))
            if listener >= 0 { Darwin.close(listener) }
            unlink(path.path)
            throw ShellError(.words("mcp.not_made", ["file": path.path, "why": reason]))
        }
        accepting = DispatchSource.makeReadSource(fileDescriptor: listener, queue: queue)
        accepting.setEventHandler { [weak self] in self?.accept(listener) }
        accepting.setCancelHandler { Darwin.close(listener) }
        accepting.resume()
    }

    /// Writes `line` and a line end to the connection, after what was sent to it before. A
    /// connection that is gone takes nothing.
    public func send(connection: UInt64, line: String) {
        guard let connection = lock.withLock({ connections[connection] }) else { return }
        let bytes = Data((line + "\n").utf8)
        connection.writes.async {
            guard connection.open else { return }
            var sent = 0
            while sent < bytes.count {
                let wrote = bytes.withUnsafeBytes { write(connection.fd, $0.baseAddress! + sent, bytes.count - sent) }
                guard wrote > 0 else { return }
                sent += wrote
            }
        }
    }

    /// Stops serving: the socket file goes, and every connection ends and is reported gone.
    public func close() {
        let open = lock.withLock {
            closed = true
            return Array(connections.values)
        }
        accepting.cancel()
        unlink(path.path)
        // Each one's reading sees its end and reports it.
        for connection in open { shutdown(connection.fd, SHUT_RDWR) }
    }

    /// On the queue.
    private func accept(_ listener: Int32) {
        let fd = Darwin.accept(listener, nil, nil)
        guard fd >= 0 else { return }
        // Writing to a client that is gone must fail, not end the app.
        var on: Int32 = 1
        setsockopt(fd, SOL_SOCKET, SO_NOSIGPIPE, &on, socklen_t(MemoryLayout<Int32>.size))
        let id = McpSocket.counter.withLock {
            McpSocket.lastConnection += 1
            return McpSocket.lastConnection
        }
        // The read source is made only for a connection that is admitted: one released before it
        // was ever resumed traps the process, and a connection that comes as the server closes is
        // dropped.
        let admitted: Connection? = lock.withLock {
            guard !closed else { return nil }
            let connection = Connection(
                fd: fd, reading: DispatchSource.makeReadSource(fileDescriptor: fd, queue: queue),
                writes: DispatchQueue(label: "io.github.realtimeagents.agent.mcp.\(id)"))
            connections[id] = connection
            return connection
        }
        guard let connection = admitted else {
            Darwin.close(fd)
            return
        }
        let reading = connection.reading
        reading.setEventHandler { [weak self] in
            // A server that is gone reads nothing more: ending the source closes the connection.
            guard let self else { return reading.cancel() }
            self.read(id, connection)
        }
        reading.setCancelHandler {
            connection.writes.async {
                connection.open = false
                Darwin.close(fd)
            }
        }
        reading.resume()
    }

    /// On the queue: what has come on a connection.
    private func read(_ id: UInt64, _ connection: Connection) {
        var buffer = [UInt8](repeating: 0, count: 64 * 1024)
        let count = Darwin.read(connection.fd, &buffer, buffer.count)
        if count < 0, errno == EAGAIN || errno == EINTR { return }
        guard count > 0 else {
            connection.reading.cancel()
            lock.withLock { _ = connections.removeValue(forKey: id) }
            return onClosed(id)
        }
        connection.pending.append(buffer, count: count)
        while let end = connection.pending.firstIndex(of: UInt8(ascii: "\n")) {
            var line = connection.pending[connection.pending.startIndex..<end]
            if line.last == UInt8(ascii: "\r") { line = line.dropLast() }
            connection.pending = Data(connection.pending[(end + 1)...])
            onLine(id, String(decoding: line, as: UTF8.self))
        }
    }

    /// A connection to the socket at `path`; nil when nothing answers there.
    static func connect(_ path: URL) -> Int32? {
        guard var address = try? address(path) else { return nil }
        let fd = socket(AF_UNIX, SOCK_STREAM, 0)
        guard fd >= 0 else { return nil }
        let connected = withUnsafePointer(to: &address) {
            $0.withMemoryRebound(to: sockaddr.self, capacity: 1) {
                Darwin.connect(fd, $0, socklen_t(MemoryLayout<sockaddr_un>.size))
            }
        }
        guard connected == 0 else {
            Darwin.close(fd)
            return nil
        }
        var on: Int32 = 1
        setsockopt(fd, SOL_SOCKET, SO_NOSIGPIPE, &on, socklen_t(MemoryLayout<Int32>.size))
        return fd
    }

    /// Throws `ShellError` when the path is too long for a socket: 103 bytes at most.
    private static func address(_ path: URL) throws -> sockaddr_un {
        var address = sockaddr_un()
        address.sun_family = sa_family_t(AF_UNIX)
        let bytes = path.path.utf8CString
        guard bytes.count <= MemoryLayout.size(ofValue: address.sun_path) else {
            throw ShellError(.words("mcp.too_long", ["file": path.path]))
        }
        withUnsafeMutableBytes(of: &address.sun_path) { raw in
            bytes.withUnsafeBytes { raw.copyMemory(from: $0) }
        }
        return address
    }
}

/// `RealtimeAgent --mcp`, what an MCP client starts: it copies the client's standard input to the
/// app's MCP socket and the socket to standard output, and does nothing else. The app, started by
/// the system with the permissions that are its own, does the work.
public enum McpRelay {
    /// Connects to the socket at `socket`; when nothing answers there, calls `launch` once and
    /// tries again for up to `waitSeconds`. Then copies `input` to the socket and the socket to
    /// `output` until the socket ends: once the input ends the app is told so, and answers what is
    /// under way before it closes. Returns nil when the copying is over, or why it never began.
    public static func run(
        socket: URL, input: Int32, output: Int32, waitSeconds: Double, launch: () -> Void
    ) -> String? {
        var connected = McpSocket.connect(socket)
        if connected == nil {
            launch()
            let end = Date().addingTimeInterval(waitSeconds)
            while connected == nil, Date() < end {
                usleep(200_000)
                connected = McpSocket.connect(socket)
            }
        }
        guard let fd = connected else {
            return "Nothing answered on the MCP socket \(socket.path) within \(Int(waitSeconds.rounded())) s. "
                + "Is Lighten running, with \"MCP server\" on in its "
                + "Settings, under Advanced, and its permissions granted?"
        }
        Thread.detachNewThread {
            copy(from: input, to: fd)
            shutdown(fd, SHUT_WR)
        }
        copy(from: fd, to: output)
        close(fd)
        return nil
    }

    /// Until `from` ends or `to` takes no more.
    private static func copy(from: Int32, to: Int32) {
        var buffer = [UInt8](repeating: 0, count: 64 * 1024)
        while true {
            let count = read(from, &buffer, buffer.count)
            if count < 0, errno == EINTR { continue }
            guard count > 0 else { return }
            var sent = 0
            while sent < count {
                let wrote = buffer.withUnsafeBytes { write(to, $0.baseAddress! + sent, count - sent) }
                guard wrote > 0 else { return }
                sent += wrote
            }
        }
    }
}
