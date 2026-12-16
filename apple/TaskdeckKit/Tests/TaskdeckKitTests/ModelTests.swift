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

    @Test func aSavedListFromBeforeTemplatesStillLoads() throws {
        let saved = #"{"id":"inbox","name":"Inbox","position":0}"#
        let list = try JSONDecoder().decode(TaskList.self, from: Data(saved.utf8))
        #expect(!list.isTemplate && list.recurrence == nil)
        let routine = TaskList(id: "r", name: "Morning", position: 1, isTemplate: true, recurrence: "every weekday", startTime: DueTime("07:00"))
        #expect(try JSONDecoder().decode(TaskList.self, from: JSONEncoder().encode(routine)) == routine)
    }

    @Test func templateTasksAreNeverDueRemindedOrCounted() {
        let lists = [
            TaskList(id: "inbox", name: "Inbox", position: 0),
            TaskList(id: "morning", name: "Morning", position: 1, isTemplate: true),
        ]
        let today = day("2026-12-10")
        let snapshot = snapshot([
            task("stretch", list: "morning", due: "2026-12-10"),
            task("call", due: "2026-12-10"),
        ], lists: lists)
        #expect(snapshot.sections(for: .today, today: today).flatMap(\.tasks).map(\.id) == ["call"])
        #expect(snapshot.dueCount(today: today) == 1)
        #expect(snapshot.sections(for: .list("morning"), today: today).flatMap(\.tasks).map(\.id) == ["stretch"])
        #expect(snapshot.sortedLists.map(\.id) == ["inbox"] && snapshot.sortedTemplates.map(\.id) == ["morning"])
        #expect(snapshot.scheduledTasks.map(\.id) == ["call"])
    }

    @Test func listPatchSendsNullToEndARoutine() throws {
        let body = ListPatchBody(recurrence: .clear, startTime: .set("07:30"))
        let json = try #require(String(data: JSONEncoder().encode(body), encoding: .utf8))
        #expect(json.contains(#""recurrence":null"#) && json.contains(#""start_time":"07:30""#) && !json.contains("name"))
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

@Suite struct NaturalQuickAddTests {
    let today = day("2026-12-08") // a Tuesday

    private func parse(_ text: String) -> QuickAdd { QuickAdd(text, today: today, calendar: utc) }

    @Test func datesInPlainWords() {
        #expect(parse("Pay rent tomorrow").dueDate == day("2026-12-09"))
        #expect(parse("Pay rent Today").title == "Pay rent")
        #expect(parse("Book flights next fri").dueDate == day("2026-12-11"))
        #expect(parse("Wrap gifts dec 24").dueDate == day("2026-12-24"))
        #expect(parse("Wrap gifts December 24th").dueDate == day("2026-12-24"))
        #expect(parse("Wrap gifts 24 dec").title == "Wrap gifts")
        // A date already past this year means next year's.
        #expect(parse("Taxes apr 15").dueDate == day("2027-04-15"))
        #expect(parse("Call back in 3 days").dueDate == day("2026-12-11"))
        #expect(parse("Renew in 2 weeks").dueDate == day("2026-12-22"))
        #expect(parse("Review in a month").dueDate == day("2027-01-08"))
        let led = parse("Send report due by fri")
        #expect(led.title == "Send report" && led.dueDate == day("2026-12-11"))
    }

    @Test func timesInPlainWords() {
        let atTime = parse("Dentist at 3pm")
        #expect(atTime.title == "Dentist" && atTime.dueTime == DueTime("15:00") && atTime.dueDate == today)
        #expect(parse("Standup at 9:30am").dueTime == DueTime("09:30"))
        #expect(parse("Lunch at noon").dueTime == DueTime("12:00"))
        #expect(parse("Call at 3 pm").dueTime == DueTime("15:00"))
        #expect(parse("Deploy at 15:00").dueTime == DueTime("15:00"))
        #expect(parse("Midnight thing at 12am").dueTime == DueTime("00:00"))
        let both = parse("Call mom friday 3pm")
        #expect(both.title == "Call mom" && both.dueDate == day("2026-12-11") && both.dueTime == DueTime("15:00"))
        let tomorrow = parse("Pay rent tomorrow at 9am !2")
        #expect(tomorrow.title == "Pay rent" && tomorrow.dueDate == day("2026-12-09") && tomorrow.dueTime == DueTime("09:00"))
    }

    @Test func repeatsUseTheServersSpellingAndStartOnTheirFirstDay() {
        let cases: [(String, String, String)] = [
            ("Water the plants every sunday", "every week on sun", "2026-12-13"),
            ("Stretch every day", "every day", "2026-12-08"),
            ("Standup every weekday", "every weekday", "2026-12-08"),
            ("Gym every mon and wed", "every week on mon,wed", "2026-12-09"),
            ("Trash every 2 weeks on thu", "every 2 weeks on thu", "2026-12-10"),
            ("Rent every month on the 10th", "every month on day 10", "2026-12-10"),
            ("Invoice every month on the 1st", "every month on day 1", "2027-01-01"),
            ("Anniversary every year on dec 10", "every year on dec 10", "2026-12-10"),
            ("Book club every month on last fri", "every month on last fri", "2026-12-25"),
            ("Review every other week", "every 2 weeks", "2026-12-08"),
        ]
        for (text, rule, first) in cases {
            let parsed = parse(text)
            #expect(parsed.recurrence == rule, "\(text)")
            #expect(parsed.dueDate == day(first), "\(text)")
            #expect(!parsed.title.lowercased().contains("every"), "\(text)")
        }
    }

    @Test func aNamedDateWinsOverTheRulesFirstDay() {
        let parsed = parse("Water plants every sunday dec 20 at 9am")
        #expect(parsed.recurrence == "every week on sun")
        #expect(parsed.dueDate == day("2026-12-20") && parsed.dueTime == DueTime("09:00"))
        #expect(parsed.title == "Water plants")
    }

    @Test func titleWordsThatOnlyLookLikeDatesStay() {
        #expect(parse("Call Monday Properties").title == "Call Monday Properties")
        #expect(parse("Call Monday Properties").dueDate == nil)
        #expect(parse("Read 1:1 notes").title == "Read 1:1 notes")
        #expect(parse("Buy 3 apples").title == "Buy 3 apples")
        #expect(parse("Plan for every team and project").recurrence == nil)
        #expect(parse("Email each client").title == "Email each client")
        #expect(parse("Prep for Sundays").dueDate == nil)
        #expect(parse("Watch the 3pm game").dueTime == nil)
        #expect(parse("Put in 2 weeks notice").title == "Put in 2 weeks notice")
        #expect(parse("Call back in 3 days at 5pm").dueDate == day("2026-12-11"))
        // A weekday after "on" counts wherever it is.
        let led = parse("Meet on monday about the lease")
        #expect(led.title == "Meet about the lease" && led.dueDate == day("2026-12-14"))
        // At the end of the line, a bare weekday counts.
        #expect(parse("Call Properties monday").dueDate == day("2026-12-14"))
        // Only the first date counts; the second stays in the title.
        let twice = parse("Move tomorrow to friday")
        #expect(twice.dueDate == day("2026-12-09") && twice.title == "Move to friday")
        // A trailing "and" isn't part of the rule.
        let trailing = parse("every sunday and wednesday stretch")
        #expect(trailing.recurrence == "every week on wed,sun")
        let notAnd = parse("Water every sunday and feed the cat")
        #expect(notAnd.recurrence == "every week on sun" && notAnd.title == "Water and feed the cat")
    }

    @Test func phrasesMarkWhatWasRecognised() {
        let text = "Water the plants every sunday #home !2"
        let parsed = parse(text)
        let pieces = parsed.phrases.map { (String(text[$0.range]), $0.kind) }
        #expect(pieces.map(\.0) == ["every sunday", "#home", "!2"])
        #expect(pieces.map(\.1) == [.recurrence, .tag, .priority])
        #expect(parsed.text(text, removing: [.date, .time, .recurrence]) == "Water the plants #home !2")
        let led = "Dentist tomorrow at 3pm"
        #expect(parse(led).phrases.map { String(led[$0.range]) } == ["tomorrow", "at 3pm"])
    }
}

@Suite struct RepeatRuleTests {
    struct Vectors: Decodable {
        struct Parse: Decodable {
            var input: String
            var canonical: String?
        }
        var parse: [Parse]
    }

    /// The same cases the server's tests use.
    @Test func readsRulesTheWayTheServerDoes() throws {
        var url = URL(fileURLWithPath: #filePath)
        for _ in 0..<5 { url.deleteLastPathComponent() }
        url.append(path: "api/recurrence-vectors.json")
        let vectors = try JSONDecoder().decode(Vectors.self, from: Data(contentsOf: url))
        #expect(vectors.parse.count > 20)
        for vector in vectors.parse {
            #expect(RepeatRule(vector.input)?.description == vector.canonical, "\(vector.input)")
        }
    }

    @Test func firstOccurrences() {
        let wednesday = day("2026-12-09")
        #expect(RepeatRule("every week on wed")!.firstOccurrence(onOrAfter: wednesday) == wednesday)
        #expect(RepeatRule("every weekday")!.firstOccurrence(onOrAfter: day("2026-12-12")) == day("2026-12-14"))
        #expect(RepeatRule("every month on day 31")!.firstOccurrence(onOrAfter: day("2027-02-01")) == day("2027-02-28"))
        #expect(RepeatRule("every month on 2nd tue")!.firstOccurrence(onOrAfter: wednesday) == day("2027-01-12"))
        #expect(RepeatRule("every year on feb 29")!.firstOccurrence(onOrAfter: wednesday) == day("2027-02-28"))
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
