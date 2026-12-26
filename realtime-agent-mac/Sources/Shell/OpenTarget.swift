import AppKit
import Foundation
import ShellProtocol

/// What an `open` action names, found the way the Dock and Finder would: an app by its own name,
/// whatever language the system is in, its name as the system shows it ("系统设置" for System
/// Settings), the last words of one app's name ("Excel" for Microsoft Excel) or its bundle id; a
/// folder or file by a path from `/` or `~`; a web page by an http or https URL.
/// Anything else is refused: no other scheme, so nothing reaches a file URL to an executable.
public enum OpenTarget {
    public struct App: Equatable, Sendable {
        public var url: URL
        /// The names it goes by: its file name without `.app`, and the name the system shows.
        public var names: [String]

        public init(url: URL, names: [String]) {
            self.url = url
            self.names = names
        }
    }

    public enum Resolved: Equatable, Sendable {
        case app(URL)
        case file(URL)
        case web(URL)
        /// A folder, a file or a web page, opened in the app at `app`.
        case inApp(URL, app: URL)
        case refused(String)
    }

    /// `exists` and `appForBundle` are the file system's and Launch Services' answers, and so is
    /// `appElsewhere`: the app of exactly this name that none of `apps` has.
    public static func resolve(
        _ target: String, apps: [App], home: URL, exists: (URL) -> Bool, appForBundle: (String) -> URL?,
        appElsewhere: (String) -> URL? = { _ in nil }
    ) -> Resolved {
        let target = target.trimmingCharacters(in: .whitespaces)
        if let url = URL(string: target), let scheme = url.scheme?.lowercased(), target.contains(":") {
            guard scheme == "http" || scheme == "https", url.host != nil else {
                return .refused("only http and https addresses are opened, not \(scheme):")
            }
            return .web(url)
        }
        if target.hasPrefix("/") || target.hasPrefix("~") {
            let path = target.hasPrefix("~") ? home.path + target.dropFirst() : target
            let url = URL(fileURLWithPath: path)
            // One of the user's apps, by its place: it opens as by its name.
            if let app = apps.first(where: { $0.url.standardizedFileURL == url.standardizedFileURL }) { return .app(app.url) }
            return exists(url) ? .file(url) : .refused("there is nothing at \(target)")
        }
        // A bundle id has dots and no spaces; an app's name may have dots too ("Pages.app").
        if !target.contains(" "), target.split(separator: ".").count >= 3, let url = appForBundle(target) {
            return .app(url)
        }
        var name = target
        if name.lowercased().hasSuffix(".app") { name = String(name.dropLast(4)) }
        if let app = called(name, among: apps) { return .app(app.url) }
        // Models write "Excel" for Microsoft Excel: a name that is the last whole words of exactly
        // one app's name opens that app.
        let words = name.lowercased().split(separator: " ")
        let ending = apps.filter { app in
            app.names.contains { shown in
                let all = shown.lowercased().split(separator: " ")
                return all.count > words.count && Array(all.suffix(words.count)) == words
            }
        }
        switch ending.count {
        case 1: return .app(ending[0].url)
        case 0: return appElsewhere(name).map(Resolved.app) ?? .refused("no installed app is called \(target)")
        default:
            let names = ending.compactMap(\.names.first).joined(separator: ", ")
            return .refused("several installed apps end with \(target): \(names); name the one to open")
        }
    }

    /// The app that goes by this whole name, whatever its case.
    static func called(_ name: String, among apps: [App]) -> App? {
        apps.first { $0.names.contains { $0.compare(name, options: .caseInsensitive) == .orderedSame } }
    }

    /// What `open` does with `target` in the app called `app`, found as an app target is. The gate
    /// lets an app be named only for a path or a URL; an app target opens by itself.
    public static func resolve(
        _ target: String, in app: String, apps: [App], home: URL, exists: (URL) -> Bool,
        appForBundle: (String) -> URL?, appElsewhere: (String) -> URL? = { _ in nil }
    ) -> Resolved {
        func find(_ name: String) -> Resolved {
            resolve(name, apps: apps, home: home, exists: exists, appForBundle: appForBundle, appElsewhere: appElsewhere)
        }
        let found = find(target)
        switch found {
        case .file(let url), .web(let url):
            guard case .app(let with) = find(app) else { return .refused("no installed app is called \(app)") }
            return .inApp(url, app: with)
        case .app, .inApp, .refused: return found
        }
    }

    /// The app that opens what a target was found to name, as far as that can be told before it is
    /// opened: the one it names itself, or the one the system opens such a page or file in, which
    /// is `opener`'s answer.
    public static func appThatOpens(_ resolved: Resolved, opener: (URL) -> URL?) -> URL? {
        switch resolved {
        case .app(let app), .inApp(_, let app): return app
        case .file(let url), .web(let url): return opener(url)
        case .refused: return nil
        }
    }

    /// The app at `url`, by its file name and the name the system shows. Apple's own apps keep their
    /// English name in the file, whatever language the system is in.
    public static func app(at url: URL) -> App {
        let file = url.deletingPathExtension().lastPathComponent
        var shown = FileManager.default.displayName(atPath: url.path)
        if shown.lowercased().hasSuffix(".app") { shown = String(shown.dropLast(4)) }
        return App(url: url, names: shown == file ? [file] : [file, shown])
    }

    private static func apps(in folder: String) -> [URL] {
        let entries = (try? FileManager.default.contentsOfDirectory(atPath: folder)) ?? []
        return entries.filter { $0.hasSuffix(".app") }.map { URL(fileURLWithPath: folder).appendingPathComponent($0) }
    }

    private static let folders = [
        "/Applications", "/Applications/Utilities", "/System/Applications", "/System/Applications/Utilities",
        FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("Applications").path,
    ]

    /// The apps in the usual folders.
    public static func installedApps() -> [App] {
        folders.flatMap(apps(in:)).map(app(at:))
    }

    /// The app of exactly this name that neither its file nor what the system shows here goes by: one
    /// that Launch Services knows by its file name, wherever it is, or one that has the name in any of
    /// its languages. The system shows a program the names of apps in the languages of that program,
    /// so on a Mac in another one they are not those on the user's screen. The Finder is among the
    /// system's own.
    static func elsewhere(_ name: String) -> URL? {
        if let path = NSWorkspace.shared.fullPath(forApplication: name) { return URL(fileURLWithPath: path) }
        let all = folders + ["/System/Library/CoreServices/Applications", "/System/Library/CoreServices"]
        return all.lazy.flatMap(apps(in:)).first { url in
            called(name, among: [App(url: url, names: namesInItsLanguages(url))]) != nil
        }
    }

    /// What an app is called in each language it has: from one table for all of them, as Apple's own
    /// apps have it, or from a file in each language's folder.
    private static func namesInItsLanguages(_ app: URL) -> [String] {
        let resources = app.appendingPathComponent("Contents/Resources")
        let table = NSDictionary(contentsOf: resources.appendingPathComponent("InfoPlist.loctable"))
        let entries = (try? FileManager.default.contentsOfDirectory(atPath: resources.path)) ?? []
        let files = entries.filter { $0.hasSuffix(".lproj") }
            .map { NSDictionary(contentsOf: resources.appendingPathComponent("\($0)/InfoPlist.strings")) }
        let languages = (table?.allValues ?? []).map { $0 as? NSDictionary } + files
        return languages.flatMap { words in
            ["CFBundleDisplayName", "CFBundleName"].compactMap { words?[$0] as? String }
        }
    }

    /// The apps with a window or a place in the Dock that run now, wherever they were started from.
    static func runningApps() -> [App] {
        NSWorkspace.shared.runningApplications.compactMap { running in
            guard running.activationPolicy == .regular, let url = running.bundleURL, let name = running.localizedName
            else { return nil }
            let known = app(at: url)
            return App(url: url, names: known.names.contains(name) ? known.names : known.names + [name])
        }
    }

    /// `installed`, and those of `running` by the names that no installed one has: an app started
    /// from a disk image or the Downloads folder is on the screen, and is gone back to by the name it
    /// has there, and so is the Finder, which is in none of the usual folders.
    public static func known(installed: [App], running: [App]) -> [App] {
        let taken = Set(installed.flatMap(\.names).map { $0.lowercased() })
        return installed + running.compactMap { app in
            let names = app.names.filter { !taken.contains($0.lowercased()) }
            return names.isEmpty ? nil : App(url: app.url, names: names)
        }
    }

    /// Which of `copies`, the processes of one app, an open goes to: the first of `prefer` that is
    /// one of them, else the one whose window is nearest to the front among `windows`, listed front
    /// to back. The system would take any of them: of two browsers with a profile each, the other
    /// one as well. Nil when neither tells.
    public static func copy(of copies: [Int64], prefer: [Int64], windows: [OnScreenWindow]) -> Int64? {
        prefer.first(where: copies.contains) ?? windows.first { $0.layer == 0 && copies.contains($0.pid) }?.pid
    }

    /// How long an app may take to come to the front when it is asked to, in seconds.
    private static let comes = 0.6

    /// Brings the running app `pid` to the front, with its window `window` above its others when one
    /// is named. False when it did not come.
    private static func bringForward(_ pid: pid_t, window: UInt32?) -> Bool {
        guard let app = NSRunningApplication(processIdentifier: pid) else { return false }
        if let window, let object = AccessibilityTargets.window(window, of: pid) {
            AXUIElementPerformAction(object, kAXRaiseAction as CFString)
            AXUIElementSetAttributeValue(object, kAXMainAttribute as CFString, kCFBooleanTrue)
        }
        let object = AXUIElementCreateApplication(pid)
        AXUIElementSetMessagingTimeout(object, AccessibilityTargets.timeout)
        // The system may leave an activation asked for by an app that is not in front undone; it
        // carries out one asked for through the accessibility permission.
        if AXUIElementSetAttributeValue(object, kAXFrontmostAttribute as CFString, kCFBooleanTrue) != .success {
            app.activate(options: [])
        }
        let until = Date(timeIntervalSinceNow: comes)
        while NSWorkspace.shared.frontmostApplication?.processIdentifier != pid {
            if Date() > until { return false }
            Thread.sleep(forTimeInterval: 0.01)
        }
        return true
    }

    /// Goes to the one running copy of the app at `url` that is meant, when there are several or a
    /// window of it is; false when that is for the system to do, as a click in the Dock would.
    private static func goBack(to url: URL, prefer: [Int64], window: UInt32?) -> Bool {
        guard let id = Bundle(url: url)?.bundleIdentifier else { return false }
        let copies = NSRunningApplication.runningApplications(withBundleIdentifier: id)
            .filter { $0.activationPolicy == .regular }.map { Int64($0.processIdentifier) }
        guard copies.count > 1 || window != nil,
            let pid = copy(of: copies, prefer: prefer, windows: Frontmost.onScreen())
        else { return false }
        return bringForward(pid_t(pid), window: window)
    }

    /// What `target` names here, in the app called `app` when there is one.
    static func find(_ target: String, in app: String?) -> Resolved {
        let apps = known(installed: installedApps(), running: runningApps())
        let home = FileManager.default.homeDirectoryForCurrentUser
        let exists = { (url: URL) in FileManager.default.fileExists(atPath: url.path) }
        let appForBundle = { (id: String) in NSWorkspace.shared.urlForApplication(withBundleIdentifier: id) }
        if let app {
            return resolve(
                target, in: app, apps: apps, home: home, exists: exists, appForBundle: appForBundle, appElsewhere: elsewhere)
        }
        return resolve(target, apps: apps, home: home, exists: exists, appForBundle: appForBundle, appElsewhere: elsewhere)
    }

    /// Opens it in front, as a click in the Dock would. Of an app that runs more
    /// than once it goes to the copy `copy(of:prefer:windows:)` says, and brings its window `window` to
    /// the front when one is named. Returns why it did not open, or else the bundle id of the app it
    /// opened in, when that is known.
    static func open(
        _ resolved: Resolved, prefer: [Int64] = [], window: UInt32? = nil
    ) -> (failure: String?, opened: String?) {
        let done = DispatchSemaphore(value: 0)
        var failure: String?
        var opened: String?
        // Asked before it is opened: when the system takes too long to say which app it was, text
        // meant for it would go to whichever comes to the front.
        let its = appThatOpens(resolved, opener: { url in NSWorkspace.shared.urlForApplication(toOpen: url) })
            .flatMap { Bundle(url: $0)?.bundleIdentifier }
        switch resolved {
        case .refused(let why): return (why, nil)
        case .app(let url):
            if goBack(to: url, prefer: prefer, window: window) { return (nil, its) }
            NSWorkspace.shared.openApplication(at: url, configuration: NSWorkspace.OpenConfiguration()) {
                running, error in
                failure = error.map { "\($0.localizedDescription)" }
                opened = running?.bundleIdentifier
                done.signal()
            }
        case .file(let url), .web(let url):
            NSWorkspace.shared.open(url, configuration: NSWorkspace.OpenConfiguration()) { running, error in
                failure = error.map { "\($0.localizedDescription)" }
                opened = running?.bundleIdentifier
                done.signal()
            }
        case .inApp(let url, let app):
            NSWorkspace.shared.open([url], withApplicationAt: app, configuration: NSWorkspace.OpenConfiguration()) {
                running, error in
                failure = error.map { "\($0.localizedDescription)" }
                opened = running?.bundleIdentifier
                done.signal()
            }
        }
        // Launch Services answers within a second or two; an app that takes longer to start is
        // still on its way, and the screen shows it.
        if done.wait(timeout: .now() + 5) == .timedOut { return (nil, its) }
        if let failure { return (failure, nil) }
        return (nil, opened ?? its)
    }
}
