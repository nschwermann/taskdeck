import SwiftUI
import TaskdeckKit

/// A meeting, time block or timed task on the calendar grid: a tinted card
/// with a bar down its left edge, the time over the title.
struct TimelineBox: View {
    @Environment(TaskdeckStore.self) private var store
    @Environment(AgendaStore.self) private var agenda
    @Environment(Inspector.self) private var inspector
    let placed: PlacedItem
    let isDragging: Bool
    /// The times a drag would land on.
    let preview: String?

    var body: some View {
        content
            .padding(.leading, 10)
            .padding(.trailing, 5)
            .padding(.vertical, isShort ? 1 : 4)
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: isShort ? .leading : .topLeading)
            .background(background)
            .clipShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
            .opacity(isDone ? 0.5 : 1)
            .shadow(color: .black.opacity(isDragging ? 0.3 : 0), radius: 10, y: 4)
            .scaleEffect(isDragging ? 1.02 : 1)
            .contentShape(Rectangle())
            .onTapGesture(perform: open)
            .contextMenu { menu }
            .help(help)
            .accessibilityElement(children: .combine)
            .accessibilityAddTraits(.isButton)
    }

    // MARK: Look

    private var tint: Color {
        switch placed.item {
        case .event(let event): Color(hex: event.color) ?? .gray
        case .block: .accentColor
        case .task(let task): store.category(task.categoryID)?.color.color ?? (task.priority > 0 ? Theme.priority(task.priority) : .accentColor)
        }
    }

    private var isDone: Bool {
        if case .block(let block) = placed.item { return block.isDone }
        return false
    }

    /// Time that's taken is filled; time still open to bookings is striped.
    private var isSolid: Bool {
        switch placed.item {
        case .event(let event): event.isBusy
        case .block(let block): block.isProtected
        case .task: true
        }
    }

    private var background: some View {
        ZStack(alignment: .leading) {
            Theme.canvas
            RoundedRectangle(cornerRadius: 7, style: .continuous).fill(tint.opacity(isSolid ? 0.24 : 0.10))
            if !isSolid {
                Stripes().stroke(tint.opacity(0.16), lineWidth: 3)
                RoundedRectangle(cornerRadius: 7, style: .continuous)
                    .strokeBorder(tint.opacity(0.55), style: StrokeStyle(lineWidth: 1, dash: [4, 3]))
            }
            RoundedRectangle(cornerRadius: 1.5)
                .fill(tint)
                .frame(width: 3)
                .padding(.vertical, 4)
                .padding(.leading, 3)
        }
    }

    private var isShort: Bool { placed.minutes.count < 40 }

    @ViewBuilder
    private var content: some View {
        let title = placed.item.title.isEmpty ? "(No title)" : placed.item.title
        if isShort {
            // One line: the title, then the time and badges as room allows.
            ViewThatFits(in: .horizontal) {
                titleLine(title, time: true, badges: true)
                titleLine(title, time: false, badges: true)
                titleLine(title, time: false, badges: false)
            }
            .font(.system(size: 11.5, weight: .semibold))
        } else {
            VStack(alignment: .leading, spacing: 1) {
                HStack(spacing: 4) {
                    Text(preview ?? timeLabel)
                        .font(.system(size: 11, weight: .medium).monospacedDigit())
                        .foregroundStyle(tint)
                        .brightness(0.12)
                        .lineLimit(1)
                    Spacer(minLength: 0)
                    badges.font(.system(size: 10))
                }
                HStack(alignment: .firstTextBaseline, spacing: 5) {
                    if case .task(let task) = placed.item {
                        TaskCheckbox(isDone: task.isDone, priority: task.priority, size: 12) {
                            Task { await store.setDone(task.id, !task.isDone) }
                        }
                    }
                    Text(title)
                        .font(.system(size: 12.5, weight: .semibold))
                        .strikethrough(isDone)
                        .lineLimit(placed.minutes.count >= 90 ? 3 : 2)
                }
            }
        }
    }

    private func titleLine(_ title: String, time: Bool, badges: Bool) -> some View {
        HStack(spacing: 4) {
            if case .task(let task) = placed.item {
                TaskCheckbox(isDone: task.isDone, priority: task.priority, size: 11) {
                    Task { await store.setDone(task.id, !task.isDone) }
                }
            }
            Text(title).strikethrough(isDone).lineLimit(1).layoutPriority(1)
            if time { Text(preview ?? startLabel).foregroundStyle(tint).brightness(0.12).lineLimit(1).fixedSize() }
            Spacer(minLength: 0)
            if badges { self.badges.font(.system(size: 10)).fixedSize() }
        }
    }

    private var badges: some View {
        HStack(spacing: 3) {
            if case .block(let block) = placed.item {
                if !block.clashes.isEmpty {
                    Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(.orange).accessibilityLabel("Clashes with a meeting")
                }
                if block.repeats { Image(systemName: "repeat").foregroundStyle(.secondary).accessibilityLabel("Repeats") }
                if block.isProtected {
                    Image(systemName: "lock.fill").foregroundStyle(.secondary).accessibilityLabel("Protected")
                }
            }
            if case .event(let event) = placed.item, event.joinURL != nil {
                Image(systemName: "video.fill").foregroundStyle(.secondary).accessibilityLabel("Has a meeting link")
            }
        }
    }

    private var startLabel: String { DueTime(minuteOfDay: placed.minutes.lowerBound)?.label ?? "" }

    private var timeLabel: String {
        guard let start = DueTime(minuteOfDay: placed.minutes.lowerBound) else { return "" }
        guard let end = DueTime(minuteOfDay: placed.minutes.upperBound) else { return "\(start.label) – midnight" }
        return DueTime.rangeLabel(start, end)
    }

    private var help: String {
        switch placed.item {
        case .event(let event): "\(event.calendarName): click for details"
        case .block(let block): block.isProtected ? "Protected: shows you as busy. Drag to move, or drag the bottom edge." : "Open: people can still book this time. Drag to move, or drag the bottom edge."
        case .task: "Due at this time. Drag to change the time."
        }
    }

    // MARK: Actions

    private func open() {
        switch placed.item {
        case .event(let event): inspector.show(event)
        case .block(let block): run { try await agenda.edit(block) }
        case .task(let task): show(task.id)
        }
    }

    private func show(_ taskID: String) { inspector.show(task: taskID) }

    @ViewBuilder
    private var menu: some View {
        switch placed.item {
        case .event(let event):
            Button("Show Details") { inspector.show(event) }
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

/// Diagonal stripes, for time that's still open to bookings.
struct Stripes: Shape {
    var spacing: CGFloat = 9

    func path(in rect: CGRect) -> Path {
        Path { path in
            var x = -rect.height
            while x < rect.width {
                path.move(to: CGPoint(x: x, y: rect.height))
                path.addLine(to: CGPoint(x: x + rect.height, y: 0))
                x += spacing
            }
        }
    }
}

/// A day's all-day events and its tasks with no time yet, which drag onto the grid.
struct AllDayCell: View {
    @Environment(TaskdeckStore.self) private var store
    @Environment(Inspector.self) private var inspector
    let timeline: DayTimeline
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
                .font(.system(size: 11, weight: .semibold))
                .lineLimit(1)
                .padding(.horizontal, 6)
                .padding(.vertical, 2)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background((Color(hex: event.color) ?? .gray).opacity(0.28), in: RoundedRectangle(cornerRadius: 5, style: .continuous))
                .contentShape(Rectangle())
                .onTapGesture { inspector.show(event) }
                .help(event.calendarName)
        case .task(let task):
            HStack(spacing: 4) {
                TaskCheckbox(isDone: task.isDone, priority: task.priority, size: 11) {
                    Task { await store.setDone(task.id, !task.isDone) }
                }
                Text(task.title).lineLimit(1)
            }
            .font(.system(size: 11, weight: .medium))
            .padding(.horizontal, 5)
            .padding(.vertical, 2)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(Theme.surface, in: RoundedRectangle(cornerRadius: 5, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: 5, style: .continuous).strokeBorder(Theme.stroke))
            .overlay(alignment: .leading) { CategoryNotch(categoryID: task.categoryID, height: 11).padding(.leading, 1) }
            .contentShape(Rectangle())
            .onTapGesture { inspector.show(task: task.id) }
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
            HStack {
                Text("Tasks").font(.system(size: 17, weight: .bold))
                Spacer()
                Picker("Tasks", selection: Binding(get: { resolvedSource }, set: { source = $0 })) {
                    Text("Overdue").tag("overdue")
                    Text("No Date").tag("undated")
                    Divider()
                    ForEach(store.snapshot.sortedLists) { Text($0.name).tag($0.id) }
                }
                .labelsHidden()
                .fixedSize()
            }
            .padding(.horizontal, 14)
            .padding(.top, 14)
            .padding(.bottom, 8)
            let tasks = self.tasks
            ScrollView {
                LazyVStack(spacing: 8) {
                    if tasks.isEmpty {
                        ContentUnavailableView("Nothing to plan", systemImage: "checkmark.circle", description: Text("No open tasks here."))
                            .padding(.top, 30)
                    }
                    ForEach(tasks) { row($0) }
                    #if os(macOS)
                    if !store.snapshot.sortedTemplates.isEmpty {
                        HStack {
                            Text("Templates").font(Theme.sectionTitle).foregroundStyle(.secondary)
                            Spacer()
                        }
                        .padding(.top, 12)
                        ForEach(store.snapshot.sortedTemplates) { template in
                            HStack(spacing: 8) {
                                Image(systemName: template.recurrence == nil ? "doc.on.doc" : "repeat")
                                    .foregroundStyle(.purple)
                                    .frame(width: 26, height: 26)
                                    .background(Color.purple.opacity(0.14), in: RoundedRectangle(cornerRadius: 7, style: .continuous))
                                Text(template.name).font(.system(size: 13, weight: .medium)).lineLimit(1)
                                Spacer(minLength: 0)
                            }
                            .padding(8)
                            .card(cornerRadius: 10)
                            .contentShape(Rectangle())
                            .draggable(DragPayload.template(template.id).text) { DragPreview(title: template.name) }
                            .help("Drag onto the calendar to copy its tasks there, laid out from that time")
                        }
                    }
                    #endif
                }
                .padding(.horizontal, 12)
                .padding(.bottom, 12)
            }
            #if os(macOS)
            Text("Drag a task onto the calendar to set time aside for it.")
                .font(.caption)
                .foregroundStyle(.secondary)
                .padding(12)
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
        let today = DueDate(.now)
        let card = HStack(alignment: .top, spacing: 9) {
            TaskCheckbox(isDone: task.isDone, priority: task.priority, size: 16) {
                Task { await store.setDone(task.id, !task.isDone) }
            }
            .padding(.top, 1)
            VStack(alignment: .leading, spacing: 4) {
                Text(task.title).font(.system(size: 13, weight: .medium)).lineLimit(2)
                HStack(spacing: 6) {
                    if task.priority > 0 {
                        Circle().fill(Theme.priority(task.priority)).frame(width: 6, height: 6)
                        Text(Priority.names[task.priority])
                    }
                    if let minutes = task.minutes {
                        if task.priority > 0 { Text("·") }
                        Text(TaskDetailView.lengthLabel(minutes))
                    }
                    Spacer(minLength: 0)
                    if let due = task.dueDate {
                        HStack(spacing: 3) {
                            Image(systemName: "calendar")
                            Text(due.label(today: today) + (task.dueTime.map { " \($0.label)" } ?? ""))
                        }
                        .foregroundStyle(task.isOverdue(today: today) ? Theme.alert : .secondary)
                    }
                }
                .font(Theme.meta)
                .foregroundStyle(.secondary)
                .lineLimit(1)
            }
        }
        .padding(10)
        .padding(.leading, store.category(task.categoryID) == nil ? 0 : 3)
        .frame(maxWidth: .infinity, alignment: .leading)
        .card(cornerRadius: 10)
        .overlay(alignment: .leading) { CategoryNotch(categoryID: task.categoryID, height: 24).padding(.leading, 4) }
        .contentShape(Rectangle())
        if let pick {
            Button { pick(task) } label: { card }
                .buttonStyle(.plain)
        } else {
            card.draggable(DragPayload.task(task.id).text) { DragPreview(title: task.title) }
        }
    }
}

/// What follows the pointer while dragging a task.
struct DragPreview: View {
    let title: String

    var body: some View {
        Label(title, systemImage: "circle")
            .font(.system(size: 13, weight: .medium))
            .lineLimit(1)
            .padding(.horizontal, 12)
            .padding(.vertical, 8)
            .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 10, style: .continuous))
    }
}
