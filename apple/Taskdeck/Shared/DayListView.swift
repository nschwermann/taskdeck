import SwiftUI
import TaskdeckKit

/// The views by date: Today, Tomorrow, This Week and Upcoming. Each day shows
/// its meetings and time blocks in a card, then the tasks due. Upcoming adds
/// a week strip to jump around with, and the views with several days can add
/// a task to any of them. Today and Tomorrow can be planned with AI.
struct DayListView: View {
    @Environment(TaskdeckStore.self) private var store
    @Environment(AgendaStore.self) private var agenda
    let view: SmartView
    @FocusState private var quickAddFocused: Bool
    /// Days whose schedule is folded away.
    @State private var folded: Set<DueDate> = []
    @State private var overdueFolded = false
    /// The day whose Add Task row is a text field.
    @State private var adding: DueDate?
    /// The day last picked in the week strip.
    @State private var picked: DueDate?
    @State private var jumping: Task<Void, Never>?
    @State private var planning: PlanRequest?

    var body: some View {
        let today = DueDate(.now)
        let plans = store.snapshot.dayPlans(from: first(today), count: dayCount, agenda: agenda.agenda)
        ScrollViewReader { proxy in
            PageScroll {
                PageHeader(symbol: view.symbol, title: view.title, subtitle: subtitle(today)) {
                    if view == .today || view == .tomorrow {
                        Button { planning = PlanRequest(day: first(today)) } label: {
                            Label("Plan my day", systemImage: "sparkles")
                        }
                        .buttonStyle(PillButtonStyle(prominent: true))
                        .help("Let AI lay out the day around your meetings")
                    }
                }
                .padding(.bottom, view == .upcoming ? 8 : 14)
                if view == .upcoming {
                    WeekStrip(today: today, days: dayCount, marked: marked(plans), picked: picked) { day in
                        picked = day
                        jump(to: day, proxy)
                    }
                    .padding(.bottom, 8)
                }
                QuickAddCard(prompt: prompt, defaultDue: view.defaultDue(today: today), focused: $quickAddFocused)
                    .padding(.bottom, 4)
                if let problem = agenda.error ?? agenda.agenda?.calendarError {
                    Label(problem, systemImage: "calendar.badge.exclamationmark")
                        .font(.caption)
                        .foregroundStyle(.orange)
                        .padding(.top, 8)
                }
                if view != .tomorrow { overdue(today) }
                ForEach(plans) { plan in
                    ForEach(rows(for: plan)) { row in content(row, plan, today: today) }
                }
                if view == .upcoming { later(today) }
            }
        }
        .navigationTitle(view.title)
        .hidesWindowTitle()
        .refreshable {
            await store.sync()
            await agenda.load()
        }
        .syncStatusToolbar()
        .focusedSceneValue(\.newTaskAction) { quickAddFocused = true }
        .sheet(item: $planning) { PlannerView(day: $0.day) }
    }

    private func subtitle(_ today: DueDate) -> String? {
        switch view {
        case .today: today.startOfDay().formatted(.dateTime.weekday(.wide).month(.wide).day())
        case .tomorrow: today.adding(days: 1).startOfDay().formatted(.dateTime.weekday(.wide).month(.wide).day())
        default: nil
        }
    }

    /// Scrolls to a day. The list only guesses the height of rows it hasn't
    /// drawn, so a long jump lands some days off; by the next tries the rows
    /// around it have been measured.
    private func jump(to day: DueDate, _ proxy: ScrollViewProxy) {
        jumping?.cancel()
        jumping = Task {
            for _ in 0..<4 {
                proxy.scrollTo(DayRow.header(day).id, anchor: .top)
                try? await Task.sleep(for: .milliseconds(50))
                if Task.isCancelled { return }
            }
        }
    }

    // MARK: Which days

    private func first(_ today: DueDate) -> DueDate { view == .tomorrow ? today.adding(days: 1) : today }

    private var dayCount: Int {
        switch view {
        case .week: 7
        case .upcoming: AgendaStore.days
        default: 1
        }
    }

    private var hasManyDays: Bool { dayCount > 1 }

    private func marked(_ plans: [DayPlan]) -> Set<DueDate> {
        Set(plans.filter { !$0.tasks.isEmpty || !$0.schedule.isEmpty }.map(\.day))
    }

    private var prompt: String {
        switch view {
        case .today, .week: "Add a task due today… (fri at 3pm, every mon, !2)"
        case .tomorrow: "Add a task due tomorrow… (at 3pm, !2, #tag)"
        default: "Add a task… (tomorrow at 3pm, every mon, !2, #tag)"
        }
    }

    // MARK: Rows

    /// One row of a day. Every row gets an id from `ForEach`, so the week
    /// strip can scroll to a day whose rows haven't been drawn yet.
    private enum DayRow: Identifiable {
        case header(DueDate)
        case schedule(DueDate)
        case task(TaskItem)
        case add(DueDate)

        enum ID: Hashable {
            case header(DueDate), schedule(DueDate), task(String), add(DueDate)
        }

        var id: ID {
            switch self {
            case .header(let day): .header(day)
            case .schedule(let day): .schedule(day)
            case .task(let task): .task(task.id)
            case .add(let day): .add(day)
            }
        }
    }

    private func rows(for plan: DayPlan) -> [DayRow] {
        (hasManyDays ? [.header(plan.day)] : [])
            + (plan.schedule.isEmpty ? [] : [.schedule(plan.day)])
            + plan.tasks.map(DayRow.task)
            + (hasManyDays ? [.add(plan.day)] : [])
    }

    @ViewBuilder
    private func content(_ row: DayRow, _ plan: DayPlan, today: DueDate) -> some View {
        switch row {
        case .header(let day):
            DayHeader(day: day, today: today) { agenda.newBlock(on: day) }
                .dropDestination(for: String.self) { items, _ in
                    guard case .task(let id)? = items.lazy.compactMap(DragPayload.init).first, var task = store.task(id) else { return false }
                    task.dueDate = day
                    Task { await store.save(task) }
                    return true
                }
                .id(row.id)
        case .schedule(let day):
            ScheduleBox(items: plan.schedule, isFolded: Binding(
                get: { folded.contains(day) },
                set: { if $0 { folded.insert(day) } else { folded.remove(day) } }
            ))
            .padding(.vertical, 8)
            .id(row.id)
        case .task(let task):
            TaskListRow(task: task, showList: true)
                .id(row.id)
        case .add(let day):
            AddTaskRow(day: day, isAdding: Binding(get: { adding == day }, set: { adding = $0 ? day : nil }))
                .padding(.bottom, 10)
                .id(row.id)
        }
    }

    @ViewBuilder
    private func overdue(_ today: DueDate) -> some View {
        let tasks = store.snapshot.overdue(today: today)
        if !tasks.isEmpty {
            SectionHeader(title: "Overdue", detail: "\(tasks.count)", tint: Theme.alert, isFolded: $overdueFolded) {
                Menu {
                    Button("Today") { move(tasks, to: today) }
                    Button("Tomorrow") { move(tasks, to: today.adding(days: 1)) }
                    Button("Next Week") { move(tasks, to: today.adding(days: 7)) }
                } label: {
                    Text("Reschedule").font(Theme.sectionTitle)
                }
                .menuStyle(.button)
                .buttonStyle(AccentLinkStyle())
                .menuIndicator(.hidden)
                .fixedSize()
                .help("Move every overdue task")
            }
            if !overdueFolded {
                ForEach(tasks) { TaskListRow(task: $0, showList: true) }
            }
            if !hasManyDays {
                SectionHeader(title: view.title, detail: today.startOfDay().formatted(.dateTime.month(.abbreviated).day()))
            }
        }
    }

    /// Moves tasks to a day, keeping their times.
    private func move(_ tasks: [TaskItem], to day: DueDate) {
        Task {
            for var task in tasks {
                task.dueDate = day
                await store.save(task)
            }
        }
    }

    /// Tasks due after the last day shown, so none are missing.
    @ViewBuilder
    private func later(_ today: DueDate) -> some View {
        let tasks = store.snapshot.due(from: today.adding(days: dayCount))
        if !tasks.isEmpty {
            SectionHeader(title: "Later", detail: "\(tasks.count)")
            ForEach(tasks) { TaskListRow(task: $0, showList: true) }
        }
    }
}

/// Something to plan: a day.
struct PlanRequest: Identifiable {
    let day: DueDate
    var id: DueDate { day }
}

/// "Dec 16 · Today · Wednesday" over a hairline, and a button to set time
/// aside that day.
private struct DayHeader: View {
    let day: DueDate
    let today: DueDate
    let newBlock: () -> Void

    var body: some View {
        SectionHeader(title: title, tint: day == today ? .accentColor : .primary) {
            Button(action: newBlock) {
                Label("Set Time Aside", systemImage: "calendar.badge.plus").labelStyle(.iconOnly)
            }
            .buttonStyle(.borderless)
            .foregroundStyle(.secondary)
            .help("Set time aside")
        }
        .padding(.top, 12)
    }

    private var title: String {
        var style = Date.FormatStyle.dateTime.month(.abbreviated).day()
        if day.year != today.year { style = style.year() }
        let date = day.startOfDay().formatted(style)
        let weekday = day.startOfDay().formatted(.dateTime.weekday(.wide))
        if day == today { return "\(date) · Today · \(weekday)" }
        if day == today.adding(days: 1) { return "\(date) · Tomorrow · \(weekday)" }
        return "\(date) · \(weekday)"
    }
}

/// "+ Add task", which turns into a quick-add field for that day.
private struct AddTaskRow: View {
    @Environment(TaskdeckStore.self) private var store
    let day: DueDate
    @Binding var isAdding: Bool
    @FocusState private var focused: Bool
    @State private var text = ""

    var body: some View {
        if isAdding {
            QuickAddField(store: store, text: $text, focused: $focused, prompt: "Add a task for \(dayName)…") { line, listID in
                Task { await store.quickAdd(line, listID: listID, defaultDue: day) }
            }
            .onAppear { focused = true }
            .onChange(of: focused) {
                // Clicking away from an empty field puts the button back.
                if !focused && text.isEmpty { isAdding = false }
            }
            #if os(macOS)
            .onExitCommand {
                text = ""
                isAdding = false
            }
            #endif
        } else {
            Button { isAdding = true } label: {
                HStack(spacing: 10) {
                    Image(systemName: "plus.circle").font(.system(size: 17))
                    Text("Add task").font(Theme.rowTitle)
                }
                .foregroundStyle(.tint)
                .padding(.vertical, 6)
            }
            .buttonStyle(AccentLinkStyle())
            .accessibilityLabel("Add a task for \(dayName)")
        }
    }

    /// "today", "tomorrow", or the day's name or date.
    private var dayName: String {
        let label = day.label()
        return ["Today", "Tomorrow"].contains(label) ? label.lowercased() : label
    }
}
