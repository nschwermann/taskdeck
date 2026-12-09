import Foundation
import Testing
import TaskdeckAPI
@testable import TaskdeckKit

struct ReminderTests {
    private var utc: Calendar {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = TimeZone(identifier: "UTC")!
        return calendar
    }

    private func timed(_ minutes: Int?) -> TaskItem {
        TaskItem(
            id: "a", listID: "l", title: "a", dueDate: DueDate("2030-01-10"), dueTime: DueTime("15:00"),
            remindBefore: minutes
        )
    }

    @Test func aRelativeReminderFollowsTheDueTime() {
        var task = timed(10)
        task.followDueTime(calendar: utc)
        #expect(task.remindAt == ISO8601DateFormatter().date(from: "2030-01-10T14:50:00Z"))
        task.dueTime = nil
        task.followDueTime(calendar: utc)
        #expect(task.remindAt == nil && task.remindBefore == nil)
    }

    @Test func relativeRemindersAreSentAsMinutesAndFixedOnesAsAnInstant() throws {
        let none = timed(nil)
        var relative = none
        relative.remindBefore = 10
        relative.followDueTime(calendar: utc)
        let toRelative = TaskEdit(from: none, to: relative).patch
        #expect(toRelative.remindBefore == .set(10) && toRelative.remindAt == nil)

        // Moving the due time sends only the time; the server moves the reminder.
        var moved = relative
        moved.dueTime = DueTime("16:00")
        moved.followDueTime(calendar: utc)
        let move = TaskEdit(from: relative, to: moved).patch
        #expect(move.remindBefore == nil && move.remindAt == nil && move.dueTime == .set("16:00"))

        // Switching to a fixed time, or to none.
        var fixed = relative
        fixed.remindBefore = nil
        #expect(TaskEdit(from: relative, to: fixed).patch.remindAt == .set(fixed.remindAt!))
        var off = relative
        off.remindBefore = nil
        off.remindAt = nil
        #expect(TaskEdit(from: relative, to: off).patch.remindAt == .clear)

        let json = try #require(String(data: JSONEncoder().encode(TaskPatchBody(remindBefore: .set(10))), encoding: .utf8))
        #expect(json == #"{"remind_before":10}"#)
    }

    @Test func reminderLabelsReadNaturally() {
        #expect(ReminderOption.presets.map(ReminderOption.label) == [
            "At time of task", "5 minutes before", "10 minutes before", "15 minutes before",
            "30 minutes before", "1 hour before", "1 day before",
        ])
        #expect(ReminderOption.label(minutes: 120) == "2 hours before")
        #expect(ReminderOption.label(minutes: 90) == "90 minutes before")
    }
}
