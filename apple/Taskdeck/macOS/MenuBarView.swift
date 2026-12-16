import SwiftUI
import TaskdeckKit

/// The menu bar extra: what's on now or next, quick add, then the week's
/// meetings, time blocks and tasks, overdue first.
struct MenuBarView: View {
    @Environment(AppModel.self) private var model
    @Environment(\.openWindow) private var openWindow
    @FocusState private var focused: Bool
    @State private var text = ""
    /// The list's natural height. A scroll view in a menu bar window has
    /// no height of its own and collapses to nothing, so it's sized to this.
    @State private var listHeight: CGFloat = 0

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            if let store = model.store, let agenda = model.agenda {
                if let next = NowNext.pick(agenda: agenda.agenda, tasks: Array(store.snapshot.tasks.values), now: model.now) {
                    NowNextCard(next: next, now: model.now)
                }
                QuickAddField(store: store, text: $text, focused: $focused, prompt: "Add a task… (tomorrow at 3pm, !2)") { line, listID in
                    Task { await store.quickAdd(line, listID: listID) }
                }
                .padding(8)
                .background(.quaternary.opacity(0.5), in: RoundedRectangle(cornerRadius: 8))

                let week = MenuWeek(store: store, agenda: agenda.agenda, now: model.now)
                if week.isEmpty {
                    Text("Nothing on this week.").foregroundStyle(.secondary).frame(maxWidth: .infinity).padding(.vertical, 12)
                } else {
                    ScrollView {
                        week
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { listHeight = $0 }
                    }
                    .frame(height: min(listHeight, 520))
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
        .frame(width: 380)
        .onAppear { focused = true }
    }
}

/// The menu bar's title: what's on now or next, or just the icon.
struct MenuBarLabel: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        if let store = model.store,
           let next = NowNext.pick(agenda: model.agenda?.agenda, tasks: Array(store.snapshot.tasks.values), now: model.now) {
            HStack(spacing: 4) {
                Image(systemName: icon(next))
                Text("\(Self.shorten(next.item.title)) · \(next.countdown(now: model.now))")
            }
        } else {
            Image(systemName: "checklist")
        }
    }

    private func icon(_ next: NowNext) -> String {
        switch next.item {
        case .event(let event): event.joinURL != nil ? "video" : "calendar"
        case .block: "timer"
        case .task: "checklist"
        }
    }

    /// Keeps the menu bar item from crowding out others.
    static func shorten(_ title: String, to limit: Int = 22) -> String {
        let title = title.isEmpty ? "(No title)" : title
        return title.count <= limit ? title : title.prefix(limit - 1).trimmingCharacters(in: .whitespaces) + "…"
    }
}

/// What's on now or about to start, with a button to join a meeting.
private struct NowNextCard: View {
    @Environment(\.openURL) private var openURL
    @Environment(\.openWindow) private var openWindow
    let next: NowNext
    let now: Date

    var body: some View {
        HStack(spacing: 10) {
            RoundedRectangle(cornerRadius: 2).fill(tint).frame(width: 4)
            VStack(alignment: .leading, spacing: 2) {
                Text(isNow ? "NOW" : "NEXT").font(.caption2.bold()).foregroundStyle(.secondary)
                Text(next.item.title.isEmpty ? "(No title)" : next.item.title).font(.headline).lineLimit(2)
                Text(detail).font(.caption).foregroundStyle(.secondary)
            }
            Spacer(minLength: 0)
            if case .event(let event) = next.item, let join = event.joinURL {
                Button { openURL(join) } label: { Label("Join", systemImage: "video.fill") }
                    .buttonStyle(.borderedProminent)
                    .controlSize(.large)
            }
        }
        .fixedSize(horizontal: false, vertical: true)
        .padding(10)
        .background(tint.opacity(0.12), in: RoundedRectangle(cornerRadius: 10))
    }

    private var isNow: Bool { if case .now = next.state { true } else { false } }

    private var tint: Color {
        if case .event(let event) = next.item { return Color(hex: event.color) ?? .accentColor }
        return .accentColor
    }

    /// "9:30 – 10:00 AM · in 8 min"
    private var detail: String {
        let when: String = switch next.item {
        case .event(let event): event.startTime.flatMap { s in event.endTime.map { "\(s.label) – \($0.label)" } } ?? ""
        case .block(let block): block.timeLabel
        case .task(let task): task.dueTime?.label ?? ""
        }
        return "\(when) · \(next.countdown(now: now))"
    }
}

/// Overdue tasks, then each of the next seven days that has anything on it:
/// its meetings and time blocks still to come, then its tasks.
private struct MenuWeek: View {
    let store: TaskdeckStore
    let agenda: Agenda?
    let now: Date

    private var today: DueDate { DueDate(now) }
    private var overdue: [TaskItem] { store.snapshot.overdue(today: today) }

    private var plans: [DayPlan] {
        store.snapshot.dayPlans(from: today, count: 7, agenda: agenda)
            .map { plan in
                var plan = plan
                plan.schedule = plan.schedule.filter { !isOver($0, on: plan.day) }
                return plan
            }
            .filter { !$0.schedule.isEmpty || !$0.tasks.isEmpty }
    }

    var isEmpty: Bool { overdue.isEmpty && plans.isEmpty }

    var body: some View {
        VStack(alignment: .leading, spacing: 5) {
            if !overdue.isEmpty {
                Text("Overdue").font(.caption.bold()).foregroundStyle(.red)
                ForEach(overdue) { TaskRow(task: $0) }
            }
            ForEach(plans) { plan in
                Text(plan.day.label(today: today)).font(.caption.bold()).foregroundStyle(.secondary)
                    .padding(.top, plan.day == plans.first?.day && overdue.isEmpty ? 0 : 6)
                ForEach(plan.schedule) { MenuScheduleRow(item: $0) }
                ForEach(plan.tasks) { TaskRow(task: $0) }
            }
        }
    }

    /// Today's meetings and blocks that have already ended drop off.
    private func isOver(_ item: ScheduleItem, on day: DueDate) -> Bool {
        guard day == today else { return false }
        let minute = DueTime(now).minuteOfDay
        switch item {
        case .event(let event): return !event.isAllDay && (event.minutes(on: day)?.upperBound ?? .max) <= minute
        case .block(let block): return block.range.upperBound <= minute
        }
    }
}

/// A meeting or time block in the menu: its time, a coloured bar, its title,
/// and a join button for a meeting with a call.
private struct MenuScheduleRow: View {
    @Environment(\.openURL) private var openURL
    let item: ScheduleItem

    var body: some View {
        HStack(spacing: 6) {
            Text(time)
                .font(.caption.monospacedDigit())
                .foregroundStyle(.secondary)
                .frame(width: 62, alignment: .leading)
            RoundedRectangle(cornerRadius: 1.5)
                .fill(color.opacity(isSolid ? 1 : 0.2))
                .strokeBorder(color, lineWidth: 1)
                .frame(width: 3, height: 14)
            Text(title).lineLimit(1)
            if case .block(let block) = item, block.isProtected {
                Image(systemName: "lock.fill").imageScale(.small).foregroundStyle(.secondary)
            }
            Spacer(minLength: 0)
            if case .event(let event) = item, let join = event.joinURL {
                Button { openURL(join) } label: { Image(systemName: "video.fill") }
                    .buttonStyle(.borderless)
                    .help("Join the call")
            }
        }
        .contentShape(Rectangle())
        .onTapGesture { if case .event(let event) = item, let link = event.link { openURL(link) } }
    }

    private var title: String { item.title.isEmpty ? "(No title)" : item.title }

    private var time: String {
        switch item {
        case .event(let event): event.startTime?.label ?? "All day"
        case .block(let block): block.start.label
        }
    }

    private var color: Color {
        switch item {
        case .event(let event): Color(hex: event.color) ?? .gray
        case .block: .accentColor
        }
    }

    private var isSolid: Bool {
        switch item {
        case .event(let event): event.isBusy
        case .block(let block): block.isProtected
        }
    }
}
