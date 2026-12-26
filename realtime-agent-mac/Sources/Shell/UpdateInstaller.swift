// Puts a downloaded version in this one's place. A build without a Developer ID replaces nothing. That
// the file is the one GitHub has, the library checks by GitHub's own SHA-256 of it.
import Foundation
import Security
import ShellProtocol

/// Who signed an app. The tests have signatures of their own.
public protocol SignatureChecking: Sendable {
    /// The team the app at `bundle` says it is of. Nil when it says none.
    func team(of bundle: URL) -> String?
    /// Whether it is signed with a Developer ID that Apple gave to `team`: any certificate can carry a
    /// team's name. `whole`: and nothing in it was changed since, for which all of it is read.
    func isSigned(_ bundle: URL, by team: String, whole: Bool) -> Bool
}

public struct SystemSignatures: SignatureChecking {
    public init() {}

    public func team(of bundle: URL) -> String? {
        var info: CFDictionary?
        guard let code = code(bundle),
            SecCodeCopySigningInformation(code, SecCSFlags(rawValue: kSecCSSigningInformation), &info) == errSecSuccess
        else { return nil }
        return (info as? [String: Any])?[kSecCodeInfoTeamIdentifier as String] as? String
    }

    public func isSigned(_ bundle: URL, by team: String, whole: Bool) -> Bool {
        // Apple's root, the mark of a Developer ID on the certificate, and the team it was given to.
        let text =
            "anchor apple generic and certificate leaf[field.1.2.840.113635.100.6.1.13] "
            + "and certificate leaf[subject.OU] = \"\(team)\""
        var requirement: SecRequirement?
        guard let code = code(bundle),
            SecRequirementCreateWithString(text as CFString, [], &requirement) == errSecSuccess
        else { return false }
        let all = kSecCSCheckAllArchitectures | kSecCSStrictValidate | kSecCSCheckNestedCode
        let flags = SecCSFlags(rawValue: whole ? all : kSecCSBasicValidateOnly)
        return SecStaticCodeCheckValidity(code, flags, requirement) == errSecSuccess
    }

    private func code(_ bundle: URL) -> SecStaticCode? {
        var code: SecStaticCode?
        return SecStaticCodeCreateWithPath(bundle as CFURL, [], &code) == errSecSuccess ? code : nil
    }
}

public protocol DiskImages: Sendable {
    /// Shows the files of `image` in `folder`, to be read only. Throws when it is no image.
    func attach(_ image: URL, at folder: URL) throws
    func detach(_ folder: URL)
}

/// The system's own tool. Finder shows nothing of it.
public struct Hdiutil: DiskImages {
    public init() {}

    public func attach(_ image: URL, at folder: URL) throws {
        let done = run(["attach", "-nobrowse", "-readonly", "-noautoopen", "-mountpoint", folder.path, image.path])
        if !done { throw ShellError(.words("update.no_image")) }
    }

    public func detach(_ folder: URL) {
        // Something that looks at every new volume may have it open.
        if !run(["detach", folder.path]) { _ = run(["detach", folder.path, "-force"]) }
    }

    private func run(_ arguments: [String]) -> Bool {
        let tool = Process()
        tool.executableURL = URL(fileURLWithPath: "/usr/bin/hdiutil")
        tool.arguments = arguments
        tool.standardOutput = FileHandle.nullDevice
        tool.standardError = FileHandle.nullDevice
        guard (try? tool.run()) != nil else { return false }
        tool.waitUntilExit()
        return tool.terminationStatus == 0
    }
}

/// Puts a new version of an app in the place of the old one, in two steps: `stage` while the app works,
/// `install` when it has nothing to do. Until `install` has returned the old one is as it was. What they
/// throw is one sentence for the user.
public struct UpdateInstaller: Sendable {
    private let folder: URL
    private let signatures: any SignatureChecking
    private let images: any DiskImages

    /// `folder` is the app's own, where the version before is kept.
    public init(
        folder: URL, signatures: any SignatureChecking = SystemSignatures(), images: any DiskImages = Hdiutil()
    ) {
        self.folder = folder
        self.signatures = signatures
        self.images = images
    }

    /// The version that was there before the last update: one, the last.
    public var previous: URL { AppFile.previous.within(folder) }

    /// Whether a new version can take the place of `app`: who signed it is known, so that a new one is
    /// known by the same, and the user may write to the folder it is in.
    public func canReplace(_ app: URL) -> Bool {
        developer(of: app) != nil && FileManager.default.isWritableFile(atPath: app.deletingLastPathComponent().path)
    }

    /// The team whose Developer ID the app is signed with.
    private func developer(of app: URL) -> String? {
        signatures.team(of: app).flatMap { signatures.isSigned(app, by: $0, whole: false) ? $0 : nil }
    }

    /// Copies the app in `image` to beside `app`, where nobody sees it, and looks whether it is `version` of
    /// the same app by the same developer. The folder that `image` is in is deleted, whatever comes of it.
    /// It takes seconds.
    public func stage(_ image: URL, beside app: URL, version: String) throws -> URL {
        let files = FileManager.default
        let staged = hidden("update", beside: app)
        let volume = image.deletingLastPathComponent().appendingPathComponent("volume")
        defer { try? files.removeItem(at: image.deletingLastPathComponent()) }
        do {
            try files.createDirectory(at: volume, withIntermediateDirectories: true)
            try images.attach(image, at: volume)
            defer { images.detach(volume) }
            let there = try files.contentsOfDirectory(at: volume, includingPropertiesForKeys: nil)
            guard let new = there.first(where: { $0.pathExtension == "app" }) else {
                throw ShellError(.words("update.not_it", ["version": version]))
            }
            try? files.removeItem(at: staged)
            try files.copyItem(at: new, to: staged)
        } catch let error as ShellError {
            throw error
        } catch {
            try? files.removeItem(at: staged)
            throw ShellError(.words("update.not_copied", ["why": error.localizedDescription]))
        }
        do {
            try check(staged, over: app, version: version)
        } catch {
            try? files.removeItem(at: staged)
            throw error
        }
        return staged
    }

    private func check(_ new: URL, over app: URL, version: String) throws {
        let facts = { (app: URL) in NSDictionary(contentsOf: app.appendingPathComponent("Contents/Info.plist")) }
        let id = { (app: URL) in facts(app)?["CFBundleIdentifier"] as? String }
        guard id(new) == id(app), facts(new)?["CFBundleShortVersionString"] as? String == version else {
            throw ShellError(.words("update.not_it", ["version": version]))
        }
        guard let team = developer(of: app), signatures.isSigned(new, by: team, whole: true) else {
            throw ShellError(.words("update.not_ours"))
        }
    }

    /// Puts what `stage` gave in the place of `app`, which is kept (`previous`).
    public func install(_ staged: URL, over app: URL, version: String) throws {
        // It lay there for as long as a task took.
        try check(staged, over: app, version: version)
        let files = FileManager.default
        let old = hidden("previous", beside: app)
        try? files.removeItem(at: old)
        do {
            _ = try files.replaceItemAt(
                app, withItemAt: staged, backupItemName: old.lastPathComponent,
                options: [.usingNewMetadataOnly, .withoutDeletingBackupItem])
        } catch {
            throw ShellError(.words("update.not_replaced", ["why": error.localizedDescription]))
        }
        // The new one is in its place: that the old one stays beside it is no reason to say it is not.
        try? files.removeItem(at: previous)
        try? files.moveItem(at: old, to: previous)
    }

    /// The version before takes its place again: the new one does not open.
    public func putBack(_ app: URL) throws {
        let old = hidden("previous", beside: app)
        if !FileManager.default.fileExists(atPath: old.path) {
            try FileManager.default.moveItem(at: previous, to: old)
        }
        _ = try FileManager.default.replaceItemAt(app, withItemAt: old, options: .usingNewMetadataOnly)
    }

    /// In the same folder, so that one takes the other's place in one step.
    private func hidden(_ what: String, beside app: URL) -> URL {
        let name = app.deletingPathExtension().lastPathComponent
        return app.deletingLastPathComponent().appendingPathComponent(".\(name)-\(what).app")
    }
}
