import SwiftUI
import TaskdeckKit

/// What's open in the modal: a task or a meeting. Any view can open one.
@MainActor @Observable
final class Inspector {
    enum Item: Identifiable, Equatable {
        case task(String)
        case event(CalendarEvent)

        var id: String {
            switch self {
            case .task(let id): "task/\(id)"
            case .event(let event): "event/\(event.id)"
            }
        }
    }

    var item: Item?

    func show(task id: String) { item = .task(id) }
    func show(_ event: CalendarEvent) { item = .event(event) }
    func close() { item = nil }

    /// The task open, if it's a task.
    var taskID: String? {
        if case .task(let id) = item { id } else { nil }
    }
}

extension View {
    /// Shows the inspector's item over this view: a centred card on a dimmed
    /// window on the Mac, a sheet on iPhone.
    func itemModal(_ inspector: Inspector) -> some View { modifier(ItemModalHost(inspector: inspector)) }
}

private struct ItemModalHost: ViewModifier {
    @Environment(TaskdeckStore.self) private var store
    @Bindable var inspector: Inspector

    func body(content: Content) -> some View {
        #if os(macOS)
        content
            .overlay {
                if let item = inspector.item {
                    GeometryReader { geometry in
                        ZStack {
                            Color.black.opacity(0.38)
                                .ignoresSafeArea()
                                .onTapGesture { inspector.close() }
                                .accessibilityHidden(true)
                            card(for: item)
                                .frame(width: min(width(for: item), geometry.size.width - 48))
                                .frame(maxHeight: min(height(for: item), geometry.size.height - 48))
                                // A meeting's card is as tall as its details; a task's is fixed.
                                .fixedSize(horizontal: false, vertical: isEvent(item))
                                .background(Theme.canvas, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
                                .clipShape(RoundedRectangle(cornerRadius: 16, style: .continuous))
                                .overlay(RoundedRectangle(cornerRadius: 16, style: .continuous).strokeBorder(Theme.stroke))
                                .shadow(color: .black.opacity(0.35), radius: 30, y: 12)
                                .transition(.scale(scale: 0.97).combined(with: .opacity))
                        }
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                    }
                    // Escape closes it, wherever focus is.
                    .background {
                        Button("Close") { inspector.close() }
                            .keyboardShortcut(.cancelAction)
                            .hidden()
                    }
                }
            }
            .animation(.snappy(duration: 0.2), value: inspector.item?.id)
            .onChange(of: store.snapshot.tasks.keys.count) {
                // A task deleted elsewhere closes its modal.
                if let id = inspector.taskID, store.task(id) == nil { inspector.close() }
            }
        #else
        content.sheet(item: $inspector.item) { item in
            NavigationStack { card(for: item) }
                .presentationDetents([.large])
        }
        #endif
    }

    @ViewBuilder
    private func card(for item: Inspector.Item) -> some View {
        switch item {
        case .task(let id):
            if store.task(id) != nil {
                TaskDetailView(taskID: id) { inspector.close() }
                    .id(id)
            }
        case .event(let event):
            EventDetailView(event: event) { inspector.close() }
        }
    }

    private func isEvent(_ item: Inspector.Item) -> Bool {
        if case .event = item { true } else { false }
    }

    private func width(for item: Inspector.Item) -> CGFloat {
        if case .event = item { return 520 }
        return 820
    }

    private func height(for item: Inspector.Item) -> CGFloat {
        if case .event = item { return 620 }
        return 640
    }
}

/// The bar across the top of the modal: what it is on the left, actions and
/// a close button on the right.
struct ModalBar<Leading: View, Actions: View>: View {
    let close: () -> Void
    @ViewBuilder var leading: Leading
    @ViewBuilder var actions: Actions

    var body: some View {
        HStack(spacing: 8) {
            leading
                .font(.system(size: 12.5, weight: .medium))
                .foregroundStyle(.secondary)
            Spacer(minLength: 8)
            actions
                .buttonStyle(.borderless)
                .labelStyle(.iconOnly)
            Button(action: close) {
                Image(systemName: "xmark")
                    .font(.system(size: 12, weight: .semibold))
                    .frame(width: 24, height: 24)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.borderless)
            .help("Close")
            .accessibilityLabel("Close")
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 10)
        .overlay(alignment: .bottom) { Rectangle().fill(Theme.hairline).frame(height: 1) }
    }
}

/// Everything about a meeting: when, where, who, the description, and how to
/// join it.
struct EventDetailView: View {
    @Environment(\.openURL) private var openURL
    let event: CalendarEvent
    let close: () -> Void

    var body: some View {
        VStack(spacing: 0) {
            ModalBar(close: close) {
                HStack(spacing: 6) {
                    Circle().fill(tint).frame(width: 8, height: 8)
                    Text(event.calendarName.isEmpty ? "Calendar" : event.calendarName)
                }
            } actions: {
                if let link = event.link {
                    Button { openURL(link) } label: { Label("Open in Google Calendar", systemImage: "arrow.up.forward.square") }
                        .help("Open in Google Calendar")
                }
            }
            ScrollView {
                VStack(alignment: .leading, spacing: 18) {
                    header
                    if let join = event.joinURL {
                        Button { openURL(join) } label: {
                            Label("Join \(service(join))", systemImage: "video.fill")
                                .frame(maxWidth: .infinity)
                        }
                        .buttonStyle(PillButtonStyle(prominent: true))
                        .controlSize(.large)
                    }
                    if let location = event.location, !location.isEmpty, location != event.joinURL?.absoluteString {
                        detailRow("mappin.and.ellipse") {
                            if let url = URL(string: location), url.scheme == "https" {
                                Link(location, destination: url).lineLimit(2)
                            } else {
                                Button { openMaps(location) } label: { Text(location).multilineTextAlignment(.leading) }
                                    .buttonStyle(AccentLinkStyle())
                                    .help("Show in Maps")
                            }
                        }
                    }
                    if !event.attendees.isEmpty { attendees }
                    if let details = event.details?.trimmingCharacters(in: .whitespacesAndNewlines), !details.isEmpty {
                        detailRow("text.alignleft") {
                            Text(Self.linked(details))
                                .font(.callout)
                                .textSelection(.enabled)
                                .frame(maxWidth: .infinity, alignment: .leading)
                        }
                    }
                    if !event.isBusy {
                        detailRow("circle.dashed") { Text("Shows you as free").foregroundStyle(.secondary) }
                    }
                }
                .padding(22)
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .scrollBounceBehavior(.basedOnSize)
        }
        .fixedSize(horizontal: false, vertical: true)
    }

    private var tint: Color { Color(hex: event.color) ?? .gray }

    private var header: some View {
        HStack(alignment: .top, spacing: 12) {
            RoundedRectangle(cornerRadius: 2).fill(tint).frame(width: 4)
            VStack(alignment: .leading, spacing: 4) {
                Text(event.title.isEmpty ? "(No title)" : event.title)
                    .font(.system(size: 20, weight: .bold))
                    .textSelection(.enabled)
                Text(when).font(.callout).foregroundStyle(.secondary)
            }
        }
        .fixedSize(horizontal: false, vertical: true)
    }

    private var attendees: some View {
        let going = event.attendees.count { $0.response == .accepted }
        return detailRow("person.2") {
            VStack(alignment: .leading, spacing: 6) {
                Text("\(event.attendees.count) guests" + (going > 0 ? " · \(going) yes" : ""))
                    .font(.callout.weight(.medium))
                ForEach(event.attendees) { person in
                    HStack(spacing: 8) {
                        Initials(name: person.displayName)
                            .overlay(alignment: .bottomTrailing) { responseBadge(person.response) }
                        VStack(alignment: .leading, spacing: 0) {
                            Text(person.displayName + (person.isSelf ? " (you)" : "")).font(.callout).lineLimit(1)
                            if person.isOrganizer {
                                Text("Organiser").font(.caption).foregroundStyle(.secondary)
                            } else if person.name != nil, let email = person.email {
                                Text(email).font(.caption).foregroundStyle(.secondary).lineLimit(1)
                            }
                        }
                    }
                }
            }
        }
    }

    @ViewBuilder
    private func responseBadge(_ response: CalendarEvent.Attendee.Response) -> some View {
        let (symbol, color): (String, Color) = switch response {
        case .accepted: ("checkmark.circle.fill", .green)
        case .declined: ("xmark.circle.fill", Theme.alert)
        case .tentative: ("questionmark.circle.fill", .orange)
        case .needsAction: ("circle.fill", .gray)
        }
        Image(systemName: symbol)
            .font(.system(size: 9))
            .foregroundStyle(.white, color)
            .background(Circle().fill(Theme.canvas).padding(-1))
            .accessibilityLabel(response.rawValue)
    }

    private func detailRow<Content: View>(_ symbol: String, @ViewBuilder content: () -> Content) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 12) {
            Image(systemName: symbol).foregroundStyle(.secondary).frame(width: 18)
            content()
        }
    }

    private var when: String {
        let start = event.startDate.startOfDay()
        let day = start.formatted(.dateTime.weekday(.wide).month(.wide).day())
        guard let startTime = event.startTime, let endTime = event.endTime else {
            if event.endDate > event.startDate {
                return "\(day) – \(event.endDate.startOfDay().formatted(.dateTime.weekday(.wide).month(.wide).day())) · All day"
            }
            return "\(day) · All day"
        }
        let length = event.startDate.at(startTime).distance(to: event.endDate.at(endTime))
        return "\(day) · \(startTime.label) – \(endTime.label) (\(Self.duration(length)))"
    }

    static func duration(_ seconds: TimeInterval) -> String {
        let minutes = Int(seconds / 60)
        if minutes < 60 { return "\(minutes) min" }
        return minutes % 60 == 0 ? "\(minutes / 60) h" : "\(minutes / 60) h \(minutes % 60) min"
    }

    /// "Google Meet", "Zoom" and so on, from the join link.
    private func service(_ url: URL) -> String {
        let host = url.host() ?? ""
        if host.hasSuffix("meet.google.com") { return "Google Meet" }
        if host.hasSuffix("zoom.us") { return "Zoom" }
        if host.hasSuffix("teams.microsoft.com") || host.hasSuffix("teams.live.com") { return "Teams" }
        if host.hasSuffix("webex.com") { return "Webex" }
        let names = ["whereby.com": "Whereby", "around.co": "Around", "meet.comeet.co": "Comeet", "meet.jit.si": "Jitsi", "app.chime.aws": "Chime", "bluejeans.com": "BlueJeans", "join.skype.com": "Skype"]
        if let name = names[host] { return name }
        if host.hasSuffix("goto.com") || host.hasSuffix("gotomeeting.com") { return "GoTo" }
        return "Call"
    }

    private func openMaps(_ place: String) {
        var components = URLComponents(string: "https://maps.apple.com/")!
        components.queryItems = [URLQueryItem(name: "q", value: place)]
        if let url = components.url { openURL(url) }
    }

    /// The text with its web links made clickable.
    static func linked(_ text: String) -> AttributedString {
        var attributed = AttributedString(text)
        guard let detector = try? NSDataDetector(types: NSTextCheckingResult.CheckingType.link.rawValue) else { return attributed }
        let whole = NSRange(text.startIndex..., in: text)
        for match in detector.matches(in: text, range: whole) {
            guard let url = match.url, ["https", "http", "mailto"].contains(url.scheme ?? ""),
                  let range = Range(match.range, in: text),
                  let lower = AttributedString.Index(range.lowerBound, within: attributed),
                  let upper = AttributedString.Index(range.upperBound, within: attributed) else { continue }
            attributed[lower..<upper].link = url
        }
        return attributed
    }
}

/// A round badge with someone's initials.
struct Initials: View {
    let name: String
    var size: CGFloat = 26

    var body: some View {
        Text(initials)
            .font(.system(size: size * 0.4, weight: .semibold))
            .foregroundStyle(.white)
            .frame(width: size, height: size)
            .background(Circle().fill(color.gradient))
            .accessibilityHidden(true)
    }

    private var initials: String {
        let words = name.split(whereSeparator: { $0 == " " || $0 == "." || $0 == "@" }).prefix(2)
        return words.compactMap(\.first).map(String.init).joined().uppercased()
    }

    private var color: Color {
        let palette: [Color] = [.indigo, .teal, .orange, .pink, .purple, .blue, .green, .brown]
        let sum = name.unicodeScalars.reduce(0) { $0 &+ Int($1.value) }
        return palette[sum % palette.count]
    }
}
