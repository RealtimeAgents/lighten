import AgentLink
import SwiftUI

/// The task, its question, and the ways to say something and to stop.
struct TaskPanel: View {
    let isWide: Bool
    /// Else only what may not be put away: the question, and Stop while something runs.
    let showsAll: Bool
    let isTyping: FocusState<Bool>.Binding
    @Environment(AppModel.self) private var model

    private var state: AgentState { model.state }
    private var isColumn: Bool { isWide && showsAll }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            if showsAll {
                if model.status == .connected, let problem = state.problem {
                    Label(problem, systemImage: "exclamationmark.triangle").font(.subheadline).foregroundStyle(.orange)
                }
                if let task = state.task {
                    TaskSteps(
                        task: task, question: state.question, isPersistent: state.persistent == true, came: model.stateCame,
                        isLive: model.status == .connected)
                }
                if model.status == .connected, state.task?.asksAtMac == true {
                    Label("Your Mac asks you something. Answer it there.", systemImage: "laptopcomputer")
                        .font(.subheadline).foregroundStyle(.orange)
                }
            }
            if let question = state.question {
                QuestionCard(question: question, came: model.stateCame).id(question.number)
                    // It comes softly, but the panel makes room for it at once: the steps scroll, and what
                    // scrolls does not move along with the rest, but would lie over the title meanwhile.
                    .transition(.asymmetric(insertion: .opacity.animation(.snappy), removal: .identity))
                    // Its words are to be read whole before they are answered: where there is little
                    // room the steps get less of it.
                    .layoutPriority(1)
            } else if showsAll, let pause = state.task?.pause, model.status == .connected {
                PauseButtons(pause: pause, came: model.stateCame)
            }
            if showsAll {
                if let hearing = state.hearing { HearingLine(hearing: hearing) }
                Composer(isWide: isWide, isTyping: isTyping)
            } else if state.task?.phase.isOver == false {
                StopButton().frame(maxWidth: .infinity, alignment: .trailing)
            }
        }
        .padding(12)
        .frame(
            maxWidth: isColumn ? 280 : isWide ? 420 : .infinity, maxHeight: isColumn ? .infinity : nil, alignment: .bottom)
        .background {
            if showsAll {
                Color(.systemBackground).ignoresSafeArea()
            } else if state.question != nil {
                RoundedRectangle(cornerRadius: 18).fill(.regularMaterial)
            }
        }
        .padding(showsAll ? 0 : 8)
    }
}

/// What the task is, how it stands, and the last things that happened in it.
private struct TaskSteps: View {
    let task: TaskView
    /// The question that is open, which has a card of its own.
    let question: Question?
    let isPersistent: Bool
    let came: Date
    /// Else it is what was last known of the task, and its time stands still.
    let isLive: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(alignment: .firstTextBaseline, spacing: 8) {
                Text(task.text).font(.headline).lineLimit(2)
                Spacer(minLength: 0)
                TimelineView(.periodic(from: came, by: 1)) { now in
                    let more = isLive && task.phase == .running ? now.date.timeIntervalSince(came) : 0
                    Text("\(Text(Words.state(task.phase))) · \(Words.time(task.seconds + more))")
                }
                .font(.caption.monospacedDigit())
                .foregroundStyle(.secondary)
                .fixedSize()
                .accessibilityIdentifier("phase")
            }
            if isPersistent, !task.phase.isOver {
                Label("Persistent", systemImage: "infinity").font(.caption).foregroundStyle(.secondary)
                    .accessibilityIdentifier("persistent")
            }
            // Half a row says nothing: with less room than for one there is none.
            UpTo(height: 200, least: 36) { Scrolls(cutAt: .top) { rows } }
        }
        .opacity(isLive ? 1 : 0.5)
    }

    /// The row of the question that stands under the steps.
    private func isAsked(_ row: TaskRow) -> Bool {
        row.kind == TaskRow.Kind.confirm.rawValue && row.result == .waiting && row.text == question?.text
    }

    private var rows: some View {
        VStack(alignment: .leading, spacing: 8) {
            ForEach(task.rows.filter { !isAsked($0) }) { StepRow(row: $0, isLive: isLive) }
            if isLive, task.phase == .running {
                if task.now != nil {
                    NowLine(task: task, came: came)
                } else if task.thinking {
                    // The Mac's app is an older one.
                    AtWork { Text("Thinking…") }
                }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

/// What the task is doing now, in the Mac's words, and for how long it has been where that is worth reading.
private struct NowLine: View {
    let task: TaskView
    let came: Date

    var body: some View {
        // A line may stand for less than a second.
        TimelineView(.periodic(from: came, by: task.now?.first?.holds == nil ? 1 : 0.2)) { at in
            if let now = task.after(at.date.timeIntervalSince(came)).now?.first {
                AtWork(waits: now.kind == "question") {
                    Text([now.words, now.seconds.map(Words.time)].compactMap { $0 }.joined(separator: " · "))
                }
            }
        }
        .accessibilityIdentifier("now")
    }
}

/// The last row while the Mac is at work; `waits`: for the user.
private struct AtWork<Content: View>: View {
    var waits = false
    @ViewBuilder let words: Content

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            if waits {
                Image(systemName: "questionmark.bubble").font(.caption).foregroundStyle(.secondary).frame(width: 22)
            } else {
                ProgressView().controlSize(.small).frame(width: 22)
                    .alignmentGuide(.firstTextBaseline) { $0[VerticalAlignment.center] + 5 }
            }
            words.font(.subheadline.monospacedDigit()).foregroundStyle(.secondary).lineLimit(4)
        }
    }
}

/// As tall as its one view wants to be, and no taller than this; not there where it wants more than
/// there is and that is less than `least`.
private struct UpTo: Layout {
    let height: CGFloat
    var least: CGFloat = 0

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let wanted = subviews[0].sizeThatFits(ProposedViewSize(width: proposal.width, height: nil)).height
        let room = min(proposal.height ?? height, height)
        return subviews[0].sizeThatFits(ProposedViewSize(width: proposal.width, height: room < min(least, wanted) ? 0 : room))
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        // The room comes in whole pixels, and is then a hair less than what fits.
        subviews[0].place(at: bounds.origin, proposal: ProposedViewSize(width: bounds.width, height: bounds.height.rounded(.up)))
    }
}

/// Scrolls when there is less room than it takes, and goes out softly where it is cut off at first, so
/// that it is seen to go on there.
private struct Scrolls<Content: View>: View {
    let cutAt: VerticalEdge
    @ViewBuilder let content: Content

    private static var soft: CGFloat { 14 }

    var body: some View {
        ViewThatFits(in: .vertical) {
            content
            ScrollView { content.padding(cutAt == .top ? .top : .bottom, Scrolls.soft) }
                .defaultScrollAnchor(cutAt == .top ? .bottom : .top)
                .scrollIndicatorsFlash(onAppear: cutAt == .bottom)
                .mask {
                    VStack(spacing: 0) {
                        LinearGradient(colors: [.clear, .black], startPoint: .top, endPoint: .bottom).frame(height: Scrolls.soft)
                        Rectangle()
                    }
                    .scaleEffect(y: cutAt == .top ? 1 : -1)
                }
        }
    }
}

private struct StepRow: View {
    let row: TaskRow
    let isLive: Bool

    /// What the agent says to the user, and above all its last words, is there to be read whole.
    private var isSaid: Bool { [.say, .ask, .end].contains(TaskRow.Kind(rawValue: row.kind)) }

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            Image(systemName: Words.mark(row)).font(.caption).foregroundStyle(.secondary).frame(width: 22)
            VStack(alignment: .leading, spacing: 2) {
                Text(Words.title(row)).font(.subheadline).lineLimit(isSaid ? nil : 4)
                if let reason = row.reason {
                    Text(Words.reason(reason)).font(.caption).foregroundStyle(row.result == .failed ? .red : .secondary)
                }
            }
            Spacer(minLength: 0)
            switch row.result {
            case .none: EmptyView()
            case .waiting:
                if isLive {
                    // It has no text: its middle goes to the middle of the small letters beside it.
                    ProgressView().controlSize(.mini).alignmentGuide(.firstTextBaseline) { $0[VerticalAlignment.center] + 5 }
                }
            case .ok:
                Image(systemName: "checkmark").font(.caption).foregroundStyle(row.reason == nil ? .green : .secondary)
                    .accessibilityLabel("Done")
            case .failed: Image(systemName: "xmark").font(.caption).foregroundStyle(.red).accessibilityLabel("Not done")
            }
        }
        .accessibilityElement(children: .combine)
    }
}

/// Whether the agent may do something, asked in the Mac's words. The first answer counts, here or
/// there.
private struct QuestionCard: View {
    let question: Question
    let came: Date
    @Environment(AppModel.self) private var model
    /// Whether it has been here long enough for a tap to be meant for it: one that was on its way
    /// when the card came up was not.
    @State private var isSettled = false
    @State private var isAnswered = false

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            UpTo(height: 160) { Scrolls(cutAt: .bottom) { words } }
            // In the narrow column beside the picture the time has a line of its own: a button's words are on one.
            ViewThatFits(in: .horizontal) {
                HStack {
                    time
                    Spacer()
                    buttons
                }
                VStack(alignment: .leading, spacing: 6) {
                    time
                    HStack { buttons }
                }
            }
            .controlSize(.large)
            .disabled(isAnswered)
        }
        .padding(14)
        .background(Color.orange.opacity(0.16), in: RoundedRectangle(cornerRadius: 14))
        .task {
            try? await Task.sleep(for: .seconds(0.5))
            isSettled = true
        }
    }

    private var time: some View {
        TimelineView(.periodic(from: came, by: 1)) { now in
            Text(Words.time((question.secondsLeft - now.date.timeIntervalSince(came)).rounded(.up)))
        }
        .font(.subheadline.monospacedDigit())
        .foregroundStyle(.secondary)
        .accessibilityLabel("Time left")
    }

    @ViewBuilder private var buttons: some View {
        Button { answer(false) } label: { Text("Don't allow").lineLimit(1).minimumScaleFactor(0.7).frame(minWidth: 60) }
            .buttonStyle(.bordered)
            .accessibilityIdentifier("no")
        Button { answer(true) } label: { Text("Allow").lineLimit(1).minimumScaleFactor(0.7).frame(minWidth: 60) }
            .buttonStyle(.borderedProminent)
            .disabled(!isSettled)
            .accessibilityIdentifier("yes")
    }

    private var words: some View {
        Text(question.text).font(.body.weight(.medium)).frame(maxWidth: .infinity, alignment: .leading)
            .accessibilityIdentifier("question")
    }

    private func answer(_ yes: Bool) {
        isAnswered = true
        model.answer(question, yes: yes)
    }
}

/// Whether a paused task goes on: what it gets then, and when it ends without an answer.
private struct PauseButtons: View {
    let pause: TaskPause
    let came: Date
    @Environment(AppModel.self) private var model

    var body: some View {
        HStack {
            Button("End") { model.answer(pause, goOn: false) }.buttonStyle(.bordered)
            Button("Continue") { model.answer(pause, goOn: true) }.buttonStyle(.borderedProminent)
            VStack(alignment: .leading, spacing: 2) {
                if let more = pause.more { Text(Words.more(more)) }
                if let left = pause.secondsLeft {
                    TimelineView(.periodic(from: came, by: 1)) { now in
                        Text("Ends in \(Words.time((left - now.date.timeIntervalSince(came)).rounded(.up)))").monospacedDigit()
                    }
                }
            }
            .font(.caption)
            .foregroundStyle(.secondary)
        }
    }
}

/// What the Mac hears of the talk button's words.
private struct HearingLine: View {
    let hearing: Hearing

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            Image(systemName: "waveform").symbolEffect(.variableColor.iterative)
            switch hearing {
            case .listening(let words): Text(words.isEmpty ? String(localized: "Listening…") : words)
            case .writing(let words): Text(words.isEmpty ? String(localized: "Writing it down…") : words)
            }
        }
        .font(.subheadline)
        .foregroundStyle(.secondary)
        // The words said last are the ones to see.
        .lineLimit(3)
        .truncationMode(.head)
    }
}
