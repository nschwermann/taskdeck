import SwiftUI
import TaskdeckKit

/// The hour-by-hour calendar: a week or a day of meetings, time blocks and
/// tasks due at a time.
///
/// - Drag a block or a timed task to another time, or in the week to
///   another day.
/// - Drag a block's bottom edge to change its length.
/// - Drop a task on the grid to set time aside for it there.
/// - Drop one on a day's top row to make it due that day.
///
/// Meetings stay put: Taskdeck only reads them.
struct CalendarView: View {
    @Environment(TaskdeckStore.self) private var store
    @Environment(AgendaStore.self) private var agenda
    #if os(macOS)
    @AppStorage("calendar.mode") private var mode = CalendarMode.week
    @AppStorage("calendar.tray") private var showsTray = true
    #else
    @State private var mode = CalendarMode.day
    @State private var planning = false
    #endif
    @State private var anchor = DueDate(.now)
    @State private var drag: GridDrag?
    /// The width of one day's column, for drags from day to day.
    @State private var columnWidth: CGFloat = 100

    #if os(macOS)
    static let hourHeight: CGFloat = 48
    #else
    static let hourHeight: CGFloat = 56
    #endif
    static let gutter: CGFloat = 52

    var body: some View {
        let days = shownDays
        let range = days.first!...days.last!
        let timelines = store.snapshot.timelines(from: days[0], count: days.count, agenda: agenda.agenda(for: range))
        HStack(spacing: 0) {
            #if os(macOS)
            if showsTray {
                PlanningTray()
                    .frame(width: 270)
                    .background(Theme.sidebar)
                Rectangle().fill(Theme.hairline).frame(width: 1)
            }
            #endif
            VStack(spacing: 0) {
                #if os(macOS)
                topBar
                #endif
                if let problem = agenda.error ?? agenda.agenda?.calendarError {
                    Label(problem, systemImage: "calendar.badge.exclamationmark")
                        .font(.caption)
                        .foregroundStyle(.orange)
                        .padding(6)
                }
                if mode == .month {
                    MonthGrid(month: anchor, timelines: timelines) { day in
                        anchor = day
                        mode = .day
                    } drop: { items, day in
                        dropOnDay(items, day, keepingTime: true)
                    }
                } else {
                    header(days)
                    allDay(timelines)
                    Rectangle().fill(Theme.hairline).frame(height: 1)
                    grid(timelines)
                }
            }
            .background(Theme.canvas)
        }
        .navigationTitle(title)
        #if os(macOS)
        .hidesWindowTitle()
        #else
        .navigationBarTitleDisplayMode(.inline)
        .sheet(isPresented: $planning) {
            NavigationStack {
                PlanningTray { task in
                    planning = false
                    place(task, on: anchor, at: nil)
                }
                .navigationTitle("Plan \(anchor.label())")
                .navigationBarTitleDisplayMode(.inline)
                .toolbar { Button("Done") { planning = false } }
            }
            .presentationDetents([.medium, .large])
        }
        #endif
        .toolbar { toolbar }
        .task(id: range) { await agenda.show(range) }
        .refreshable {
            await store.sync()
            await agenda.load()
        }
        .syncStatusToolbar()
    }

    // MARK: Days

    private var shownDays: [DueDate] {
        switch mode {
        case .day: return [anchor]
        case .week: return (0..<7).map { Self.weekStart(of: anchor).adding(days: $0) }
        case .month: return MonthGrid.days(for: anchor)
        }
    }

    /// The first day of the week `day` is in.
    static func weekStart(of day: DueDate) -> DueDate {
        let calendar = Calendar.current
        let weekday = calendar.component(.weekday, from: day.startOfDay())
        return day.adding(days: -((weekday - calendar.firstWeekday + 7) % 7))
    }

    private var title: String {
        let date = anchor.startOfDay()
        #if os(macOS)
        if mode != .day { return date.formatted(.dateTime.month(.wide).year()) }
        #endif
        return date.formatted(.dateTime.weekday(.abbreviated).month(.abbreviated).day())
    }

    @ToolbarContentBuilder
    private var toolbar: some ToolbarContent {
        #if os(iOS)
        ToolbarItemGroup {
            Button { planning = true } label: { Label("Plan", systemImage: "text.badge.plus") }
            Button { step(-1) } label: { Label("Previous", systemImage: "chevron.left") }
            Button("Today") { anchor = DueDate(.now) }
            Button { step(1) } label: { Label("Next", systemImage: "chevron.right") }
        }
        #else
        ToolbarItem { EmptyView() }
        #endif
    }

    #if os(macOS)
    @State private var planningDay: PlanRequest?

    /// The month, the controls to move around, and the planner.
    private var topBar: some View {
        HStack(spacing: 10) {
            Button { showsTray.toggle() } label: {
                Image(systemName: "sidebar.left")
                    .frame(width: 26, height: 24)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.borderless)
            .help(showsTray ? "Hide the tasks to plan" : "Show tasks to drag onto the calendar")
            Text(anchor.startOfDay().formatted(.dateTime.month(.wide)))
                .font(.system(size: 22, weight: .bold))
            + Text(" " + anchor.startOfDay().formatted(.dateTime.year()))
                .font(.system(size: 22, weight: .bold))
                .foregroundStyle(.tint)
            Spacer(minLength: 10)
            Picker("View", selection: $mode) {
                Text("Day").tag(CalendarMode.day)
                Text("Week").tag(CalendarMode.week)
                #if os(macOS)
                Text("Month").tag(CalendarMode.month)
                #endif
            }
            .pickerStyle(.segmented)
            .labelsHidden()
            .fixedSize()
            HStack(spacing: 0) {
                Button { step(-1) } label: { Image(systemName: "chevron.left").frame(width: 26, height: 22) }
                    .help(mode == .month ? "Previous month" : mode == .week ? "Previous week" : "Previous day")
                Rectangle().fill(Theme.stroke).frame(width: 1, height: 14)
                Button("Today") { anchor = DueDate(.now) }
                    .font(.system(size: 12.5, weight: .semibold))
                    .padding(.horizontal, 10)
                Rectangle().fill(Theme.stroke).frame(width: 1, height: 14)
                Button { step(1) } label: { Image(systemName: "chevron.right").frame(width: 26, height: 22) }
                    .help(mode == .month ? "Next month" : mode == .week ? "Next week" : "Next day")
            }
            .buttonStyle(.borderless)
            .padding(.vertical, 3)
            .card(cornerRadius: 8, fill: .clear)
            Button { planningDay = PlanRequest(day: mode == .day ? anchor : max(anchor, DueDate(.now))) } label: {
                Label("Planner", systemImage: "sparkles")
            }
            .buttonStyle(PillButtonStyle(prominent: true))
            .help("Let AI lay out the day around your meetings")
        }
        .padding(.horizontal, 18)
        .padding(.top, 14)
        .padding(.bottom, 8)
        .sheet(item: $planningDay) { PlannerView(day: $0.day) }
    }
    #endif

    private func step(_ direction: Int) {
        switch mode {
        case .day: anchor = anchor.adding(days: direction)
        case .week: anchor = anchor.adding(days: direction * 7)
        case .month:
            let moved = Calendar.current.date(byAdding: .month, value: direction, to: anchor.startOfDay()) ?? anchor.startOfDay()
            anchor = DueDate(moved)
        }
    }

    // MARK: Top rows

    private func header(_ days: [DueDate]) -> some View {
        let today = DueDate(.now)
        return HStack(spacing: 0) {
            Color.clear.frame(width: Self.gutter, height: 1)
            ForEach(days, id: \.self) { day in
                Button {
                    anchor = day
                    mode = .day
                } label: {
                    VStack(spacing: 2) {
                        Text(day.startOfDay().formatted(.dateTime.weekday(mode == .day ? .wide : .abbreviated)).uppercased())
                            .font(.system(size: 10.5, weight: .semibold))
                            .foregroundStyle(day == today ? AnyShapeStyle(.tint) : AnyShapeStyle(.secondary))
                        Text(String(day.day))
                            .font(.system(size: 17, weight: day == today ? .bold : .medium).monospacedDigit())
                            .foregroundStyle(day == today ? AnyShapeStyle(.white) : day < today ? AnyShapeStyle(.secondary) : AnyShapeStyle(.primary))
                            .frame(minWidth: 28, minHeight: 28)
                            .background { if day == today { Circle().fill(.tint) } }
                    }
                    .frame(maxWidth: .infinity)
                    .padding(.vertical, 6)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .allowsHitTesting(mode == .week)
                .help("Show this day")
            }
        }
    }

    /// All-day events and the tasks due each day that have no time yet.
    private func allDay(_ timelines: [DayTimeline]) -> some View {
        HStack(alignment: .top, spacing: 0) {
            Text("ALL-DAY")
                .font(.system(size: 9, weight: .semibold))
                .foregroundStyle(.secondary)
                .frame(width: Self.gutter, alignment: .trailing)
                .padding(.trailing, 4)
                .padding(.top, 4)
            ForEach(timelines, id: \.day) { timeline in
                AllDayCell(timeline: timeline, compact: mode == .week)
                    .frame(maxWidth: .infinity, alignment: .topLeading)
                    .dropDestination(for: String.self) { items, _ in
                        dropOnDay(items, timeline.day)
                    }
            }
        }
        .padding(.vertical, 3)
    }

    // MARK: The grid

    private func grid(_ timelines: [DayTimeline]) -> some View {
        ScrollViewReader { proxy in
            ScrollView {
                HStack(alignment: .top, spacing: 0) {
                    HourGutter(hourHeight: Self.hourHeight)
                        .frame(width: Self.gutter)
                    ForEach(timelines, id: \.day) { timeline in
                        DayColumn(
                            timeline: timeline, hourHeight: Self.hourHeight, columnWidth: columnWidth,
                            dragsAcrossDays: mode == .week, drag: $drag,
                            finish: finish, drop: { items, minute in drop(items, on: timeline.day, at: minute) }
                        )
                        .frame(maxWidth: .infinity)
                        .overlay(alignment: .leading) { Rectangle().fill(Theme.hairline).frame(width: 1) }
                    }
                }
                .frame(height: 24 * Self.hourHeight)
                .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { width in
                    columnWidth = max(1, (width - Self.gutter) / CGFloat(max(1, timelines.count)))
                }
            }
            .onAppear {
                let now = DueTime(.now).hour
                proxy.scrollTo(HourGutter.anchor(max(0, min(now - 1, 8))), anchor: .top)
            }
        }
    }

    // MARK: Actions

    /// Applies a finished drag of a block or timed task.
    private func finish(_ drag: GridDrag, _ placed: PlacedItem, on day: DueDate) {
        let minutes = drag.minuteDelta(hourHeight: Self.hourHeight)
        let days = mode == .week ? drag.dayDelta(columnWidth: columnWidth) : 0
        switch placed.item {
        case .block(let block):
            let start: Int, length: Int
            switch drag.kind {
            case .move:
                length = block.minutes
                start = min(max(0, block.start.minuteOfDay + minutes), DueTime.minutesPerDay - length)
            case .resize:
                start = block.start.minuteOfDay
                length = min(max(15, block.minutes + minutes), DueTime.minutesPerDay - start)
            }
            let target = drag.kind == .move ? block.date.adding(days: days) : block.date
            run { try await agenda.move(block, to: target, start: DueTime(minuteOfDay: start)!, minutes: length) }
        case .task(let task):
            guard drag.kind == .move, let time = task.dueTime else { return }
            var edited = task
            let start = min(max(0, time.minuteOfDay + minutes), DueTime.minutesPerDay - 15)
            edited.dueDate = day.adding(days: days)
            edited.dueTime = DueTime(minuteOfDay: start)
            Task { await store.save(edited) }
        case .event:
            return
        }
    }

    /// A task dropped on the grid gets time set aside there. One that was
    /// undated or overdue also becomes due that day.
    private func drop(_ items: [String], on day: DueDate, at minute: Int) -> Bool {
        guard let payload = items.lazy.compactMap(DragPayload.init).first else { return false }
        switch payload {
        case .task(let id):
            guard let task = store.task(id) else { return false }
            place(task, on: day, at: DueTime(minuteOfDay: minute))
            return true
        case .template(let id):
            guard store.list(id)?.isTemplate == true else { return false }
            apply(template: id, on: day, at: DueTime(minuteOfDay: minute))
            return true
        }
    }

    private func place(_ task: TaskItem, on day: DueDate, at start: DueTime?) {
        if task.dueDate.map({ $0 < day }) ?? true {
            var edited = task
            edited.dueDate = day
            Task { await store.save(edited) }
        }
        run { try await agenda.schedule(task, on: day, at: start, minutes: task.minutes ?? 60) }
    }

    /// Copies a template onto a day, its tasks laid out from `start` if given.
    private func apply(template id: String, on day: DueDate, at start: DueTime?) {
        Task {
            if await store.apply(template: id, on: day, at: start) != nil { await agenda.load() }
        }
    }

    /// A task dropped on a day's top row becomes due that day, with no time;
    /// a template there copies its tasks to the day without blocks.
    private func dropOnDay(_ items: [String], _ day: DueDate, keepingTime: Bool = false) -> Bool {
        let payload = items.lazy.compactMap(DragPayload.init).first
        if case .template(let id)? = payload, store.list(id)?.isTemplate == true {
            apply(template: id, on: day, at: nil)
            return true
        }
        guard case .task(let id)? = payload, var task = store.task(id) else { return false }
        task.dueDate = day
        if !keepingTime { task.dueTime = nil }
        let edited = task
        Task { await store.save(edited) }
        return true
    }

    private func run(_ action: @escaping () async throws -> Void) {
        Task {
            do { try await action() } catch { store.banner = error.localizedDescription }
        }
    }
}

enum CalendarMode: String {
    case day, week, month
}

/// A drag under way on the grid.
struct GridDrag: Equatable {
    enum Kind { case move, resize }
    var itemID: String
    var kind: Kind
    var translation: CGSize

    /// The minutes moved, in quarter hours.
    func minuteDelta(hourHeight: CGFloat) -> Int {
        Int((translation.height / hourHeight * 4).rounded()) * 15
    }

    /// The days moved, by whole columns.
    func dayDelta(columnWidth: CGFloat) -> Int {
        Int((translation.width / max(1, columnWidth)).rounded())
    }
}

/// The hour labels down the left.
private struct HourGutter: View {
    let hourHeight: CGFloat

    static func anchor(_ hour: Int) -> String { "hour-\(hour)" }

    var body: some View {
        VStack(spacing: 0) {
            ForEach(0..<24, id: \.self) { hour in
                Text(hour == 0 ? "" : DueDate(.now).at(DueTime(hour: hour, minute: 0)!).formatted(.dateTime.hour()))
                    .font(.caption2)
                    .foregroundStyle(.secondary)
                    .frame(maxWidth: .infinity, alignment: .trailing)
                    .padding(.trailing, 6)
                    .offset(y: -6)
                    .frame(height: hourHeight, alignment: .top)
                    .id(Self.anchor(hour))
            }
        }
    }
}

/// One day of the grid: hour lines, the items, and the time now.
private struct DayColumn: View {
    @Environment(AgendaStore.self) private var agenda
    let timeline: DayTimeline
    let hourHeight: CGFloat
    let columnWidth: CGFloat
    let dragsAcrossDays: Bool
    @Binding var drag: GridDrag?
    let finish: (GridDrag, PlacedItem, DueDate) -> Void
    let drop: ([String], Int) -> Bool
    @State private var dropTarget: CGFloat?
    /// The time being marked out by dragging over an empty part of the day.
    @State private var sweeping: Range<Int>?

    private var perMinute: CGFloat { hourHeight / 60 }

    /// Dragging down an empty part of the day marks out a block, then opens
    /// the editor with it.
    private var sweep: some Gesture {
        DragGesture(minimumDistance: 6, coordinateSpace: .local)
            .onChanged { value in
                let a = minute(at: value.startLocation.y), b = minute(at: value.location.y)
                sweeping = min(a, b)..<max(a, b) + 15
            }
            .onEnded { _ in
                guard let range = sweeping else { return }
                sweeping = nil
                agenda.editing = BlockRequest(block: nil, occurrence: nil, draft: BlockDraft(
                    date: timeline.day, start: DueTime(minuteOfDay: range.lowerBound)!, minutes: range.count
                ))
            }
    }

    private func span(_ range: Range<Int>) -> String {
        let label = { (minute: Int) in DueTime(minuteOfDay: minute).map(\.label) ?? "" }
        return "\(label(range.lowerBound)) – \(range.upperBound >= DueTime.minutesPerDay ? "midnight" : label(range.upperBound))"
    }

    var body: some View {
        GeometryReader { geometry in
            ZStack(alignment: .topLeading) {
                lines
                    .contentShape(Rectangle())
                    .onTapGesture(coordinateSpace: .local) { location in
                        let start = Int(location.y / perMinute) / 30 * 30
                        let begins = DueTime(minuteOfDay: min(start, DueTime.minutesPerDay - 60))!
                        agenda.editing = BlockRequest(block: nil, occurrence: nil, draft: BlockDraft(date: timeline.day, start: begins))
                    }
                    #if os(macOS)
                    .gesture(sweep)
                    #endif
                if let sweeping {
                    RoundedRectangle(cornerRadius: 7, style: .continuous)
                        .fill(Color.accentColor.opacity(0.22))
                        .strokeBorder(Color.accentColor.opacity(0.8), style: StrokeStyle(lineWidth: 1, dash: [4, 3]))
                        .overlay(alignment: .topLeading) {
                            Text(span(sweeping)).font(.caption.weight(.semibold)).foregroundStyle(.tint).padding(6)
                        }
                        .frame(width: geometry.size.width - 4, height: CGFloat(sweeping.count) * perMinute)
                        .offset(x: 2, y: CGFloat(sweeping.lowerBound) * perMinute)
                        .allowsHitTesting(false)
                }
                if let dropTarget {
                    RoundedRectangle(cornerRadius: 7, style: .continuous)
                        .fill(Color.accentColor.opacity(0.18))
                        .strokeBorder(Color.accentColor.opacity(0.6), style: StrokeStyle(lineWidth: 1, dash: [4, 3]))
                        .frame(width: geometry.size.width - 4, height: hourHeight)
                        .offset(x: 2, y: dropTarget)
                        .allowsHitTesting(false)
                }
                ForEach(timeline.placed) { placed in
                    item(placed, width: geometry.size.width)
                }
                if timeline.day == DueDate(.now) { NowLine(perMinute: perMinute) }
            }
            .onDrop(of: [.plainText], delegate: GridDropDelegate(
                hover: { y in dropTarget = y.map { CGFloat(minute(at: $0)) * perMinute } },
                perform: { text, y in drop([text], minute(at: y)) }
            ))
        }
    }

    /// The quarter hour at a height in the column.
    private func minute(at y: CGFloat) -> Int {
        min(max(0, Int(y / perMinute) / 15 * 15), DueTime.minutesPerDay - 15)
    }

    private var lines: some View {
        Canvas { context, size in
            for hour in 0..<24 {
                let y = CGFloat(hour) * hourHeight
                context.stroke(Path { $0.move(to: CGPoint(x: 0, y: y)); $0.addLine(to: CGPoint(x: size.width, y: y)) },
                               with: .color(.primary.opacity(0.07)), lineWidth: 1)
            }
        }
    }

    private func item(_ placed: PlacedItem, width: CGFloat) -> some View {
        let slot = width / CGFloat(placed.columns)
        let active = drag?.itemID == placed.id ? drag : nil
        let start = CGFloat(placed.minutes.lowerBound) * perMinute
        var height = max(CGFloat(placed.minutes.count) * perMinute - 1, 16)
        var offset = CGSize(width: slot * CGFloat(placed.column) + 1, height: start)
        if let active {
            let minutes = active.minuteDelta(hourHeight: hourHeight)
            switch active.kind {
            case .move:
                offset.height = CGFloat(min(max(0, placed.minutes.lowerBound + minutes), DueTime.minutesPerDay - placed.minutes.count)) * perMinute
                if dragsAcrossDays { offset.width += CGFloat(active.dayDelta(columnWidth: columnWidth)) * columnWidth }
            case .resize:
                height = max(CGFloat(placed.minutes.count + minutes), 15) * perMinute - 1
            }
        }
        return TimelineBox(placed: placed, isDragging: active != nil, preview: active.map { preview($0, placed) })
            .frame(width: max(slot - 2, 10), height: height)
            .overlay(alignment: .bottom) {
                if case .block = placed.item { resizeHandle(placed) }
            }
            .gesture(moveGesture(placed))
            .offset(offset)
            .zIndex(active != nil ? 1 : 0)
    }

    /// The times a drag would land on, shown while dragging.
    private func preview(_ drag: GridDrag, _ placed: PlacedItem) -> String {
        let minutes = drag.minuteDelta(hourHeight: hourHeight)
        let start: Int, end: Int
        switch drag.kind {
        case .move:
            start = min(max(0, placed.minutes.lowerBound + minutes), DueTime.minutesPerDay - placed.minutes.count)
            end = start + placed.minutes.count
        case .resize:
            start = placed.minutes.lowerBound
            end = min(max(start + 15, placed.minutes.upperBound + minutes), DueTime.minutesPerDay)
        }
        let label = { (minute: Int) in DueTime(minuteOfDay: minute).map(\.label) ?? "12:00 AM" }
        return "\(label(start)) – \(label(end))"
    }

    private func moveGesture(_ placed: PlacedItem) -> some Gesture {
        let movable: Bool = switch placed.item {
        case .event: false
        case .block, .task: true
        }
        #if os(iOS)
        return LongPressGesture(minimumDuration: 0.3)
            .sequenced(before: DragGesture(minimumDistance: 0, coordinateSpace: .global))
            .onChanged { value in
                guard movable, case .second(true, let drag?) = value else { return }
                self.drag = GridDrag(itemID: placed.id, kind: .move, translation: drag.translation)
            }
            .onEnded { value in
                guard movable, case .second(true, let drag?) = value else { self.drag = nil; return }
                finish(GridDrag(itemID: placed.id, kind: .move, translation: drag.translation), placed, timeline.day)
                self.drag = nil
            }
        #else
        return DragGesture(minimumDistance: 4, coordinateSpace: .global)
            .onChanged { value in
                guard movable else { return }
                drag = GridDrag(itemID: placed.id, kind: .move, translation: value.translation)
            }
            .onEnded { value in
                guard movable else { return }
                finish(GridDrag(itemID: placed.id, kind: .move, translation: value.translation), placed, timeline.day)
                drag = nil
            }
        #endif
    }

    private func resizeHandle(_ placed: PlacedItem) -> some View {
        Color.clear
            .frame(height: 8)
            .frame(maxWidth: .infinity)
            .contentShape(Rectangle())
            #if os(macOS)
            .pointerStyle(.frameResize(position: .bottom))
            #endif
            .gesture(
                DragGesture(minimumDistance: 1, coordinateSpace: .global)
                    .onChanged { value in
                        drag = GridDrag(itemID: placed.id, kind: .resize, translation: value.translation)
                    }
                    .onEnded { value in
                        finish(GridDrag(itemID: placed.id, kind: .resize, translation: value.translation), placed, timeline.day)
                        drag = nil
                    }
            )
            .accessibilityHidden(true)
    }
}

/// Takes a task dropped on a day's grid, and follows it while it hovers to
/// show where it would land.
private struct GridDropDelegate: DropDelegate {
    let hover: (CGFloat?) -> Void
    let perform: (String, CGFloat) -> Bool

    func validateDrop(info: DropInfo) -> Bool { info.hasItemsConforming(to: [.plainText]) }

    func dropUpdated(info: DropInfo) -> DropProposal? {
        hover(info.location.y)
        return DropProposal(operation: .copy)
    }

    func dropExited(info: DropInfo) { hover(nil) }

    func performDrop(info: DropInfo) -> Bool {
        hover(nil)
        guard let provider = info.itemProviders(for: [.plainText]).first else { return false }
        let y = info.location.y
        _ = provider.loadObject(ofClass: String.self) { text, _ in
            guard let text else { return }
            Task { @MainActor in _ = perform(text, y) }
        }
        return true
    }
}

/// A coral line at the time now.
private struct NowLine: View {
    let perMinute: CGFloat

    var body: some View {
        TimelineView(.everyMinute) { context in
            let minute = DueTime(context.date).minuteOfDay
            HStack(spacing: 0) {
                Circle().fill(Theme.alert).frame(width: 9, height: 9)
                Rectangle().fill(Theme.alert).frame(height: 2)
            }
            .shadow(color: Theme.alert.opacity(0.4), radius: 3)
            .offset(x: -4.5, y: CGFloat(minute) * perMinute - 4.5)
            .allowsHitTesting(false)
        }
    }
}
