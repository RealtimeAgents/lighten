// The app the tests act on, by `AcceptMode` in its Info.plist: `notes`, a small native one with a
// text and a button; `drawn`, one whose controls are only painted, which the accessibility
// interface does not tell of; `steps`, a checklist as large as the screen that says which button
// to press next, so that a press that falls anywhere beside the buttons is counted too. What is
// done to it goes into a file (`AcceptFile`), which is what the tests read.

import AppKit

let info = Bundle.main.infoDictionary ?? [:]
let file = URL(fileURLWithPath: info["AcceptFile"] as? String ?? "/tmp/ra-accept/target.json")
let mode = info["AcceptMode"] as? String ?? "notes"
var state: [String: Any] = ["pid": ProcessInfo.processInfo.processIdentifier, "clicks": [String: Int](), "text": ""]

func keep() {
    state["at"] = Date().timeIntervalSince1970
    try? FileManager.default.createDirectory(at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
    try? JSONSerialization.data(withJSONObject: state, options: [.sortedKeys]).write(to: file, options: .atomic)
}

/// The presses and when each came, in seconds since 1970.
var presses: [[String: Any]] = []

func count(_ name: String) {
    var clicks = state["clicks"] as? [String: Int] ?? [:]
    clicks[name, default: 0] += 1
    state["clicks"] = clicks
    presses.append(["id": name, "at": Date().timeIntervalSince1970])
    state["presses"] = presses
    keep()
}

/// Two painted buttons, and nothing for the accessibility interface.
final class Painted: NSView {
    private let buttons: [(name: String, place: NSRect, colour: NSColor)] = [
        ("LEFT", NSRect(x: 40, y: 80, width: 160, height: 90), .systemGreen),
        ("RIGHT", NSRect(x: 280, y: 80, width: 160, height: 90), .systemBlue),
    ]
    private var last: String?

    override func isAccessibilityElement() -> Bool { false }
    override func accessibilityChildren() -> [Any]? { [] }
    override func accessibilityRole() -> NSAccessibility.Role? { .unknown }

    override func draw(_ dirtyRect: NSRect) {
        for button in buttons {
            button.colour.setFill()
            button.place.fill()
            if button.name == last {
                NSColor.labelColor.setStroke()
                let line = NSBezierPath(rect: button.place)
                line.lineWidth = 6
                line.stroke()
            }
            let style: [NSAttributedString.Key: Any] = [
                .font: NSFont.boldSystemFont(ofSize: 30), .foregroundColor: NSColor.white,
            ]
            let size = (button.name as NSString).size(withAttributes: style)
            (button.name as NSString).draw(
                at: NSPoint(x: button.place.midX - size.width / 2, y: button.place.midY - size.height / 2),
                withAttributes: style)
        }
    }

    override func mouseDown(with event: NSEvent) {
        let point = convert(event.locationInWindow, from: nil)
        last = buttons.first { $0.place.contains(point) }?.name
        count(last?.lowercased() ?? "miss")
        needsDisplay = true
    }
}

/// Six buttons, of which the text over them asks for one after the other: the next name shows
/// only once the one before it was pressed.
final class Checklist: NSView {
    static let names = ["Amber", "Birch", "Cedar", "Dune", "Ember", "Fern"]
    static let steps = 6
    private let line = NSTextField(labelWithString: "")

    private var step: Int { state["step"] as? Int ?? 0 }
    /// The same rule as the page's (pages/page.html, `follow`).
    private func name(at step: Int) -> String { Checklist.names[(step * 4 + 2 + step / 3) % Checklist.names.count] }

    override init(frame: NSRect) {
        super.init(frame: frame)
        state["step"] = 0
        state["steps"] = Checklist.steps
        state["wrong"] = 0
        state["stray"] = 0
        state["finished"] = false
        line.font = .systemFont(ofSize: 24)
        line.frame = NSRect(x: 60, y: frame.height - 90, width: 700, height: 36)
        line.autoresizingMask = [.minYMargin]
        addSubview(line)
        for (i, name) in Checklist.names.enumerated() {
            let button = NSButton(title: name, target: self, action: #selector(press))
            button.frame = NSRect(x: 60 + CGFloat(i % 3) * 170, y: frame.height - 150 - CGFloat(i / 3) * 50, width: 150, height: 36)
            button.autoresizingMask = [.minYMargin]
            addSubview(button)
        }
        show()
    }

    required init?(coder: NSCoder) { nil }

    private func show() {
        let finished = state["finished"] as? Bool == true
        line.stringValue = finished ? "FINISHED" : "Step \(step + 1) of \(Checklist.steps): press \(name(at: step))"
    }

    @objc private func press(_ button: NSButton) {
        if state["finished"] as? Bool != true, button.title == name(at: step) {
            state["step"] = step + 1
            state["finished"] = step == Checklist.steps
        } else {
            state["wrong"] = (state["wrong"] as? Int ?? 0) + 1
        }
        show()
        count(button.title.lowercased())
    }

    // Beside the buttons: the window's first press counts too, as when another app was in front.
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    override func mouseDown(with event: NSEvent) {
        state["stray"] = (state["stray"] as? Int ?? 0) + 1
        count("beside")
    }
}

final class Target: NSObject, NSApplicationDelegate, NSTextViewDelegate {
    private var window: NSWindow!
    private let label = NSTextField(labelWithString: "0 so far")

    func applicationDidFinishLaunching(_ notification: Notification) {
        let screen = NSScreen.main?.visibleFrame ?? NSRect(x: 0, y: 0, width: 1200, height: 800)
        let style: NSWindow.StyleMask = [.titled, .closable, .miniaturizable]
        let small = NSRect(x: 0, y: 0, width: 480, height: 250)
        window = NSWindow(
            contentRect: mode == "steps" ? NSWindow.contentRect(forFrameRect: screen, styleMask: style) : small,
            styleMask: style, backing: .buffered, defer: false)
        window.title = Bundle.main.object(forInfoDictionaryKey: "CFBundleDisplayName") as? String ?? "Acceptance"
        window.isReleasedWhenClosed = false
        switch mode {
        case "drawn": window.contentView = Painted()
        case "steps": window.contentView = Checklist(frame: window.contentView!.frame)
        default: controls(in: window.contentView!)
        }
        // In the middle, where it covers none of the checklist's buttons.
        if mode != "steps" { window.setFrameTopLeftPoint(NSPoint(x: screen.midX - 240, y: screen.midY + 125)) }
        window.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
        keep()
    }

    func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows: Bool) -> Bool {
        window.makeKeyAndOrderFront(nil)
        return true
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { true }

    private func controls(in view: NSView) {
        let scroll = NSScrollView(frame: NSRect(x: 20, y: 80, width: 440, height: 150))
        scroll.hasVerticalScroller = true
        scroll.borderType = .bezelBorder
        let text = NSTextView(frame: NSRect(x: 0, y: 0, width: 420, height: 150))
        text.font = .systemFont(ofSize: 18)
        text.isRichText = false
        text.isAutomaticSpellingCorrectionEnabled = false
        text.isAutomaticTextReplacementEnabled = false
        text.autoresizingMask = [.width]
        text.delegate = self
        text.setAccessibilityLabel("Note")
        scroll.documentView = text
        view.addSubview(scroll)
        let button = NSButton(title: "Count", target: self, action: #selector(press))
        button.frame = NSRect(x: 20, y: 24, width: 120, height: 32)
        view.addSubview(button)
        label.frame = NSRect(x: 160, y: 28, width: 200, height: 24)
        view.addSubview(label)
        // What is typed right after the app opens goes into the text.
        window.initialFirstResponder = text
    }

    func textDidChange(_ notification: Notification) {
        state["text"] = (notification.object as? NSTextView)?.string ?? ""
        keep()
    }

    @objc private func press() {
        count("count")
        label.stringValue = "\((state["clicks"] as? [String: Int])?["count"] ?? 0) so far"
    }
}

let app = NSApplication.shared
let target = Target()
app.delegate = target
app.setActivationPolicy(.regular)
app.run()
