import SwiftUI
import TaskdeckKit

/// Asks for the server and a device token, and checks them before saving.
struct SignInView: View {
    @Environment(AppModel.self) private var model
    @State private var server = ""
    @State private var token = ""
    @State private var error: String?
    @State private var working = false

    var body: some View {
        Form {
            Section {
                VStack(alignment: .leading, spacing: 6) {
                    Image(systemName: "checklist").font(.largeTitle).foregroundStyle(.tint)
                    Text("Connect to your Taskdeck server").font(.title2.bold())
                    Text("Create a token for this device on the server with `taskdeck-server token create <name> --kind device`.")
                        .foregroundStyle(.secondary)
                }
                .padding(.vertical, 6)
            }
            Section {
                TextField("Server", text: $server, prompt: Text("tasks.example.com"))
                    .textContentType(.URL)
                    #if os(iOS)
                    .keyboardType(.URL)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                    #endif
                SecureField("Token", text: $token)
            } footer: {
                if let error { Text(error).foregroundStyle(.red) }
            }
            Section {
                Button {
                    Task { await signIn() }
                } label: {
                    HStack {
                        Text("Sign In")
                        if working { Spacer(); ProgressView().controlSize(.small) }
                    }
                }
                .disabled(server.isEmpty || token.isEmpty || working)
                .keyboardShortcut(.defaultAction)
            }
        }
        .formStyle(.grouped)
        .frame(maxWidth: 520)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    private func signIn() async {
        working = true
        defer { working = false }
        do {
            try await model.signIn(server: server, token: token)
            token = ""
        } catch {
            self.error = error.localizedDescription
        }
    }
}
