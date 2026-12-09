import SwiftUI
import TaskdeckKit

/// Sidebar, task list and task detail. On iPhone the columns stack.
struct MainView: View {
    @Environment(TaskdeckStore.self) private var store
    @State private var view: SmartView? = .today
    @State private var selectedTask: String?
    #if os(iOS)
    @State private var dictation: Dictation?
    #endif

    var body: some View {
        NavigationSplitView {
            SidebarView(selection: $view)
        } content: {
            if let view {
                TaskListView(view: view, selection: $selectedTask)
            } else {
                ContentUnavailableView("Pick a view", systemImage: "sidebar.left")
            }
        } detail: {
            if let id = selectedTask, store.task(id) != nil {
                TaskDetailView(taskID: id, selection: $selectedTask)
                    .id(id)
            } else {
                ContentUnavailableView("No task selected", systemImage: "checklist")
            }
        }
        .onChange(of: view) { selectedTask = nil }
        .onChange(of: store.needsSignIn) {
            if store.needsSignIn { store.banner = "The server rejected the token. Sign in again in Settings." }
        }
        #if os(iOS)
        .onChange(of: DictationRequest.shared.isPending, initial: true) {
            if DictationRequest.shared.take() { dictation = Dictation(store: store) }
        }
        .sheet(item: $dictation) { dictation in
            DictationView(dictation: dictation) { self.dictation = nil }
                .presentationDetents([.height(230)])
                .presentationDragIndicator(.visible)
        }
        #endif
    }
}
