import AgentLink
import SwiftUI

struct SettingsView: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    @State private var outside = ""
    @State private var forgets = false
    @FocusState private var types: Bool

    private var isAddress: Bool { outside.isEmpty || TypedAddress(typed: outside) != nil }

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    LabeledContent("Mac", value: model.name)
                    LabeledContent("Connection") {
                        Text(model.status == .connected ? "Connected, encrypted" : "Not connected")
                    }
                }
                Section {
                    TextField("Address", text: $outside)
                        .keyboardType(.URL)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                        .fillsRow($types)
                } header: {
                    Text("Away from home")
                } footer: {
                    if isAddress {
                        Text("Leave it empty at home: the two find each other. To reach the Mac from another place, both must be in a private network of yours, and this is the Mac's address in it.")
                    } else {
                        Text("This is not an address.").foregroundStyle(.red)
                    }
                }
                Section {
                    Button("Forget this Mac", role: .destructive) { forgets = true }
                        .confirmationDialog("Forget \(model.name)?", isPresented: $forgets, titleVisibility: .visible) {
                            Button("Forget", role: .destructive) {
                                dismiss()
                                model.forget()
                            }
                        } message: {
                            Text("To use it again, pair the two anew. On the Mac, remove this iPhone from the list as well.")
                        }
                }
            }
            .navigationTitle("Settings")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } } }
        }
        .onAppear { outside = model.outside }
        .onDisappear { if isAddress { model.setOutside(outside) } }
    }
}
