import Foundation
import Testing
@testable import TaskdeckAPI
@testable import TaskdeckKit

@Suite struct DueDateTests {
    @Test func parsesAndPrints() {
        #expect(day("2026-12-24").description == "2026-12-24")
        #expect(DueDate("2026-02-30") == nil)
        #expect(DueDate("2026-1-05") == nil)
        #expect(DueTime("09:30")?.description == "09:30")
        #expect(DueTime("24:00") == nil)
    }

    @Test func ordersAndAddsDays() {
        #expect(day("2026-12-31") < day("2027-01-01"))
        #expect(day("2026-12-31").adding(days: 1, calendar: utc) == day("2027-01-01"))
        #expect(day("2026-03-01").adding(days: -1, calendar: utc) == day("2026-02-28"))
    }
}

@Suite struct SnapshotTests {
    @Test func appliesUpsertsAndDeletions() {
        var snap = snapshot([task("a"), task("b")])
        var changes = ChangeSet(cursor: 5)
        changes.tasks = [TaskItem(id: "a", listID: "inbox", title: "renamed")]
        changes.deleted = ["b"]
        snap.apply(changes)
        #expect(snap.tasks["a"]?.title == "renamed")
        #expect(snap.tasks["b"] == nil)
        #expect(snap.cursor == 5)
    }

    @Test func leavesPendingTasksAlone() {
        var snap = snapshot([task("a")])
        var changes = ChangeSet(cursor: 2)
        changes.tasks = [TaskItem(id: "a", listID: "inbox", title: "stale")]
        changes.deleted = ["a"]
        snap.apply(changes, keeping: ["a"])
        #expect(snap.tasks["a"]?.title == "a")
    }

    @Test func cursorNeverMovesBack() {
        var snap = snapshot([])
        snap.apply(ChangeSet(cursor: 9))
        snap.apply(ChangeSet(cursor: 3))
        #expect(snap.cursor == 9)
    }
}

@Suite struct SmartViewTests {
    let today = day("2026-12-08")

    @Test func todaySplitsOverdueAndToday() {
        let snap = snapshot([
            task("late", due: "2026-12-01"),
            task("now-high", due: "2026-12-08", priority: 3),
            task("now-timed", due: "2026-12-08", time: "09:00"),
            task("later", due: "2026-12-09"),
            task("undated"),
            task("done-late", due: "2026-12-01", done: true),
        ])
        let sections = snap.sections(for: .today, today: today, calendar: utc)
        #expect(sections.map(\.title) == ["Overdue", "Today"])
        #expect(sections[0].tasks.map(\.id) == ["late"])
        // A set time sorts before none.
        #expect(sections[1].tasks.map(\.id) == ["now-timed", "now-high"])
        #expect(snap.dueCount(today: today) == 3)
    }

    @Test func upcomingGroupsByDay() {
        let snap = snapshot([task("a", due: "2026-12-09"), task("b", due: "2026-12-20"), task("c", due: "2026-12-09")])
        let sections = snap.sections(for: .upcoming, today: today, calendar: utc, locale: Locale(identifier: "en_US"))
        #expect(sections.map(\.id) == ["2026-12-09", "2026-12-20"])
        #expect(sections[0].title == "Tomorrow")
        #expect(sections[1].title.contains("Dec"))
        #expect(sections[0].tasks.count == 2)
    }

    @Test func tomorrowShowsOnlyTomorrow() {
        let snap = snapshot([task("late", due: "2026-12-01"), task("now", due: "2026-12-08"), task("next", due: "2026-12-09"), task("after", due: "2026-12-10")])
        let sections = snap.sections(for: .tomorrow, today: today, calendar: utc)
        #expect(sections.flatMap(\.tasks).map(\.id) == ["next"])
        #expect(snap.openCount(for: .tomorrow, today: today, calendar: utc) == 1)
    }

    @Test func weekIsOverdueThenSevenDaysByDay() {
        let snap = snapshot([
            task("late", due: "2026-12-01"),
            task("now", due: "2026-12-08"),
            task("next", due: "2026-12-09"),
            task("sunday", due: "2026-12-14"),
            task("too-far", due: "2026-12-15"),
            task("undated"),
            task("done-now", due: "2026-12-08", done: true),
        ])
        let sections = snap.sections(for: .week, today: today, calendar: utc, locale: Locale(identifier: "en_US"))
        #expect(sections.map(\.id) == ["overdue", "2026-12-08", "2026-12-09", "2026-12-14"])
        #expect(sections.map(\.title).prefix(3) == ["Overdue", "Today", "Tomorrow"])
        #expect(sections[3].title.hasPrefix("Monday"))
        #expect(snap.openCount(for: .week, today: today, calendar: utc) == 4)
    }

    @Test func addingInADateViewDefaultsTheDueDate() {
        #expect(SmartView.today.defaultDue(today: today, calendar: utc) == today)
        #expect(SmartView.week.defaultDue(today: today, calendar: utc) == today)
        #expect(SmartView.tomorrow.defaultDue(today: today, calendar: utc) == day("2026-12-09"))
        #expect(SmartView.list("inbox").defaultDue(today: today) == nil)
        #expect(SmartView.upcoming.defaultDue(today: today) == nil)
    }

    @Test func listOutlinesSubtasksUnderParents() {
        let snap = snapshot([
            task("second", position: 2),
            task("first", position: 1),
            task("child-b", parent: "first", position: 2),
            task("child-a", parent: "first", position: 1),
            task("other-list", list: "work"),
        ])
        let ids = snap.sections(for: .list("inbox"), today: today).flatMap(\.tasks).map(\.id)
        #expect(ids == ["first", "child-a", "child-b", "second"])
    }

    @Test func completedSectionIsOptIn() {
        let snap = snapshot([task("open"), task("closed", done: true)])
        #expect(snap.sections(for: .list("inbox"), today: today).map(\.id) == ["open"])
        #expect(snap.sections(for: .list("inbox"), today: today, showCompleted: true).map(\.id) == ["open", "completed"])
    }
}

@Suite struct TaskEditTests {
    @Test func sendsOnlyChangedFields() {
        let old = task("a", due: "2026-12-08", time: "09:00", project: "p")
        var new = old
        new.title = "New title"
        new.projectID = nil
        let edit = TaskEdit(from: old, to: new)
        #expect(edit.patch.title == "New title")
        #expect(edit.patch.projectId == .clear)
        #expect(edit.patch.dueDate == nil)
        #expect(edit.listID == nil && edit.isDone == nil)
    }

    @Test func clearingTheDateLeavesTheTimeToTheServer() {
        let old = task("a", due: "2026-12-08", time: "09:00")
        var new = old
        new.dueDate = nil
        new.dueTime = nil
        let edit = TaskEdit(from: old, to: new)
        #expect(edit.patch.dueDate == .clear)
        #expect(edit.patch.dueTime == nil)
    }

    @Test func repeatRuleChangesAreSentAndClearedWithNull() throws {
        let old = task("a", due: "2026-12-10")
        var new = old
        new.recurrence = "every thursday"
        #expect(TaskEdit(from: old, to: new).patch.recurrence == .set("every thursday"))
        #expect(TaskEdit(from: new, to: old).patch.recurrence == .clear)
        let json = try #require(String(data: JSONEncoder().encode(TaskPatchBody(recurrence: .clear)), encoding: .utf8))
        #expect(json == #"{"recurrence":null}"#)
    }

    @Test func repeatPresetsUseTheServersSpellingForTheDueDay() {
        // Thursday, December 10th 2026.
        let options = RepeatOption.presets(for: day("2026-12-10"), locale: Locale(identifier: "en_US"))
        #expect(options.map(\.rule) == [
            "every day", "every weekday", "every week on thu", "every 2 weeks on thu",
            "every month on day 10", "every year on dec 10",
        ])
        #expect(options[2].title == "Every week on Thursday")
        #expect(options[4].title == "Every month on the 10th")
        #expect(options[5].title == "Every year on Dec 10")
    }

    @Test func aSavedCopyFromBeforeRepeatsStillLoads() throws {
        var saved = try JSONSerialization.jsonObject(with: JSONEncoder().encode(task("a"))) as! [String: Any]
        saved["recurrence"] = nil
        saved["nextDueDate"] = nil
        let decoded = try JSONDecoder().decode(TaskItem.self, from: JSONSerialization.data(withJSONObject: saved))
        #expect(decoded.recurrence == nil && decoded.title == "a")
    }

    @Test func patchEncodesNullForClearAndOmitsTheRest() throws {
        let body = TaskPatchBody(title: "x", dueDate: .clear, projectId: .set("p"))
        let json = try #require(String(data: JSONEncoder().encode(body), encoding: .utf8))
        #expect(json.contains(#""due_date":null"#))
        #expect(json.contains(#""project_id":"p""#))
        #expect(!json.contains("notes"))
        #expect(try JSONDecoder().decode(TaskPatchBody.self, from: Data(json.utf8)) == body)
    }
}

@Suite struct QuickAddTests {
    let today = day("2026-12-08") // a Tuesday

    @Test func parsesTokens() {
        let parsed = QuickAdd("Pay rent @tomorrow !2 #proj/home #cat/admin #bills #bills", today: today, calendar: utc)
        #expect(parsed.title == "Pay rent")
        #expect(parsed.dueDate == day("2026-12-09"))
        #expect(parsed.priority == 2)
        #expect(parsed.projectSlug == "home")
        #expect(parsed.categorySlug == "admin")
        #expect(parsed.tags == ["bills"])
    }

    @Test func weekdaysAndTimes() {
        #expect(QuickAdd("x @fri", today: today, calendar: utc).dueDate == day("2026-12-11"))
        #expect(QuickAdd("x @tue", today: today, calendar: utc).dueDate == day("2026-12-15"))
        let timed = QuickAdd("standup @09:30", today: today, calendar: utc)
        #expect(timed.dueDate == today && timed.dueTime == DueTime("09:30"))
    }

    @Test func leavesNonTokensInTheTitle() {
        let parsed = QuickAdd("Email a@b.com about #Bad_tag !9 @monkey", today: today, calendar: utc)
        #expect(parsed.title == "Email a@b.com about #Bad_tag !9 @monkey")
        #expect(parsed.tags.isEmpty && parsed.priority == nil && parsed.dueDate == nil)
    }
}

@Suite struct ReminderPlanTests {
    @Test func plansFutureOpenRemindersSoonestFirst() {
        let now = Date(timeIntervalSince1970: 1_000_000)
        var soon = task("soon"); soon.remindAt = now.addingTimeInterval(60)
        var later = task("later"); later.remindAt = now.addingTimeInterval(3600)
        var past = task("past"); past.remindAt = now.addingTimeInterval(-60)
        var done = task("done", done: true); done.remindAt = now.addingTimeInterval(60)
        let plan = NotificationReminders.plan([later, past, soon, done], now: now)
        #expect(plan.map(\.taskID) == ["soon", "later"])
        #expect(plan[0].identifier.hasSuffix(".\(1_000_060)"))
    }
}
