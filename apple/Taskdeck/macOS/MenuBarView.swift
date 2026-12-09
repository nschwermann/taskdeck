import SwiftUI
import TaskdeckKit

/// The menu bar extra: quick add, and what's due today or overdue.
struct MenuBarView: View {
    @Environment(AppModel.self) private var model
    @Environment(\.openWindow) private var openWindow
    @FocusState private var focused: Bool
    @State private var text = ""

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            if let store = model.store {
                QuickAddField(text: $text, focused: $focused, prompt: "Add a task… (@today, !2)") { line in
                    Task { await store.quickAdd(line, listID: nil) }
                }
                .padding(8)
                .background(.quaternary.opacity(0.5), in: RoundedRectangle(cornerRadius: 8))

                let sections = store.sections(for: .today)
                if sections.isEmpty {
                    Text("Nothing due today.").foregroundStyle(.secondary).frame(maxWidth: .infinity).padding(.vertical, 12)
                } else {
                    ScrollView {
                        VStack(alignment: .leading, spacing: 6) {
                            ForEach(sections) { section in
                                Text(section.title).font(.caption.bold())
                                    .foregroundStyle(section.id == "overdue" ? .red : .secondary)
                                ForEach(section.tasks) { task in
                                    TaskRow(task: task)
                                }
                            }
                        }
                        .frame(maxWidth: .infinity, alignment: .leading)
                    }
                    .frame(maxHeight: 360)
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
        .frame(width: 340)
        .onAppear { focused = true }
    }
}
