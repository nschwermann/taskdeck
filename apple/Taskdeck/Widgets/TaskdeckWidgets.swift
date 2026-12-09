import AppIntents
import SwiftUI
import TaskdeckKit
import WidgetKit

@main
struct TaskdeckWidgets: WidgetBundle {
    var body: some Widget {
        DictateWidget()
        DictateControl()
    }
}

/// A Home Screen or Lock Screen button that opens Taskdeck listening for a task.
struct DictateWidget: Widget {
    var body: some WidgetConfiguration {
        StaticConfiguration(kind: "Dictate", provider: OneEntry()) { _ in
            DictateWidgetView()
                .widgetURL(AppLink.dictate.url)
        }
        .configurationDisplayName("Dictate a Task")
        .description("Tap, say a task, and pause. Taskdeck adds it.")
        .supportedFamilies([.systemSmall, .accessoryCircular, .accessoryRectangular])
    }
}

/// The same action as a control, for Control Center, the Lock Screen and the
/// Action button.
struct DictateControl: ControlWidget {
    var body: some ControlWidgetConfiguration {
        StaticControlConfiguration(kind: "DictateControl") {
            ControlWidgetButton(action: DictateTaskIntent()) {
                Label("Dictate a Task", systemImage: "mic.badge.plus")
            }
        }
        .displayName("Dictate a Task")
        .description("Opens Taskdeck listening for a new task.")
    }
}

struct DictateWidgetView: View {
    @Environment(\.widgetFamily) private var family

    var body: some View {
        switch family {
        case .accessoryCircular:
            ZStack {
                AccessoryWidgetBackground()
                Image(systemName: "mic.badge.plus").font(.title2)
            }
            .containerBackground(.clear, for: .widget)
        case .accessoryRectangular:
            Label("Dictate a task", systemImage: "mic.badge.plus")
                .font(.headline)
                .containerBackground(.clear, for: .widget)
        default:
            VStack(alignment: .leading, spacing: 8) {
                Image(systemName: "mic.circle.fill")
                    .font(.system(size: 44))
                    .foregroundStyle(.tint)
                Spacer()
                Text("Dictate a task").font(.headline)
                Text("Tap and say it").font(.caption).foregroundStyle(.secondary)
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .leading)
            .containerBackground(.fill.tertiary, for: .widget)
        }
    }
}

/// The widget never changes, so its timeline is one entry.
struct OneEntry: TimelineProvider {
    struct Entry: TimelineEntry {
        let date: Date
    }

    func placeholder(in context: Context) -> Entry { Entry(date: .now) }

    func getSnapshot(in context: Context, completion: @escaping (Entry) -> Void) {
        completion(Entry(date: .now))
    }

    func getTimeline(in context: Context, completion: @escaping (Timeline<Entry>) -> Void) {
        completion(Timeline(entries: [Entry(date: .now)], policy: .never))
    }
}
