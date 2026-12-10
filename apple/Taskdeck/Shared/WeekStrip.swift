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
        VStack(spacing: 6) {
            HStack {
                Text(week[0].startOfDay().formatted(.dateTime.month(.wide).year())).font(.subheadline.weight(.semibold))
                Spacer()
                Button { page -= 1 } label: { Label("Previous Week", systemImage: "chevron.left") }
                    .disabled(page == 0)
                Button("Today") {
                    page = 0
                    pick(today)
                }
                Button { page += 1 } label: { Label("Next Week", systemImage: "chevron.right") }
                    .disabled(self.week(page + 1)[0] > lastDay)
            }
            .labelStyle(.iconOnly)
            .buttonStyle(.borderless)
            HStack(spacing: 0) {
                ForEach(week, id: \.self) { day in
                    Button { pick(day) } label: { cell(day) }
                        .buttonStyle(.plain)
                        .disabled(day < today || day > lastDay)
                        .frame(maxWidth: .infinity)
                }
            }
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 8)
        .background(.bar)
        .overlay(alignment: .bottom) { Divider() }
    }

    private func cell(_ day: DueDate) -> some View {
        let isPicked = day == (picked ?? today)
        return VStack(spacing: 3) {
            Text(day.startOfDay().formatted(.dateTime.weekday(.narrow))).font(.caption2).foregroundStyle(.secondary)
            Text(String(day.day))
                .font(.callout.weight(day == today ? .bold : .regular))
                .monospacedDigit()
                .foregroundStyle(isPicked ? AnyShapeStyle(.white) : day == today ? AnyShapeStyle(.tint) : AnyShapeStyle(.primary))
                .frame(width: 28, height: 28)
                .background { if isPicked { Circle().fill(.tint) } }
            Circle()
                .fill(.secondary)
                .frame(width: 4, height: 4)
                .opacity(marked.contains(day) ? 1 : 0)
        }
        .opacity(day < today || day > lastDay ? 0.35 : 1)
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
