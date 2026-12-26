// Where the app keeps the models' keys, the voice engine's key and the ChatGPT sign-in. The login
// keychain is the default. A build signed by an identity with no Apple team ID is asked again
// after every rebuild before it may read a keychain item, once per item; with
// `"secrets": "file"` the app keeps them in a file only the user can read instead.

import Foundation
import ShellProtocol

/// The configuration file's `secrets`: where the keys and the ChatGPT sign-in are kept.
public enum SecretsPlace: String, Sendable {
    /// The login keychain, the default.
    case keychain
    /// A file in the app's folder, `AppFile.secrets` (`SecretFile`).
    case file
}

/// A place secrets are kept, each under a name: the name of the environment variable a key goes
/// into, or the ChatGPT sign-in's. Each call throws `ShellError` saying why when the place cannot
/// be used; no message holds a value.
public protocol SecretStore {
    /// Whether something is kept under `name`.
    func contains(_ name: String) throws -> Bool
    /// What is kept under `name`; nil when nothing is.
    func find(_ name: String) throws -> String?
    /// Keeps `value` under `name`, in place of what was kept there.
    func save(_ value: String, as name: String) throws
    /// Removes what is kept under `name`.
    func delete(_ name: String) throws
}

/// The place the configuration names now, with the other one, where the user may have kept them
/// before: what is asked for and is only there moves over, so that nobody has to sign in or give a
/// key again for changing `secrets`.
public struct MovingSecrets: SecretStore {
    let here: any SecretStore
    let before: any SecretStore

    public init(here: any SecretStore, before: any SecretStore) {
        self.here = here
        self.before = before
    }

    /// A place not used any more that cannot be read holds nothing for this.
    public func contains(_ name: String) throws -> Bool {
        try here.contains(name) || (try? before.contains(name)) ?? false
    }

    public func find(_ name: String) throws -> String? {
        if let value = try here.find(name) { return value }
        guard (try? before.contains(name)) == true, let value = try before.find(name) else { return nil }
        try here.save(value, as: name)
        // Kept here now. A copy that cannot be removed there is one that is not read again.
        try? before.delete(name)
        return value
    }

    public func save(_ value: String, as name: String) throws { try here.save(value, as: name) }

    /// From both: what stayed in the other place would come back.
    public func delete(_ name: String) throws {
        if (try? before.contains(name)) == true { try before.delete(name) }
        if try here.contains(name) { try here.delete(name) }
    }
}

/// Secrets in a JSON file, `{"NAME": "value", …}`, that only its owner can read or change: made
/// with mode 0600, and replaced whole in one step (a new file written beside it, then renamed over
/// it), so that a reader finds it as it was before a change or after, never half written. A file
/// that another user owns or that others can read or change, or one in a folder others can
/// change, is refused before anything in it is read, and is left as it is.
public struct SecretFile: SecretStore, Sendable {
    public let url: URL

    public init(url: URL) {
        self.url = url
    }

    public func contains(_ name: String) throws -> Bool { try values()[name] != nil }

    public func find(_ name: String) throws -> String? { try values()[name] }

    public func save(_ value: String, as name: String) throws { try change { $0[name] = value } }

    /// Nothing kept under `name` is not an error, and makes no file.
    public func delete(_ name: String) throws { try change { $0[name] = nil } }

    private func change(_ edit: (inout [String: String]) -> Void) throws {
        let before = try values()
        var after = before
        edit(&after)
        if after != before { try write(after) }
    }

    /// What the file holds; nothing when there is no file.
    private func values() throws -> [String: String] {
        let folder = url.deletingLastPathComponent().path
        var status = stat()
        if stat(folder, &status) == 0, status.st_mode & (S_IWGRP | S_IWOTH) != 0 {
            throw ShellError(.words("secrets.open_folder", ["folder": folder]))
        }
        let descriptor = open(url.path, O_RDONLY | O_CLOEXEC)
        guard descriptor >= 0 else {
            if errno == ENOENT { return [:] }
            throw ShellError(.words("secrets.not_opened", ["file": url.path, "why": String(cString: strerror(errno))]))
        }
        defer { close(descriptor) }
        // The file opened is the one checked: a rename in between cannot swap another in.
        guard fstat(descriptor, &status) == 0 else {
            throw ShellError(.words("secrets.not_checked", ["file": url.path, "why": String(cString: strerror(errno))]))
        }
        guard status.st_uid == getuid() else {
            throw ShellError(.words("secrets.not_yours", ["file": url.path, "user": NSUserName()]))
        }
        guard status.st_mode & (S_IRWXG | S_IRWXO) == 0 else {
            throw ShellError(
                .words("secrets.open_file", ["file": url.path, "mode": String(status.st_mode & 0o777, radix: 8)]))
        }
        let data: Data
        do {
            data = try FileHandle(fileDescriptor: descriptor, closeOnDealloc: false).readToEnd() ?? Data()
        } catch {
            throw ShellError(.words("secrets.not_read", ["file": url.path, "why": error.localizedDescription]))
        }
        // The parser's own message may quote the text, which is a secret.
        guard let values = (try? JSONSerialization.jsonObject(with: data)) as? [String: String] else {
            throw ShellError(.words("secrets.no_object", ["file": url.path]))
        }
        return values
    }

    private func write(_ values: [String: String]) throws {
        // Each name on a line of its own, in order, for someone who opens the file.
        let data = try JSONSerialization.data(
            withJSONObject: values, options: [.prettyPrinted, .sortedKeys, .withoutEscapingSlashes])
        let folder = url.deletingLastPathComponent()
        let temporary = folder.appendingPathComponent(".\(url.lastPathComponent).\(UUID().uuidString)")
        // 0600 from the moment it exists: no other user can open it even before it is complete.
        let descriptor = open(temporary.path, O_WRONLY | O_CREAT | O_EXCL | O_CLOEXEC, 0o600)
        guard descriptor >= 0 else {
            throw ShellError(
                .words("secrets.not_made", ["folder": folder.path, "why": String(cString: strerror(errno))]))
        }
        do {
            let handle = FileHandle(fileDescriptor: descriptor, closeOnDealloc: true)
            try handle.write(contentsOf: data)
            guard rename(temporary.path, url.path) == 0 else {
                throw ShellError(
                    .words("secrets.not_replaced", ["file": url.path, "why": String(cString: strerror(errno))]))
            }
        } catch {
            unlink(temporary.path)
            throw error as? ShellError ?? ShellError(
                .words("secrets.not_written", ["file": url.path, "why": error.localizedDescription]))
        }
    }
}
