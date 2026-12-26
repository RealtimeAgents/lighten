import AgentLink
import SwiftUI

/// The user's Mac on the phone: its screen, the agent's task there, and a way to talk to it.
@main
struct RealtimeAgentApp: App {
    @State private var model = AppModel()
    @Environment(\.scenePhase) private var phase

    var body: some Scene {
        WindowGroup {
            Group {
                if model.mac != nil { MacView() } else if model.isReady { PairView() } else { Color.black.ignoresSafeArea() }
            }
            .environment(model)
            .onOpenURL { model.scanned = PairingLink(url: $0.absoluteString) }
        }
        .onChange(of: phase, initial: true) { _, phase in
            switch phase {
            case .active: model.cameToFront()
            // Out of sight nothing is shown, so the Mac need not stay awake for it.
            case .background: model.wentAway()
            default: break
            }
        }
    }
}
