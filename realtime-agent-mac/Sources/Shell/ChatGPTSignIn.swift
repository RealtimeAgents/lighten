// The part of the ChatGPT sign-in that needs no machine: what the sign-in reports, and the name it
// is kept under. The calls into the library are in the app (Sources/App/ChatGPTAccount.swift).

import Foundation

/// What a ChatGPT sign-in reports as it goes: the JSON of `ra_sign_in_fn` in the library's header
/// (realtime-agent-core/crates/embed/include/ra_embed.h).
public enum SignInStep: Equatable, Sendable {
    /// The user is to enter this code on `page`.
    case code(String, page: URL)
    case signedIn
    /// The sign-in ended without signing in, for this reason; `kind` tells the pages what to do now
    /// (docs/code/bridge.md, `model.test`).
    case failed(String, kind: String? = nil)

    /// Throws `ShellError` when the JSON is not a step.
    public init(json: Data) throws {
        let fields = (try? JSONSerialization.jsonObject(with: json)) as? [String: Any] ?? [:]
        switch fields["step"] as? String {
        case "code":
            guard let code = fields["user_code"] as? String,
                let page = (fields["verification_uri"] as? String).flatMap(URL.init(string:))
            else { break }
            self = .code(code, page: page)
            return
        case "signed_in":
            self = .signedIn
            return
        case "failed":
            guard let reason = fields["detail"] as? String else { break }
            self = .failed(reason, kind: fields["kind"] as? String)
            return
        default:
            break
        }
        throw ShellError("the library reported a sign-in step this app cannot read: \(String(decoding: json, as: UTF8.self))")
    }
}

/// The ChatGPT sign-in as the app keeps it.
public enum ChatGPTSignIn {
    /// The name the sign-in is kept under, beside the models' keys. No environment variable has
    /// this name, so it is never taken for a key.
    public static let account = "chatgpt-sign-in"
}
