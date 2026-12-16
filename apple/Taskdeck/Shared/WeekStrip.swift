import SwiftUI
import TaskdeckKit

/// A week of days to jump to, with arrows to the weeks around it. Days with
/// something on them have a dot.
struct WeekStrip: View {
    let today: DueDate
    /// How many days from today can be picked.
    let days: Int
    let marked: Set<DueDate>
    let picked: DueDate?
    let pick: (DueDate) -> Void
    /// Weeks after this one.
    @State private var page = 0

    var body: some View {
        let week = week(page)
        VStack(spacing: 10) {
            HStack {
                Text(week[0].startOfDay().formatted(.dateTime.month(.wide).year()))
                    .font(.system(size: 15, weight: .semibold))
                Spacer()
                HStack(spacing: 0) {
                    Button { page -= 1 } label: { Label("Previous Week", systemImage: "chevron.left").frame(width: 26, height: 22) }
                        .disabled(page == 0)
                    Rectangle().fill(Theme.stroke).frame(width: 1, height: 14)
                    Button("Today") {
                        page = 0
                        pick(today)
                    }
                    .font(.system(size: 12.5, weight: .semibold))
                    .padding(.horizontal, 10)
                    Rectangle().fill(Theme.stroke).frame(width: 1, height: 14)
                    Button { page += 1 } label: { Label("Next Week", systemImage: "chevron.right").frame(width: 26, height: 22) }
                        .disabled(self.week(page + 1)[0] > lastDay)
                }
                .labelStyle(.iconOnly)
                .buttonStyle(.borderless)
                .padding(.vertical, 3)
                .card(cornerRadius: 8, fill: .clear)
            }
            HStack(spacing: 0) {
                ForEach(week, id: \.self) { day in
                    Button { pick(day) } label: { cell(day) }
                        .buttonStyle(.plain)
                        .disabled(day < today || day > lastDay)
                        .frame(maxWidth: .infinity)
                }
            }
            Rectangle().fill(Theme.hairline).frame(height: 1)
        }
    }

    private func cell(_ day: DueDate) -> some View {
        let isPicked = day == (picked ?? today)
        let isToday = day == today
        return VStack(spacing: 5) {
            HStack(spacing: 5) {
                Text(day.startOfDay().formatted(.dateTime.weekday(.abbreviated)))
                Text(String(day.day))
                    .monospacedDigit()
                    .padding(.horizontal, isToday ? 5 : 0)
                    .padding(.vertical, isToday ? 1 : 0)
                    .foregroundStyle(isToday ? AnyShapeStyle(.white) : AnyShapeStyle(.primary))
                    .background { if isToday { RoundedRectangle(cornerRadius: 5).fill(.tint) } }
            }
            .font(.system(size: 13, weight: isPicked || isToday ? .semibold : .regular))
            Capsule()
                .fill(isPicked ? AnyShapeStyle(.tint) : marked.contains(day) ? AnyShapeStyle(Color.secondary.opacity(0.35)) : AnyShapeStyle(.clear))
                .frame(width: isPicked ? 28 : 4, height: isPicked ? 2.5 : 4)
        }
        .opacity(day < today || day > lastDay ? 0.4 : 1)
        .frame(maxWidth: .infinity)
        .padding(.vertical, 2)
        .contentShape(Rectangle())
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(day.startOfDay().formatted(.dateTime.weekday(.wide).month(.wide).day()))
        .accessibilityAddTraits(isPicked ? .isSelected : [])
    }

    private var lastDay: DueDate { today.adding(days: days - 1) }

    /// The seven days of the week `page` weeks after this one.
    private func week(_ page: Int) -> [DueDate] {
        let calendar = Calendar.current
        let weekday = calendar.component(.weekday, from: today.startOfDay())
        let sinceStart = (weekday - calendar.firstWeekday + 7) % 7
        return (0..<7).map { today.adding(days: page * 7 - sinceStart + $0) }
    }
}
