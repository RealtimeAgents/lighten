// Made from the Rust types by `cargo run -p ra-embed --example swift_types`
// (realtime-agent-core/crates/embed/examples/swift_types.rs). Do not change it by hand.

import Foundation

/// What `Hello.protocol` holds. A shell and a core of different versions do not start.
public let protocolName = "shell/1"

/// The most elements of a frame.
public let maxElements = 300

/// The most elements of a window, read on beside the frames.
public let maxWindowElements = 1000

/// The most characters of an element's `within`.
public let maxWithin = 40

/// The most controls of a `Located`.
public let maxLocated = 20

/// What happened on the machine.
public enum ShellEvent: Codable, ByField, Equatable, Sendable {
    /// A frame was captured. Its JPEG is the event's block; a frame that shows no change may
    /// come without one.
    case frame(
        frameId: UInt64, capturedUs: UInt64, geometry: Geometry, changed: Changed, skipped: UInt32,
        frontmost: Frontmost? = nil, pointer: Point? = nil, elements: Elements? = nil, stages: FrameStages? = nil)
    /// The controls of the window of frame `frame_id`, read on beside the frames where the
    /// frame's own read stopped short.
    /// - frameId: The newest frame when the read began: the window is the one it names, the rectangles are
    ///   in its image pixels, and what changed on the screen since may not be as read.
    /// - elements: At most `maxWindowElements`.
    case elements(frameId: UInt64, elements: Elements)
    /// The display layout changed. Frames of the old layout can no longer be an action's basis.
    case displays(displays: [Display], layout: UInt64)
    /// Where the window in front is, in global points. Sent before the first frame it is so on and
    /// each time it is another place, by a shell with more than one display; with no window in front
    /// the last one stands. The library tells which display that is (`displayOf`).
    case front(rect: Rect)
    /// The user touched the mouse or the keyboard. While a confirmation is shown, the shell
    /// leaves out the input that answers it (a click on its buttons, its keys).
    case userInput(kind: InputKind)
    /// The user pressed Escape twice.
    case escapeTwice
    /// A global hot key. `stop` down stops; `start` down lets agents act again after a stop.
    case hotkey(key: HotkeyName, phase: KeyPhase)
    /// The stop button on the screen.
    case stopButton
    case confirmAnswered(actionId: String, answer: Answer)
    /// Nothing is answered with it: the question comes again, as a new `ShellCommand.showQuestion`.
    /// - folder: The whole path of the one they chose; left out when they chose none.
    case questionFolder(questionId: String, folder: String? = nil)
    /// The user pressed Continue or End on the card of a paused task. The shell leaves the click
    /// itself out of `ShellEvent.userInput`.
    /// - pause: The number of the pause whose Continue or End was pressed, as the shell was told it
    ///   (`pause` of the step `pause`). An answer to any other than the one there is does nothing.
    case pauseAnswered(pause: UInt64, answer: PauseAnswer)
    /// The user pressed a button of a question about a policy on the card. The shell leaves the click
    /// itself out of `ShellEvent.userInput`.
    /// - question: The number of the question, as the shell was told it (`question` of the steps `policy_ask`,
    ///   `policy_keep` and `memory`).
    /// - policy: With `keep` and `drop`: the name of the policy it is about, by which it is found also when
    ///   another session put the question.
    case policyAnswered(question: UInt64, answer: PolicyAnswer, policy: String? = nil)
    /// The executor held back the action it was handed, before its first event: what it lands
    /// on needs the user's word by the shell's own rule. The gate asks with `confirm`, or, when
    /// the session is pre-authorized, answers yes at once (`ShellCommand.allow`).
    /// - sends: The message the action is about to send, as far as actions typed it. When the same one
    ///   went out there shortly before, the gate puts that to the question
    ///   (`Gate.needsConfirmToSend`); a yes covers the longer question too.
    case needsConfirm(confirm: Confirm, sends: String? = nil)
    /// The executor held back the action it was handed, before its first event: it needs the
    /// real pointer, which the post did not give it; `why` says what needs it. The gate hands it
    /// over again once the user's pointer rests, or refuses it (`Gate.needsPointer`).
    case needsPointer(why: String)
    /// The executor has taken the borrowed pointer to the target of the click it was handed
    /// (`ShellCommand.post` with `borrow`) and has pressed nothing yet; `moved_us` is when it
    /// posted the move. The gate checks the click once more and answers with
    /// `ShellCommand.press` or `ShellCommand.abort` (`Gate.arrived`).
    case arrived(movedUs: UInt64)
    /// The executor finished with the action it was handed.
    /// - way: How it was carried out; absent when nothing was done (an action that could not be
    ///   planned).
    case posted(startUs: UInt64, endUs: UInt64, outcome: Outcome, held: [String], way: Way? = nil)
    /// The user submitted text.
    case userText(text: String)
    /// The talk key went down and the shell listens: nothing new is posted until
    /// `ShellEvent.utteranceEnded`, and the core is told (`UserSpeech`). Sent
    /// once for each utterance that begins.
    case utteranceStarted
    /// The words heard so far of the utterance under way, all of them each time, from a speech
    /// engine that has words before the end. They reach the core only when its configuration has it
    /// guess at them (`speculate`); otherwise they are dropped here, and the session's records do not
    /// keep them.
    case userWords(text: String)
    /// What the user said with the talk key is known: its text, or none when nothing came of it
    /// (nothing was heard, Escape, the engine failed). Sent once after each
    /// `ShellEvent.utteranceStarted`. The text reaches the core as the user's words unless
    /// the user stopped, took over or typed something since the talk key went down.
    case utteranceEnded(text: String? = nil)
    /// A change in the shell's own state.
    /// - allowedApps: With `allowed_apps_changed`.
    /// - permissions: With `permissions_changed`.
    case status(
        code: StatusCode, detail: Wording? = nil, allowedApps: AllowedApps? = nil, permissions: Permissions? = nil)
    /// A line an MCP client wrote on its connection: one JSON-RPC message, without its line end.
    /// Its answers come as `ShellCommand.mcpReply`.
    case mcpLine(connection: UInt64, line: String)
    /// The MCP client of this connection is gone.
    case mcpClosed(connection: UInt64)
    /// The user turned Live on; the answers come as `ShellCommand.liveState`. With `text_only`
    /// nothing is taken from the microphone: only words typed for the user (the MCP tool `live_say`)
    /// reach Live. With `goes_on` the talk of the session before this one goes on. With `by_client`
    /// it is on for a client's `ShellCommand.liveSwitch`, which said so.
    /// - textOnly: Live takes nothing from the microphone: no sound goes to the model, and neither the
    ///   shell's voice detection nor its speech engine counts; only words typed for the user reach
    ///   it. For tests and automation, where sound in the room must not be taken as the user's.
    /// - goesOn: The shell ended the session before this one while Live was on, for a change of the settings:
    ///   the talk goes on where it was, when it is with the same model and can still be had.
    /// - byClient: A client outside the shell turned it on, not the user: it is given nothing of their memory.
    case liveStart(textOnly: Bool = false, goesOn: Bool = false, byClient: Bool = false)
    /// The user turned Live off.
    case liveStop
    /// The user muted Live's microphone, or unmuted it.
    case liveMuted(Bool)
    /// The user turned Persistent on or off. The session goes on, and Live with it.
    case persistent(on: Bool)
    /// Whether what a client says is typed into a terminal, and a yes given at a client, count as
    /// the user's own word: as the user set it in the app, when the session starts and at each
    /// change. Until it is said they do not.
    case terminalAnswers(on: Bool)
    /// A piece of the microphone's sound while Live is on, silence too: 20 to 40 ms of 16-bit
    /// little-endian samples as the event's block. Live takes 16 kHz mono.
    case liveMic(rate: UInt32, channels: UInt8)
    /// The shell's own voice detection: the user started or stopped speaking.
    case liveSpeech(speaking: Bool)
    /// While Live is on: what the app's own speech engine, on this machine, wrote down of a
    /// short utterance from the microphone Live holds. A stop word stops the task under way without
    /// waiting for the model.
    case liveHeard(text: String)
    /// The text read for a `ShellCommand.ocr`.
    case ocrResult(OcrResult)
    /// A `ShellCommand.ocr` was not read: the frame is no longer held, or the system failed.
    case ocrFailed(OcrFailed)
    /// The close-up a `ShellCommand.zoom` asked for, as the event's block: a JPEG of `image`
    /// pixels.
    case zoomResult(requestId: UInt64, image: PixelSize)
    /// A `ShellCommand.zoom` came to nothing, and why in plain words.
    case zoomFailed(ZoomFailed)
    /// What a `ShellCommand.locate` found: for a point, the control there, if any; for a name,
    /// the controls of the window that bear it. Rectangles in the image pixels of the request's
    /// frame.
    case located(Located)
    /// A `ShellCommand.locate` was not answered, and why in plain words.
    case locateFailed(LocateFailed)

    init(_ fields: inout Fields) throws {
        let tag: String = try fields.get("event")
        switch tag {
        case "frame":
            self = .frame(
                frameId: try fields.get("frame_id"), capturedUs: try fields.get("captured_us"),
                geometry: try fields.get("geometry"), changed: try fields.get("changed"),
                skipped: try fields.get("skipped"), frontmost: try fields.maybe("frontmost"),
                pointer: try fields.maybe("pointer"), elements: try fields.maybe("elements"),
                stages: try fields.maybe("stages"))
        case "elements":
            self = .elements(frameId: try fields.get("frame_id"), elements: try fields.get("elements"))
        case "displays":
            self = .displays(displays: try fields.get("displays"), layout: try fields.get("layout"))
        case "front":
            self = .front(rect: try fields.get("rect"))
        case "user_input":
            self = .userInput(kind: try fields.get("kind"))
        case "escape_twice":
            self = .escapeTwice
        case "hotkey":
            self = .hotkey(key: try fields.get("key"), phase: try fields.get("phase"))
        case "stop_button":
            self = .stopButton
        case "confirm_answered":
            self = .confirmAnswered(actionId: try fields.get("action_id"), answer: try fields.get("answer"))
        case "question_folder":
            self = .questionFolder(questionId: try fields.get("question_id"), folder: try fields.maybe("folder"))
        case "pause_answered":
            self = .pauseAnswered(pause: try fields.get("pause"), answer: try fields.get("answer"))
        case "policy_answered":
            self = .policyAnswered(
                question: try fields.get("question"), answer: try fields.get("answer"),
                policy: try fields.maybe("policy"))
        case "needs_confirm":
            self = .needsConfirm(confirm: try fields.get("confirm"), sends: try fields.maybe("sends"))
        case "needs_pointer":
            self = .needsPointer(why: try fields.get("why"))
        case "arrived":
            self = .arrived(movedUs: try fields.get("moved_us"))
        case "posted":
            self = .posted(
                startUs: try fields.get("start_us"), endUs: try fields.get("end_us"),
                outcome: try Outcome(parts: &fields), held: try fields.get("held"), way: try fields.maybe("way"))
        case "user_text":
            self = .userText(text: try fields.get("text"))
        case "utterance_started":
            self = .utteranceStarted
        case "user_words":
            self = .userWords(text: try fields.get("text"))
        case "utterance_ended":
            self = .utteranceEnded(text: try fields.maybe("text"))
        case "status":
            self = .status(
                code: try fields.get("code"), detail: try fields.maybe("detail"),
                allowedApps: try fields.maybe("allowed_apps"), permissions: try fields.maybe("permissions"))
        case "mcp_line":
            self = .mcpLine(connection: try fields.get("connection"), line: try fields.get("line"))
        case "mcp_closed":
            self = .mcpClosed(connection: try fields.get("connection"))
        case "live_start":
            self = .liveStart(
                textOnly: try fields.maybe("text_only") ?? false, goesOn: try fields.maybe("goes_on") ?? false,
                byClient: try fields.maybe("by_client") ?? false)
        case "live_stop":
            self = .liveStop
        case "live_muted":
            self = .liveMuted(try fields.get("muted"))
        case "persistent":
            self = .persistent(on: try fields.get("on"))
        case "terminal_answers":
            self = .terminalAnswers(on: try fields.get("on"))
        case "live_mic":
            self = .liveMic(rate: try fields.get("rate"), channels: try fields.get("channels"))
        case "live_speech":
            self = .liveSpeech(speaking: try fields.get("speaking"))
        case "live_heard":
            self = .liveHeard(text: try fields.get("text"))
        case "ocr_result":
            self = .ocrResult(try OcrResult(&fields))
        case "ocr_failed":
            self = .ocrFailed(try OcrFailed(&fields))
        case "zoom_result":
            self = .zoomResult(requestId: try fields.get("request_id"), image: try fields.get("image"))
        case "zoom_failed":
            self = .zoomFailed(try ZoomFailed(&fields))
        case "located":
            self = .located(try Located(&fields))
        case "locate_failed":
            self = .locateFailed(try LocateFailed(&fields))
        default: throw fields.unknown("event", tag)
        }
    }

    func write(_ object: inout Object) throws {
        switch self {
        case .frame(
            let frameId, let capturedUs, let geometry, let changed, let skipped, let frontmost, let pointer,
            let elements, let stages):
            try object.encode("frame", forKey: "event")
            try object.encode(frameId, forKey: "frame_id")
            try object.encode(capturedUs, forKey: "captured_us")
            try object.encode(geometry, forKey: "geometry")
            try object.encode(changed, forKey: "changed")
            try object.encode(skipped, forKey: "skipped")
            try object.encodeIfPresent(frontmost, forKey: "frontmost")
            try object.encodeIfPresent(pointer, forKey: "pointer")
            try object.encodeIfPresent(elements, forKey: "elements")
            try object.encodeIfPresent(stages, forKey: "stages")
        case .elements(let frameId, let elements):
            try object.encode("elements", forKey: "event")
            try object.encode(frameId, forKey: "frame_id")
            try object.encode(elements, forKey: "elements")
        case .displays(let displays, let layout):
            try object.encode("displays", forKey: "event")
            try object.encode(displays, forKey: "displays")
            try object.encode(layout, forKey: "layout")
        case .front(let rect):
            try object.encode("front", forKey: "event")
            try object.encode(rect, forKey: "rect")
        case .userInput(let kind):
            try object.encode("user_input", forKey: "event")
            try object.encode(kind, forKey: "kind")
        case .escapeTwice:
            try object.encode("escape_twice", forKey: "event")
        case .hotkey(let key, let phase):
            try object.encode("hotkey", forKey: "event")
            try object.encode(key, forKey: "key")
            try object.encode(phase, forKey: "phase")
        case .stopButton:
            try object.encode("stop_button", forKey: "event")
        case .confirmAnswered(let actionId, let answer):
            try object.encode("confirm_answered", forKey: "event")
            try object.encode(actionId, forKey: "action_id")
            try object.encode(answer, forKey: "answer")
        case .questionFolder(let questionId, let folder):
            try object.encode("question_folder", forKey: "event")
            try object.encode(questionId, forKey: "question_id")
            try object.encodeIfPresent(folder, forKey: "folder")
        case .pauseAnswered(let pause, let answer):
            try object.encode("pause_answered", forKey: "event")
            try object.encode(pause, forKey: "pause")
            try object.encode(answer, forKey: "answer")
        case .policyAnswered(let question, let answer, let policy):
            try object.encode("policy_answered", forKey: "event")
            try object.encode(question, forKey: "question")
            try object.encode(answer, forKey: "answer")
            try object.encodeIfPresent(policy, forKey: "policy")
        case .needsConfirm(let confirm, let sends):
            try object.encode("needs_confirm", forKey: "event")
            try object.encode(confirm, forKey: "confirm")
            try object.encodeIfPresent(sends, forKey: "sends")
        case .needsPointer(let why):
            try object.encode("needs_pointer", forKey: "event")
            try object.encode(why, forKey: "why")
        case .arrived(let movedUs):
            try object.encode("arrived", forKey: "event")
            try object.encode(movedUs, forKey: "moved_us")
        case .posted(let startUs, let endUs, let outcome, let held, let way):
            try object.encode("posted", forKey: "event")
            try object.encode(startUs, forKey: "start_us")
            try object.encode(endUs, forKey: "end_us")
            try outcome.write(parts: &object)
            try object.encode(held, forKey: "held")
            try object.encodeIfPresent(way, forKey: "way")
        case .userText(let text):
            try object.encode("user_text", forKey: "event")
            try object.encode(text, forKey: "text")
        case .utteranceStarted:
            try object.encode("utterance_started", forKey: "event")
        case .userWords(let text):
            try object.encode("user_words", forKey: "event")
            try object.encode(text, forKey: "text")
        case .utteranceEnded(let text):
            try object.encode("utterance_ended", forKey: "event")
            try object.encodeIfPresent(text, forKey: "text")
        case .status(let code, let detail, let allowedApps, let permissions):
            try object.encode("status", forKey: "event")
            try object.encode(code, forKey: "code")
            try object.encodeIfPresent(detail, forKey: "detail")
            try object.encodeIfPresent(allowedApps, forKey: "allowed_apps")
            try object.encodeIfPresent(permissions, forKey: "permissions")
        case .mcpLine(let connection, let line):
            try object.encode("mcp_line", forKey: "event")
            try object.encode(connection, forKey: "connection")
            try object.encode(line, forKey: "line")
        case .mcpClosed(let connection):
            try object.encode("mcp_closed", forKey: "event")
            try object.encode(connection, forKey: "connection")
        case .liveStart(let textOnly, let goesOn, let byClient):
            try object.encode("live_start", forKey: "event")
            if textOnly { try object.encode(textOnly, forKey: "text_only") }
            if goesOn { try object.encode(goesOn, forKey: "goes_on") }
            if byClient { try object.encode(byClient, forKey: "by_client") }
        case .liveStop:
            try object.encode("live_stop", forKey: "event")
        case .liveMuted(let muted):
            try object.encode("live_muted", forKey: "event")
            try object.encode(muted, forKey: "muted")
        case .persistent(let on):
            try object.encode("persistent", forKey: "event")
            try object.encode(on, forKey: "on")
        case .terminalAnswers(let on):
            try object.encode("terminal_answers", forKey: "event")
            try object.encode(on, forKey: "on")
        case .liveMic(let rate, let channels):
            try object.encode("live_mic", forKey: "event")
            try object.encode(rate, forKey: "rate")
            try object.encode(channels, forKey: "channels")
        case .liveSpeech(let speaking):
            try object.encode("live_speech", forKey: "event")
            try object.encode(speaking, forKey: "speaking")
        case .liveHeard(let text):
            try object.encode("live_heard", forKey: "event")
            try object.encode(text, forKey: "text")
        case .ocrResult(let ocrResult):
            try object.encode("ocr_result", forKey: "event")
            try ocrResult.write(&object)
        case .ocrFailed(let ocrFailed):
            try object.encode("ocr_failed", forKey: "event")
            try ocrFailed.write(&object)
        case .zoomResult(let requestId, let image):
            try object.encode("zoom_result", forKey: "event")
            try object.encode(requestId, forKey: "request_id")
            try object.encode(image, forKey: "image")
        case .zoomFailed(let zoomFailed):
            try object.encode("zoom_failed", forKey: "event")
            try zoomFailed.write(&object)
        case .located(let located):
            try object.encode("located", forKey: "event")
            try located.write(&object)
        case .locateFailed(let locateFailed):
            try object.encode("locate_failed", forKey: "event")
            try locateFailed.write(&object)
        }
    }

    public init(from decoder: Decoder) throws { try self.init(object: decoder) }
    public func encode(to encoder: Encoder) throws { try write(object: encoder) }
}

/// What the shell does next. Commands arrive one at a time, in the order to carry them out.
public enum ShellCommand: Codable, ByField, Equatable, Sendable {
    /// Capture this way from now on.
    case configure(capture: CaptureConfig)
    /// Hand this action to the executor now; report with `ShellEvent.posted` when it ends.
    /// Its points are in the image pixels of `geometry`. With `background`, do it without input
    /// events where the shell can, on the control itself; without `pointer`, the real pointer
    /// must not be used: an action that needs it is held back with `ShellEvent.needsPointer`.
    /// With `borrow`, written only when it is true, a click that needs the real pointer is not
    /// held back: the shell takes the pointer to the target, reports `ShellEvent.arrived`,
    /// presses on `ShellCommand.press` and puts the pointer back where the user's hand has it
    /// by then. `pid` and, for keys and text, `window` say which app and window it is meant for,
    /// when that is known: where another one is there, the shell does nothing
    /// (`OutcomeName.stale`). With `more`, written only when it is true, the action is a text
    /// that is still being written: the rest follows with `ShellCommand.typeMore`, and the
    /// shell reports when it has typed the last of it. A Space in it, or that it is, is not pressed
    /// while a control of `not_on` has the keyboard (`OutcomeName.notAgreed`).
    case post(
        actionId: String, action: Action, geometry: Geometry, background: Bool, pointer: Bool, borrow: Bool = false,
        pid: Int64? = nil, window: UInt32? = nil, more: Bool = false, notOn: [NotOn] = [])
    /// Only for a shell that can (`Capability.judge`). The model asks `confirm` before
    /// this action: say what the shell would ask about it, and do nothing of it. Answer with
    /// `ShellEvent.needsConfirm`: the shell's own question where it has one, else `confirm` as it is.
    /// Where the action cannot be done, say so with `ShellEvent.posted`, as for a `post`.
    case judge(
        actionId: String, action: Action, geometry: Geometry, pid: Int64? = nil, window: UInt32? = nil,
        confirm: Confirm)
    /// What follows of the text of the action at the executor, right after what it has; `last`
    /// when the text ends there. The keyboard's focus must be where the text before it went:
    /// where it moved by anything but that text, the shell types no more and reports the action
    /// interrupted.
    /// - text: Goes right after the text sent so far; empty when nothing follows it.
    /// - last: The text ends here.
    case typeMore(actionId: String, text: String, last: Bool)
    /// The borrowed click whose pointer has arrived still passes the checks: press now.
    case press(actionId: String)
    /// Ask the user; answer with `ShellEvent.confirmAnswered`.
    case showConfirm(actionId: String, confirm: Confirm)
    /// The session is pre-authorized: take the question about this action as answered yes, as
    /// if the user had said yes to `text`, without showing it. Its `post` follows.
    case allow(actionId: String, text: String)
    case hideConfirm(actionId: String)
    /// The user has answered this question somewhere else, in a terminal that follows the task:
    /// it goes off the screen, and whatever is answered to it there after all counts for nothing.
    /// `yes` stands for the user's word as one given on the screen does; the action it was about
    /// follows.
    case endConfirm(actionId: String, yes: Bool)
    /// Ask the user about something that is no action: what a command-line agent is to do.
    /// It is shown as a `show_confirm` is, but no `post` follows a yes. The answer is a `ShellEvent.confirmAnswered` with `question_id` as its
    /// `action_id`, and so is the `ShellCommand.hideConfirm` that takes it back.
    case showQuestion(questionId: String, confirm: Confirm)
    /// Stop the action at the executor before its next event. The executor still reports it.
    case abort(actionId: String)
    /// Let go of these keys and mouse buttons, and of what else an action has left down.
    case release(keys: [String])
    case show(Show)
    /// The session is over; with an error when it did not end by being stopped.
    case ended(error: String? = nil)
    /// Write this line, and a line end, to the MCP client of this connection.
    case mcpReply(connection: UInt64, line: String)
    /// The MCP client of this name holds the right to act, so the user can see who acts; `None`
    /// once no client does.
    case driver(name: String? = nil)
    /// A step of a task, for the user to follow: the core's `Progress`, one command
    /// each, in the order the core sent them. A shell passes it on to the page that shows it: here it
    /// may be any object.
    case progress(ProgressStep)
    /// How the session stands, at its beginning and whenever something of it changes: what the
    /// shell shows of the switches and of who works, and whether it may begin another session.
    /// Told again as it was, it says that a switch could not be turned on. It goes on to the pages as
    /// `progress` does, and may be any object too.
    case standing(Standing)
    /// Capture and read the screen this way from now on.
    case perceive(Perceive)
    /// Read the text in these rectangles of a frame, in its image pixels; answer with
    /// `ShellEvent.ocrResult` or `ShellEvent.ocrFailed`.
    case ocr(Ocr)
    /// Capture `rect`, in the image pixels of the frame `frame_id`, anew at the display's own
    /// pixels, scaled down to fit `max_image`; answer with `ShellEvent.zoomResult` or
    /// `ShellEvent.zoomFailed`.
    case zoom(Zoom)
    /// Look a control up in the accessibility data now, beyond the frame's table: the control at
    /// a point, or those of a window that bear a name; answer with `ShellEvent.located` or
    /// `ShellEvent.locateFailed`. Points are in the image pixels of the frame `frame_id`.
    case locate(Locate)
    /// How Live stands, on every change; `reason` is for the user.
    /// - reason: In words for the user: with `error`, and with an `off` the user did not ask for.
    case liveState(state: LivePhase, reason: String? = nil)
    /// A piece of the model's voice to play after what is queued: 16-bit little-endian samples
    /// as base64 in `pcm`, since a command is JSON only.
    case liveAudio(rate: UInt32, channels: UInt8, pcm: Data)
    /// Stop playing now and throw away the voice that is queued. A `live_audio` after it is to
    /// be played.
    case liveDrop
    /// Words said in Live; the pieces of one utterance share an `id` and add up.
    case liveWords(who: Speaker, id: String, text: String)
    /// What Live has used since it was turned on.
    /// - costUsd: Absent when the model's configuration has no prices.
    case liveUsage(inputTokens: UInt64, outputTokens: UInt64, costUsd: Double? = nil)
    /// What became of a command of Live's, for the user to see: `applied` when it ran, else the
    /// gate's `reason` or the core's own `detail` in words.
    /// - line: The command as the model wrote it: `(Send) click 494 213`.
    /// - status: `applied` when it ran; else what a receipt would say of it.
    /// - reason: The gate's reason, when the gate did not run it.
    /// - detail: In words for the user, why the core refused it before the gate: it named a control that
    ///   is not on the screen, the call had more than three commands. With `applied`, that the
    ///   screen does not show that it worked.
    case liveAction(line: String, status: ReceiptStatus, reason: Reason? = nil, detail: String? = nil)
    /// An MCP client asks Live on or off (the tool `live`): what Live's menu item does, its
    /// consent asked as there. On, without `microphone` Live takes nothing from it
    /// (`ShellEvent.liveStart` `text_only`), and without `speaker` its voice is not played.
    /// - byClient: Whether that is not the user's own word (`ShellEvent.liveStart` `by_client`).
    case liveSwitch(on: Bool, microphone: Bool, speaker: Bool, byClient: Bool = false)

    init(_ fields: inout Fields) throws {
        let tag: String = try fields.get("do")
        switch tag {
        case "configure":
            self = .configure(capture: try fields.get("capture"))
        case "post":
            self = .post(
                actionId: try fields.get("action_id"), action: try fields.get("action"),
                geometry: try fields.get("geometry"), background: try fields.get("background"),
                pointer: try fields.get("pointer"), borrow: try fields.maybe("borrow") ?? false,
                pid: try fields.maybe("pid"), window: try fields.maybe("window"),
                more: try fields.maybe("more") ?? false, notOn: try fields.maybe("not_on") ?? [])
        case "judge":
            self = .judge(
                actionId: try fields.get("action_id"), action: try fields.get("action"),
                geometry: try fields.get("geometry"), pid: try fields.maybe("pid"), window: try fields.maybe("window"),
                confirm: try Confirm(parts: &fields))
        case "type_more":
            self = .typeMore(
                actionId: try fields.get("action_id"), text: try fields.get("text"), last: try fields.get("last"))
        case "press":
            self = .press(actionId: try fields.get("action_id"))
        case "show_confirm":
            self = .showConfirm(actionId: try fields.get("action_id"), confirm: try Confirm(parts: &fields))
        case "allow":
            self = .allow(actionId: try fields.get("action_id"), text: try fields.get("text"))
        case "hide_confirm":
            self = .hideConfirm(actionId: try fields.get("action_id"))
        case "end_confirm":
            self = .endConfirm(actionId: try fields.get("action_id"), yes: try fields.get("yes"))
        case "show_question":
            self = .showQuestion(questionId: try fields.get("question_id"), confirm: try Confirm(parts: &fields))
        case "abort":
            self = .abort(actionId: try fields.get("action_id"))
        case "release":
            self = .release(keys: try fields.get("keys"))
        case "show":
            self = .show(try fields.get("show"))
        case "ended":
            self = .ended(error: try fields.maybe("error"))
        case "mcp_reply":
            self = .mcpReply(connection: try fields.get("connection"), line: try fields.get("line"))
        case "driver":
            self = .driver(name: try fields.maybe("name"))
        case "progress":
            self = .progress(try fields.get("progress"))
        case "standing":
            self = .standing(try fields.get("standing"))
        case "perceive":
            self = .perceive(try Perceive(&fields))
        case "ocr":
            self = .ocr(try Ocr(&fields))
        case "zoom":
            self = .zoom(try Zoom(&fields))
        case "locate":
            self = .locate(try Locate(&fields))
        case "live_state":
            self = .liveState(state: try fields.get("state"), reason: try fields.maybe("reason"))
        case "live_audio":
            self = .liveAudio(
                rate: try fields.get("rate"), channels: try fields.get("channels"), pcm: try fields.get("pcm"))
        case "live_drop":
            self = .liveDrop
        case "live_words":
            self = .liveWords(who: try fields.get("who"), id: try fields.get("id"), text: try fields.get("text"))
        case "live_usage":
            self = .liveUsage(
                inputTokens: try fields.get("input_tokens"), outputTokens: try fields.get("output_tokens"),
                costUsd: try fields.maybe("cost_usd"))
        case "live_action":
            self = .liveAction(
                line: try fields.get("line"), status: try fields.get("status"), reason: try fields.maybe("reason"),
                detail: try fields.maybe("detail"))
        case "live_switch":
            self = .liveSwitch(
                on: try fields.get("on"), microphone: try fields.get("microphone"), speaker: try fields.get("speaker"),
                byClient: try fields.maybe("by_client") ?? false)
        default: throw fields.unknown("do", tag)
        }
    }

    func write(_ object: inout Object) throws {
        switch self {
        case .configure(let capture):
            try object.encode("configure", forKey: "do")
            try object.encode(capture, forKey: "capture")
        case .post(
            let actionId, let action, let geometry, let background, let pointer, let borrow, let pid, let window,
            let more, let notOn):
            try object.encode("post", forKey: "do")
            try object.encode(actionId, forKey: "action_id")
            try object.encode(action, forKey: "action")
            try object.encode(geometry, forKey: "geometry")
            try object.encode(background, forKey: "background")
            try object.encode(pointer, forKey: "pointer")
            if borrow { try object.encode(borrow, forKey: "borrow") }
            try object.encodeIfPresent(pid, forKey: "pid")
            try object.encodeIfPresent(window, forKey: "window")
            if more { try object.encode(more, forKey: "more") }
            if !notOn.isEmpty { try object.encode(notOn, forKey: "not_on") }
        case .judge(let actionId, let action, let geometry, let pid, let window, let confirm):
            try object.encode("judge", forKey: "do")
            try object.encode(actionId, forKey: "action_id")
            try object.encode(action, forKey: "action")
            try object.encode(geometry, forKey: "geometry")
            try object.encodeIfPresent(pid, forKey: "pid")
            try object.encodeIfPresent(window, forKey: "window")
            try confirm.write(parts: &object)
        case .typeMore(let actionId, let text, let last):
            try object.encode("type_more", forKey: "do")
            try object.encode(actionId, forKey: "action_id")
            try object.encode(text, forKey: "text")
            try object.encode(last, forKey: "last")
        case .press(let actionId):
            try object.encode("press", forKey: "do")
            try object.encode(actionId, forKey: "action_id")
        case .showConfirm(let actionId, let confirm):
            try object.encode("show_confirm", forKey: "do")
            try object.encode(actionId, forKey: "action_id")
            try confirm.write(parts: &object)
        case .allow(let actionId, let text):
            try object.encode("allow", forKey: "do")
            try object.encode(actionId, forKey: "action_id")
            try object.encode(text, forKey: "text")
        case .hideConfirm(let actionId):
            try object.encode("hide_confirm", forKey: "do")
            try object.encode(actionId, forKey: "action_id")
        case .endConfirm(let actionId, let yes):
            try object.encode("end_confirm", forKey: "do")
            try object.encode(actionId, forKey: "action_id")
            try object.encode(yes, forKey: "yes")
        case .showQuestion(let questionId, let confirm):
            try object.encode("show_question", forKey: "do")
            try object.encode(questionId, forKey: "question_id")
            try confirm.write(parts: &object)
        case .abort(let actionId):
            try object.encode("abort", forKey: "do")
            try object.encode(actionId, forKey: "action_id")
        case .release(let keys):
            try object.encode("release", forKey: "do")
            try object.encode(keys, forKey: "keys")
        case .show(let show):
            try object.encode("show", forKey: "do")
            try object.encode(show, forKey: "show")
        case .ended(let error):
            try object.encode("ended", forKey: "do")
            try object.encodeIfPresent(error, forKey: "error")
        case .mcpReply(let connection, let line):
            try object.encode("mcp_reply", forKey: "do")
            try object.encode(connection, forKey: "connection")
            try object.encode(line, forKey: "line")
        case .driver(let name):
            try object.encode("driver", forKey: "do")
            try object.encodeIfPresent(name, forKey: "name")
        case .progress(let progress):
            try object.encode("progress", forKey: "do")
            try object.encode(progress, forKey: "progress")
        case .standing(let standing):
            try object.encode("standing", forKey: "do")
            try object.encode(standing, forKey: "standing")
        case .perceive(let perceive):
            try object.encode("perceive", forKey: "do")
            try perceive.write(&object)
        case .ocr(let ocr):
            try object.encode("ocr", forKey: "do")
            try ocr.write(&object)
        case .zoom(let zoom):
            try object.encode("zoom", forKey: "do")
            try zoom.write(&object)
        case .locate(let locate):
            try object.encode("locate", forKey: "do")
            try locate.write(&object)
        case .liveState(let state, let reason):
            try object.encode("live_state", forKey: "do")
            try object.encode(state, forKey: "state")
            try object.encodeIfPresent(reason, forKey: "reason")
        case .liveAudio(let rate, let channels, let pcm):
            try object.encode("live_audio", forKey: "do")
            try object.encode(rate, forKey: "rate")
            try object.encode(channels, forKey: "channels")
            try object.encode(pcm, forKey: "pcm")
        case .liveDrop:
            try object.encode("live_drop", forKey: "do")
        case .liveWords(let who, let id, let text):
            try object.encode("live_words", forKey: "do")
            try object.encode(who, forKey: "who")
            try object.encode(id, forKey: "id")
            try object.encode(text, forKey: "text")
        case .liveUsage(let inputTokens, let outputTokens, let costUsd):
            try object.encode("live_usage", forKey: "do")
            try object.encode(inputTokens, forKey: "input_tokens")
            try object.encode(outputTokens, forKey: "output_tokens")
            try object.encodeIfPresent(costUsd, forKey: "cost_usd")
        case .liveAction(let line, let status, let reason, let detail):
            try object.encode("live_action", forKey: "do")
            try object.encode(line, forKey: "line")
            try object.encode(status, forKey: "status")
            try object.encodeIfPresent(reason, forKey: "reason")
            try object.encodeIfPresent(detail, forKey: "detail")
        case .liveSwitch(let on, let microphone, let speaker, let byClient):
            try object.encode("live_switch", forKey: "do")
            try object.encode(on, forKey: "on")
            try object.encode(microphone, forKey: "microphone")
            try object.encode(speaker, forKey: "speaker")
            if byClient { try object.encode(byClient, forKey: "by_client") }
        }
    }

    public init(from decoder: Decoder) throws { try self.init(object: decoder) }
    public func encode(to encoder: Encoder) throws { try write(object: encoder) }
}

/// The shell's first message.
public struct Hello: Codable, ByField, Equatable, Sendable {
    public var `protocol`: String
    public var platform: Platform
    /// The shell's own version.
    public var shell: String
    public var displays: [Display]
    public var layout: UInt64
    public var capabilities: [Capability]
    public var permissions: Permissions
    public var allowedApps: AllowedApps
    /// Every question before an action, the model's `confirm` and the shell's own alike, counts
    /// as a yes given in advance: none is shown, and each is reported as `pre_authorized`
    /// (`Confirmation`). For benchmark and test runs whose task already grants what it asks
    /// for; left out when off.
    public var preAuthorized: Bool

    public init(
        protocol: String, platform: Platform, shell: String, displays: [Display], layout: UInt64,
        capabilities: [Capability], permissions: Permissions, allowedApps: AllowedApps, preAuthorized: Bool = false
    ) {
        self.protocol = `protocol`
        self.platform = platform
        self.shell = shell
        self.displays = displays
        self.layout = layout
        self.capabilities = capabilities
        self.permissions = permissions
        self.allowedApps = allowedApps
        self.preAuthorized = preAuthorized
    }

    init(_ fields: inout Fields) throws {
        `protocol` = try fields.get("protocol")
        platform = try fields.get("platform")
        shell = try fields.get("shell")
        displays = try fields.get("displays")
        layout = try fields.get("layout")
        capabilities = try fields.get("capabilities")
        permissions = try fields.get("permissions")
        allowedApps = try fields.get("allowed_apps")
        preAuthorized = try fields.maybe("pre_authorized") ?? false
    }

    func write(_ object: inout Object) throws {
        try object.encode(`protocol`, forKey: "protocol")
        try object.encode(platform, forKey: "platform")
        try object.encode(shell, forKey: "shell")
        try object.encode(displays, forKey: "displays")
        try object.encode(layout, forKey: "layout")
        try object.encode(capabilities, forKey: "capabilities")
        try object.encode(permissions, forKey: "permissions")
        try object.encode(allowedApps, forKey: "allowed_apps")
        if preAuthorized { try object.encode(preAuthorized, forKey: "pre_authorized") }
    }

    public init(from decoder: Decoder) throws { try self.init(object: decoder) }
    public func encode(to encoder: Encoder) throws { try write(object: encoder) }
}

public struct Hotkey: Codable, ByField, Equatable, Sendable {
    public var key: HotkeyName
    public var phase: KeyPhase
    public var atUs: UInt64

    public init(key: HotkeyName, phase: KeyPhase, atUs: UInt64) {
        self.key = key
        self.phase = phase
        self.atUs = atUs
    }

    init(_ fields: inout Fields) throws {
        key = try fields.get("key")
        phase = try fields.get("phase")
        atUs = try fields.get("at_us")
    }

    func write(_ object: inout Object) throws {
        try object.encode(key, forKey: "key")
        try object.encode(phase, forKey: "phase")
        try object.encode(atUs, forKey: "at_us")
    }

    public init(from decoder: Decoder) throws { try self.init(object: decoder) }
    public func encode(to encoder: Encoder) throws { try write(object: encoder) }
}

/// What a question before an action is about. Each part is there only when it is certain.
public struct About: Codable, ByField, Equatable, Sendable {
    public var does: Does
    public var app: String
    /// The name of the control that is pressed, or of the field a key is pressed in, as its app has
    /// it.
    public var control: String?
    /// The keys that are pressed, as a keyboard of the system labels them.
    public var keys: String?
    /// How many more are selected than are named.
    public var more: Int?
    /// The kind of that control, when it has a name.
    public var role: ElementRole?
    /// The message that goes out, whole, as it was typed.
    public var sends: String?
    /// The same text went out there this long ago (`Micros` in whole seconds).
    public var sentBeforeS: UInt64?
    /// How many tabs go with the window.
    public var tabs: Int?
    /// What the window's field for the recipient holds.
    public var to: String?
    /// The names of what is selected, for what deletes that: the first five, as the app has them.
    public var what: [String]
    /// The user may say yes to all of this kind for the rest of the task. The gate says so.
    public var wholeTask: Bool

    public init(
        does: Does, app: String, control: String? = nil, keys: String? = nil, more: Int? = nil,
        role: ElementRole? = nil, sends: String? = nil, sentBeforeS: UInt64? = nil, tabs: Int? = nil, to: String? = nil,
        what: [String] = [], wholeTask: Bool = false
    ) {
        self.does = does
        self.app = app
        self.control = control
        self.keys = keys
        self.more = more
        self.role = role
        self.sends = sends
        self.sentBeforeS = sentBeforeS
        self.tabs = tabs
        self.to = to
        self.what = what
        self.wholeTask = wholeTask
    }

    init(_ fields: inout Fields) throws {
        does = try fields.get("does")
        app = try fields.get("app")
        control = try fields.maybe("control")
        keys = try fields.maybe("keys")
        more = try fields.maybe("more")
        role = try fields.maybe("role")
        sends = try fields.maybe("sends")
        sentBeforeS = try fields.maybe("sent_before_s")
        tabs = try fields.maybe("tabs")
        to = try fields.maybe("to")
        what = try fields.maybe("what") ?? []
        wholeTask = try fields.maybe("whole_task") ?? false
    }

    func write(_ object: inout Object) throws {
        try object.encode(does, forKey: "does")
        try object.encode(app, forKey: "app")
        try object.encodeIfPresent(control, forKey: "control")
        try object.encodeIfPresent(keys, forKey: "keys")
        try object.encodeIfPresent(more, forKey: "more")
        try object.encodeIfPresent(role, forKey: "role")
        try object.encodeIfPresent(sends, forKey: "sends")
        try object.encodeIfPresent(sentBeforeS, forKey: "sent_before_s")
        try object.encodeIfPresent(tabs, forKey: "tabs")
        try object.encodeIfPresent(to, forKey: "to")
        if !what.isEmpty { try object.encode(what, forKey: "what") }
        if wholeTask { try object.encode(wholeTask, forKey: "whole_task") }
    }

    public init(from decoder: Decoder) throws { try self.init(object: decoder) }
    public func encode(to encoder: Encoder) throws { try write(object: encoder) }
}

public enum Action: Codable, ByField, Equatable, Sendable {
    /// Where a point is absent the action happens at the pointer.
    /// - count: 1 to 3.
    case click(at: Point? = nil, button: Button, count: UInt8, modifiers: [String])
    case mouseDown(at: Point? = nil, button: Button)
    case mouseUp(at: Point? = nil, button: Button)
    case move(to: Point)
    case drag(from: Point? = nil, to: Point, button: Button, modifiers: [String])
    /// `dx` and `dy` in lines: positive is right and down.
    case scroll(at: Point? = nil, dx: Double, dy: Double, modifiers: [String])
    case type(text: String)
    /// Press the keys together and let go, `repeat` times: `["cmd", "l"]`. Keys have the names of
    /// `realtime-agent-core/crates/protocol/src/keys.rs`, here and wherever an action names one.
    /// What `delete` deletes is up to the machine: it is the key so labelled. A key the computer
    /// itself takes, such as `volumeup`, comes alone, and goes to no window.
    case key(keys: [String], repeat: UInt32)
    case keyDown(keys: [String])
    case keyUp(keys: [String])
    case holdKey(keys: [String], durationMs: UInt32)
    case wait(ms: UInt32)
    /// Let go of every key and mouse button the shell holds.
    case releaseAll
    /// Open an app, a folder, a file or a web page, as a click in the Dock or in Finder would.
    /// `target` is an app's name or bundle id, a path that starts with `/` or `~`, or an http or
    /// https URL. The shell finds what it names.
    /// - app: For a path or a URL: the app to open it in, by its name or bundle id, found as an app
    ///   target is. Absent: the app the system opens it in, such as the default browser.
    /// - prefer: For an app that runs more than once: the processes the agent has worked in, the latest
    ///   first. The first of them that is this app is gone back to; without one, the shell goes
    ///   to the copy whose window is nearest to the front.
    /// - window: For an app that runs: the window of it to bring to the front. Absent: the app's own
    ///   choice.
    case open(target: String, app: String? = nil, prefer: [Int64] = [], window: UInt32? = nil)
    /// Scroll the front window's control of this role and exact name into view, through the
    /// system's accessibility data: the pointer stays where it is. It fails when no control out
    /// of view is called so. `rect` is where it was found, in the image pixels of `basis_frame`:
    /// of several called so the one there is meant, and it fails when none is.
    case reveal(role: ElementRole, name: String, rect: Rect)

    init(_ fields: inout Fields) throws {
        let tag: String = try fields.get("kind")
        switch tag {
        case "click":
            self = .click(
                at: try fields.maybe("at"), button: try fields.get("button"), count: try fields.get("count"),
                modifiers: try fields.get("modifiers"))
        case "mouse_down":
            self = .mouseDown(at: try fields.maybe("at"), button: try fields.get("button"))
        case "mouse_up":
            self = .mouseUp(at: try fields.maybe("at"), button: try fields.get("button"))
        case "move":
            self = .move(to: try fields.get("to"))
        case "drag":
            self = .drag(
                from: try fields.maybe("from"), to: try fields.get("to"), button: try fields.get("button"),
                modifiers: try fields.get("modifiers"))
        case "scroll":
            self = .scroll(
                at: try fields.maybe("at"), dx: try fields.get("dx"), dy: try fields.get("dy"),
                modifiers: try fields.get("modifiers"))
        case "type":
            self = .type(text: try fields.get("text"))
        case "key":
            self = .key(keys: try fields.get("keys"), repeat: try fields.get("repeat"))
        case "key_down":
            self = .keyDown(keys: try fields.get("keys"))
        case "key_up":
            self = .keyUp(keys: try fields.get("keys"))
        case "hold_key":
            self = .holdKey(keys: try fields.get("keys"), durationMs: try fields.get("duration_ms"))
        case "wait":
            self = .wait(ms: try fields.get("ms"))
        case "release_all":
            self = .releaseAll
        case "open":
            self = .open(
                target: try fields.get("target"), app: try fields.maybe("app"),
                prefer: try fields.maybe("prefer") ?? [], window: try fields.maybe("window"))
        case "reveal":
            self = .reveal(role: try fields.get("role"), name: try fields.get("name"), rect: try fields.get("rect"))
        default: throw fields.unknown("kind", tag)
        }
    }

    func write(_ object: inout Object) throws {
        switch self {
        case .click(let at, let button, let count, let modifiers):
            try object.encode("click", forKey: "kind")
            try object.encodeIfPresent(at, forKey: "at")
            try object.encode(button, forKey: "button")
            try object.encode(count, forKey: "count")
            try object.encode(modifiers, forKey: "modifiers")
        case .mouseDown(let at, let button):
            try object.encode("mouse_down", forKey: "kind")
            try object.encodeIfPresent(at, forKey: "at")
            try object.encode(button, forKey: "button")
        case .mouseUp(let at, let button):
            try object.encode("mouse_up", forKey: "kind")
            try object.encodeIfPresent(at, forKey: "at")
            try object.encode(button, forKey: "button")
        case .move(let to):
            try object.encode("move", forKey: "kind")
            try object.encode(to, forKey: "to")
        case .drag(let from, let to, let button, let modifiers):
            try object.encode("drag", forKey: "kind")
            try object.encodeIfPresent(from, forKey: "from")
            try object.encode(to, forKey: "to")
            try object.encode(button, forKey: "button")
            try object.encode(modifiers, forKey: "modifiers")
        case .scroll(let at, let dx, let dy, let modifiers):
            try object.encode("scroll", forKey: "kind")
            try object.encodeIfPresent(at, forKey: "at")
            try object.encode(dx, forKey: "dx")
            try object.encode(dy, forKey: "dy")
            try object.encode(modifiers, forKey: "modifiers")
        case .type(let text):
            try object.encode("type", forKey: "kind")
            try object.encode(text, forKey: "text")
        case .key(let keys, let `repeat`):
            try object.encode("key", forKey: "kind")
            try object.encode(keys, forKey: "keys")
            try object.encode(`repeat`, forKey: "repeat")
        case .keyDown(let keys):
            try object.encode("key_down", forKey: "kind")
            try object.encode(keys, forKey: "keys")
        case .keyUp(let keys):
            try object.encode("key_up", forKey: "kind")
            try object.encode(keys, forKey: "keys")
        case .holdKey(let keys, let durationMs):
            try object.encode("hold_key", forKey: "kind")
            try object.encode(keys, forKey: "keys")
            try object.encode(durationMs, forKey: "duration_ms")
        case .wait(let ms):
            try object.encode("wait", forKey: "kind")
            try object.encode(ms, forKey: "ms")
        case .releaseAll:
            try object.encode("release_all", forKey: "kind")
        case .open(let target, let app, let prefer, let window):
            try object.encode("open", forKey: "kind")
            try object.encode(target, forKey: "target")
            try object.encodeIfPresent(app, forKey: "app")
            if !prefer.isEmpty { try object.encode(prefer, forKey: "prefer") }
            try object.encodeIfPresent(window, forKey: "window")
        case .reveal(let role, let name, let rect):
            try object.encode("reveal", forKey: "kind")
            try object.encode(role, forKey: "role")
            try object.encode(name, forKey: "name")
            try object.encode(rect, forKey: "rect")
        }
    }

    public init(from decoder: Decoder) throws { try self.init(object: decoder) }
    public func encode(to encoder: Encoder) throws { try write(object: encoder) }
}

/// The apps actions may land on. The user sets it in the shell; the core only reads it.
public enum AllowedApps: Codable, ByField, Equatable, Sendable {
    case all
    /// Bundle identifiers on macOS. An `open` names one of them by its bundle identifier.
    case only(apps: [String])

    init(_ fields: inout Fields) throws {
        let tag: String = try fields.get("mode")
        switch tag {
        case "all":
            self = .all
        case "only":
            self = .only(apps: try fields.get("apps"))
        default: throw fields.unknown("mode", tag)
        }
    }

    func write(_ object: inout Object) throws {
        switch self {
        case .all:
            try object.encode("all", forKey: "mode")
        case .only(let apps):
            try object.encode("only", forKey: "mode")
            try object.encode(apps, forKey: "apps")
        }
    }

    public init(from decoder: Decoder) throws { try self.init(object: decoder) }
    public func encode(to encoder: Encoder) throws { try write(object: encoder) }
}

public enum Answer: String, CaseIterable, Codable, Sendable {
    case yes
    case no
    case timedOut = "timed_out"
    /// Yes, and to all of its kind until the next task (`Answer.yesForTask`).
    case yesForTask = "yes_for_task"
}

public enum Button: String, CaseIterable, Codable, Sendable {
    case left
    case right
    case middle
}

public enum Capability: String, CaseIterable, Codable, Sendable {
    case capture
    case input
    case overlay
    case hotkeys
    case microphone
    /// It answers `Locate`: what control is at a point, and which controls of a window bear a
    /// name, beyond those a frame lists.
    case locate
    /// It types a text that is still being written (`Act.more`, `TypeMore`).
    case typeMore = "type_more"
    /// It has rules of its own for what the user is asked about, and says before a question of the
    /// model's what it would ask itself: then that is the one question.
    case judge
    /// It has the text of all of the page in front, also of what is scrolled out of sight: it
    /// answers an `Ocr` whose rectangle reaches beyond the frame's image.
    case pageText = "page_text"
}

public struct CaptureConfig: Codable, ByField, Equatable, Sendable {
    public var target: CaptureTarget
    /// The image is scaled down to fit this width and height, keeping its shape; never up.
    public var maxImage: PixelSize
    /// The most frames a second the shell sends; it captures faster than it sends.
    public var maxFps: Double
    /// A frame is sent this often when nothing changes.
    public var heartbeatMs: UInt32
    /// 0 to 1.
    public var jpegQuality: Double
    /// Apps whose windows are left out of the image, as the shell's own are, whose controls are
    /// never read and in whose windows nothing is clicked: bundle identifiers on macOS.
    public var excludedApps: [String]

    public init(
        target: CaptureTarget, maxImage: PixelSize, maxFps: Double, heartbeatMs: UInt32, jpegQuality: Double,
        excludedApps: [String] = []
    ) {
        self.target = target
        self.maxImage = maxImage
        self.maxFps = maxFps
        self.heartbeatMs = heartbeatMs
        self.jpegQuality = jpegQuality
        self.excludedApps = excludedApps
    }

    init(_ fields: inout Fields) throws {
        target = try fields.get("target")
        maxImage = try fields.get("max_image")
        maxFps = try fields.get("max_fps")
        heartbeatMs = try fields.get("heartbeat_ms")
        jpegQuality = try fields.get("jpeg_quality")
        excludedApps = try fields.maybe("excluded_apps") ?? []
    }

    func write(_ object: inout Object) throws {
        try object.encode(target, forKey: "target")
        try object.encode(maxImage, forKey: "max_image")
        try object.encode(maxFps, forKey: "max_fps")
        try object.encode(heartbeatMs, forKey: "heartbeat_ms")
        try object.encode(jpegQuality, forKey: "jpeg_quality")
        if !excludedApps.isEmpty { try object.encode(excludedApps, forKey: "excluded_apps") }
    }

    public init(from decoder: Decoder) throws { try self.init(object: decoder) }
    public func encode(to encoder: Encoder) throws { try write(object: encoder) }
}

public enum CaptureTarget: Codable, ByField, Equatable, Sendable {
    case display(id: UInt32)
    case window(id: UInt32)
    case app(bundleId: String)

    init(_ fields: inout Fields) throws {
        let tag: String = try fields.get("kind")
        switch tag {
        case "display":
            self = .display(id: try fields.get("id"))
        case "window":
            self = .window(id: try fields.get("id"))
        case "app":
            self = .app(bundleId: try fields.get("bundle_id"))
        default: throw fields.unknown("kind", tag)
        }
    }

    func write(_ object: inout Object) throws {
        switch self {
        case .display(let id):
            try object.encode("display", forKey: "kind")
            try object.encode(id, forKey: "id")
        case .window(let id):
            try object.encode("window", forKey: "kind")
            try object.encode(id, forKey: "id")
        case .app(let bundleId):
            try object.encode("app", forKey: "kind")
            try object.encode(bundleId, forKey: "bundle_id")
        }
    }

    public init(from decoder: Decoder) throws { try self.init(object: decoder) }
    public func encode(to encoder: Encoder) throws { try write(object: encoder) }
}

public enum Changed: Codable, ByField, Equatable, Sendable {
    /// The first frame, or one whose changes are not known as rectangles.
    case everything
    /// Rectangles in image pixels.
    case rects(rects: [Rect])
    /// A heartbeat: nothing changed.
    case nothing

    init(_ fields: inout Fields) throws {
        let tag: String = try fields.get("kind")
        switch tag {
        case "everything":
            self = .everything
        case "rects":
            self = .rects(rects: try fields.get("rects"))
        case "nothing":
            self = .nothing
        default: throw fields.unknown("kind", tag)
        }
    }

    func write(_ object: inout Object) throws {
        switch self {
        case .everything:
            try object.encode("everything", forKey: "kind")
        case .rects(let rects):
            try object.encode("rects", forKey: "kind")
            try object.encode(rects, forKey: "rects")
        case .nothing:
            try object.encode("nothing", forKey: "kind")
        }
    }

    public init(from decoder: Decoder) throws { try self.init(object: decoder) }
    public func encode(to encoder: Encoder) throws { try write(object: encoder) }
}

public struct Confirm: Codable, ByField, Equatable, Sendable {
    public var text: Wording
    /// No answer for this long is a no.
    public var timeoutMs: UInt32
    /// Of the shell's own question: the same as facts, for whoever shows it in words and in a
    /// language of its own. Left out of a model's question and of one about an app that the user
    /// keeps out of the picture.
    public var about: About?
    /// Of a `Question` about work that has not begun: the folder it would be done in, which the user
    /// may change first (`QuestionFolder`).
    public var folder: String?

    public init(text: Wording, timeoutMs: UInt32, about: About? = nil, folder: String? = nil) {
        self.text = text
        self.timeoutMs = timeoutMs
        self.about = about
        self.folder = folder
    }

    init(_ fields: inout Fields) throws {
        text = try fields.get("text")
        timeoutMs = try fields.get("timeout_ms")
        about = try fields.maybe("about")
        folder = try fields.maybe("folder")
    }

    func write(_ object: inout Object) throws {
        try object.encode(text, forKey: "text")
        try object.encode(timeoutMs, forKey: "timeout_ms")
        try object.encodeIfPresent(about, forKey: "about")
        try object.encodeIfPresent(folder, forKey: "folder")
    }

    public init(from decoder: Decoder) throws { try self.init(object: decoder) }
    public func encode(to encoder: Encoder) throws { try write(object: encoder) }
}

public struct Display: Codable, ByField, Equatable, Sendable {
    public var id: UInt32
    /// The top-left corner in global points.
    public var origin: Point
    /// Width and height in points.
    public var size: Size
    /// Width and height in pixels.
    public var pixels: PixelSize
    public var main: Bool
    /// What the system calls it, no two alike: by this a configuration names one, as its `id` may
    /// be another once it is plugged in again.
    public var name: String?

    public init(id: UInt32, origin: Point, size: Size, pixels: PixelSize, main: Bool, name: String? = nil) {
        self.id = id
        self.origin = origin
        self.size = size
        self.pixels = pixels
        self.main = main
        self.name = name
    }

    init(_ fields: inout Fields) throws {
        id = try fields.get("id")
        origin = try fields.get("origin")
        size = try fields.get("size")
        pixels = try fields.get("pixels")
        main = try fields.get("main")
        name = try fields.maybe("name")
    }

    func write(_ object: inout Object) throws {
        try object.encode(id, forKey: "id")
        try object.encode(origin, forKey: "origin")
        try object.encode(size, forKey: "size")
        try object.encode(pixels, forKey: "pixels")
        try object.encode(main, forKey: "main")
        try object.encodeIfPresent(name, forKey: "name")
    }

    public init(from decoder: Decoder) throws { try self.init(object: decoder) }
    public func encode(to encoder: Encoder) throws { try write(object: encoder) }
}

/// What an action would do, by the name of what it presses, or by the key and what has the keyboard.
public enum Does: String, CaseIterable, Codable, Sendable {
    case send
    case publish
    case submit
    case share
    case pay
    case buy
    case delete
    case quit
    case move
    case rename
    /// What is selected goes to the Trash, from which it can be taken back.
    case trash
    /// The Trash is emptied.
    case empty
    /// Changes are thrown away.
    case discard
    /// Something is allowed to an app, a person or a site.
    case grant
    /// A window goes that has changes which are not saved.
    case closeUnsaved = "close_unsaved"
    /// A window goes with all its tabs.
    case closeTabs = "close_tabs"
    /// A command that is typed in a terminal runs.
    case run
    /// What is pasted into a terminal runs, if it has a line end.
    case paste
    /// Something kept is changed or removed.
    case change
    /// Text goes into a password field, or may go into one.
    case password
    /// One of the words the user is asked about, and nothing more is known of it.
    case press
}

public struct ScreenElement: Codable, ByField, Equatable, Sendable {
    public var role: ElementRole
    /// What it is called: its title, else its description, else its placeholder text.
    public var name: String?
    /// The text around it that tells it from others of its kind and name in the same reading, or
    /// of its kind and without a name: "April" for the button "Report" in April's row. It is what
    /// the smallest thing that holds it and none of them (a row, an item, a card, a group, a
    /// dialog) is called or first says, else the heading it stands under; at most `maxWithin`
    /// characters. Left out for a control whose name is its own, and where the shell found no
    /// such text in its time.
    public var within: String?
    /// Its value when short: a text field's text, `on` or `off` for a checkbox. Never a
    /// password field's. A stepper has one only when text can be typed into it.
    public var value: String?
    public var enabled: Bool
    /// Where it is, in image pixels.
    public var rect: Rect
    /// It is scrolled out of view, `rect` where it would be: only a `LocateQuery.name` that
    /// asks for such controls finds one, and an `Action.reveal` brings it into view.
    public var outOfSight: Bool

    public init(
        role: ElementRole, name: String? = nil, within: String? = nil, value: String? = nil, enabled: Bool, rect: Rect,
        outOfSight: Bool = false
    ) {
        self.role = role
        self.name = name
        self.within = within
        self.value = value
        self.enabled = enabled
        self.rect = rect
        self.outOfSight = outOfSight
    }

    init(_ fields: inout Fields) throws {
        role = try fields.get("role")
        name = try fields.maybe("name")
        within = try fields.maybe("within")
        value = try fields.maybe("value")
        enabled = try fields.get("enabled")
        rect = try fields.get("rect")
        outOfSight = try fields.maybe("out_of_sight") ?? false
    }

    func write(_ object: inout Object) throws {
        try object.encode(role, forKey: "role")
        try object.encodeIfPresent(name, forKey: "name")
        try object.encodeIfPresent(within, forKey: "within")
        try object.encodeIfPresent(value, forKey: "value")
        try object.encode(enabled, forKey: "enabled")
        try object.encode(rect, forKey: "rect")
        if outOfSight { try object.encode(outOfSight, forKey: "out_of_sight") }
    }

    public init(from decoder: Decoder) throws { try self.init(object: decoder) }
    public func encode(to encoder: Encoder) throws { try write(object: encoder) }
}

public enum ElementRole: String, CaseIterable, Codable, Sendable {
    case button
    case link
    case textField = "text_field"
    case searchField = "search_field"
    case passwordField = "password_field"
    case textArea = "text_area"
    case comboBox = "combo_box"
    case checkbox
    case `switch`
    case radioButton = "radio_button"
    case tab
    case popUpButton = "pop_up_button"
    case menuButton = "menu_button"
    case menuItem = "menu_item"
    case slider
    case disclosureTriangle = "disclosure_triangle"
    case stepper
    /// A row of a list or a table.
    case row
}

/// The controls a shell found in the front window: those whose centre is in the image.
public struct Elements: Codable, ByField, Equatable, Sendable {
    /// In the order the shell found them; at most `maxElements`.
    public var items: [ScreenElement]
    /// The window has more: the shell stopped at `maxElements` or at its time limit.
    public var truncated: Bool

    public init(items: [ScreenElement], truncated: Bool) {
        self.items = items
        self.truncated = truncated
    }

    init(_ fields: inout Fields) throws {
        items = try fields.get("items")
        truncated = try fields.get("truncated")
    }

    func write(_ object: inout Object) throws {
        try object.encode(items, forKey: "items")
        try object.encode(truncated, forKey: "truncated")
    }

    public init(from decoder: Decoder) throws { try self.init(object: decoder) }
    public func encode(to encoder: Encoder) throws { try write(object: encoder) }
}

public enum ElementsWhen: String, CaseIterable, Codable, Sendable {
    case everyFrame = "every_frame"
    /// After the picture changed, as in `normal`.
    case onChange = "on_change"
    /// Never: frames carry no controls.
    case off
}

/// The shell's steps for one frame, each by the time it ended on the shell's clock. The frame is
/// sent right after the last of them.
public struct FrameStages: Codable, ByField, Equatable, Sendable {
    /// The system handed the picture to the shell.
    public var arrivedUs: UInt64
    /// The shell took the frame up to send it; until then it waited behind the frame before.
    public var takenUs: UInt64
    /// The window in front was looked up.
    public var frontmostUs: UInt64
    /// The controls were read; absent when the frame kept the table read before.
    public var elementsUs: UInt64?
    /// The picture was encoded; absent for a frame sent without one.
    public var encodedUs: UInt64?
    /// The steps the frame went without although its picture changed, because of how the core
    /// asked the shell to perceive (`Perceive`); left out when there are none.
    public var skipped: [FrameStep]

    public init(
        arrivedUs: UInt64, takenUs: UInt64, frontmostUs: UInt64, elementsUs: UInt64? = nil, encodedUs: UInt64? = nil,
        skipped: [FrameStep] = []
    ) {
        self.arrivedUs = arrivedUs
        self.takenUs = takenUs
        self.frontmostUs = frontmostUs
        self.elementsUs = elementsUs
        self.encodedUs = encodedUs
        self.skipped = skipped
    }

    init(_ fields: inout Fields) throws {
        arrivedUs = try fields.get("arrived_us")
        takenUs = try fields.get("taken_us")
        frontmostUs = try fields.get("frontmost_us")
        elementsUs = try fields.maybe("elements_us")
        encodedUs = try fields.maybe("encoded_us")
        skipped = try fields.maybe("skipped") ?? []
    }

    func write(_ object: inout Object) throws {
        try object.encode(arrivedUs, forKey: "arrived_us")
        try object.encode(takenUs, forKey: "taken_us")
        try object.encode(frontmostUs, forKey: "frontmost_us")
        try object.encodeIfPresent(elementsUs, forKey: "elements_us")
        try object.encodeIfPresent(encodedUs, forKey: "encoded_us")
        if !skipped.isEmpty { try object.encode(skipped, forKey: "skipped") }
    }

    public init(from decoder: Decoder) throws { try self.init(object: decoder) }
    public func encode(to encoder: Encoder) throws { try write(object: encoder) }
}

/// A step of the shell's for a frame.
public enum FrameStep: String, CaseIterable, Codable, Sendable {
    /// Reading the controls: the frame's `elements`, if it has any, were read on an earlier
    /// picture.
    case elements
}

public struct Frontmost: Codable, ByField, Equatable, Sendable {
    public var app: String
    public var bundleId: String?
    public var pid: Int64
    /// The app's window with the keyboard; its topmost one when the app does not say.
    public var window: Window?

    public init(app: String, bundleId: String? = nil, pid: Int64, window: Window? = nil) {
        self.app = app
        self.bundleId = bundleId
        self.pid = pid
        self.window = window
    }

    init(_ fields: inout Fields) throws {
        app = try fields.get("app")
        bundleId = try fields.maybe("bundle_id")
        pid = try fields.get("pid")
        window = try fields.maybe("window")
    }

    func write(_ object: inout Object) throws {
        try object.encode(app, forKey: "app")
        try object.encodeIfPresent(bundleId, forKey: "bundle_id")
        try object.encode(pid, forKey: "pid")
        try object.encodeIfPresent(window, forKey: "window")
    }

    public init(from decoder: Decoder) throws { try self.init(object: decoder) }
    public func encode(to encoder: Encoder) throws { try write(object: encoder) }
}

public struct Geometry: Codable, ByField, Equatable, Sendable {
    /// The image's width and height in pixels.
    public var image: PixelSize
    /// The part of the desktop the image shows, in global points.
    public var source: Rect
    public var display: UInt32
    /// The layout the frame was captured under (`Displays.layout`).
    public var layout: UInt64

    public init(image: PixelSize, source: Rect, display: UInt32, layout: UInt64) {
        self.image = image
        self.source = source
        self.display = display
        self.layout = layout
    }

    init(_ fields: inout Fields) throws {
        image = try fields.get("image")
        source = try fields.get("source")
        display = try fields.get("display")
        layout = try fields.get("layout")
    }

    func write(_ object: inout Object) throws {
        try object.encode(image, forKey: "image")
        try object.encode(source, forKey: "source")
        try object.encode(display, forKey: "display")
        try object.encode(layout, forKey: "layout")
    }

    public init(from decoder: Decoder) throws { try self.init(object: decoder) }
    public func encode(to encoder: Encoder) throws { try write(object: encoder) }
}

public enum Grant: String, CaseIterable, Codable, Sendable {
    case granted
    case denied
    /// The user has not been asked yet.
    case undetermined
}

/// The control that has the keyboard, as the app tells it: it need not be in `Elements`.
public struct HasKeyboard: Codable, ByField, Equatable, Sendable {
    /// Absent for one of a kind that `Elements` does not name.
    public var role: ElementRole?
    public var name: String

    public init(role: ElementRole? = nil, name: String) {
        self.role = role
        self.name = name
    }

    init(_ fields: inout Fields) throws {
        role = try fields.maybe("role")
        name = try fields.get("name")
    }

    func write(_ object: inout Object) throws {
        try object.encodeIfPresent(role, forKey: "role")
        try object.encode(name, forKey: "name")
    }

    public init(from decoder: Decoder) throws { try self.init(object: decoder) }
    public func encode(to encoder: Encoder) throws { try write(object: encoder) }
}

public enum HotkeyName: String, CaseIterable, Codable, Sendable {
    case talk
    case stop
    /// Opens the input box, or starts again after a stop.
    case start
    /// Switches the progress card between its two views. The core does nothing with it.
    case card
}

public enum InputKind: String, CaseIterable, Codable, Sendable {
    /// The pointer moved with no button down.
    case pointerMove = "pointer_move"
    /// A key.
    case key
    /// A key while the app's own box is open, which has the keyboard then.
    case ownBox = "own_box"
    /// A button, a scroll or a drag.
    case other
}

public enum KeyPhase: String, CaseIterable, Codable, Sendable {
    case down
    case up
}

public enum LivePhase: String, CaseIterable, Codable, Sendable {
    /// Live is off: the microphone need not be sent.
    case off
    /// The session with the model is being opened, or opened again.
    case connecting
    /// Open, and the model is quiet.
    case listening
    /// The model's voice is coming.
    case speaking
    /// An action of the model is on its way through the gate; it wins over `speaking`.
    case acting
    /// Live ended without being asked to, and is off.
    case error
}

/// Look a control up in the system's accessibility data now, beyond the frame's table: a shell
/// says it can with `Capability.locate`. Answered with one `located` or one `locate.failed`.
/// The controls of an app left out of the picture are never read.
public struct Locate: Codable, ByField, Equatable, Sendable {
    public var requestId: UInt64
    /// A frame the shell sent lately: its geometry says where on the desktop the query's points
    /// are, and the answer's rectangles are in its image pixels.
    public var frameId: UInt64
    public var query: LocateQuery

    public init(requestId: UInt64, frameId: UInt64, query: LocateQuery) {
        self.requestId = requestId
        self.frameId = frameId
        self.query = query
    }

    init(_ fields: inout Fields) throws {
        requestId = try fields.get("request_id")
        frameId = try fields.get("frame_id")
        query = try fields.get("query")
    }

    func write(_ object: inout Object) throws {
        try object.encode(requestId, forKey: "request_id")
        try object.encode(frameId, forKey: "frame_id")
        try object.encode(query, forKey: "query")
    }

    public init(from decoder: Decoder) throws { try self.init(object: decoder) }
    public func encode(to encoder: Encoder) throws { try write(object: encoder) }
}

/// A `Locate` was not answered, and why in plain words: the frame is no longer known, the app
/// is left out of the picture, the app did not answer.
public struct LocateFailed: Codable, ByField, Equatable, Sendable {
    public var requestId: UInt64
    public var reason: String

    public init(requestId: UInt64, reason: String) {
        self.requestId = requestId
        self.reason = reason
    }

    init(_ fields: inout Fields) throws {
        requestId = try fields.get("request_id")
        reason = try fields.get("reason")
    }

    func write(_ object: inout Object) throws {
        try object.encode(requestId, forKey: "request_id")
        try object.encode(reason, forKey: "reason")
    }

    public init(from decoder: Decoder) throws { try self.init(object: decoder) }
    public func encode(to encoder: Encoder) throws { try write(object: encoder) }
}

public enum LocateQuery: Codable, ByField, Equatable, Sendable {
    /// The control a click at this point lands on: what the system finds at the point, or the
    /// nearest of its parents that is a control. Whatever window is there.
    case point(at: Point)
    /// The controls of this window, in sight, that have every word of `name` in their name or in
    /// the text around them (`ScreenElement.within`), one at least in their name: words are
    /// runs of letters and digits, compared without case; one written without spaces (Chinese) is
    /// looked for inside the name. At most `maxLocated`, read for at most 150 ms, or 800 ms
    /// with `out_of_sight`: a long page has many more out of view than in it.
    /// - pid: The window's app and the window server's number for it, as the frame's
    ///   `Frontmost` gives them.
    /// - outOfSight: Those scrolled out of view too, after the ones in sight and each marked so
    ///   (`ScreenElement.outOfSight`).
    case name(name: String, pid: Int64, window: UInt32, outOfSight: Bool = false)

    init(_ fields: inout Fields) throws {
        let tag: String = try fields.get("kind")
        switch tag {
        case "point":
            self = .point(at: try fields.get("at"))
        case "name":
            self = .name(
                name: try fields.get("name"), pid: try fields.get("pid"), window: try fields.get("window"),
                outOfSight: try fields.maybe("out_of_sight") ?? false)
        default: throw fields.unknown("kind", tag)
        }
    }

    func write(_ object: inout Object) throws {
        switch self {
        case .point(let at):
            try object.encode("point", forKey: "kind")
            try object.encode(at, forKey: "at")
        case .name(let name, let pid, let window, let outOfSight):
            try object.encode("name", forKey: "kind")
            try object.encode(name, forKey: "name")
            try object.encode(pid, forKey: "pid")
            try object.encode(window, forKey: "window")
            if outOfSight { try object.encode(outOfSight, forKey: "out_of_sight") }
        }
    }

    public init(from decoder: Decoder) throws { try self.init(object: decoder) }
    public func encode(to encoder: Encoder) throws { try write(object: encoder) }
}

/// What a `Locate` found: for a point, the control there, if any; for a name, the controls of
/// the window that bear it.
public struct Located: Codable, ByField, Equatable, Sendable {
    public var requestId: UInt64
    /// In the image pixels of the request's frame: one at most for a point, `maxLocated` at
    /// most for a name.
    public var elements: [ScreenElement]
    /// For a point with no control: what is there. Absent for a name, for a point on a control,
    /// and when the shell cannot tell.
    public var surface: Surface?
    /// For a point: the app and the window there, when that is an app's ordinary window beside the
    /// one in front. Absent for a name, and on a menu, a panel or what the system shows.
    public var beside: Frontmost?
    /// How many controls the shell looked at: for a name, 0 says the window has none.
    public var controls: UInt32
    /// The search stopped at its time limit before it had looked at the whole window.
    public var truncated: Bool
    /// How long it took, from the request's arrival to the answer.
    public var elapsedUs: UInt64

    public init(
        requestId: UInt64, elements: [ScreenElement], surface: Surface? = nil, beside: Frontmost? = nil,
        controls: UInt32, truncated: Bool, elapsedUs: UInt64
    ) {
        self.requestId = requestId
        self.elements = elements
        self.surface = surface
        self.beside = beside
        self.controls = controls
        self.truncated = truncated
        self.elapsedUs = elapsedUs
    }

    init(_ fields: inout Fields) throws {
        requestId = try fields.get("request_id")
        elements = try fields.get("elements")
        surface = try fields.maybe("surface")
        beside = try fields.maybe("beside")
        controls = try fields.get("controls")
        truncated = try fields.get("truncated")
        elapsedUs = try fields.get("elapsed_us")
    }

    func write(_ object: inout Object) throws {
        try object.encode(requestId, forKey: "request_id")
        try object.encode(elements, forKey: "elements")
        try object.encodeIfPresent(surface, forKey: "surface")
        try object.encodeIfPresent(beside, forKey: "beside")
        try object.encode(controls, forKey: "controls")
        try object.encode(truncated, forKey: "truncated")
        try object.encode(elapsedUs, forKey: "elapsed_us")
    }

    public init(from decoder: Decoder) throws { try self.init(object: decoder) }
    public func encode(to encoder: Encoder) throws { try write(object: encoder) }
}

public enum Means: String, CaseIterable, Codable, Sendable {
    /// Mouse events: the real pointer moved, or a button went down or up where it is.
    case pointer
    /// Key events only; the pointer stayed where it was.
    case keyboard
    /// Through the system's accessibility interface, on the control itself: no input events,
    /// and the pointer stayed where it was.
    case accessibility
    /// By the system, as an `open` is: no input events.
    case system
}

/// A control that the user was asked about and has not said yes to: Space does not press it.
public struct NotOn: Codable, ByField, Equatable, Sendable {
    public var role: ElementRole
    public var name: String
    /// Why, for whoever sent the action.
    public var why: String

    public init(role: ElementRole, name: String, why: String) {
        self.role = role
        self.name = name
        self.why = why
    }

    init(_ fields: inout Fields) throws {
        role = try fields.get("role")
        name = try fields.get("name")
        why = try fields.get("why")
    }

    func write(_ object: inout Object) throws {
        try object.encode(role, forKey: "role")
        try object.encode(name, forKey: "name")
        try object.encode(why, forKey: "why")
    }

    public init(from decoder: Decoder) throws { try self.init(object: decoder) }
    public func encode(to encoder: Encoder) throws { try write(object: encoder) }
}

/// Read the text in these rectangles of a frame the shell still holds. Answered with one
/// `ocr.result` or one `ocr.failed`.
public struct Ocr: Codable, ByField, Equatable, Sendable {
    public var requestId: UInt64
    public var frameId: UInt64
    /// In the frame's image pixels; at least one. One that reaches beyond the image is only for a
    /// shell with `Capability.pageText`.
    public var rects: [Rect]

    public init(requestId: UInt64, frameId: UInt64, rects: [Rect]) {
        self.requestId = requestId
        self.frameId = frameId
        self.rects = rects
    }

    init(_ fields: inout Fields) throws {
        requestId = try fields.get("request_id")
        frameId = try fields.get("frame_id")
        rects = try fields.get("rects")
    }

    func write(_ object: inout Object) throws {
        try object.encode(requestId, forKey: "request_id")
        try object.encode(frameId, forKey: "frame_id")
        try object.encode(rects, forKey: "rects")
    }

    public init(from decoder: Decoder) throws { try self.init(object: decoder) }
    public func encode(to encoder: Encoder) throws { try write(object: encoder) }
}

/// An `Ocr` request was not read: the shell no longer holds the frame, or the system failed.
public struct OcrFailed: Codable, ByField, Equatable, Sendable {
    public var requestId: UInt64
    /// In plain words.
    public var reason: String

    public init(requestId: UInt64, reason: String) {
        self.requestId = requestId
        self.reason = reason
    }

    init(_ fields: inout Fields) throws {
        requestId = try fields.get("request_id")
        reason = try fields.get("reason")
    }

    func write(_ object: inout Object) throws {
        try object.encode(requestId, forKey: "request_id")
        try object.encode(reason, forKey: "reason")
    }

    public init(from decoder: Decoder) throws { try self.init(object: decoder) }
    public func encode(to encoder: Encoder) throws { try write(object: encoder) }
}

public struct OcrLine: Codable, ByField, Equatable, Sendable {
    public var text: String
    /// Where the line is, in the frame's image pixels.
    public var rect: Rect
    /// 0 to 1.
    public var confidence: Double

    public init(text: String, rect: Rect, confidence: Double) {
        self.text = text
        self.rect = rect
        self.confidence = confidence
    }

    init(_ fields: inout Fields) throws {
        text = try fields.get("text")
        rect = try fields.get("rect")
        confidence = try fields.get("confidence")
    }

    func write(_ object: inout Object) throws {
        try object.encode(text, forKey: "text")
        try object.encode(rect, forKey: "rect")
        try object.encode(confidence, forKey: "confidence")
    }

    public init(from decoder: Decoder) throws { try self.init(object: decoder) }
    public func encode(to encoder: Encoder) throws { try write(object: encoder) }
}

public struct OcrRegion: Codable, ByField, Equatable, Sendable {
    /// The rectangle asked about, in the frame's image pixels.
    public var rect: Rect
    /// The lines read in it, top to bottom; none when it holds no text.
    public var lines: [OcrLine]

    public init(rect: Rect, lines: [OcrLine]) {
        self.rect = rect
        self.lines = lines
    }

    init(_ fields: inout Fields) throws {
        rect = try fields.get("rect")
        lines = try fields.get("lines")
    }

    func write(_ object: inout Object) throws {
        try object.encode(rect, forKey: "rect")
        try object.encode(lines, forKey: "lines")
    }

    public init(from decoder: Decoder) throws { try self.init(object: decoder) }
    public func encode(to encoder: Encoder) throws { try write(object: encoder) }
}

/// The text the shell read in the rectangles of an `Ocr` request, on the frame it names.
public struct OcrResult: Codable, ByField, Equatable, Sendable {
    public var requestId: UInt64
    public var frameId: UInt64
    /// One for each of the request's rectangles, in its order.
    public var regions: [OcrRegion]
    /// How long the reading took, from the request's arrival to the result.
    public var elapsedUs: UInt64

    public init(requestId: UInt64, frameId: UInt64, regions: [OcrRegion], elapsedUs: UInt64) {
        self.requestId = requestId
        self.frameId = frameId
        self.regions = regions
        self.elapsedUs = elapsedUs
    }

    init(_ fields: inout Fields) throws {
        requestId = try fields.get("request_id")
        frameId = try fields.get("frame_id")
        regions = try fields.get("regions")
        elapsedUs = try fields.get("elapsed_us")
    }

    func write(_ object: inout Object) throws {
        try object.encode(requestId, forKey: "request_id")
        try object.encode(frameId, forKey: "frame_id")
        try object.encode(regions, forKey: "regions")
        try object.encode(elapsedUs, forKey: "elapsed_us")
    }

    public init(from decoder: Decoder) throws { try self.init(object: decoder) }
    public func encode(to encoder: Encoder) throws { try write(object: encoder) }
}

public enum OutcomeName: String, CaseIterable, Codable, Sendable {
    case done
    case failed
    case interrupted
    /// The shell would not carry it out (`Outcome.refused`).
    case refused
    /// It would have landed in an app the user keeps out of the picture or does not allow acting
    /// in: nothing was done.
    case notAllowed = "not_allowed"
    /// The key would have pressed a control of the post's `not_on`; `detail` is its `why`.
    case notAgreed = "not_agreed"
    /// Another app's window is over its target now, or another window has the keyboard than the
    /// one it is meant for (`ShellCommand.post`): nothing was done.
    case stale
    /// Done on the control itself, and what the shell read back says nothing happened
    /// (`Outcome.noEffect`).
    case noEffect = "no_effect"
}

public enum PauseAnswer: String, CaseIterable, Codable, Sendable {
    /// The task goes on.
    case goOn = "continue"
    /// It ends with what is done.
    case end
}

/// How the shell captures and reads the screen from now on, until the next `perceive`. Password
/// fields stay masked and left-out apps stay out of the picture in every mode.
public struct Perceive: Codable, ByField, Equatable, Sendable {
    public var mode: PerceiveMode
    /// The most frames a second the shell sends, in place of `CaptureConfig.maxFps`.
    public var maxFps: Double
    /// When the shell reads the front window's controls.
    public var elements: ElementsWhen

    public init(mode: PerceiveMode, maxFps: Double, elements: ElementsWhen) {
        self.mode = mode
        self.maxFps = maxFps
        self.elements = elements
    }

    init(_ fields: inout Fields) throws {
        mode = try fields.get("mode")
        maxFps = try fields.get("max_fps")
        elements = try fields.get("elements")
    }

    func write(_ object: inout Object) throws {
        try object.encode(mode, forKey: "mode")
        try object.encode(maxFps, forKey: "max_fps")
        try object.encode(elements, forKey: "elements")
    }

    public init(from decoder: Decoder) throws { try self.init(object: decoder) }
    public func encode(to encoder: Encoder) throws { try write(object: encoder) }
}

public enum PerceiveMode: String, CaseIterable, Codable, Sendable {
    /// As configured: what the shell does when no `perceive` came.
    case normal
    /// For a policy that acts on every frame: no frame waits for the controls, and the
    /// frame's `stages` say what was skipped.
    case motion
}

public struct Permissions: Codable, ByField, Equatable, Sendable {
    public var screenRecording: Grant
    public var accessibility: Grant
    public var microphone: Grant

    public init(screenRecording: Grant, accessibility: Grant, microphone: Grant) {
        self.screenRecording = screenRecording
        self.accessibility = accessibility
        self.microphone = microphone
    }

    init(_ fields: inout Fields) throws {
        screenRecording = try fields.get("screen_recording")
        accessibility = try fields.get("accessibility")
        microphone = try fields.get("microphone")
    }

    func write(_ object: inout Object) throws {
        try object.encode(screenRecording, forKey: "screen_recording")
        try object.encode(accessibility, forKey: "accessibility")
        try object.encode(microphone, forKey: "microphone")
    }

    public init(from decoder: Decoder) throws { try self.init(object: decoder) }
    public func encode(to encoder: Encoder) throws { try write(object: encoder) }
}

public enum Platform: String, CaseIterable, Codable, Sendable {
    case macos
    case windows
    case linux
    /// One web page in a browser of its own, with no desktop around it.
    case page
    /// A scripted shell with no machine behind it, for tests and replays.
    case fake
}

public enum PolicyAnswer: String, CaseIterable, Codable, Sendable {
    /// One is to be written.
    case write
    /// The kept one that was offered is to be used, and gone on from.
    case useKept = "use_kept"
    /// None is to be written in this task.
    case notNow = "not_now"
    /// The policy that is over is kept, in the place of the one it began from; what was proposed for
    /// the user's memory is kept.
    case keep
    /// It is not. What a model kept in the user's memory or let go of, and said so, is taken back.
    case drop
    /// It is not, and no model may propose anything for the user's memory again.
    case never
}

public struct Progress: Codable, ByField, Equatable, Sendable {
    /// Steps done; of a `type`, how many characters (Unicode scalar values) of its text were
    /// typed, so that the core can say which part of it stands there.
    public var done: UInt32
    public var of: UInt32

    public init(done: UInt32, of: UInt32) {
        self.done = done
        self.of = of
    }

    init(_ fields: inout Fields) throws {
        done = try fields.get("done")
        of = try fields.get("of")
    }

    func write(_ object: inout Object) throws {
        try object.encode(done, forKey: "done")
        try object.encode(of, forKey: "of")
    }

    public init(from decoder: Decoder) throws { try self.init(object: decoder) }
    public func encode(to encoder: Encoder) throws { try write(object: encoder) }
}

public enum Reason: String, CaseIterable, Codable, Sendable {
    case notHolder = "not_holder"
    case layoutChanged = "layout_changed"
    case confirmDenied = "confirm_denied"
    case confirmTimeout = "confirm_timeout"
    case priorRejected = "prior_rejected"
    case userTakeover = "user_takeover"
    case stopped
    case invalid
    case injectionFailed = "injection_failed"
    case cancelledByCore = "cancelled_by_core"
    /// The basis frame is no longer in the shell's history.
    case frameUnknown = "frame_unknown"
    /// The target region changed after the basis frame, another app's window is over it, or the
    /// keyboard is no longer in the window it was in.
    case staleTarget = "stale_target"
    /// The shell has no recent frame to check against.
    case captureStalled = "capture_stalled"
    /// It would land in an app the user does not allow acting in, or keeps out of the picture.
    case appNotAllowed = "app_not_allowed"
    /// The user was asked about it before, whoever sent it then, and has not said yes: it is
    /// refused without a question until they say or do something.
    case notAgreed = "not_agreed"
    /// The action id was used before with other content.
    case idReused = "id_reused"
    /// The user pressed the talk key: the action was stopped part of the way, or, with the rest
    /// of its reply, not started.
    case userTalking = "user_talking"
    /// The user said something new, typed or spoken, before it ran.
    case userSaid = "user_said"
    /// The agent's last tries at this target, two unless the user set another number, showed no
    /// effect: another is not made.
    case repeated
    /// Done through the accessibility interface, and what the shell read back shows that nothing
    /// happened: the box is not ticked, the field does not hold the text.
    case noEffect = "no_effect"
    /// It needs the real pointer and the user kept moving it: it was not posted.
    case userUsingMouse = "user_using_mouse"
    /// What the policy's decision rested on (`Guard.evidence`) no longer holds.
    case evidenceChanged = "evidence_changed"
    /// The policy's decision ran out of time (`Guard.expiresUs`) before it was posted.
    case expired
    /// Text or a key after an `open` of its reply, and the window in front once the screen was at
    /// rest was not one of what that opened; or a policy's action, and another app than the one it
    /// works in (`Guard.process`) is in front. The detail says what is in front.
    case notInFront = "not_in_front"
}

public enum ReceiptStatus: String, CaseIterable, Codable, Sendable {
    case queued
    /// Its events were posted to the system. Whether they took effect shows in `Settled` and in
    /// the next frame.
    case applied
    /// A check failed; nothing was posted.
    case rejected
    /// Stopped part of the way: the user took over, or the action was cancelled while it ran.
    case interrupted
    /// Cancelled at the core's request before it started.
    case cancelled
    /// Never started: an earlier action of its reply was rejected, or the holder changed.
    case dropped
    /// The system refused the events.
    case failed
}

public struct Rect: Codable, ByField, Equatable, Sendable {
    public var x: Double
    public var y: Double
    public var w: Double
    public var h: Double

    public init(x: Double, y: Double, w: Double, h: Double) {
        self.x = x
        self.y = y
        self.w = w
        self.h = h
    }

    init(_ fields: inout Fields) throws {
        x = try fields.get("x")
        y = try fields.get("y")
        w = try fields.get("w")
        h = try fields.get("h")
    }

    func write(_ object: inout Object) throws {
        try object.encode(x, forKey: "x")
        try object.encode(y, forKey: "y")
        try object.encode(w, forKey: "w")
        try object.encode(h, forKey: "h")
    }

    public init(from decoder: Decoder) throws { try self.init(object: decoder) }
    public func encode(to encoder: Encoder) throws { try write(object: encoder) }
}

/// What the shell shows the user. A field left out keeps what is shown.
public struct Show: Codable, ByField, Equatable, Sendable {
    public var state: ShowState?
    public var text: ShowText?
    /// What the session has spent so far.
    public var costUsd: Double?

    public init(state: ShowState? = nil, text: ShowText? = nil, costUsd: Double? = nil) {
        self.state = state
        self.text = text
        self.costUsd = costUsd
    }

    init(_ fields: inout Fields) throws {
        state = try fields.maybe("state")
        text = try fields.maybe("text")
        costUsd = try fields.maybe("cost_usd")
    }

    func write(_ object: inout Object) throws {
        try object.encodeIfPresent(state, forKey: "state")
        try object.encodeIfPresent(text, forKey: "text")
        try object.encodeIfPresent(costUsd, forKey: "cost_usd")
    }

    public init(from decoder: Decoder) throws { try self.init(object: decoder) }
    public func encode(to encoder: Encoder) throws { try write(object: encoder) }
}

public enum ShowState: String, CaseIterable, Codable, Sendable {
    case idle
    case listening
    case thinking
    case acting
    case waitingUser = "waiting_user"
    case stopped
}

public struct ShowText: Codable, ByField, Equatable, Sendable {
    /// One reply's pieces share an id.
    public var id: String
    public var text: String
    /// Add to the text shown under this id, in place of replacing it.
    public var append: Bool

    public init(id: String, text: String, append: Bool) {
        self.id = id
        self.text = text
        self.append = append
    }

    init(_ fields: inout Fields) throws {
        id = try fields.get("id")
        text = try fields.get("text")
        append = try fields.get("append")
    }

    func write(_ object: inout Object) throws {
        try object.encode(id, forKey: "id")
        try object.encode(text, forKey: "text")
        try object.encode(append, forKey: "append")
    }

    public init(from decoder: Decoder) throws { try self.init(object: decoder) }
    public func encode(to encoder: Encoder) throws { try write(object: encoder) }
}

public enum Speaker: String, CaseIterable, Codable, Sendable {
    case user
    case agent
}

public enum StatusCode: String, CaseIterable, Codable, Sendable {
    case permissionsChanged = "permissions_changed"
    case allowedAppsChanged = "allowed_apps_changed"
    case captureStopped = "capture_stopped"
    case captureResumed = "capture_resumed"
    /// The shell can no longer tell the user's input from its own; it lets nobody act.
    case inputMonitorFailed = "input_monitor_failed"
    /// It can again.
    case inputMonitorRecovered = "input_monitor_recovered"
    /// From the next frame on the screen is hidden from the models: the shell sends the frames'
    /// pictures all black, without the window's title or its controls, and answers no `zoom`
    /// and no `locate`. `detail` says why, in words for the user: the system's Secure Event
    /// Input is on (a password is being typed) or a password manager is in front. Sent before
    /// the first such frame.
    case screenHidden = "screen_hidden"
    /// From the next frame on the screen is shown again. Sent before the first frame captured
    /// after the shell found it safe, which carries its picture.
    case screenShown = "screen_shown"
    /// For the records only: when the end of one utterance of the talk key happened. `detail`
    /// holds the shell's times in microseconds and the length of the audio (`key_up_us`,
    /// `asked_us`, `answered_us`, `audio_ms`), and after `no_text=` why it gave no text (it was
    /// cancelled, nothing was heard, or the engine's reason); never the audio or its words.
    case utteranceTimes = "utterance_times"
    /// For the records only: Live did not start, or it stopped by itself, on the shell's side
    /// (its microphone or its speakers did not open, gave nothing, or changed and could not go
    /// on). `detail` is the reason, in the words the user was shown. What ends Live in the core
    /// is in the core's own records.
    case liveStopped = "live_stopped"
}

/// What a point lies on where there is no control.
public enum Surface: String, CaseIterable, Codable, Sendable {
    /// A picture whose parts the system does not know: a canvas, a game, a remote desktop, a
    /// window of an app that tells the system nothing of what it shows.
    case canvas
    /// A page's or a window's own content or background: text, an empty space between controls.
    case content
}

/// How the shell carried out an action, and why that way.
public struct Way: Codable, ByField, Equatable, Sendable {
    public var by: Means
    /// In plain words: what in the controls or the action decided it.
    public var why: String
    /// With an `open`: the app it opened its target in, by the id `Frontmost.bundleId` gives,
    /// when the shell can tell. What the open names and what the app calls itself differ (a path,
    /// a web address, a name in another language).
    public var opened: String?
    /// With a `type`: the pieces of its text that went into a password field, or may have, each
    /// from its first character to the one after its last, counted as in `Progress`. Empty when
    /// none did; absent when there is no password field about, or the shell cannot tell. The core
    /// keeps them out of every file it writes.
    public var passwords: [[UInt32]]?
    /// With a `type`: the control that had the keyboard as its text went out, when the app says.
    public var into: HasKeyboard?

    public init(by: Means, why: String, opened: String? = nil, passwords: [[UInt32]]? = nil, into: HasKeyboard? = nil) {
        self.by = by
        self.why = why
        self.opened = opened
        self.passwords = passwords
        self.into = into
    }

    init(_ fields: inout Fields) throws {
        by = try fields.get("by")
        why = try fields.get("why")
        opened = try fields.maybe("opened")
        passwords = try fields.maybe("passwords")
        into = try fields.maybe("into")
    }

    func write(_ object: inout Object) throws {
        try object.encode(by, forKey: "by")
        try object.encode(why, forKey: "why")
        try object.encodeIfPresent(opened, forKey: "opened")
        try object.encodeIfPresent(passwords, forKey: "passwords")
        try object.encodeIfPresent(into, forKey: "into")
    }

    public init(from decoder: Decoder) throws { try self.init(object: decoder) }
    public func encode(to encoder: Encoder) throws { try write(object: encoder) }
}

public struct Window: Codable, ByField, Equatable, Sendable {
    public var id: UInt32
    public var title: String?

    public init(id: UInt32, title: String? = nil) {
        self.id = id
        self.title = title
    }

    init(_ fields: inout Fields) throws {
        id = try fields.get("id")
        title = try fields.maybe("title")
    }

    func write(_ object: inout Object) throws {
        try object.encode(id, forKey: "id")
        try object.encodeIfPresent(title, forKey: "title")
    }

    public init(from decoder: Decoder) throws { try self.init(object: decoder) }
    public func encode(to encoder: Encoder) throws { try write(object: encoder) }
}

/// Capture a part of the screen anew at the display's own pixels, as it is now: a close-up a
/// model asked for, to read small text or to point at a small control. Password fields are
/// blacked out and left-out apps stay out of it, as in a frame. Answered with one `zoom.result`
/// or one `zoom.failed`.
public struct Zoom: Codable, ByField, Equatable, Sendable {
    public var requestId: UInt64
    /// A frame the shell sent lately: its geometry says where on the desktop `rect` is.
    public var frameId: UInt64
    /// In that frame's image pixels, inside its image.
    public var rect: Rect
    /// The close-up is scaled down to fit this width and height, keeping its shape; it is never
    /// larger than the display's own pixels under `rect`.
    public var maxImage: PixelSize

    public init(requestId: UInt64, frameId: UInt64, rect: Rect, maxImage: PixelSize) {
        self.requestId = requestId
        self.frameId = frameId
        self.rect = rect
        self.maxImage = maxImage
    }

    init(_ fields: inout Fields) throws {
        requestId = try fields.get("request_id")
        frameId = try fields.get("frame_id")
        rect = try fields.get("rect")
        maxImage = try fields.get("max_image")
    }

    func write(_ object: inout Object) throws {
        try object.encode(requestId, forKey: "request_id")
        try object.encode(frameId, forKey: "frame_id")
        try object.encode(rect, forKey: "rect")
        try object.encode(maxImage, forKey: "max_image")
    }

    public init(from decoder: Decoder) throws { try self.init(object: decoder) }
    public func encode(to encoder: Encoder) throws { try write(object: encoder) }
}

/// A `Zoom` came to nothing, and why in plain words: the frame it names is no longer known,
/// its rectangle is not on the display, the system refused the capture.
public struct ZoomFailed: Codable, ByField, Equatable, Sendable {
    public var requestId: UInt64
    public var reason: String

    public init(requestId: UInt64, reason: String) {
        self.requestId = requestId
        self.reason = reason
    }

    init(_ fields: inout Fields) throws {
        requestId = try fields.get("request_id")
        reason = try fields.get("reason")
    }

    func write(_ object: inout Object) throws {
        try object.encode(requestId, forKey: "request_id")
        try object.encode(reason, forKey: "reason")
    }

    public init(from decoder: Decoder) throws { try self.init(object: decoder) }
    public func encode(to encoder: Encoder) throws { try write(object: encoder) }
}
