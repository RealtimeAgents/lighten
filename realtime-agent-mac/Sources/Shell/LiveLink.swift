// Live mode joined to a session's core: the controller's messages go out as the Rust library's
// events (`live_start`, `live_stop`, `live_mic` with the samples beside it, `live_speech`,
// `live_muted`…), and what the library's commands say about Live is what the controller takes.

import Foundation
import Live
import Overlay
import ShellProtocol

/// The core's side of Live for the controller, over a session's core.
@MainActor
public final class LiveLink: LiveCore {
    private let core: Core

    public init(core: Core) {
        self.core = core
    }

    public func liveStart(textOnly: Bool, goesOn: Bool, byClient: Bool) {
        core.send(event: .liveStart(textOnly: textOnly, goesOn: goesOn, byClient: byClient), block: nil)
    }

    public func liveStop() {
        core.send(event: .liveStop, block: nil)
    }

    public func liveMic(_ samples: Data) {
        core.send(event: .liveMic(rate: UInt32(LiveFormat.captureRate), channels: 1), block: samples)
    }

    public func liveSpeech(_ speaking: Bool) {
        core.send(event: .liveSpeech(speaking: speaking), block: nil)
    }

    public func liveMuted(_ muted: Bool) {
        core.send(event: .liveMuted(muted), block: nil)
    }

    public func liveHeard(_ text: String) {
        core.send(event: .liveHeard(text: text), block: nil)
    }

    public func liveFailed(_ reason: Wording) {
        core.send(event: .status(code: .liveStopped, detail: reason), block: nil)
    }
}

extension LiveCommand {
    /// What a command of the core's says about Live; nil for a command that is about something
    /// else.
    public init?(_ command: ShellCommand) {
        switch command {
        case .liveState(let phase, let reason):
            let state: LiveMark.State
            switch phase {
            case .off: state = .off
            case .connecting: state = .connecting
            case .listening: state = .listening
            case .speaking: state = .speaking
            case .acting: state = .acting
            case .error: state = .error
            }
            self = .state(state, reason: reason.map { Wording($0) })
        case .liveAudio(let rate, let channels, let pcm): self = .audio(pcm, rate: Int(rate), channels: Int(channels))
        case .liveDrop: self = .drop
        case .liveWords(let who, let id, let text):
            self = .words(who: who == .user ? .user : .agent, id: id, text: text)
        case .liveUsage(_, _, let costUsd): self = .usage(costUsd: costUsd)
        case .liveAction(let line, let status, let reason, let detail):
            self = .action(LiveActionNote(line: line, status: status.rawValue, reason: reason?.rawValue, detail: detail))
        default: return nil
        }
    }
}
