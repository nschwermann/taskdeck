import SwiftUI
import TaskdeckKit

/// Sidebar, task list and task detail. On iPhone the columns stack.
struct MainView: View {
    @Environment(TaskdeckStore.self) private var store
    @Environment(AgendaStore.self) private var agenda
    @Environment(AppModel.self) private var model
    @State private var view: SmartView? = .today
    @State private var selectedTask: String?
    #if os(iOS)
    @State private var dictation: Dictation?
    #endif

    var body: some View {
        NavigationSplitView {
            SidebarView(selection: $view)
        } content: {
            if view == .calendar {
                CalendarView(selection: $selectedTask)
            } else if let view, view.isByDate {
                DayListView(view: view, selection: $selectedTask)
                    .id(view)
            } else if let view {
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
        .task(id: AgendaTrigger(store: store, calendar: model.calendar)) {
            // Let a burst of changes settle before fetching once.
            try? await Task.sleep(for: .milliseconds(300))
            if !Task.isCancelled { await agenda.load() }
        }
        .sheet(item: Bindable(agenda).editing) { BlockEditor(request: $0) }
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

/// What makes the agenda worth fetching again, besides each sync (which
/// ``AppModel`` follows with a fetch): every saved change (a task's title,
/// priority and completion show in its blocks), and a different choice of
/// calendars.
@MainActor
private struct AgendaTrigger: Equatable {
    let saved: Date?
    let calendars: [String]?

    init(store: TaskdeckStore, calendar: CalendarSettings?) {
        saved = store.lastSaved
        calendars = calendar?.connection?.readCalendarIDs
    }
}
