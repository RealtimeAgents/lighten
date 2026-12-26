import CRaEmbed
import Foundation
import Shell
import ShellProtocol

/// The ChatGPT sign-in: one secret, kept where the models' keys are, which the Rust library reads,
/// refreshes and writes through the store this object hands it, and which its sign-in and
/// sign-out make and remove. The tokens go nowhere else: not to another file, a log or the screen.
final class ChatGPTAccount: @unchecked Sendable {
    /// The name the sign-in is kept under, beside the models' keys (`ChatGPTSignIn.account`).
    static let account = ChatGPTSignIn.account

    /// Kept where the app's configuration file says, signing in at OpenAI. The app with its self tests in it
    /// can put one in its place that signs in elsewhere, before the app starts.
    nonisolated(unsafe) static var standard = ChatGPTAccount(configuration: .standard, signInServer: nil)

    /// Its file says where the sign-in is kept (`Configuration.secrets`). The file is read again
    /// each time the sign-in is, as a session reads it when it starts.
    let configuration: Configuration
    /// The address of a server on this machine that stands in for OpenAI's sign-in server; nil for
    /// OpenAI's.
    private let signInServer: String?
    /// What the library calls. Its context is this object, unretained: the object must outlive
    /// every session and sign-in given the store, as `standard` and a self-test's do.
    private(set) var store = ra_secret_store()

    init(configuration: Configuration, signInServer: String?) {
        self.configuration = configuration
        self.signInServer = signInServer
        store = ra_secret_store(
            context: Unmanaged.passUnretained(self).toOpaque(),
            load: { context, out, found in
                do {
                    guard let kept = try ChatGPTAccount.of(context).secrets().find(ChatGPTAccount.account) else {
                        return true
                    }
                    Array(kept.utf8).withUnsafeBufferPointer { found?(out, $0.baseAddress, $0.count) }
                    return true
                } catch {
                    return false
                }
            },
            save: { context, value, length in
                guard let value else { return false }
                let text = String(decoding: UnsafeBufferPointer(start: value, count: length), as: UTF8.self)
                return (try? ChatGPTAccount.of(context).secrets().save(text, as: ChatGPTAccount.account)) != nil
            },
            remove: { context in
                do {
                    let secrets = try ChatGPTAccount.of(context).secrets()
                    if try secrets.contains(ChatGPTAccount.account) { try secrets.delete(ChatGPTAccount.account) }
                    return true
                } catch {
                    return false
                }
            })
    }

    /// Whether a sign-in is kept. In the keychain what it holds is not read. Throws `ShellError`
    /// when the place it is kept cannot be read.
    var isSignedIn: Bool {
        get throws { try secrets().contains(ChatGPTAccount.account) }
    }

    /// Where the sign-in is kept, as the configuration file says now.
    private func secrets() throws -> any SecretStore {
        try configuration.secrets()
    }

    /// The object a store's context names: always one of these, set in `init`.
    private static func of(_ context: UnsafeMutableRawPointer?) -> ChatGPTAccount {
        Unmanaged<ChatGPTAccount>.fromOpaque(context!).takeUnretainedValue()
    }

    private func withServer<T>(_ body: (UnsafePointer<CChar>?) -> T) -> T {
        guard let signInServer else { return body(nil) }
        return signInServer.withCString(body)
    }

    /// A sign-in under way.
    final class SignIn {
        fileprivate final class Handler {
            let onStep: @MainActor (SignInStep) -> Void

            init(_ onStep: @escaping @MainActor (SignInStep) -> Void) {
                self.onStep = onStep
            }
        }

        private let pointer: OpaquePointer
        private let handler: Unmanaged<Handler>

        fileprivate init(pointer: OpaquePointer, handler: Unmanaged<Handler>) {
            self.pointer = pointer
            self.handler = handler
        }

        /// Ends it, waiting or not, and frees it; call it once, after its last step or to cancel
        /// it. Nothing is reported after this returns but what was already on its way to the main
        /// thread.
        func stop() {
            ra_sign_in_stop(pointer)
            handler.release()
        }
    }

    /// Starts a device-code sign-in. `onStep` gets what it reports, on the main thread: the code
    /// and its page first, then whether it signed in. Nil when it could not start.
    func signIn(onStep: @escaping @MainActor (SignInStep) -> Void) -> SignIn? {
        let handler = Unmanaged.passRetained(SignIn.Handler(onStep))
        let pointer = withUnsafePointer(to: store) { store in
            withServer { server in
                ra_chatgpt_sign_in(
                    store, server,
                    { context, json, length in
                        guard let context, let json else { return }
                        let handler = Unmanaged<SignIn.Handler>.fromOpaque(context).takeUnretainedValue()
                        let step: SignInStep
                        do {
                            step = try SignInStep(json: Data(bytes: json, count: length))
                        } catch {
                            // The library is linked into this app: a step it cannot read is a build
                            // of two halves that do not match.
                            step = .failed(Wording(error).shown)
                        }
                        DispatchQueue.main.async { MainActor.assumeIsolated { handler.onStep(step) } }
                    }, handler.toOpaque())
            }
        }
        guard let pointer else {
            handler.release()
            return nil
        }
        return SignIn(pointer: pointer, handler: handler)
    }

    /// Signs out on a thread of its own: OpenAI is asked to revoke the sign-in, then it is removed
    /// from where it is kept. `done` gets what the library had to say, nil for nothing, on the main
    /// thread.
    func signOut(done: @escaping @MainActor (String?) -> Void) {
        DispatchQueue.global(qos: .userInitiated).async { [self] in
            let said = withUnsafePointer(to: store) { store in withServer { ra_chatgpt_sign_out(store, $0) } }
            let text = said.map { String(cString: $0) }
            ra_string_free(said)
            DispatchQueue.main.async { MainActor.assumeIsolated { done(text) } }
        }
    }
}
