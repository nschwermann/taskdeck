import SwiftUI
import TaskdeckKit

/// A day's meetings and time blocks in a box that folds away.
struct ScheduleBox: View {
    @Environment(AgendaStore.self) private var agenda
    let items: [ScheduleItem]
    @Binding var isFolded: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            Button { withAnimation(.snappy) { isFolded.toggle() } } label: {
                HStack(spacing: 5) {
                    Image(systemName: "chevron.right").imageScale(.small).rotationEffect(.degrees(isFolded ? 0 : 90))
                    Text(summary)
                    Spacer(minLength: 0)
                }
                .font(.caption)
                .foregroundStyle(.secondary)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityHint(isFolded ? "Shows the schedule" : "Hides the schedule")
            if !isFolded {
                ForEach(items) { item in
                    switch item {
                    case .event(let event): EventRow(event: event)
                    case .block(let block): BlockRow(block: block, clashes: clashes(of: block))
                    }
                }
            }
        }
        .padding(10)
        .background(.quaternary.opacity(0.4), in: RoundedRectangle(cornerRadius: 8))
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

/// A meeting. Opens in Google Calendar.
private struct EventRow: View {
    @Environment(\.openURL) private var openURL
    let event: CalendarEvent

    var body: some View {
        Button { if let link = event.link { openURL(link) } } label: {
            ScheduleLine(color: Color(hex: event.color) ?? .gray, title: event.title.isEmpty ? "(No title)" : event.title, isSolid: event.isBusy) {
                Text(time)
                if !event.isBusy { Text("· Free") }
            }
        }
        .buttonStyle(.plain)
        .help("\(event.calendarName): open in Google Calendar")
    }

    private var time: String {
        guard let start = event.startTime, let end = event.endTime else { return "All day" }
        return "\(start.label) – \(end.label)"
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
            ScheduleLine(color: .accentColor, title: block.title, isSolid: block.isProtected) {
                Text(block.timeLabel)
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

/// A coloured bar, a title, and a line of details. The bar is solid for time
/// that's taken and an outline for time that's still free.
private struct ScheduleLine<Details: View>: View {
    let color: Color
    let title: String
    let isSolid: Bool
    @ViewBuilder let details: Details

    var body: some View {
        HStack(spacing: 8) {
            RoundedRectangle(cornerRadius: 2)
                .fill(color.opacity(isSolid ? 1 : 0.15))
                .strokeBorder(color, lineWidth: 1)
                .frame(width: 4)
            VStack(alignment: .leading, spacing: 1) {
                Text(title).lineLimit(1)
                HStack(spacing: 5) { details }
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
            }
            Spacer(minLength: 0)
        }
        .fixedSize(horizontal: false, vertical: true)
        .contentShape(Rectangle())
    }
}

extension BlockOccurrence {
    /// "9:00 AM – 11:00 AM"
    var timeLabel: String {
        "\(start.label) – \(DueTime(minuteOfDay: range.upperBound)?.label ?? "")"
    }
}
