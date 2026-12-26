import AVFoundation
import AgentLink
import SwiftUI
import VisionKit

/// Before the phone has a Mac: reads the code that the Mac shows, or takes it as it is typed.
struct PairView: View {
    @Environment(AppModel.self) private var model
    @State private var scans = false
    @State private var typed = ""
    @State private var address = ""
    @State private var isPairing = false
    @State private var problem: String?
    @FocusState private var typesCode: Bool
    @FocusState private var typesAddress: Bool

    private var scanner: Bool { DataScannerViewController.isSupported }
    private var code: PairingCode? { PairingCode(typed: typed) }

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    VStack(alignment: .leading, spacing: 10) {
                        Text("See your Mac's screen here, and tell the agent on it what to do.")
                        Text("On your Mac, open the settings of Lighten. Turn on “Control it from an iPhone” and press “Show a code”.")
                            .foregroundStyle(.secondary)
                    }
                    .padding(.vertical, 4)
                    if scanner {
                        Button { scans = true } label: {
                            Label("Scan the code", systemImage: "qrcode.viewfinder").frame(maxWidth: .infinity)
                        }
                        .buttonStyle(.borderedProminent)
                        .controlSize(.large)
                        .listRowSeparator(.hidden)
                    }
                }
                Section {
                    TextField("24 letters and digits", text: $typed, axis: .vertical)
                        .font(.body.monospaced())
                        // Not the keyboard of a language that makes words of letters, as for Chinese.
                        .keyboardType(.asciiCapable)
                        .textInputAutocapitalization(.characters)
                        .autocorrectionDisabled()
                        .accessibilityIdentifier("code")
                        .fillsRow($typesCode)
                    TextField("Address, if it is not found", text: $address)
                        .keyboardType(.URL)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                        .accessibilityIdentifier("address")
                        .fillsRow($typesAddress)
                    Button("Pair with this Mac") { pair() }
                        .disabled(code == nil || (!address.isEmpty && TypedAddress(typed: address) == nil))
                        .accessibilityIdentifier("pair")
                } header: {
                    Text(scanner ? "Or type it" : "Type the code")
                } footer: {
                    Text("The Mac shows its address beside the code. It is needed only where the two do not find each other.")
                }
                if isPairing || problem != nil {
                    Section {
                        if isPairing {
                            HStack(spacing: 10) {
                                ProgressView()
                                Text("Looking for your Mac…")
                            }
                        }
                        if let problem {
                            Label(problem, systemImage: "exclamationmark.triangle").foregroundStyle(.orange)
                                .accessibilityIdentifier("problem")
                        }
                    }
                }
            }
            .disabled(isPairing)
            .navigationTitle("Pair your Mac")
        }
        .sheet(isPresented: $scans) {
            ScanView { link in
                scans = false
                pair(link)
            }
        }
        // A link that another app opened: it fills the form, and the user presses the button. Whose
        // Mac it leads to is not for that app to decide.
        .onChange(of: model.scanned, initial: true) { _, link in
            guard let link else { return }
            typed = link.code.text
            address = link.addresses.first.map { TypedAddress(host: $0, port: link.port).typed } ?? ""
        }
        // What was wrong is said of the code and the address that were tried.
        .onChange(of: [typed, address]) { problem = nil }
        // The code is whole: on a small iPhone the keyboard lies over the button.
        .onChange(of: code != nil) { _, isWhole in
            if isWhole { typesCode = false }
        }
        .notices()
    }

    private func pair() {
        guard let code else { return }
        pair(code, TypedAddress(typed: address).map { [$0] } ?? [])
    }

    private func pair(_ link: PairingLink) {
        pair(link.code, link.addresses.map { TypedAddress(host: $0, port: link.port) })
    }

    private func pair(_ code: PairingCode, _ places: [TypedAddress]) {
        guard !isPairing else { return }
        isPairing = true
        problem = nil
        // How it goes stands where the keyboard is.
        (typesCode, typesAddress) = (false, false)
        Task {
            do {
                try await model.pair(code, at: places)
            } catch {
                problem = (error as? LinkFailure).map(Words.whyNotPaired) ?? error.localizedDescription
            }
            isPairing = false
        }
    }
}

extension View {
    /// Makes a text field take a tap anywhere in its row of a form, and not only one on its text.
    func fillsRow(_ focus: FocusState<Bool>.Binding) -> some View {
        self.focused(focus)
            .padding(.horizontal, 20)
            .padding(.vertical, 11)
            .contentShape(Rectangle())
            .onTapGesture { focus.wrappedValue = true }
            .listRowInsets(EdgeInsets())
    }
}

/// The camera, until it sees a Mac's code.
private struct ScanView: View {
    let onLink: (PairingLink) -> Void
    @Environment(\.dismiss) private var dismiss
    @State private var access = AVCaptureDevice.authorizationStatus(for: .video)
    @State private var isOther = false

    var body: some View {
        NavigationStack {
            Group {
                switch access {
                case .authorized:
                    Scanner { text in
                        if let link = PairingLink(url: text) { onLink(link) } else { isOther = true }
                    }
                    .ignoresSafeArea(edges: .bottom)
                case .notDetermined: Color.black
                default:
                    ContentUnavailableView {
                        Label("The camera is not allowed", systemImage: "camera")
                    } description: {
                        Text("Allow it in the iPhone's Settings, or type the code.")
                    } actions: {
                        AllowButton()
                    }
                }
            }
            .safeAreaInset(edge: .bottom) {
                if access == .authorized {
                    Text(isOther ? "That is not a code of Lighten." : "Point the camera at the code on your Mac.")
                        .padding(12)
                        .background(.regularMaterial, in: Capsule())
                        .padding()
                }
            }
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } } }
        }
        .task {
            if access == .notDetermined { access = await AVCaptureDevice.requestAccess(for: .video) ? .authorized : .denied }
        }
    }
}

/// The system's scanner, for QR codes alone.
private struct Scanner: UIViewControllerRepresentable {
    let onText: (String) -> Void

    func makeUIViewController(context: Context) -> DataScannerViewController {
        let scanner = DataScannerViewController(recognizedDataTypes: [.barcode(symbologies: [.qr])], isHighlightingEnabled: true)
        scanner.delegate = context.coordinator
        return scanner
    }

    func updateUIViewController(_ scanner: DataScannerViewController, context: Context) {
        if !scanner.isScanning { try? scanner.startScanning() }
    }

    static func dismantleUIViewController(_ scanner: DataScannerViewController, coordinator: Coordinator) { scanner.stopScanning() }

    func makeCoordinator() -> Coordinator { Coordinator(onText: onText) }

    @MainActor
    final class Coordinator: NSObject, DataScannerViewControllerDelegate {
        private let onText: (String) -> Void

        init(onText: @escaping (String) -> Void) { self.onText = onText }

        func dataScanner(_ scanner: DataScannerViewController, didAdd added: [RecognizedItem], allItems: [RecognizedItem]) {
            for case .barcode(let code) in added {
                if let text = code.payloadStringValue { onText(text) }
            }
        }
    }
}

/// To this app's page in the iPhone's Settings, where the user allows what was refused.
struct AllowButton: View {
    @Environment(\.openURL) private var openURL

    var body: some View {
        Button("Open Settings") { openURL(URL(string: UIApplication.openSettingsURLString)!) }
    }
}
