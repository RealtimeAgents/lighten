import AppKit
import RustParts
import Security
import Shell
import ShellProtocol

/// The app's folder: its configuration file and where its keys are. What the file says, and every
/// change of it, is the library's (`pages`); it writes the first one, too.
struct Configuration {
    /// The folder itself: `AppFile` says what is where in it.
    let directory: URL
    /// The file as the app and its pages read and change it.
    let pages: Pages
    private let store: @Sendable (SecretsPlace) -> any SecretStore

    /// `~/Library/Application Support/Lighten`, its keys in the app's own keychain service.
    static let standard = Configuration(directory: AppFile.home, keychain: .keys)

    /// `keychain` is where the keys are kept when the file says `"secrets": "keychain"` or nothing.
    init(directory: URL, keychain: Keychain) {
        self.directory = directory
        let secretFile = AppFile.secrets.within(directory)
        store = { place in
            let file = SecretFile(url: secretFile)
            switch place {
            case .keychain: return MovingSecrets(here: keychain, before: file)
            case .file: return MovingSecrets(here: file, before: keychain)
            }
        }
        pages = Pages(
            RustPages(
                version: Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "unbundled",
                folder: directory,
                examples: Bundle.main.resourceURL!.appendingPathComponent("examples"), store: store))
    }

    var file: URL { AppFile.config.within(directory) }

    /// Where the keys are kept when the file says `"secrets": "file"`.
    var secretFile: URL { AppFile.secrets.within(directory) }

    /// Where the keys and the ChatGPT sign-in are kept, as the file says now. Throws `ShellError` when it
    /// names neither place.
    func secrets() throws -> any SecretStore { store(try pages.secrets()) }

    /// What becomes of a newer version of the app that runs.
    @MainActor func updater() -> Updater {
        Updater(
            pages: pages, installer: UpdateInstaller(folder: directory), app: Bundle.main.bundleURL,
            open: { NSWorkspace.shared.open($0) })
    }
}

/// The generic passwords of one service in the login keychain, each under an account name.
struct Keychain: SecretStore {
    let service: String

    /// The models' keys and the voice engine's, each under the name of the environment variable
    /// its configuration names.
    static let keys = Keychain(service: "io.github.realtimeagents.agent")

    /// Whether there is an item for `account`. What it holds is not read: reading an item another
    /// program made, such as `security add-generic-password`, asks the user first.
    func contains(_ account: String) -> Bool {
        var query = query(account)
        query[kSecReturnAttributes] = true
        var found: CFTypeRef?
        return SecItemCopyMatching(query as CFDictionary, &found) == errSecSuccess
    }

    /// What the item for `account` holds, as text; nil when there is none. Throws `ShellError` with
    /// the system's reason when the keychain cannot be read.
    func find(_ account: String) throws -> String? {
        var query = query(account)
        query[kSecReturnData] = true
        var found: CFTypeRef?
        let status = SecItemCopyMatching(query as CFDictionary, &found)
        if status == errSecItemNotFound { return nil }
        try check(status)
        guard let data = found as? Data, let text = String(data: data, encoding: .utf8) else {
            throw ShellError(.words("keychain.no_text", ["name": account]))
        }
        return text
    }

    /// Adds the item for `account`, or changes what it holds when there is one. Throws
    /// `ShellError` with the system's reason when the keychain refuses.
    func save(_ value: String, as account: String) throws {
        let data = Data(value.utf8)
        var status = SecItemUpdate(query(account) as CFDictionary, [kSecValueData: data] as CFDictionary)
        if status == errSecItemNotFound {
            var item = query(account)
            item[kSecValueData] = data
            status = SecItemAdd(item as CFDictionary, nil)
        }
        try check(status)
    }

    /// Removes the item for `account`. Throws `ShellError` with the system's reason when the
    /// keychain refuses or there is none.
    func delete(_ account: String) throws {
        try check(SecItemDelete(query(account) as CFDictionary))
    }

    private func query(_ account: String) -> [CFString: Any] {
        [kSecClass: kSecClassGenericPassword, kSecAttrService: service, kSecAttrAccount: account]
    }

    private func check(_ status: OSStatus) throws {
        guard status != errSecSuccess else { return }
        let reason = SecCopyErrorMessageString(status, nil) as String? ?? "error"
        throw ShellError(.words("keychain.refused", ["why": reason, "status": Int(status)]))
    }
}
