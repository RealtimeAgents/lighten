import AgentLink
import SwiftUI

/// What the app says about things that come as names.
enum Words {
    /// Why pairing came to nothing.
    static func whyNotPaired(_ why: LinkFailure) -> String {
        switch why {
        case .notFound:
            String(localized: "Your Mac was not found. Are both on the same network, and is “Control it from an iPhone” turned on there?")
        case .refused, .code(.over): String(localized: "This code is over. Show a new one on your Mac.")
        case .code(.wrong): String(localized: "The Mac shows another code. Check the last eight characters.")
        case .wrongMac: String(localized: "Another computer answered at that address, not the Mac with this code.")
        case .notAllowed: notAllowed
        }
    }

    /// Why the Mac is not there yet, while it is looked for; nil for the first moment.
    static func whyNotConnected(_ why: LinkFailure?) -> String? {
        switch why {
        case nil: nil
        case .notAllowed: notAllowed
        case .wrongMac: String(localized: "Another computer answers at your Mac's address. Still looking.")
        default:
            String(localized: "Your Mac was not found. It may be asleep, on another network, or its “Control it from an iPhone” switch may be off. Still looking.")
        }
    }

    private static var notAllowed: String {
        String(localized: "This app may not use the local network. Allow it in the iPhone's Settings.")
    }

    /// Why the picture is black, or not there.
    static func hidden(_ why: Hidden) -> String {
        switch why {
        case .secret: String(localized: "Hidden while a password is typed")
        case .notAllowed: String(localized: "Lighten may not record the screen. Allow it on your Mac.")
        case .noPicture: String(localized: "No picture comes from the Mac's screen")
        case .locked: String(localized: "Your Mac is locked. Unlock it to see its screen.")
        case .otherCopy:
            String(localized: "Another copy of Lighten is open on your Mac, and only one gets the screen. Quit one of them.")
        }
    }

    static func state(_ state: TaskState) -> LocalizedStringKey {
        switch state {
        case .running: "Working"
        case .asking: "Waiting for your answer"
        case .paused: "Paused"
        case .done: "Task done"
        case .failed: "Could not finish"
        case .stopped: "Stopped"
        }
    }

    /// A row's own words; the end and a pause may have none.
    static func title(_ row: TaskRow) -> String {
        guard row.text.isEmpty else { return row.text }
        switch TaskRow.Kind(rawValue: row.kind) {
        case .paused: return String(localized: "Paused")
        case .resumed: return String(localized: "Going on")
        case .end: return row.result == .ok ? String(localized: "Task done") : String(localized: "Stopped")
        default: return row.act ?? row.kind
        }
    }

    /// Why an action was not done, or that it changed nothing, by its name in `TaskRow.reason`: in
    /// the words of the Mac's card (`short_reasons` of its pages).
    static func reason(_ name: String) -> String {
        switch name {
        case "no_effect": String(localized: "No visible change")
        case "withdrawn": String(localized: "The question was taken back")
        case "not_holder": String(localized: "It did not have control")
        case "frame_unknown": String(localized: "Its screenshot was too old")
        case "layout_changed": String(localized: "The displays changed")
        case "not_in_front": String(localized: "What it opened was not in front")
        case "capture_stalled": String(localized: "No recent screenshot")
        case "app_not_allowed": String(localized: "App not allowed")
        case "no", "confirm_denied": String(localized: "You said no")
        case "timed_out", "confirm_timeout": String(localized: "No answer in time")
        case "not_agreed": String(localized: "You have not said yes to it")
        case "prior_rejected": String(localized: "An earlier action was refused")
        case "user_takeover": String(localized: "You took over")
        case "stopped": String(localized: "You stopped it")
        case "invalid": String(localized: "Not a valid action")
        case "id_reused": String(localized: "Sent twice")
        case "injection_failed": String(localized: "The system refused the input")
        case "cancelled_by_core": String(localized: "Taken back")
        case "user_talking": String(localized: "You started talking")
        case "user_said": String(localized: "You said something new")
        case "repeated": String(localized: "Repeated with no change")
        case "user_using_mouse": String(localized: "You used the mouse")
        case "stale_target", "evidence_changed": String(localized: "The screen had changed")
        case "expired": String(localized: "Too late")
        default: String(localized: "Not done")
        }
    }

    /// What Continue adds to a limit that was reached.
    static func more(_ more: TaskPause.More) -> String {
        let much = more.much.formatted()
        return switch more.of {
        case "rounds": more.much == 1 ? String(localized: "1 more step") : String(localized: "\(much) more steps")
        case "minutes": more.much == 1 ? String(localized: "1 more minute") : String(localized: "\(much) more minutes")
        case "usd": String(localized: "\(more.much.formatted(.currency(code: "USD"))) more")
        default: ""
        }
    }

    /// The mark in front of a row.
    static func mark(_ row: TaskRow) -> String {
        switch TaskRow.Kind(rawValue: row.kind) {
        case .action: "cursorarrow.click"
        case .user: "person"
        case .say: "text.bubble"
        case .ask: "questionmark.bubble"
        case .note: "note.text"
        case .confirm: "hand.raised"
        case .job: "terminal"
        case .watch: "eye"
        case .paused: "pause"
        case .resumed: "play"
        case .end: "flag.checkered"
        case nil: "circle"
        }
    }

    /// "38s", "2m 5s".
    static func time(_ seconds: Double) -> String {
        Duration.seconds(Int(max(0, seconds)))
            .formatted(.units(allowed: [.hours, .minutes, .seconds], width: .narrow))
    }
}
