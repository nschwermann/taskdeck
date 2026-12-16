import SwiftUI
import TaskdeckKit

/// Something already on the day that a plan works around: a meeting, or a
/// block set aside before.
struct PlanFixed: Identifiable {
    let id: String
    let range: Range<Int>
    let title: String
    /// Busy time can't be planned over; free time can.
    let isBusy: Bool
}

/// A proposed plan to rework by hand before it's applied. The day is a
/// timeline: drag a block to a new time, onto another block to swap them, or
/// by its bottom edge to make it longer. Beside it, "Not today" holds what
/// moves to another day and "Unplanned" what's due but has no time; drag
/// tasks between them and the day.
struct PlanBoard: View {
    @Environment(TaskdeckStore.self) private var store
    @Binding var draft: PlanDraft
    let fixed: [PlanFixed]
    /// Minutes after midnight before which nothing is planned (now, today).
    let earliest: Int
    let unplanned: [TaskItem]

    @State private var drag: Drag?
    @State private var resizing: (id: Int, minutes: Int)?
    @State private var grid: CGRect = .zero
    @State private var viewport: CGRect = .zero
    @State private var laterZone: CGRect = .zero
    @State private var unplannedZone: CGRect = .zero

    private nonisolated static let space = "plan-board"
    private static let hourHeight: CGFloat = 52
    private static let gutter: CGFloat = 60
    private static let topPad: CGFloat = 10
    private var perMinute: CGFloat { Self.hourHeight / 60 }

    /// Something being dragged: a block on the day, or a task from the side.
    private struct Drag {
        enum Source: Equatable {
            case block(Int)
            case task(String)
        }

        var source: Source
        var title: String
        var minutes: Int
        var location: CGPoint
        /// How far below the item's top the pointer holds it.
        var grab: CGFloat
    }

    private enum Target: Equatable {
        case slot(Int)
        case swap(Int)
        case later
        case unplanned
        case nowhere
    }

    var body: some View {
        HStack(spacing: 0) {
            timeline
            Rectangle().fill(Theme.hairline).frame(width: 1)
            side.frame(width: 300)
        }
        .coordinateSpace(.named(Self.space))
        .overlay(alignment: .topLeading) { ghost }
    }

    // MARK: The day

    private var hours: Range<Int> {
        let starts = draft.blocks.map(\.start) + fixed.map(\.range.lowerBound)
        let ends = draft.blocks.map(\.range.upperBound) + fixed.map(\.range.upperBound)
        let first = min(7, (starts.min() ?? 7 * 60) / 60)
        let last = max(20, ((ends.max() ?? 0) + 59) / 60)
        return first..<min(last, 24)
    }

    private func y(_ minute: Int) -> CGFloat {
        Self.topPad + CGFloat(minute - hours.lowerBound * 60) * perMinute
    }

    private func minute(atY y: CGFloat) -> Int {
        hours.lowerBound * 60 + Int(((y - grid.minY - Self.topPad) / perMinute).rounded())
    }

    private var timeline: some View {
        ScrollViewReader { proxy in
            ScrollView {
                ZStack(alignment: .topLeading) {
                    hourLines
                    if earliest > hours.lowerBound * 60 {
                        Rectangle()
                            .fill(Color.primary.opacity(0.035))
                            .frame(height: y(min(earliest, hours.upperBound * 60)) - Self.topPad)
                            .padding(.leading, Self.gutter)
                            .offset(y: Self.topPad)
                            .allowsHitTesting(false)
                    }
                    ForEach(fixed) { item in
                        fixedCard(item)
                            .frame(height: max(CGFloat(item.range.count) * perMinute - 2, 14))
                            .padding(.leading, Self.gutter + 2)
                            .padding(.trailing, 16)
                            .offset(y: y(item.range.lowerBound) + 1)
                    }
                    let plan = shown
                    let clashes = plan.clashes(with: fixed.filter(\.isBusy).map { ($0.range, $0.title) })
                    let lanes = Self.lanes(plan.blocks)
                    // Room on the left for a meeting a group of blocks overlaps.
                    let indented = Set(plan.blocks.filter { block in fixed.contains { $0.isBusy && $0.range.overlaps(block.range) } }.compactMap { lanes[$0.id]?.group })
                    ForEach(plan.blocks) { block in
                        let lifted = isLifted(block)
                        let lane = lanes[block.id] ?? (0, 1, 0)
                        let indent: CGFloat = indented.contains(lane.group) ? 56 : 0
                        let width = max((grid.width - Self.gutter - 18 - indent) / CGFloat(lane.count), 40)
                        blockCard(block, lifted: lifted, clash: clashes[block.id])
                            .frame(width: width - (lane.count > 1 ? 3 : 0), height: max(CGFloat(block.minutes) * perMinute - 2, 16))
                            .offset(x: Self.gutter + 2 + indent + CGFloat(lane.index) * width, y: y(block.start) + 1)
                            .zIndex(lifted ? 2 : 1)
                    }
                    if earliest > hours.lowerBound * 60, earliest < hours.upperBound * 60 {
                        nowLine.offset(y: y(earliest) - 4)
                    }
                }
                .frame(height: y(hours.upperBound * 60) + Self.topPad, alignment: .top)
                .onGeometryChange(for: CGRect.self) { $0.frame(in: .named(Self.space)) } action: { grid = $0 }
            }
            .onGeometryChange(for: CGRect.self) { $0.frame(in: .named(Self.space)) } action: { viewport = $0 }
            .onAppear {
                let first = (draft.blocks.map(\.start).min() ?? earliest) / 60 - 1
                if first > hours.lowerBound { proxy.scrollTo(first, anchor: .top) }
            }
        }
    }

    private var hourLines: some View {
        VStack(spacing: 0) {
            ForEach(Array(hours), id: \.self) { hour in
                HStack(alignment: .top, spacing: 8) {
                    Text(hourLabel(hour))
                        .font(.system(size: 10.5, weight: .medium).monospacedDigit())
                        .foregroundStyle(.tertiary)
                        .frame(width: Self.gutter - 8, alignment: .trailing)
                        .offset(y: -6)
                    Rectangle().fill(Theme.hairline).frame(height: 1)
                }
                .frame(height: Self.hourHeight, alignment: .top)
                .id(hour)
            }
        }
        .padding(.top, Self.topPad)
    }

    /// Side-by-side lanes for blocks that overlap: each block's lane, how
    /// many lanes its overlapping group needs, and which group it's in.
    private static func lanes(_ blocks: [PlanDraft.Block]) -> [Int: (index: Int, count: Int, group: Int)] {
        var result: [Int: (index: Int, count: Int, group: Int)] = [:]
        var groups = 0
        var group: [Int] = []
        var groupEnd = Int.min
        var laneEnds: [Int] = []
        func close() {
            for id in group { result[id]?.count = laneEnds.count }
            group = []
            laneEnds = []
            groups += 1
        }
        for block in blocks.sorted(by: { ($0.start, $0.id) < ($1.start, $1.id) }) {
            if block.start >= groupEnd { close() }
            let lane = laneEnds.firstIndex { $0 <= block.start } ?? laneEnds.count
            if lane == laneEnds.count { laneEnds.append(block.range.upperBound) } else { laneEnds[lane] = block.range.upperBound }
            result[block.id] = (lane, 1, groups)
            group.append(block.id)
            groupEnd = max(groupEnd, block.range.upperBound)
        }
        close()
        return result
    }

    private func hourLabel(_ hour: Int) -> String {
        hour == 12 ? "Noon" : (DueTime(hour: hour, minute: 0)?.short(withPeriod: true) ?? "")
    }

    private var nowLine: some View {
        HStack(spacing: 0) {
            Circle().fill(Theme.alert).frame(width: 8, height: 8)
            Rectangle().fill(Theme.alert).frame(height: 1.5)
        }
        .padding(.leading, Self.gutter - 4)
        .allowsHitTesting(false)
    }

    private func fixedCard(_ item: PlanFixed) -> some View {
        HStack(spacing: 5) {
            Image(systemName: item.isBusy ? "lock.fill" : "lock.open").font(.system(size: 9))
            Text(item.title.isEmpty ? "(No title)" : item.title).font(.system(size: 11.5, weight: .semibold)).lineLimit(1)
            Text(rangeLabel(item.range)).font(.system(size: 10.5).monospacedDigit()).lineLimit(1)
        }
        .foregroundStyle(.secondary)
        .padding(.horizontal, 9)
        .padding(.top, item.range.count < 30 ? 0 : 4)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: item.range.count < 30 ? .leading : .topLeading)
        .background {
            ZStack {
                RoundedRectangle(cornerRadius: 7, style: .continuous).fill(Color.gray.opacity(item.isBusy ? 0.16 : 0.07))
                if !item.isBusy { Stripes().stroke(Color.gray.opacity(0.12), lineWidth: 3) }
            }
        }
        .clipShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
        .help(item.isBusy ? "\(item.title), already on your calendar" : "\(item.title), free time that blocks can overlap")
    }

    // MARK: Blocks

    /// The plan as it would be if the drag in progress were dropped now.
    private var shown: PlanDraft {
        guard let drag else { return draft }
        var plan = draft
        let target = target(for: drag)
        if case .slot = target { perform(drag, target, on: &plan) }
        if case .swap = target { perform(drag, target, on: &plan) }
        return plan
    }

    private func isLifted(_ block: PlanDraft.Block) -> Bool {
        switch drag?.source {
        case .block(let id): block.id == id
        case .task(let id): block.taskID == id
        case nil: false
        }
    }

    private func tint(for block: PlanDraft.Block) -> Color {
        guard let task = block.taskID.flatMap(store.task) else { return .teal }
        return store.category(task.categoryID)?.color.color ?? (task.priority > 0 ? Theme.priority(task.priority) : .accentColor)
    }

    private func title(of block: PlanDraft.Block) -> String {
        block.taskID.flatMap(store.task)?.title ?? block.title ?? "Block"
    }

    private func blockCard(_ block: PlanDraft.Block, lifted: Bool, clash: String?) -> some View {
        let tint = tint(for: block)
        let short = block.minutes < 40
        let swapTarget = drag.map { target(for: $0) == .swap(block.id) } ?? false
        let dimmed = drag.map { $0.source == .block(block.id) && [.later, .unplanned, .nowhere].contains(target(for: $0)) } ?? false
        return HStack(alignment: short ? .center : .top, spacing: 6) {
            Button {
                draft.setIncluded(block: block.id, !block.included)
            } label: {
                Image(systemName: block.included ? "checkmark.circle.fill" : "circle")
                    .font(.system(size: short ? 12 : 13))
                    .foregroundStyle(block.included ? tint : .secondary)
            }
            .buttonStyle(.plain)
            .help(block.included ? "Leave this out" : "Include this")
            .accessibilityLabel(block.included ? "Included" : "Left out")
            VStack(alignment: .leading, spacing: 1) {
                if short {
                    HStack(spacing: 5) {
                        Text(title(of: block)).font(.system(size: 12, weight: .semibold)).lineLimit(1)
                        Text(rangeLabel(block.range)).font(.system(size: 10.5).monospacedDigit()).foregroundStyle(.secondary).lineLimit(1)
                    }
                } else {
                    Text(rangeLabel(block.range))
                        .font(.system(size: 10.5, weight: .medium).monospacedDigit())
                        .foregroundStyle(tint)
                        .brightness(0.12)
                    Text(title(of: block)).font(.system(size: 12.5, weight: .semibold)).lineLimit(block.minutes >= 75 ? 2 : 1)
                    if block.minutes >= 60, let reason = block.reason, !reason.isEmpty {
                        Text(reason).font(.system(size: 11)).foregroundStyle(.secondary).lineLimit(block.minutes >= 90 ? 2 : 1)
                    }
                }
            }
            Spacer(minLength: 0)
            if let clash {
                Image(systemName: "exclamationmark.triangle.fill")
                    .font(.system(size: 11))
                    .foregroundStyle(.orange)
                    .help("Overlaps \(clash)")
                    .accessibilityLabel("Overlaps \(clash)")
            }
            if block.taskID == nil {
                Text("New").font(.system(size: 9.5, weight: .bold)).foregroundStyle(.secondary)
                    .padding(.horizontal, 5).padding(.vertical, 1)
                    .background(Theme.raised, in: Capsule())
            }
        }
        .padding(.leading, 9)
        .padding(.trailing, 7)
        .padding(.vertical, short ? 0 : 5)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: short ? .leading : .topLeading)
        .background { blockBackground(tint: tint, included: block.included) }
        .overlay {
            if swapTarget {
                RoundedRectangle(cornerRadius: 7, style: .continuous).strokeBorder(Color.accentColor, lineWidth: 2)
            } else if clash != nil {
                RoundedRectangle(cornerRadius: 7, style: .continuous).strokeBorder(.orange.opacity(0.8), lineWidth: 1.5)
            }
        }
        .overlay(alignment: .topTrailing) {
            if swapTarget {
                Label("Swap", systemImage: "arrow.up.arrow.down")
                    .font(.system(size: 10, weight: .bold))
                    .foregroundStyle(.white)
                    .padding(.horizontal, 6).padding(.vertical, 2)
                    .background(Color.accentColor, in: Capsule())
                    .padding(4)
            }
        }
        .clipShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
        .overlay(alignment: .bottom) { resizeHandle(block) }
        .opacity(dimmed ? 0.3 : block.included ? 1 : 0.6)
        .shadow(color: .black.opacity(lifted && !dimmed ? 0.3 : 0), radius: 10, y: 4)
        .scaleEffect(lifted && !dimmed ? 1.015 : 1)
        .contentShape(Rectangle())
        .gesture(dragging(.block(block.id), title: title(of: block), minutes: block.minutes, top: grid.minY + y(block.start)))
        .contextMenu { blockMenu(block) }
        .help(block.reason ?? "")
        .accessibilityElement(children: .combine)
        .accessibilityLabel("\(title(of: block)), \(rangeLabel(block.range))")
    }

    private func blockBackground(tint: Color, included: Bool) -> some View {
        ZStack(alignment: .leading) {
            Theme.canvas
            if included {
                RoundedRectangle(cornerRadius: 7, style: .continuous).fill(tint.opacity(0.24))
            } else {
                RoundedRectangle(cornerRadius: 7, style: .continuous)
                    .strokeBorder(tint.opacity(0.6), style: StrokeStyle(lineWidth: 1, dash: [4, 3]))
            }
            RoundedRectangle(cornerRadius: 1.5)
                .fill(tint.opacity(included ? 1 : 0.5))
                .frame(width: 3)
                .padding(.vertical, 4)
                .padding(.leading, 3)
        }
    }

    /// The bottom edge, which drags to make the block longer or shorter.
    private func resizeHandle(_ block: PlanDraft.Block) -> some View {
        Color.clear
            .frame(height: 7)
            .contentShape(Rectangle())
            #if os(macOS)
            .pointerStyle(.frameResize(position: .bottom))
            #endif
            .gesture(
                DragGesture(minimumDistance: 1, coordinateSpace: .named(Self.space))
                    .onChanged { value in
                        if resizing?.id != block.id { resizing = (block.id, block.minutes) }
                        let from = resizing?.minutes ?? block.minutes
                        let end = PlanDraft.snapped(block.start + from + Int(value.translation.height / perMinute))
                        draft.resize(block.id, to: end - block.start)
                    }
                    .onEnded { _ in resizing = nil }
            )
            .accessibilityHidden(true)
    }

    @ViewBuilder
    private func blockMenu(_ block: PlanDraft.Block) -> some View {
        Button(block.included ? "Leave Out" : "Include") { draft.setIncluded(block: block.id, !block.included) }
        Menu("Length") {
            ForEach([15, 30, 45, 60, 90, 120], id: \.self) { minutes in
                Button(TaskDetailView.lengthLabel(minutes)) { draft.resize(block.id, to: minutes) }
            }
        }
        Divider()
        if let taskID = block.taskID {
            moveMenu(for: taskID)
            Button("Take Off the Day") { withAnimation { draft.unplan(block.id) } }
        } else {
            Button("Remove", role: .destructive) { withAnimation { draft.unplan(block.id) } }
        }
    }

    // MARK: The side

    private var side: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 20) {
                if !draft.summary.isEmpty {
                    HStack(alignment: .top, spacing: 9) {
                        Image(systemName: "sparkles").foregroundStyle(.tint)
                        Text(draft.summary).font(.system(size: 12.5)).textSelection(.enabled)
                    }
                    .padding(11)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(Color.accentColor.opacity(0.1), in: RoundedRectangle(cornerRadius: 10, style: .continuous))
                }
                zone("Not Today", systemImage: "arrow.turn.down.right", count: draft.moves.count, target: .later, frame: $laterZone) {
                    if draft.moves.isEmpty {
                        hint("Drag a block here to move its task to tomorrow.")
                    }
                    ForEach(draft.moves) { moveRow($0) }
                }
                zone("Unplanned", systemImage: "tray", count: unplanned.count, target: .unplanned, frame: $unplannedZone) {
                    if unplanned.isEmpty {
                        hint("Drag a block here to take it off the day.")
                    }
                    ForEach(unplanned) { unplannedRow($0) }
                }
            }
            .padding(16)
        }
        .background(Theme.sidebar.opacity(0.6))
    }

    private func zone(_ title: String, systemImage: String, count: Int, target: Target, frame: Binding<CGRect>, @ViewBuilder content: () -> some View) -> some View {
        let active = drag.map { self.target(for: $0) == target } ?? false
        return VStack(alignment: .leading, spacing: 7) {
            HStack(spacing: 6) {
                Image(systemName: systemImage).font(.system(size: 11, weight: .semibold)).foregroundStyle(.secondary)
                Text(title).font(Theme.sectionTitle)
                if count > 0 { Text("\(count)").font(.system(size: 11.5)).foregroundStyle(.tertiary) }
            }
            content()
        }
        .padding(8)
        .frame(maxWidth: .infinity, minHeight: 90, alignment: .topLeading)
        .background {
            RoundedRectangle(cornerRadius: 11, style: .continuous)
                .fill(Color.accentColor.opacity(active ? 0.1 : 0))
            RoundedRectangle(cornerRadius: 11, style: .continuous)
                .strokeBorder(Color.accentColor.opacity(active ? 0.7 : 0), style: StrokeStyle(lineWidth: 1.5, dash: [5, 3]))
        }
        .padding(-8)
        .onGeometryChange(for: CGRect.self) { $0.frame(in: .named(Self.space)) } action: { frame.wrappedValue = $0 }
        .animation(.easeOut(duration: 0.12), value: active)
    }

    private func hint(_ text: String) -> some View {
        Text(text)
            .font(.caption)
            .foregroundStyle(.tertiary)
            .frame(maxWidth: .infinity, minHeight: 44)
            .multilineTextAlignment(.center)
            .overlay {
                RoundedRectangle(cornerRadius: 9, style: .continuous)
                    .strokeBorder(Theme.hairline, style: StrokeStyle(lineWidth: 1, dash: [4, 3]))
            }
    }

    private func moveRow(_ move: PlanDraft.Move) -> some View {
        let task = store.task(move.taskID)
        return HStack(alignment: .top, spacing: 8) {
            Button {
                draft.setIncluded(move: move.taskID, !move.included)
            } label: {
                Image(systemName: move.included ? "checkmark.circle.fill" : "circle")
                    .font(.system(size: 14))
                    .foregroundStyle(move.included ? Color.accentColor : .secondary)
            }
            .buttonStyle(.plain)
            .help(move.included ? "Leave this out" : "Include this")
            VStack(alignment: .leading, spacing: 3) {
                Text(task?.title ?? "Task").font(.system(size: 12.5, weight: .medium)).lineLimit(2)
                Menu {
                    moveMenu(for: move.taskID)
                } label: {
                    Text(move.toDate.map { "To \($0.label())" } ?? "To the backlog, no date")
                }
                #if os(macOS)
                .menuStyle(.borderlessButton)
                #endif
                .menuIndicator(.visible)
                .fixedSize()
                .font(.system(size: 11.5))
                .tint(.accentColor)
                if let reason = move.reason, !reason.isEmpty {
                    Text(reason).font(.system(size: 11)).foregroundStyle(.secondary).lineLimit(2)
                }
            }
            Spacer(minLength: 0)
        }
        .padding(.vertical, 8)
        .padding(.horizontal, 9)
        .card(cornerRadius: 9)
        .overlay(alignment: .leading) { CategoryNotch(categoryID: task?.categoryID, height: 18).padding(.leading, -1) }
        .opacity(move.included ? 1 : 0.55)
        .contentShape(Rectangle())
        .gesture(dragging(.task(move.taskID), title: task?.title ?? "Task", minutes: task?.minutes ?? 30, top: nil))
        .contextMenu {
            Button("Plan for \(draft.day.label())") { placeNext(move.taskID) }
            Button("Keep It Where It Is") { withAnimation { draft.keep(move.taskID) } }
        }
    }

    private func unplannedRow(_ task: TaskItem) -> some View {
        HStack(spacing: 8) {
            VStack(alignment: .leading, spacing: 2) {
                Text(task.title).font(.system(size: 12.5, weight: .medium)).lineLimit(2)
                if let meta = meta(task) {
                    Text(meta).font(.system(size: 11)).foregroundStyle(task.dueDate.map { $0 < draft.day } ?? false ? Theme.alert : .secondary)
                }
            }
            Spacer(minLength: 0)
            Button { placeNext(task.id) } label: {
                Image(systemName: "plus").font(.system(size: 11, weight: .bold))
                    .frame(width: 22, height: 22)
                    .background(Theme.raised, in: Circle())
            }
            .buttonStyle(.plain)
            .help("Plan it at the next free time")
            .accessibilityLabel("Plan \(task.title) at the next free time")
        }
        .padding(.vertical, 7)
        .padding(.horizontal, 9)
        .card(cornerRadius: 9)
        .overlay(alignment: .leading) { CategoryNotch(categoryID: task.categoryID, height: 18).padding(.leading, -1) }
        .contentShape(Rectangle())
        .gesture(dragging(.task(task.id), title: task.title, minutes: task.minutes ?? 30, top: nil))
        .contextMenu {
            Button("Plan at the Next Free Time") { placeNext(task.id) }
            moveMenu(for: task.id)
        }
    }

    private func meta(_ task: TaskItem) -> String? {
        var parts: [String] = []
        if let due = task.dueDate { parts.append(due < draft.day ? "Overdue, \(due.label())" : due.label()) }
        if let minutes = task.minutes { parts.append(TaskDetailView.lengthLabel(minutes)) }
        return parts.isEmpty ? nil : parts.joined(separator: " · ")
    }

    /// Days a task can move to, and the backlog.
    @ViewBuilder
    private func moveMenu(for taskID: String) -> some View {
        let day = draft.day
        let monday = (1...7).map { day.adding(days: $0) }.first { Calendar.current.component(.weekday, from: $0.startOfDay()) == 2 }
        let days = [day.adding(days: 1), day.adding(days: 2), monday, day.adding(days: 7)].compactMap(\.self)
        ForEach(Array(Set(days)).sorted(), id: \.self) { date in
            Button("Move to \(date.label())") { withAnimation { draft.moveTask(taskID, to: date) } }
        }
        if store.task(taskID)?.recurrence == nil {
            Button("Move to Backlog (No Date)") { withAnimation { draft.moveTask(taskID, to: nil) } }
        }
    }

    private func placeNext(_ taskID: String) {
        let minutes = store.task(taskID)?.minutes ?? 30
        let busy = fixed.filter(\.isBusy).map(\.range)
        guard let start = draft.firstFreeStart(minutes: minutes, earliest: max(earliest, 9 * 60), fixed: busy) else {
            store.banner = "There's no free time left on \(draft.day.label())."
            return
        }
        withAnimation(.snappy(duration: 0.25)) { _ = draft.place(task: taskID, at: start, minutes: minutes) }
    }

    private func rangeLabel(_ range: Range<Int>) -> String {
        let start = DueTime(minuteOfDay: range.lowerBound) ?? DueTime(hour: 0, minute: 0)!
        return DueTime.rangeLabel(start, DueTime(minuteOfDay: range.upperBound) ?? DueTime(hour: 0, minute: 0)!)
    }

    // MARK: Dragging

    private func dragging(_ source: Drag.Source, title: String, minutes: Int, top: CGFloat?) -> some Gesture {
        DragGesture(minimumDistance: 4, coordinateSpace: .named(Self.space))
            .onChanged { value in
                if drag == nil {
                    let grab = top.map { min(max(value.startLocation.y - $0, 0), CGFloat(minutes) * perMinute) } ?? 10
                    drag = Drag(source: source, title: title, minutes: minutes, location: value.location, grab: grab)
                } else {
                    drag?.location = value.location
                }
            }
            .onEnded { _ in
                guard let drag else { return }
                let target = target(for: drag)
                withAnimation(.snappy(duration: 0.25)) {
                    perform(drag, target, on: &draft)
                    self.drag = nil
                }
            }
    }

    private func target(for drag: Drag) -> Target {
        let point = drag.location
        let isMove = if case .task(let id) = drag.source { draft.moves.contains { $0.taskID == id } } else { false }
        if laterZone.contains(point) {
            if isMove { return .nowhere }
            if case .block(let id) = drag.source, draft.block(id)?.taskID == nil { return .nowhere }
            return .later
        }
        if unplannedZone.contains(point) {
            if case .task = drag.source, !isMove { return .nowhere }
            return .unplanned
        }
        guard viewport.contains(point) else { return .nowhere }
        let pointed = minute(atY: point.y)
        let others = draft.blocks.filter { block in
            if case .block(let id) = drag.source { block.id != id } else { true }
        }
        if let hit = others.first(where: { $0.range.contains(pointed) }) { return .swap(hit.id) }
        var start = PlanDraft.snapped(minute(atY: point.y - drag.grab))
        if earliest > 0 { start = max(start, PlanDraft.snapped(earliest, rounding: .up)) }
        start = min(max(start, hours.lowerBound * 60), hours.upperBound * 60 - drag.minutes)
        return .slot(start)
    }

    private func perform(_ drag: Drag, _ target: Target, on plan: inout PlanDraft) {
        let tomorrow = plan.day.adding(days: 1)
        switch (drag.source, target) {
        case (.block(let id), .slot(let start)): plan.move(id, to: start)
        case (.block(let id), .swap(let other)): plan.swap(id, other)
        case (.block(let id), .later): plan.unplan(id, movingTo: tomorrow)
        case (.block(let id), .unplanned): plan.unplan(id)
        case (.task(let id), .slot(let start)): plan.place(task: id, at: start, minutes: drag.minutes)
        case (.task(let id), .swap(let other)):
            // The task takes the block's place; the block's task goes to Unplanned.
            guard let replaced = plan.block(other) else { return }
            plan.unplan(other)
            plan.place(task: id, at: replaced.start, minutes: drag.minutes)
        case (.task(let id), .later): plan.moveTask(id, to: tomorrow)
        case (.task(let id), .unplanned): plan.keep(id)
        default: break
        }
    }

    /// The card under the pointer while a drag is away from the day.
    @ViewBuilder
    private var ghost: some View {
        if let drag, [.later, .unplanned, .nowhere].contains(target(for: drag)) {
            HStack(spacing: 6) {
                Image(systemName: "line.3.horizontal").font(.system(size: 10)).foregroundStyle(.secondary)
                Text(drag.title).font(.system(size: 12.5, weight: .semibold)).lineLimit(1)
                Text(TaskDetailView.lengthLabel(drag.minutes)).font(.system(size: 11)).foregroundStyle(.secondary)
            }
            .padding(.horizontal, 10)
            .padding(.vertical, 7)
            .frame(maxWidth: 240, alignment: .leading)
            .fixedSize()
            .background(Theme.raised, in: RoundedRectangle(cornerRadius: 8, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: 8, style: .continuous).strokeBorder(Theme.stroke))
            .shadow(color: .black.opacity(0.3), radius: 12, y: 5)
            .offset(x: drag.location.x - 18, y: drag.location.y - 14)
            .allowsHitTesting(false)
        }
    }
}
