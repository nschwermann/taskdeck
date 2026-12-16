import SwiftUI
import TaskdeckKit

/// A meeting, time block or timed task on the calendar grid.
struct TimelineBox: View {
    @Environment(TaskdeckStore.self) private var store
    @Environment(AgendaStore.self) private var agenda
    let placed: PlacedItem
    let isDragging: Bool
    /// The times a drag would land on.
    let preview: String?
    @Binding var selection: String?
    @State private var showsEvent = false
    #if os(iOS)
    @State private var shownTask: ShownTask?
    #endif

    var body: some View {
        content
            .padding(.horizontal, 5)
            .padding(.vertical, 2)
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            .background(background)
            .clipShape(RoundedRectangle(cornerRadius: 5))
            .opacity(isDone ? 0.55 : 1)
            .shadow(color: .black.opacity(isDragging ? 0.25 : 0), radius: 6, y: 2)
            .contentShape(Rectangle())
            .onTapGesture(perform: open)
            .contextMenu { menu }
            .help(help)
            #if os(iOS)
            .sheet(item: $shownTask) { TaskSheet(taskID: $0.id) }
            #endif
            .popover(isPresented: $showsEvent) {
                if case .event(let event) = placed.item { EventDetail(event: event) }
            }
            .accessibilityElement(children: .combine)
            .accessibilityAddTraits(.isButton)
    }

    // MARK: Look

    private var tint: Color {
        switch placed.item {
        case .event(let event): Color(hex: event.color) ?? .gray
        case .block: .accentColor
        case .task: .secondary
        }
    }

    private var isDone: Bool {
        if case .block(let block) = placed.item { return block.isDone }
        return false
    }

    /// Time that's taken is filled; time still open to bookings is a dashed outline.
    private var isSolid: Bool {
        switch placed.item {
        case .event(let event): event.isBusy
        case .block(let block): block.isProtected
        case .task: false
        }
    }

    private var background: some View {
        ZStack(alignment: .leading) {
            RoundedRectangle(cornerRadius: 5).fill(tint.opacity(isSolid ? 0.28 : 0.12))
            RoundedRectangle(cornerRadius: 5)
                .strokeBorder(tint.opacity(0.7), style: StrokeStyle(lineWidth: 1, dash: isSolid ? [] : [3, 2]))
            Rectangle().fill(tint).frame(width: 3)
        }
    }

    private var isShort: Bool { placed.minutes.count < 40 }

    @ViewBuilder
    private var content: some View {
        let title = placed.item.title.isEmpty ? "(No title)" : placed.item.title
        VStack(alignment: .leading, spacing: 1) {
            // Drops the time, then the badges, when the box is narrow.
            ViewThatFits(in: .horizontal) {
                titleLine(title, time: isShort, badges: true)
                titleLine(title, time: false, badges: true)
                titleLine(title, time: false, badges: false)
            }
            if !isShort {
                Text(preview ?? timeLabel).foregroundStyle(.secondary).lineLimit(1)
            }
        }
        .font(.caption)
    }

    private func titleLine(_ title: String, time: Bool, badges: Bool) -> some View {
        HStack(spacing: 3) {
            if case .task = placed.item { Image(systemName: "circle").imageScale(.small) }
            Text(title).fontWeight(.medium).strikethrough(isDone).lineLimit(1).layoutPriority(1)
            if time { Text(preview ?? startLabel).foregroundStyle(.secondary).lineLimit(1).fixedSize() }
            Spacer(minLength: 0)
            if badges { self.badges.fixedSize() }
        }
    }

    @ViewBuilder
    private var badges: some View {
        if case .block(let block) = placed.item {
            if !block.clashes.isEmpty {
                Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(.orange).accessibilityLabel("Clashes with a meeting")
            }
            if block.repeats { Image(systemName: "repeat").foregroundStyle(.secondary).accessibilityLabel("Repeats") }
            Image(systemName: block.isProtected ? "lock.fill" : "lock.open")
                .foregroundStyle(.secondary)
                .accessibilityLabel(block.isProtected ? "Protected" : "Open for bookings")
        }
        if case .event(let event) = placed.item, event.joinURL != nil {
            Image(systemName: "video.fill").foregroundStyle(.secondary).accessibilityLabel("Has a meeting link")
        }
    }

    private var startLabel: String { DueTime(minuteOfDay: placed.minutes.lowerBound)?.label ?? "" }

    private var timeLabel: String {
        "\(startLabel) – \(DueTime(minuteOfDay: placed.minutes.upperBound).map(\.label) ?? "midnight")"
    }

    private var help: String {
        switch placed.item {
        case .event(let event): "\(event.calendarName): meetings stay where Google Calendar has them"
        case .block(let block): block.isProtected ? "Protected: shows you as busy. Drag to move, or drag the bottom edge." : "Open: people can still book this time. Drag to move, or drag the bottom edge."
        case .task: "Due at this time. Drag to change the time."
        }
    }

    // MARK: Actions

    private func open() {
        switch placed.item {
        case .event: showsEvent = true
        case .block(let block): run { try await agenda.edit(block) }
        case .task(let task): show(task.id)
        }
    }

    private func show(_ taskID: String) {
        #if os(iOS)
        shownTask = ShownTask(id: taskID)
        #else
        selection = taskID
        #endif
    }

    @ViewBuilder
    private var menu: some View {
        switch placed.item {
        case .event(let event):
            if let join = event.joinURL { Link("Join Meeting", destination: join) }
            if let link = event.link { Link("Open in Google Calendar", destination: link) }
        case .block(let block):
            Button("Edit…") { run { try await agenda.edit(block) } }
            if let taskID = block.taskID, let task = store.task(taskID) {
                Button("Show Task") { show(taskID) }
                if !task.isDone { Button("Mark Task Done") { Task { await store.setDone(taskID, true) } } }
            }
            if block.repeats { Button("Skip This Day") { run { try await agenda.skip(block) } } }
            Divider()
            Button(block.repeats ? "Delete Every Day" : "Delete", role: .destructive) { run { try await agenda.delete(block.blockID) } }
        case .task(let task):
            Button("Show Task") { show(task.id) }
            Button("Mark as Done") { Task { await store.setDone(task.id, true) } }
            Button("Set Time Aside…") { agenda.newBlock(on: task.dueDate, for: task) }
            Button("Remove Time") {
                var edited = task
                edited.dueTime = nil
                Task { await store.save(edited) }
            }
        }
    }

    private func run(_ action: @escaping () async throws -> Void) {
        Task {
            do { try await action() } catch { store.banner = error.localizedDescription }
        }
    }
}

/// A meeting's details, with a button to join it.
struct EventDetail: View {
    @Environment(\.openURL) private var openURL
    let event: CalendarEvent

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 6) {
                Circle().fill(Color(hex: event.color) ?? .gray).frame(width: 9, height: 9)
                Text(event.title.isEmpty ? "(No title)" : event.title).font(.headline)
            }
            Text(when).foregroundStyle(.secondary)
            if !event.calendarName.isEmpty { Text(event.calendarName).font(.caption).foregroundStyle(.secondary) }
            HStack {
                if let join = event.joinURL {
                    Button { openURL(join) } label: { Label("Join", systemImage: "video.fill") }
                        .buttonStyle(.borderedProminent)
                }
                if let link = event.link {
                    Button("Open in Google Calendar") { openURL(link) }
                }
            }
            .padding(.top, 4)
        }
        .padding(14)
        .frame(minWidth: 240, alignment: .leading)
        .presentationCompactAdaptation(.popover)
    }

    private var when: String {
        let day = event.startDate.startOfDay().formatted(.dateTime.weekday(.wide).month(.abbreviated).day())
        guard let start = event.startTime, let end = event.endTime else { return "\(day), all day" }
        return "\(day), \(start.label) – \(end.label)"
    }
}

/// A day's all-day events and its tasks with no time yet, which drag onto the grid.
struct AllDayCell: View {
    @Environment(TaskdeckStore.self) private var store
    let timeline: DayTimeline
    @Binding var selection: String?
    /// True in the week, where a day's column is narrow.
    let compact: Bool
    @State private var showsAll = false

    private var limit: Int { compact ? 3 : 6 }

    var body: some View {
        let chips = timeline.allDay.map(Chip.event) + timeline.unscheduled.map(Chip.task)
        VStack(alignment: .leading, spacing: 2) {
            ForEach(chips.prefix(chips.count > limit ? limit - 1 : limit)) { chip(for: $0) }
            if chips.count > limit {
                Button("\(chips.count - limit + 1) more") { showsAll = true }
                    .buttonStyle(.borderless)
                    .font(.caption2)
                    .popover(isPresented: $showsAll) {
                        VStack(alignment: .leading, spacing: 3) { ForEach(chips) { chip(for: $0) } }
                            .padding(10)
                            .frame(width: 240)
                            .presentationCompactAdaptation(.popover)
                    }
            }
        }
        .padding(.horizontal, 2)
        .frame(minHeight: 22, alignment: .top)
        .contentShape(Rectangle())
    }

    private enum Chip: Identifiable {
        case event(CalendarEvent)
        case task(TaskItem)

        var id: String {
            switch self {
            case .event(let event): "event/\(event.id)"
            case .task(let task): "task/\(task.id)"
            }
        }
    }

    @ViewBuilder
    private func chip(for chip: Chip) -> some View {
        switch chip {
        case .event(let event):
            Text(event.title.isEmpty ? "(No title)" : event.title)
                .font(.caption2)
                .lineLimit(1)
                .padding(.horizontal, 4)
                .padding(.vertical, 1)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background((Color(hex: event.color) ?? .gray).opacity(0.25), in: RoundedRectangle(cornerRadius: 3))
                .help(event.calendarName)
        case .task(let task):
            HStack(spacing: 3) {
                Image(systemName: "circle").imageScale(.small)
                Text(task.title).lineLimit(1)
            }
            .font(.caption2)
            .padding(.horizontal, 4)
            .padding(.vertical, 1)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(.quaternary.opacity(0.6), in: RoundedRectangle(cornerRadius: 3))
            .contentShape(Rectangle())
            .onTapGesture { selection = task.id }
            .draggable(DragPayload.task(task.id).text) { DragPreview(title: task.title) }
            .help("Due this day with no time. Drag onto the grid to set time aside.")
        }
    }
}

/// Tasks to drag onto the calendar, from a list or the overdue ones. On
/// iPhone, where there's nothing beside the calendar to drag from, tapping
/// one places it instead.
struct PlanningTray: View {
    @Environment(TaskdeckStore.self) private var store
    @AppStorage("calendar.traySource") private var source = ""
    /// Tapping a task picks it, when set.
    var pick: ((TaskItem) -> Void)?

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Picker("Tasks", selection: Binding(get: { resolvedSource }, set: { source = $0 })) {
                Text("Overdue").tag("overdue")
                Text("No Date").tag("undated")
                Divider()
                ForEach(store.snapshot.sortedLists) { Text($0.name).tag($0.id) }
            }
            .labelsHidden()
            .padding(8)
            let tasks = self.tasks
            if tasks.isEmpty {
                ContentUnavailableView("Nothing to plan", systemImage: "checkmark.circle", description: Text("No open tasks here."))
                    .frame(maxHeight: .infinity)
            } else {
                List(tasks) { task in
                    row(task)
                }
                #if os(macOS)
                .listStyle(.sidebar)
                #endif
            }
            #if os(macOS)
            if !store.snapshot.sortedTemplates.isEmpty {
                Divider()
                Text("Templates").font(.caption.bold()).foregroundStyle(.secondary).padding([.horizontal, .top], 8)
                ForEach(store.snapshot.sortedTemplates) { template in
                    Label(template.name, systemImage: template.recurrence == nil ? "doc.on.doc" : "repeat")
                        .padding(.horizontal, 10)
                        .padding(.vertical, 3)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .contentShape(Rectangle())
                        .draggable(DragPayload.template(template.id).text) { DragPreview(title: template.name) }
                        .help("Drag onto the calendar to copy its tasks there, laid out from that time")
                }
            }
            Text("Drag a task onto the calendar to set time aside for it.")
                .font(.caption)
                .foregroundStyle(.secondary)
                .padding(8)
            #endif
        }
    }

    /// The list picked before, or the first list.
    private var resolvedSource: String {
        if source == "overdue" || source == "undated" || store.list(source) != nil { return source }
        return store.defaultList?.id ?? "undated"
    }

    private var tasks: [TaskItem] {
        let today = DueDate(.now)
        let open = store.snapshot.tasks.values.filter { !$0.isDone && $0.parentID == nil }
        let picked: [TaskItem] = switch resolvedSource {
        case "overdue": open.filter { $0.isOverdue(today: today) }
        case "undated": open.filter { $0.dueDate == nil }
        case let id: open.filter { $0.listID == id }
        }
        return picked.sorted { a, b in
            if (a.dueDate == nil) != (b.dueDate == nil) { return a.dueDate != nil }
            if a.dueDate != b.dueDate { return a.dueDate! < b.dueDate! }
            if a.priority != b.priority { return a.priority > b.priority }
            return (a.position, a.id) < (b.position, b.id)
        }
    }

    @ViewBuilder
    private func row(_ task: TaskItem) -> some View {
        let label = HStack(spacing: 6) {
            Image(systemName: "circle").foregroundStyle(.secondary)
            VStack(alignment: .leading, spacing: 1) {
                Text(task.title).lineLimit(2)
                if let due = task.dueDate {
                    Text(due.label() + (task.dueTime.map { " \($0.label)" } ?? ""))
                        .font(.caption)
                        .foregroundStyle(task.isOverdue(today: DueDate(.now)) ? .red : .secondary)
                }
            }
            Spacer(minLength: 0)
            if task.priority > 0 { Text(Priority.marks(task.priority)).foregroundStyle(.orange).font(.caption.bold()) }
        }
        .contentShape(Rectangle())
        if let pick {
            Button { pick(task) } label: { label }
                .buttonStyle(.plain)
        } else {
            label.draggable(DragPayload.task(task.id).text) { DragPreview(title: task.title) }
        }
    }
}

/// What follows the pointer while dragging a task.
struct DragPreview: View {
    let title: String

    var body: some View {
        Label(title, systemImage: "circle")
            .lineLimit(1)
            .padding(.horizontal, 10)
            .padding(.vertical, 6)
            .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 8))
    }
}

#if os(iOS)
private struct ShownTask: Identifiable {
    let id: String
}

/// A task's details over the calendar.
private struct TaskSheet: View {
    @Environment(\.dismiss) private var dismiss
    let taskID: String
    @State private var selection: String?

    var body: some View {
        NavigationStack {
            TaskDetailView(taskID: taskID, selection: $selection)
                .toolbar { Button("Done") { dismiss() } }
        }
        .onChange(of: selection) { if selection == nil { dismiss() } }
        .onAppear { selection = taskID }
    }
}
#endif
