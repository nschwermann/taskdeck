import SwiftUI
import TaskdeckKit

/// One line saying whether your changes have reached the server.
/// Click or tap it to sync now.
struct SyncStatusView: View {
    @Environment(TaskdeckStore.self) private var store

    var body: some View {
        TimelineView(.periodic(from: .now, by: 15)) { context in
            Button { Task { await store.sync() } } label: { label(now: context.date) }
                .buttonStyle(.plain)
                .font(.caption)
                .foregroundStyle(.secondary)
                .help(help)
                .animation(.default, value: store.syncStatus)
        }
    }

    @ViewBuilder
    private func label(now: Date) -> some View {
        HStack(spacing: 5) {
            switch store.syncStatus {
            case .saving:
                ProgressView().controlSize(.mini)
                Text("Saving…")
            case .syncing:
                ProgressView().controlSize(.mini)
                Text("Syncing…")
            case .offline:
                Image(systemName: "wifi.slash").foregroundStyle(.orange)
                Text("Offline")
            case .upToDate(let date):
                Image(systemName: "checkmark.icloud")
                Text(Self.since(date, now: now))
            case .notYet:
                Image(systemName: "icloud")
                Text("Not synced yet")
            }
        }
        .contentShape(Rectangle())
    }

    private var help: String {
        switch store.syncStatus {
        case .offline: "Can't reach the server. Changes made now won't save until it's back. Click to try again."
        default: "Click to sync now."
        }
    }

    /// "Synced just now" for the first minute, then "Synced 5 min. ago".
    static func since(_ date: Date, now: Date) -> String {
        if now.timeIntervalSince(date) < 60 { return "Synced just now" }
        return "Synced " + date.formatted(.relative(presentation: .numeric, unitsStyle: .abbreviated))
    }
}

extension View {
    /// The sync status in the bottom toolbar, on iPhone and iPad. The Mac shows
    /// it once, under the sidebar.
    func syncStatusToolbar() -> some View {
        #if os(iOS)
        toolbar {
            ToolbarItem(placement: .status) { SyncStatusView() }
        }
        #else
        self
        #endif
    }
}
