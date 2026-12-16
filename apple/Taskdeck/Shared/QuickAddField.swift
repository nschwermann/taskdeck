import SwiftUI
import TaskdeckKit

/// A one-line field that adds a task on Return, with a button to say it
/// instead. What it recognises as you type (see ``QuickAdd``) is highlighted,
/// and chips underneath show the list the task goes to, its date and repeat,
/// and its priority.
struct QuickAddField: View {
    let store: TaskdeckStore
    @Binding var text: String
    var focused: FocusState<Bool>.Binding
    let prompt: String
    /// The list the task goes to unless another is picked; nil for the default list.
    var list: String?
    let submit: (_ line: String, _ listID: String?) -> Void

    @State private var pickedList: String?
    @State private var fieldWidth: CGFloat = 0
    @State private var textWidth: CGFloat = 0

    /// Where a plain text field starts drawing its text.
    #if os(macOS)
    private static let textInset: CGFloat = 2
    #else
    private static let textInset: CGFloat = 0
    #endif

    var body: some View {
        let parsed = QuickAdd(text, today: DueDate(.now))
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 8) {
                Image(systemName: "plus.circle.fill").foregroundStyle(.tint).imageScale(.large)
                TextField(prompt, text: $text)
                    .textFieldStyle(.plain)
                    .focused(focused)
                    .onSubmit(add)
                    .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { fieldWidth = $0 }
                    .background(alignment: .leading) { highlights(parsed) }
                Button { DictationRequest.shared.request() } label: {
                    Label("Dictate a Task", systemImage: "mic")
                        .labelStyle(.iconOnly)
                }
                .buttonStyle(.borderless)
                .help("Dictate a task")
            }
            if !text.trimmingCharacters(in: .whitespaces).isEmpty {
                chips(parsed)
            }
        }
        .padding(.vertical, 4)
        .onChange(of: list) { pickedList = nil }
    }

    private func add() {
        let line = text.trimmingCharacters(in: .whitespaces)
        guard !line.isEmpty else { return }
        submit(line, pickedList ?? list)
        text = ""
        focused.wrappedValue = true
    }

    // MARK: - Highlighting

    /// A copy of the text drawn behind the field: the glyphs are invisible,
    /// only the recognised phrases' backgrounds show. A text field can't show
    /// attributed text itself. Once the text is wider than the field it
    /// scrolls, and the copy would no longer line up, so it hides.
    private func highlights(_ parsed: QuickAdd) -> some View {
        var attributed = AttributedString()
        var cursor = text.startIndex
        for phrase in parsed.phrases where phrase.range.lowerBound >= cursor && phrase.range.upperBound <= text.endIndex {
            attributed += AttributedString(String(text[cursor..<phrase.range.lowerBound]))
            var piece = AttributedString(String(text[phrase.range]))
            piece.backgroundColor = Self.color(phrase.kind).opacity(0.3)
            attributed += piece
            cursor = phrase.range.upperBound
        }
        attributed += AttributedString(String(text[cursor...]))
        return Text(attributed)
            .foregroundStyle(.clear)
            .lineLimit(1)
            .fixedSize()
            .padding(.leading, Self.textInset)
            .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { textWidth = $0 }
            .opacity(textWidth <= fieldWidth ? 1 : 0)
            .allowsHitTesting(false)
            .accessibilityHidden(true)
    }

    private static func color(_ kind: QuickAdd.Kind) -> Color {
        switch kind {
        case .date, .time, .recurrence: .accentColor
        case .priority: .orange
        case .project, .category, .tag: .purple
        }
    }

    // MARK: - Chips

    private func chips(_ parsed: QuickAdd) -> some View {
        HStack(spacing: 6) {
            listMenu
            if let date = parsed.dueDate {
                chip(tint: .accentColor) {
                    Image(systemName: "calendar")
                    Text(dateText(date, parsed.dueTime))
                    if parsed.recurrence != nil {
                        Image(systemName: "repeat").help(parsed.recurrence ?? "")
                    }
                    clearButton("Clear Date") { text = parsed.text(text, removing: [.date, .time, .recurrence]) }
                }
            }
            if let priority = parsed.priority {
                chip(tint: .orange) {
                    Image(systemName: "flag.fill")
                    Text(Priority.names[priority])
                    clearButton("Clear Priority") { text = parsed.text(text, removing: [.priority]) }
                }
            }
            Spacer(minLength: 0)
        }
        .font(.caption)
        .buttonStyle(.borderless)
    }

    private var listMenu: some View {
        // A template's own view adds steps to the template.
        let template = list.flatMap { store.list($0) }.flatMap { $0.isTemplate ? $0 : nil }
        let lists = store.snapshot.sortedLists + (template.map { [$0] } ?? [])
        let current = pickedList ?? list ?? store.defaultList?.id
        return Menu {
            Picker("List", selection: Binding(get: { current }, set: { pickedList = $0 })) {
                ForEach(lists) { Text($0.name).tag(Optional($0.id)) }
            }
            .pickerStyle(.inline)
        } label: {
            chip(tint: .secondary) {
                Image(systemName: "tray")
                Text(lists.first { $0.id == current }?.name ?? "Inbox")
            }
        }
        #if os(macOS)
        .menuStyle(.borderlessButton)
        .menuIndicator(.hidden)
        #endif
        .fixedSize()
        .help("Choose the list")
    }

    private func chip<Content: View>(tint: Color, @ViewBuilder content: () -> Content) -> some View {
        HStack(spacing: 4) { content() }
            .foregroundStyle(tint)
            .padding(.horizontal, 8)
            .padding(.vertical, 3)
            .background(tint.opacity(0.12), in: Capsule())
    }

    private func clearButton(_ title: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Label(title, systemImage: "xmark").labelStyle(.iconOnly)
        }
        .help(title)
    }

    private func dateText(_ date: DueDate, _ time: DueTime?) -> String {
        guard let time else { return date.label() }
        return "\(date.label()) \(time.label)"
    }
}
