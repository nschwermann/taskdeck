import SwiftUI
import TaskdeckKit

extension LabelColor {
    /// The system colour for this label, so it follows dark mode and contrast settings.
    var color: Color {
        switch self {
        case .red: .red
        case .orange: .orange
        case .yellow: .yellow
        case .green: .green
        case .mint: .mint
        case .teal: .teal
        case .cyan: .cyan
        case .blue: .blue
        case .indigo: .indigo
        case .purple: .purple
        case .pink: .pink
        case .brown: .brown
        case .gray: .gray
        }
    }
}

extension SmartView {
    var title: String {
        switch self {
        case .today: "Today"
        case .tomorrow: "Tomorrow"
        case .week: "This Week"
        case .upcoming: "Upcoming"
        case .calendar: "Calendar"
        case .list, .project, .category: ""
        }
    }

    var symbol: String {
        switch self {
        case .today: "star"
        case .tomorrow: "sunrise"
        case .week: "calendar.day.timeline.left"
        case .upcoming: "calendar"
        case .calendar: "calendar.day.timeline.leading"
        case .list: "list.bullet"
        case .project: "folder"
        case .category: "tag"
        }
    }
}

enum Priority {
    static let names = ["None", "Low", "Medium", "High"]

    /// `!`, `!!` or `!!!`, or nothing.
    static func marks(_ priority: Int) -> String { String(repeating: "!", count: max(0, min(priority, 3))) }
}

extension DueDate {
    /// "Today", "Tomorrow", "Yesterday", a weekday within the week, else a short date.
    func label(today: DueDate = DueDate(.now)) -> String {
        if self == today { return "Today" }
        if self == today.adding(days: 1) { return "Tomorrow" }
        if self == today.adding(days: -1) { return "Yesterday" }
        let date = startOfDay()
        if self > today && self < today.adding(days: 7) { return date.formatted(.dateTime.weekday(.wide)) }
        return year == today.year
            ? date.formatted(.dateTime.month(.abbreviated).day())
            : date.formatted(.dateTime.month(.abbreviated).day().year())
    }
}

extension DueTime {
    var label: String {
        DueDate(.now).at(self).formatted(date: .omitted, time: .shortened)
    }
}

extension View {
    /// Keeps a form footer that wraps lined up on the left; the Mac's grouped
    /// forms would push it to the right.
    func leadingFooter() -> some View {
        multilineTextAlignment(.leading).frame(maxWidth: .infinity, alignment: .leading)
    }
}
