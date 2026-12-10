import SwiftUI
import TaskdeckKit

/// Google Calendar's sections in Settings: connecting, choosing which
/// calendars are read, and disconnecting. The form around them loads `settings`.
struct CalendarSettingsSections: View {
    let settings: CalendarSettings
    @Environment(\.openURL) private var openURL
    @State private var confirmDisconnect = false

    var body: some View {
        Section {
            if settings.isWaiting {
                LabeledContent {
                    Button("Cancel") { settings.cancelWaiting() }
                } label: {
                    HStack {
                        ProgressView().controlSize(.small)
                        Text("Waiting for you to approve in your browser…")
                    }
                }
            } else if let connection = settings.connection {
                if connection.isConnected {
                    connected(connection)
                } else {
                    Button("Connect Google Calendar…") { connect() }
                        .disabled(settings.isWorking)
                }
            } else if settings.error != nil {
                Button("Try Again") { Task { await settings.load() } }
            } else {
                ProgressView().controlSize(.small)
            }
        } header: {
            Text("Google Calendar")
        } footer: {
            VStack(alignment: .leading, spacing: 4) {
                if let error = settings.error { Text(error).foregroundStyle(.red) }
                if settings.connection?.isConnected != true {
                    Text("Shows your meetings to Taskdeck, and writes your time blocks to a calendar of their own named “Taskdeck”. It can't change your other calendars.")
                }
            }
                .leadingFooter()
        }

        if !readable.isEmpty {
            Section {
                ForEach(readable) { calendar in
                    Toggle(isOn: Binding(
                        get: { calendar.isRead },
                        set: { read in Task { await settings.setRead(calendar.id, read) } }
                    )) {
                        HStack {
                            Circle()
                                .fill(Color(hex: calendar.color) ?? .gray)
                                .frame(width: 9, height: 9)
                                .accessibilityHidden(true)
                            Text(calendar.name)
                            if calendar.isPrimary { Text("Main").font(.caption).foregroundStyle(.secondary) }
                        }
                    }
                }
                .disabled(settings.isWorking)
            } header: {
                Text("Show events from")
            } footer: {
                Text("If people book time with you, set your booking page to check the “Taskdeck” calendar too, so they can't book over protected blocks.")
                    .leadingFooter()
            }
        }
    }

    /// Every calendar but Taskdeck's own, the main one first.
    private var readable: [GoogleCalendar] {
        let others = settings.calendars.filter { !$0.isTaskdeck }
        return others.filter(\.isPrimary) + others.filter { !$0.isPrimary }
    }

    @ViewBuilder
    private func connected(_ connection: CalendarConnection) -> some View {
        LabeledContent("Account", value: connection.email ?? "Connected")
        if connection.needsReconnect {
            Label("Google ended the connection. Connect again to keep syncing.", systemImage: "exclamationmark.triangle")
                .foregroundStyle(.orange)
            Button("Connect Again…") { connect() }
                .disabled(settings.isWorking)
        } else {
            LabeledContent("Blocks last written") {
                if let date = connection.lastSync {
                    Text(date, style: .relative) + Text(" ago")
                } else {
                    Text("Not yet")
                }
            }
            if let problem = connection.lastError {
                Label(problem, systemImage: "exclamationmark.triangle").foregroundStyle(.orange)
            }
        }
        Button("Disconnect…", role: .destructive) { confirmDisconnect = true }
            .disabled(settings.isWorking)
            .confirmationDialog("Disconnect Google Calendar?", isPresented: $confirmDisconnect) {
                Button("Disconnect", role: .destructive) { Task { await settings.disconnect() } }
            } message: {
                Text("Taskdeck stops reading your events and writing time blocks. What's already on the “Taskdeck” calendar stays there.")
            }
    }

    private func connect() {
        Task {
            if let url = await settings.connect() { openURL(url) }
        }
    }
}

extension Color {
    /// A `#rrggbb` colour, or nil if that's not what it is.
    init?(hex: String?) {
        guard let hex, hex.hasPrefix("#"), hex.count == 7, let value = UInt32(hex.dropFirst(), radix: 16) else { return nil }
        self.init(
            red: Double(value >> 16 & 0xff) / 255,
            green: Double(value >> 8 & 0xff) / 255,
            blue: Double(value & 0xff) / 255
        )
    }
}
