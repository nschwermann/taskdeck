import SwiftUI
import TaskdeckKit

/// A month on a grid of weeks: each day's meetings, time blocks and tasks as
/// chips. Click a day to open it; drop a task on a day to make it due then.
struct MonthGrid: View {
    let month: DueDate
    let timelines: [DayTimeline]
    let open: (DueDate) -> Void
    let drop: ([String], DueDate) -> Bool

    /// Every day on the grid: whole weeks from the one the month starts in,
    /// five or six of them.
    static func days(for month: DueDate) -> [DueDate] {
        let first = DueDate(year: month.year, month: month.month, day: 1) ?? month
        let start = CalendarView.weekStart(of: first)
        let length = Calendar.current.range(of: .day, in: .month, for: first.startOfDay())?.count ?? 30
        let lead = Calendar.current.dateComponents([.day], from: start.startOfDay(), to: first.startOfDay()).day ?? 0
        let weeks = (lead + length + 6) / 7
        return (0..<(weeks * 7)).map { start.adding(days: $0) }
    }

    var body: some View {
        let weeks = stride(from: 0, to: timelines.count, by: 7).map { Array(timelines[$0..<min($0 + 7, timelines.count)]) }
        VStack(spacing: 0) {
            HStack(spacing: 0) {
                ForEach(weeks.first ?? [], id: \.day) { timeline in
                    Text(timeline.day.startOfDay().formatted(.dateTime.weekday(.abbreviated)).uppercased())
                        .font(.system(size: 10.5, weight: .semibold))
                        .foregroundStyle(.secondary)
                        .frame(maxWidth: .infinity)
                }
            }
            .padding(.vertical, 8)
            Rectangle().fill(Theme.hairline).frame(height: 1)
            GeometryReader { geometry in
                let rowHeight = geometry.size.height / CGFloat(max(weeks.count, 1))
                VStack(spacing: 0) {
                    ForEach(weeks.indices, id: \.self) { index in
                        HStack(spacing: 0) {
                            ForEach(weeks[index], id: \.day) { timeline in
                                MonthCell(timeline: timeline, inMonth: timeline.day.month == month.month, height: rowHeight, open: open)
                                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                                    .overlay(alignment: .leading) { Rectangle().fill(Theme.hairline).frame(width: 1) }
                                    .dropDestination(for: String.self) { items, _ in drop(items, timeline.day) }
                            }
                        }
                        .frame(height: rowHeight)
                        .overlay(alignment: .bottom) { Rectangle().fill(Theme.hairline).frame(height: 1) }
                    }
                }
            }
        }
    }
}

/// One day of the month: its date, then as many chips as fit.
private struct MonthCell: View {
    @Environment(TaskdeckStore.self) private var store
    @Environment(Inspector.self) private var inspector
    let timeline: DayTimeline
    let inMonth: Bool
    let height: CGFloat
    let open: (DueDate) -> Void
    @State private var showsAll = false
    @State private var hovering = false

    private static let chipHeight: CGFloat = 19

    var body: some View {
        let chips = self.chips
        let room = max(0, Int((height - 32) / (Self.chipHeight + 2)))
        let shown = chips.count > room ? max(room - 1, 0) : chips.count
        VStack(alignment: .leading, spacing: 2) {
            HStack {
                Spacer()
                Text(String(timeline.day.day))
                    .font(.system(size: 12.5, weight: isToday ? .bold : .medium).monospacedDigit())
                    .foregroundStyle(isToday ? AnyShapeStyle(.white) : inMonth ? AnyShapeStyle(.primary) : AnyShapeStyle(.tertiary))
                    .frame(minWidth: 22, minHeight: 22)
                    .background { if isToday { Circle().fill(.tint) } }
            }
            ForEach(chips.prefix(shown)) { chip($0) }
            if chips.count > shown {
                Button("\(chips.count - shown) more") { showsAll = true }
                    .buttonStyle(.plain)
                    .font(.system(size: 10.5, weight: .semibold))
                    .foregroundStyle(.secondary)
                    .padding(.leading, 4)
                    .popover(isPresented: $showsAll) {
                        VStack(alignment: .leading, spacing: 3) {
                            Text(timeline.day.startOfDay().formatted(.dateTime.weekday(.wide).month(.abbreviated).day()))
                                .font(Theme.sectionTitle)
                                .padding(.bottom, 4)
                            ForEach(chips) { chip($0) }
                        }
                        .padding(12)
                        .frame(width: 240)
                    }
            }
            Spacer(minLength: 0)
        }
        .padding(4)
        .background(hovering ? Color.primary.opacity(0.03) : inMonth ? Color.clear : Color.primary.opacity(0.015))
        .contentShape(Rectangle())
        .onHover { hovering = $0 }
        .onTapGesture(count: 2) { open(timeline.day) }
        .help("Double-click to open this day")
    }

    private var isToday: Bool { timeline.day == DueDate(.now) }

    private enum Chip: Identifiable {
        case event(CalendarEvent)
        case block(BlockOccurrence)
        case task(TaskItem)

        var id: String {
            switch self {
            case .event(let event): "e/\(event.id)"
            case .block(let block): "b/\(block.id)"
            case .task(let task): "t/\(task.id)"
            }
        }
    }

    /// All-day events, then the timed items in order, then tasks with no time.
    private var chips: [Chip] {
        var chips = timeline.allDay.map(Chip.event)
        for placed in timeline.placed {
            switch placed.item {
            case .event(let event): chips.append(.event(event))
            case .block(let block): chips.append(.block(block))
            case .task(let task): chips.append(.task(task))
            }
        }
        return chips + timeline.unscheduled.map(Chip.task)
    }

    @ViewBuilder
    private func chip(_ chip: Chip) -> some View {
        switch chip {
        case .event(let event):
            let tint = Color(hex: event.color) ?? .gray
            line(tint: tint, filled: event.isAllDay, time: event.startTime, title: event.title.isEmpty ? "(No title)" : event.title)
                .onTapGesture { inspector.show(event) }
        case .block(let block):
            line(tint: .accentColor, filled: false, time: block.start, title: block.title)
                .opacity(block.isDone ? 0.5 : 1)
        case .task(let task):
            HStack(spacing: 4) {
                TaskCheckbox(isDone: task.isDone, priority: task.priority, size: 10) {
                    Task { await store.setDone(task.id, !task.isDone) }
                }
                if let time = task.dueTime {
                    Text(time.short(withPeriod: false)).foregroundStyle(.secondary).monospacedDigit()
                }
                Text(task.title).lineLimit(1)
                Spacer(minLength: 0)
            }
            .font(.system(size: 11, weight: .medium))
            .padding(.horizontal, 4)
            .frame(height: Self.chipHeight)
            .background(Theme.surface, in: RoundedRectangle(cornerRadius: 4, style: .continuous))
            .overlay(alignment: .leading) { CategoryNotch(categoryID: task.categoryID, height: 11).padding(.leading, -1) }
            .contentShape(Rectangle())
            .onTapGesture { inspector.show(task: task.id) }
            .draggable(DragPayload.task(task.id).text) { DragPreview(title: task.title) }
        }
    }

    private func line(tint: Color, filled: Bool, time: DueTime?, title: String) -> some View {
        HStack(spacing: 4) {
            if filled {
                Text(title).lineLimit(1)
            } else {
                Circle().fill(tint).frame(width: 6, height: 6)
                if let time { Text(time.short(withPeriod: false)).foregroundStyle(.secondary).monospacedDigit() }
                Text(title).lineLimit(1)
            }
            Spacer(minLength: 0)
        }
        .font(.system(size: 11, weight: filled ? .semibold : .medium))
        .padding(.horizontal, 4)
        .frame(height: Self.chipHeight)
        .background(filled ? tint.opacity(0.3) : .clear, in: RoundedRectangle(cornerRadius: 4, style: .continuous))
        .contentShape(Rectangle())
    }
}
