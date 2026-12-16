import SwiftUI
import TaskdeckKit

/// Picks a new day, and optionally a time, for a task: a quick choice or
/// any date.
struct RescheduleSheet: View {
    @Environment(TaskdeckStore.self) private var store
    @Environment(\.dismiss) private var dismiss
    let task: TaskItem
    @State private var date: Date
    @State private var hasTime: Bool
    @State private var time: Date

    init(task: TaskItem) {
        self.task = task
        let day = task.dueDate ?? DueDate(.now)
        _date = State(initialValue: day.startOfDay())
        _hasTime = State(initialValue: task.dueTime != nil)
        _time = State(initialValue: day.at(task.dueTime ?? DueTime(hour: 9, minute: 0)!))
    }

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    ForEach(choices, id: \.name) { choice in
                        Button {
                            save(choice.day, time: choice.time ?? (hasTime ? DueTime(time) : nil))
                        } label: {
                            HStack {
                                Label(choice.name, systemImage: choice.symbol)
                                Spacer()
                                Text(choice.time?.label ?? choice.day.label()).foregroundStyle(.secondary)
                            }
                            .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                    }
                    if task.dueDate != nil {
                        Button { save(nil, time: nil) } label: { Label("No Date", systemImage: "xmark.circle") }
                            .buttonStyle(.plain)
                    }
                }
                Section {
                    DatePicker("Day", selection: $date, displayedComponents: .date)
                        .datePickerStyle(.graphical)
                    Toggle("At a time", isOn: $hasTime)
                    if hasTime {
                        DatePicker("Time", selection: $time, displayedComponents: .hourAndMinute)
                    }
                }
            }
            .formStyle(.grouped)
            .navigationTitle("Reschedule")
            #if os(iOS)
            .navigationBarTitleDisplayMode(.inline)
            #endif
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Save") { save(DueDate(date), time: hasTime ? DueTime(time) : nil) }
                }
            }
        }
        #if os(macOS)
        .frame(width: 380, height: 640)
        #endif
    }

    private struct Choice {
        let name: String
        let symbol: String
        let day: DueDate
        /// Set when the choice decides the time too.
        var time: DueTime?
    }

    private var choices: [Choice] {
        let now = Date.now
        let today = DueDate(now)
        let calendar = Calendar.current
        let weekday = calendar.component(.weekday, from: now)
        // Saturday is 7 in the Gregorian calendar; next Monday is 2.
        let toSaturday = (7 - weekday + 7) % 7
        let toMonday = (2 - weekday + 7) % 7
        var choices = [
            Choice(name: "Today", symbol: "star", day: today),
            Choice(name: "Tomorrow", symbol: "sunrise", day: today.adding(days: 1)),
            Choice(name: "This Weekend", symbol: "sofa", day: today.adding(days: toSaturday == 0 ? 7 : toSaturday)),
            Choice(name: "Next Week", symbol: "arrow.right.circle", day: today.adding(days: toMonday == 0 ? 7 : toMonday)),
        ]
        // Snoozing by hours only makes sense before the evening.
        let later = now.addingTimeInterval(3 * 3600)
        if DueDate(later) == today {
            let minute = (DueTime(later).minuteOfDay + 14) / 15 * 15
            if let time = DueTime(minuteOfDay: min(minute, DueTime.minutesPerDay - 15)) {
                choices.insert(Choice(name: "Later Today", symbol: "clock", day: today, time: time), at: 1)
            }
        }
        if let due = task.dueDate, due >= today {
            choices.append(Choice(name: "A Week Later", symbol: "calendar.badge.clock", day: due.adding(days: 7)))
        }
        return choices
    }

    private func save(_ day: DueDate?, time: DueTime?) {
        var edited = task
        edited.dueDate = day
        edited.dueTime = day == nil ? nil : time
        Task { await store.save(edited) }
        dismiss()
    }
}
