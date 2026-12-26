import SwiftUI

/// The ways to say something: a text to type, a button to hold and talk; and Stop.
struct Composer: View {
    /// In the narrow column beside the picture.
    let isWide: Bool
    let isTyping: FocusState<Bool>.Binding
    @Environment(AppModel.self) private var model
    @State private var text = ""

    private var isEmpty: Bool { text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }

    var body: some View {
        VStack(spacing: 10) {
            HStack(alignment: .bottom, spacing: 6) {
                TextField("Tell me what to do", text: $text, axis: .vertical)
                    .lineLimit(1...(isWide ? 3 : 5))
                    .focused(isTyping)
                    .padding(.vertical, 9)
                    .accessibilityIdentifier("task")
                if !isEmpty {
                    Button(action: send) { Image(systemName: "arrow.up.circle.fill").font(.title2) }
                        .disabled(!model.takesTasks)
                        .padding(.bottom, 7)
                        .accessibilityLabel("Send")
                        .accessibilityIdentifier("send")
                }
            }
            .padding(.horizontal, 12)
            .background(Color(.secondarySystemBackground), in: RoundedRectangle(cornerRadius: 20))
            .contentShape(RoundedRectangle(cornerRadius: 20))
            .onTapGesture { isTyping.wrappedValue = true }
            HStack(spacing: 10) {
                TalkButton(isShort: isWide)
                StopButton()
            }
            .fixedSize(horizontal: false, vertical: true)
        }
    }

    private func send() {
        model.send(task: text)
        text = ""
        isTyping.wrappedValue = false
    }
}

/// Held down it talks; let go, the words are sent. The finger slid away from it takes them back.
private struct TalkButton: View {
    let isShort: Bool
    @Environment(AppModel.self) private var model
    @State private var isAway = false
    /// Goes back to false by itself, also when the system takes the finger away.
    @GestureState private var isHeld = false

    private static let far = 70.0

    var body: some View {
        Label(title, systemImage: isAway ? "xmark" : "mic.fill")
            .font(.headline)
            .lineLimit(1)
            .minimumScaleFactor(0.7)
            .foregroundStyle(.white)
            .padding(.horizontal, 16)
            .frame(maxWidth: .infinity, minHeight: 48)
            .background(color, in: Capsule())
            .opacity(model.takesTasks ? 1 : 0.4)
            .contentShape(Capsule())
            .gesture(
                DragGesture(minimumDistance: 0)
                    .updating($isHeld) { _, isHeld, _ in isHeld = true }
                    .onChanged { isAway = TalkButton.isAway($0) }
                    .onEnded { model.letGo(send: !TalkButton.isAway($0)) }
            )
            .onChange(of: isHeld) { _, isHeld in
                if isHeld { model.talk() } else { model.letGo(send: false) }
                isAway = false
            }
            .accessibilityElement()
            .accessibilityLabel(model.isTalking ? "Send what I said" : "Talk")
            .accessibilityAddTraits(.isButton)
            // Without the holding, for those who cannot.
            .accessibilityAction { if model.isTalking { model.letGo(send: true) } else { model.talk() } }
            .accessibilityIdentifier("talk")
    }

    private var title: LocalizedStringKey {
        if !model.isTalking { return isShort ? "Talk" : "Hold to talk" }
        return isAway ? "Let go to cancel" : "Let go to send"
    }

    private var color: Color { !model.isTalking ? .accentColor : isAway ? .gray : .green }

    private static func isAway(_ drag: DragGesture.Value) -> Bool {
        hypot(drag.translation.width, drag.translation.height) > far
    }
}

/// Stops the agent at once. It is always there; with nothing to stop it does nothing.
struct StopButton: View {
    @Environment(AppModel.self) private var model

    private var isRunning: Bool { model.state.task?.phase.isOver == false }

    var body: some View {
        Button { model.stop() } label: {
            Label("Stop", systemImage: "stop.fill").font(.headline).padding(.horizontal, 16).frame(minHeight: 48)
                .foregroundStyle(isRunning ? .white : .secondary)
                .background(isRunning ? Color.red : Color(.secondarySystemBackground), in: Capsule())
                .opacity(model.status == .connected ? 1 : 0.4)
        }
        .disabled(model.status != .connected)
        .accessibilityIdentifier("stop")
    }
}
