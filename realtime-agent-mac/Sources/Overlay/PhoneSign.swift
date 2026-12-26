import AppKit
import ShellProtocol

/// The sign that a phone is connected to this Mac, for as long as one is: a line under the menu
/// bar's right end with a button that ends the connection, and a phone in the menu bar with the
/// same two. It is there with or without a session, and never in a picture of the screen, as no
/// window of this app is.
@MainActor
public final class PhoneSign: NSObject {
    private let onDisconnect: () -> Void
    private let words = NSTextField(labelWithString: "")
    private let button: ClickButton
    private let panel: OverlayPanel
    /// What it says now; nil while it is away.
    private var shown: Wording?
    private var item: NSStatusItem?
    private nonisolated(unsafe) var screenObserver: NSObjectProtocol?
    private nonisolated(unsafe) var languageObserver: NSObjectProtocol?

    public init(onDisconnect: @escaping () -> Void) {
        self.onDisconnect = onDisconnect
        words.font = .systemFont(ofSize: 13, weight: .medium)
        let dot = StateDot()
        dot.color = .systemGreen
        button = ClickButton(title: Wording.words("phone.disconnect").shown, fill: NSColor(white: 1, alpha: 0.18))
        let row = NSStackView(views: [dot, words, button])
        row.spacing = 8
        panel = OverlayPanel(
            content: Surface(row, radius: 16, padding: NSSize(width: 12, height: 4)), clickThrough: false, takesKeyboard: false)
        super.init()
        button.onClick = onDisconnect
        screenObserver = NotificationCenter.default.addObserver(
            forName: NSApplication.didChangeScreenParametersNotification, object: nil, queue: .main
        ) { [weak self] _ in MainActor.assumeIsolated { self?.place() } }
        languageObserver = Words.onChange { [weak self] in
            guard let self else { return }
            self.button.title = Wording.words("phone.disconnect").shown
            if let shown = self.shown { self.show(shown) }
        }
    }

    deinit {
        if let screenObserver { NotificationCenter.default.removeObserver(screenObserver) }
        if let languageObserver { NotificationCenter.default.removeObserver(languageObserver) }
    }

    /// Shows these words, or takes the sign away with nil.
    public func show(_ said: Wording?) {
        shown = said
        guard let text = said?.shown else {
            panel.orderOut(nil)
            if let item { NSStatusBar.system.removeStatusItem(item) }
            item = nil
            return
        }
        words.stringValue = text
        panel.fit()
        place()
        panel.orderFrontRegardless()
        let item = item ?? NSStatusBar.system.statusItem(withLength: NSStatusItem.squareLength)
        item.button?.image = NSImage(systemSymbolName: "iphone", accessibilityDescription: text)
        item.button?.toolTip = text
        let menu = NSMenu()
        menu.addItem(withTitle: text, action: nil, keyEquivalent: "")
        menu.addItem(withTitle: Wording.words("phone.disconnect").shown, action: #selector(disconnect), keyEquivalent: "").target = self
        item.menu = menu
        self.item = item
    }

    @objc private func disconnect() { onDisconnect() }

    private func place() {
        guard let visible = NSScreen.screens.first?.visibleFrame else { return }
        panel.setFrameOrigin(NSPoint(x: visible.maxX - panel.frame.width - 12, y: visible.maxY - panel.frame.height - 6))
    }
}
