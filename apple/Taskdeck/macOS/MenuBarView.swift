import SwiftUI
import TaskdeckKit

/// The menu bar extra: quick add, and what's due this week, overdue first.
struct MenuBarView: View {
    @Environment(AppModel.self) private var model
    @Environment(\.openWindow) private var openWindow
    @FocusState private var focused: Bool
    @State private var text = ""
    /// The task list's natural height. A scroll view in a menu bar window has
    /// no height of its own and collapses to nothing, so it's sized to this.
    @State private var listHeight: CGFloat = 0

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            if let store = model.store {
                QuickAddField(store: store, text: $text, focused: $focused, prompt: "Add a task… (tomorrow at 3pm, !2)") { line, listID in
                    Task { await store.quickAdd(line, listID: listID) }
                }
                .padding(8)
                .background(.quaternary.opacity(0.5), in: RoundedRectangle(cornerRadius: 8))

                let sections = store.sections(for: .week)
                if sections.isEmpty {
                    Text("Nothing due this week.").foregroundStyle(.secondary).frame(maxWidth: .infinity).padding(.vertical, 12)
                } else {
                    ScrollView {
                        VStack(alignment: .leading, spacing: 6) {
                            ForEach(sections) { section in
                                Text(section.title).font(.caption.bold())
                                    .foregroundStyle(section.id == "overdue" ? .red : .secondary)
                                    .padding(.top, section.id == sections.first?.id ? 0 : 6)
                                ForEach(section.tasks) { task in
                                    TaskRow(task: task)
                                }
                            }
                        }
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { listHeight = $0 }
                    }
                    .frame(height: min(listHeight, 480))
                    .environment(store)
                }
            } else {
                Text("Sign in from the Taskdeck window.").foregroundStyle(.secondary)
            }
            Divider()
            HStack {
                Button("Open Taskdeck") {
                    openWindow(id: "main")
                    NSApp.activate()
                }
                Spacer()
                SettingsLink { Text("Settings…") }
                Button("Quit") { NSApp.terminate(nil) }
            }
            .buttonStyle(.borderless)
        }
        .padding(12)
        .frame(width: 360)
        .onAppear { focused = true }
    }
}
