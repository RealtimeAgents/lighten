import AppKit
import ServiceManagement
import Shell
import ShellProtocol

/// The bridge's methods that the setup and Settings both answer and that need the app
/// (docs/code/bridge.md): the login item, and the ChatGPT sign-in and sign-out.
@MainActor
final class AccountMethods {
    private let chatGPT: ChatGPTAccount
    /// Hands one message to the page.
    private let send: (String) -> Void
    /// Someone signed in with a ChatGPT plan, or out of it.
    var onSignIn: () -> Void = {}
    private var signingIn: ChatGPTAccount.SignIn?
    private var signInPage: URL?

    /// `send` hands the page a message.
    init(chatGPT: ChatGPTAccount, send: @escaping (String) -> Void) {
        self.chatGPT = chatGPT
        self.send = send
    }

    /// Answers `request` through `answer` when it is one of these methods, at once or later; false
    /// when it is not one of them. Throws `SetupError`.
    func handle(_ request: SetupRequest, answer: @escaping (Any) -> Void) throws -> Bool {
        switch request.method {
        case "login.get":
            answer(AccountMethods.loginState)
        case "login.set":
            let on = request.params["on"] as? Bool == true
            // The system refuses what is so already, such as taking out what never was in.
            guard on != AccountMethods.loginState["on"] else {
                answer(AccountMethods.loginState)
                break
            }
            do {
                if on {
                    try SMAppService.mainApp.register()
                } else {
                    try SMAppService.mainApp.unregister()
                }
            } catch {
                throw SetupError(code: "failed", message: .words("system.refused", ["why": error.localizedDescription]))
            }
            answer(AccountMethods.loginState)
        case "chatgpt.signIn":
            signingIn?.stop()
            signingIn = chatGPT.signIn { [weak self] step in self?.signInReported(step) }
            guard signingIn != nil else {
                throw SetupError(code: "failed", message: .words("sign_in.no_thread"))
            }
            answer([String: Any]())
        case "chatgpt.cancel":
            signingIn?.stop()
            signingIn = nil
            answer([String: Any]())
        case "chatgpt.openPage":
            if let signInPage { NSWorkspace.shared.open(signInPage) }
            answer([String: Any]())
        case "chatgpt.signOut":
            let chatGPT = chatGPT
            chatGPT.signOut { [weak self] said in
                // The library removes the sign-in even when OpenAI does not confirm the revocation.
                if (try? chatGPT.isSignedIn) == false {
                    answer([String: Any]())
                    self?.onSignIn()
                } else {
                    self?.send(
                        SetupMessage.failure(
                            request.id, SetupError(code: "failed", message: said.map { Wording($0) } ?? .words("sign_out.still_kept"))))
                }
            }
        default:
            return false
        }
        return true
    }

    /// Ends a sign-in under way: the page that asked for it is closing.
    func stop() {
        signingIn?.stop()
        signingIn = nil
    }

    private static var loginState: [String: Bool] {
        let status = SMAppService.mainApp.status
        return ["on": status == .enabled || status == .requiresApproval, "needs_approval": status == .requiresApproval]
    }

    private func signInReported(_ step: SignInStep) {
        switch step {
        case .code(let code, let page):
            signInPage = page
            send(SetupMessage.event("chatgpt.step", ["step": "code", "code": code, "page": page.absoluteString]))
        case .signedIn:
            stop()
            send(SetupMessage.event("chatgpt.step", ["step": "signed_in"]))
            onSignIn()
        case .failed(let reason, let kind):
            stop()
            var step = ["step": "failed", "detail": reason]
            step["kind"] = kind
            send(SetupMessage.event("chatgpt.step", step))
        }
    }
}
