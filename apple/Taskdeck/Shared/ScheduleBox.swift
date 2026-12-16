import SwiftUI
import TaskdeckKit

/// A day's meetings and time blocks in a box that folds away.
struct ScheduleBox: View {
    @Environment(AgendaStore.self) private var agenda
    let items: [ScheduleItem]
    @Binding var isFolded: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            if isFolded {
                Button { withAnimation(.snappy) { isFolded = false } } label: {
                    HStack(spacing: 6) {
                        Image(systemName: "calendar").foregroundStyle(.tint)
                        Text(summary)
                        Spacer(minLength: 0)
                        Image(systemName: "chevron.down").font(.system(size: 10, weight: .bold))
                    }
                    .font(Theme.meta)
                    .foregroundStyle(.secondary)
                    .padding(.vertical, 3)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityHint("Shows the schedule")
            } else {
                ForEach(items) { item in
                    switch item {
                    case .event(let event): EventRow(event: event)
                    case .block(let block): BlockRow(block: block, clashes: clashes(of: block))
                    }
                }
            }
        }
        .padding(.horizontal, 8)
        .padding(.vertical, 6)
        .card(cornerRadius: 10)
        .overlay(alignment: .topTrailing) {
            if !isFolded {
                Button { withAnimation(.snappy) { isFolded = true } } label: {
                    Image(systemName: "chevron.up")
                        .font(.system(size: 10, weight: .bold))
                        .frame(width: 22, height: 22)
                        .background(Theme.raised, in: RoundedRectangle(cornerRadius: 6))
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .foregroundStyle(.secondary)
                .padding(7)
                .help("Hide the schedule")
            }
        }
    }

    /// "2 events, 1 time block"
    private var summary: String {
        let blocks = items.count { if case .block = $0 { true } else { false } }
        let events = items.count - blocks
        return [
            events == 0 ? nil : events == 1 ? "1 event" : "\(events) events",
            blocks == 0 ? nil : blocks == 1 ? "1 time block" : "\(blocks) time blocks",
        ].compactMap(\.self).joined(separator: ", ")
    }

    private func clashes(of block: BlockOccurrence) -> [String] {
        guard !block.clashes.isEmpty else { return [] }
        return agenda.agenda?.events.filter { block.clashes.contains($0.eventID) }.map(\.title) ?? []
    }
}

/// A meeting. Opens its details.
private struct EventRow: View {
    @Environment(\.openURL) private var openURL
    @Environment(Inspector.self) private var inspector
    let event: CalendarEvent

    var body: some View {
        ScheduleLine(color: Color(hex: event.color) ?? .gray, time: time, title: event.title.isEmpty ? "(No title)" : event.title, isSolid: event.isBusy) {
            if !event.isBusy { Text("Free") }
            if let join = event.joinURL {
                Button { openURL(join) } label: { Label("Join", systemImage: "video.fill").labelStyle(CompactLabelStyle()) }
                    .buttonStyle(PillButtonStyle(prominent: true, small: true))
                    .help("Join the call")
            }
        }
        .onTapGesture { inspector.show(event) }
        .accessibilityAddTraits(.isButton)
        .accessibilityAction(named: "Show Details") { inspector.show(event) }
        .contextMenu {
            Button("Show Details") { inspector.show(event) }
            if let join = event.joinURL { Link("Join Meeting", destination: join) }
            if let link = event.link { Link("Open in Google Calendar", destination: link) }
        }
        .help(event.calendarName)
    }

    private var time: String {
        guard let start = event.startTime, let end = event.endTime else { return "All day" }
        return DueTime.rangeLabel(start, end)
    }
}

/// Time set aside. Opens the editor.
private struct BlockRow: View {
    @Environment(TaskdeckStore.self) private var store
    @Environment(AgendaStore.self) private var agenda
    let block: BlockOccurrence
    /// The meetings booked over it.
    let clashes: [String]

    var body: some View {
        Button(action: edit) {
            ScheduleLine(color: .accentColor, time: DueTime.rangeLabel(block.start, DueTime(minuteOfDay: block.range.upperBound) ?? block.start), title: block.title, isSolid: block.isProtected) {
                Image(systemName: block.isProtected ? "lock.fill" : "lock.open")
                    .accessibilityLabel(block.isProtected ? "Protected" : "Open for bookings")
                if block.repeats { Image(systemName: "repeat").accessibilityLabel("Repeats") }
                if !clashes.isEmpty {
                    Label("Clashes with \(clashes.joined(separator: ", "))", systemImage: "exclamationmark.triangle.fill")
                        .labelStyle(CompactLabelStyle())
                        .foregroundStyle(.orange)
                }
            }
            .opacity(block.isDone ? 0.5 : 1)
        }
        .buttonStyle(.plain)
        .contextMenu {
            Button("Edit…", action: edit)
            if block.repeats {
                Button("Skip This Day") { run { try await agenda.skip(block) } }
            }
            Divider()
            Button(block.repeats ? "Delete Every Day" : "Delete", role: .destructive) { run { try await agenda.delete(block.blockID) } }
        }
        .help(block.isProtected ? "Protected: shows you as busy" : "Open: people can still book this time")
    }

    private func edit() { run { try await agenda.edit(block) } }

    private func run(_ action: @escaping () async throws -> Void) {
        Task {
            do { try await action() } catch { store.banner = error.localizedDescription }
        }
    }
}

/// A coloured bar, the time, the title, and details on the right. The bar
/// is solid for time that's taken and an outline for time that's still free.
private struct ScheduleLine<Details: View>: View {
    let color: Color
    let time: String
    let title: String
    let isSolid: Bool
    @ViewBuilder let details: Details

    var body: some View {
        HStack(spacing: 8) {
            RoundedRectangle(cornerRadius: 1.5)
                .fill(color.opacity(isSolid ? 1 : 0.15))
                .strokeBorder(color, lineWidth: 1)
                .frame(width: 3, height: 16)
            Text(time)
                .font(.system(size: 12.5).monospacedDigit())
                .foregroundStyle(.secondary)
                .frame(minWidth: 92, alignment: .leading)
            Text(title).font(.system(size: 13)).lineLimit(1)
            HStack(spacing: 6) { details }
                .font(Theme.meta)
                .foregroundStyle(.secondary)
                .lineLimit(1)
            Spacer(minLength: 28)
        }
        .padding(.vertical, 5)
        .padding(.horizontal, 4)
        .contentShape(Rectangle())
        .hoverHighlight(cornerRadius: 6, inset: 0)
    }
}

extension BlockOccurrence {
    /// "9:00 AM – 11:00 AM"
    var timeLabel: String {
        "\(start.label) – \(DueTime(minuteOfDay: range.upperBound)?.label ?? "")"
    }
}

extension DueTime {
    /// "6–9 PM", "11:30 AM – 12 PM": shorter than two full times, as a
    /// calendar writes it.
    static func rangeLabel(_ start: DueTime, _ end: DueTime) -> String {
        let morning = { (time: DueTime) in time.minuteOfDay < 12 * 60 }
        // Midnight at the end belongs with the evening before it.
        let sameHalf = morning(start) == (morning(end) && end.minuteOfDay != 0)
        if sameHalf {
            return "\(start.short(withPeriod: false))–\(end.short(withPeriod: true))"
        }
        return "\(start.short(withPeriod: true)) – \(end.short(withPeriod: true))"
    }

    /// "9", "9:30", "9 AM", "9:30 AM".
    func short(withPeriod: Bool) -> String {
        let hour12 = hour % 12 == 0 ? 12 : hour % 12
        let text = minute == 0 ? "\(hour12)" : String(format: "%d:%02d", hour12, minute)
        guard withPeriod else { return text }
        let calendar = Calendar.current
        return text + " " + (hour < 12 ? calendar.amSymbol : calendar.pmSymbol)
    }
}
