import SwiftUI
import TaskdeckKit

struct SidebarView: View {
    @Environment(TaskdeckStore.self) private var store
    @Binding var selection: SmartView?
    @State private var addingList = false
    @State private var newListName = ""
    #if os(iOS)
    @State private var showSettings = false
    #endif

    var body: some View {
        List(selection: $selection) {
            Section {
                ForEach([SmartView.today, .tomorrow, .week], id: \.self) { view in
                    row(view, title: view.title, count: count(view))
                }
                row(.upcoming, title: "Upcoming", count: nil)
            }
            Section("Lists") {
                ForEach(store.snapshot.sortedLists) { list in
                    row(.list(list.id), title: list.name, count: count(.list(list.id)))
                }
                if addingList {
                    TextField("New list", text: $newListName)
                        .onSubmit {
                            let name = newListName
                            addingList = false
                            newListName = ""
                            Task { if let list = await store.addList(named: name) { selection = .list(list.id) } }
                        }
                } else {
                    Button { addingList = true } label: { Label("Add List", systemImage: "plus") }
                        .buttonStyle(.borderless)
                        .foregroundStyle(.secondary)
                }
            }
            if !store.snapshot.activeProjects.isEmpty {
                Section("Projects") {
                    ForEach(store.snapshot.activeProjects) { project in
                        row(.project(project.id), title: project.name, count: count(.project(project.id)), tint: project.color.color)
                    }
                }
            }
            if !store.snapshot.sortedCategories.isEmpty {
                Section("Categories") {
                    ForEach(store.snapshot.sortedCategories) { category in
                        row(.category(category.id), title: category.name, count: count(.category(category.id)), tint: category.color.color)
                    }
                }
            }
        }
        .navigationTitle("Taskdeck")
        #if os(macOS)
        .navigationSplitViewColumnWidth(min: 180, ideal: 210)
        .safeAreaInset(edge: .bottom) {
            SyncStatusView()
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.horizontal, 14)
                .padding(.vertical, 8)
        }
        #else
        .syncStatusToolbar()
        #endif
        .refreshable { await store.sync() }
        #if os(iOS)
        .toolbar {
            Button { showSettings = true } label: { Label("Settings", systemImage: "gear") }
        }
        .sheet(isPresented: $showSettings) {
            NavigationStack {
                SettingsView()
                    .navigationTitle("Settings")
                    .toolbar { Button("Done") { showSettings = false } }
            }
        }
        #endif
    }

    private func count(_ view: SmartView) -> Int {
        store.snapshot.openCount(for: view, today: DueDate(.now))
    }

    private func row(_ view: SmartView, title: String, count: Int?, tint: Color? = nil) -> some View {
        NavigationLink(value: view) {
            Label {
                Text(title)
            } icon: {
                Image(systemName: view.symbol).foregroundStyle(tint ?? .accentColor)
            }
            .badge(count ?? 0)
        }
    }
}
