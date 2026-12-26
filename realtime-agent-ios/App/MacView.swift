import AgentLink
import SwiftUI

/// The Mac: its screen, and under it the task and the ways to say something. With the phone on its
/// side they stand beside it, until a tap gives the screen the whole phone.
struct MacView: View {
    @Environment(AppModel.self) private var model
    @Environment(\.verticalSizeClass) private var height
    @State private var showsPanel = true
    @State private var showsSettings = false
    @FocusState private var isTyping: Bool

    private var isWide: Bool { height == .compact }
    /// The picture has the whole phone.
    private var isAlone: Bool { isWide && !showsPanel }

    var body: some View {
        // One layout for all, so that the picture stays the same view when the phone is turned.
        let layout = isAlone ? AnyLayout(ZStackLayout(alignment: .bottomTrailing))
            : isWide ? AnyLayout(HStackLayout(spacing: 0)) : AnyLayout(VStackLayout(spacing: 0))
        layout {
            ScreenView(player: model.screen) { [isWide] in
                if isTyping {
                    isTyping = false
                } else if isWide {
                    withAnimation(.snappy) { showsPanel.toggle() }
                }
            }
            .overlay { ScreenCover() }
            .overlay(alignment: .topTrailing) { if !isAlone { settingsButton } }
            .ignoresSafeArea(edges: isWide ? .all : [])
            // Upright the panel comes first, so that a question is whole on a small iPhone too: this
            // leaves the picture what it fills across one, and less beside the keyboard.
            .frame(minHeight: isWide ? nil : isTyping ? 120 : 230)
            TaskPanel(isWide: isWide, showsAll: !isAlone, isTyping: $isTyping)
                .layoutPriority(isWide ? 0 : 1)
        }
        .background(Color.black.ignoresSafeArea())
        .sheet(isPresented: $showsSettings) { SettingsView() }
        .notices()
        .sensoryFeedback(.warning, trigger: model.state.question?.number) { $1 != nil }
        .sensoryFeedback(.impact, trigger: model.isTalking)
    }

    private var settingsButton: some View {
        Button { showsSettings = true } label: {
            Image(systemName: "gearshape").font(.body.weight(.medium)).frame(width: 40, height: 40)
                .background(.ultraThinMaterial, in: Circle())
        }
        .tint(.primary)
        .environment(\.colorScheme, .dark)
        .padding(8)
        .accessibilityLabel("Settings")
        .accessibilityIdentifier("settings")
    }
}

/// What lies over the picture when there is none, and why.
private struct ScreenCover: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        switch model.status {
        case .connected:
            if let hidden = model.state.hidden {
                Label(Words.hidden(hidden), systemImage: "eye.slash").modifier(Note())
            }
        case .off, .connecting(problem: nil):
            HStack(spacing: 10) {
                ProgressView().tint(.white)
                Text("Connecting to \(model.name)…")
            }
            .modifier(Note())
        case .connecting(problem: let why):
            VStack(spacing: 12) {
                ProgressView().tint(.white)
                Text(Words.whyNotConnected(why) ?? "")
                if why == .notAllowed { AllowButton().buttonStyle(.bordered) }
            }
            .modifier(Note())
        case .ended(let why):
            VStack(spacing: 12) {
                Text(why == .replaced ? "Another iPhone has \(model.name) now." : "Disconnected at the Mac.")
                Button(why == .replaced ? "Use it here" : "Connect again") { model.connectAgain() }
                    .buttonStyle(.borderedProminent)
                    .accessibilityIdentifier("again")
            }
            .modifier(Note())
        case .unpaired:
            VStack(spacing: 12) {
                Text("\(model.name) does not let this iPhone in any more. It was removed there.")
                Button("Pair again") { model.forget() }.buttonStyle(.borderedProminent)
                Button("Try once more") { model.connectAgain() }.buttonStyle(.bordered)
            }
            .modifier(Note())
        }
    }

    private struct Note: ViewModifier {
        func body(content: Content) -> some View {
            content
                .font(.callout)
                .multilineTextAlignment(.center)
                .foregroundStyle(.white)
                .padding(16)
                .background(.black.opacity(0.6), in: RoundedRectangle(cornerRadius: 14))
                .frame(maxWidth: 420)
                .padding()
                .environment(\.colorScheme, .dark)
        }
    }
}

extension View {
    /// What the app has to say for a moment, at the top.
    func notices() -> some View { modifier(Notices()) }
}

private struct Notices: ViewModifier {
    @Environment(AppModel.self) private var model

    func body(content: Content) -> some View {
        content.overlay(alignment: .top) {
            if let notice = model.notice {
                Text(notice.text)
                    .font(.subheadline)
                    .padding(.horizontal, 14)
                    .padding(.vertical, 10)
                    .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 12))
                    .padding()
                    .onTapGesture { model.hush(notice) }
                    .accessibilityIdentifier("notice")
                    .transition(.move(edge: .top).combined(with: .opacity))
                    .task(id: notice.number) {
                        AccessibilityNotification.Announcement(notice.text).post()
                        // Long ones stay longer.
                        try? await Task.sleep(for: .seconds(3 + Double(notice.text.count) / 20))
                        if !Task.isCancelled { model.hush(notice) }
                    }
            }
        }
        .animation(.snappy, value: model.notice)
    }
}
