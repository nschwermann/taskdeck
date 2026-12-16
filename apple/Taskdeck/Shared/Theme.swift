import SwiftUI
import TaskdeckKit

/// The app's colours and type, for light and dark. Surfaces step up in
/// lightness from the canvas, so cards read as raised without heavy shadows.
enum Theme {
    /// Behind the content: near-black with a cool cast in dark, white in light.
    static let canvas = dynamic(light: 0xFFFFFF, dark: 0x1C1D24)
    /// The sidebar, a step off the canvas.
    static let sidebar = dynamic(light: 0xF6F6F9, dark: 0x22232B)
    /// Cards, schedule boxes and the modal.
    static let surface = dynamic(light: 0xF4F4F8, dark: 0x2A2B35)
    /// A raised surface on a surface, such as a hovered card.
    static let raised = dynamic(light: 0xEBEBF1, dark: 0x32333F)
    /// Hairlines between rows.
    static let hairline = Color.primary.opacity(0.08)
    /// A card's edge.
    static let stroke = Color.primary.opacity(0.07)
    /// Overdue dates and the now line.
    static let alert = Color(red: 0.94, green: 0.36, blue: 0.33)

    static func priority(_ level: Int) -> Color {
        switch level {
        case 3: Color(red: 0.94, green: 0.36, blue: 0.33)
        case 2: Color(red: 0.98, green: 0.62, blue: 0.22)
        case 1: Color(red: 0.36, green: 0.55, blue: 0.98)
        default: .secondary
        }
    }

    static let pageTitle = Font.system(size: 26, weight: .bold)
    static let sectionTitle = Font.system(size: 13, weight: .semibold)
    static let rowTitle = Font.system(size: 13.5)
    static let meta = Font.system(size: 11.5)

    private static func dynamic(light: UInt32, dark: UInt32) -> Color {
        #if os(macOS)
        Color(nsColor: NSColor(name: nil) { appearance in
            let isDark = appearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
            return NSColor(hex: isDark ? dark : light)
        })
        #else
        Color(uiColor: UIColor { traits in UIColor(hex: traits.userInterfaceStyle == .dark ? dark : light) })
        #endif
    }
}

#if os(macOS)
private extension NSColor {
    convenience init(hex: UInt32) {
        self.init(srgbRed: CGFloat(hex >> 16 & 0xFF) / 255, green: CGFloat(hex >> 8 & 0xFF) / 255, blue: CGFloat(hex & 0xFF) / 255, alpha: 1)
    }
}
#else
private extension UIColor {
    convenience init(hex: UInt32) {
        self.init(red: CGFloat(hex >> 16 & 0xFF) / 255, green: CGFloat(hex >> 8 & 0xFF) / 255, blue: CGFloat(hex & 0xFF) / 255, alpha: 1)
    }
}
#endif

extension View {
    /// A rounded card on the surface colour with a faint edge.
    func card(cornerRadius: CGFloat = 12, fill: Color = Theme.surface) -> some View {
        background(fill, in: RoundedRectangle(cornerRadius: cornerRadius, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: cornerRadius, style: .continuous).strokeBorder(Theme.stroke))
    }

    /// A faint highlight under the pointer.
    func hoverHighlight(cornerRadius: CGFloat = 8, inset: CGFloat = -6) -> some View {
        modifier(HoverHighlight(cornerRadius: cornerRadius, inset: inset))
    }
}

private struct HoverHighlight: ViewModifier {
    let cornerRadius: CGFloat
    let inset: CGFloat
    @State private var hovering = false

    func body(content: Content) -> some View {
        content
            .background {
                RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
                    .fill(Color.primary.opacity(hovering ? 0.045 : 0))
                    .padding(.horizontal, inset)
            }
            .onHover { hovering = $0 }
    }
}

/// The big title at the top of a page, with its icon and anything on the right.
struct PageHeader<Trailing: View>: View {
    let symbol: String
    let title: String
    var tint: Color = .accentColor
    var subtitle: String?
    @ViewBuilder var trailing: Trailing

    var body: some View {
        HStack(alignment: .center, spacing: 10) {
            Image(systemName: symbol)
                .font(.system(size: 18, weight: .semibold))
                .foregroundStyle(tint)
                .frame(width: 30, height: 30)
                .background(tint.opacity(0.14), in: RoundedRectangle(cornerRadius: 8, style: .continuous))
            VStack(alignment: .leading, spacing: 0) {
                Text(title).font(Theme.pageTitle).lineLimit(1)
                if let subtitle {
                    Text(subtitle).font(.callout).foregroundStyle(.secondary)
                }
            }
            Spacer(minLength: 12)
            trailing
        }
        .accessibilityElement(children: .contain)
    }
}

extension PageHeader where Trailing == EmptyView {
    init(symbol: String, title: String, tint: Color = .accentColor, subtitle: String? = nil) {
        self.init(symbol: symbol, title: title, tint: tint, subtitle: subtitle) { EmptyView() }
    }
}

/// A section's title over a hairline, which can fold the section away.
struct SectionHeader<Trailing: View>: View {
    let title: String
    var detail: String?
    var tint: Color = .primary
    var isFolded: Binding<Bool>?
    @ViewBuilder var trailing: Trailing

    var body: some View {
        VStack(spacing: 6) {
            HStack(spacing: 6) {
                if let isFolded {
                    Button { withAnimation(.snappy) { isFolded.wrappedValue.toggle() } } label: {
                        Image(systemName: "chevron.down")
                            .font(.system(size: 10, weight: .bold))
                            .rotationEffect(.degrees(isFolded.wrappedValue ? -90 : 0))
                            .frame(width: 14, height: 14)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .foregroundStyle(.secondary)
                    .accessibilityLabel(isFolded.wrappedValue ? "Show \(title)" : "Hide \(title)")
                }
                Text(title).font(Theme.sectionTitle).foregroundStyle(tint)
                if let detail {
                    Text(detail).font(Theme.sectionTitle).foregroundStyle(.secondary)
                }
                Spacer(minLength: 8)
                trailing
            }
            Rectangle().fill(Theme.hairline).frame(height: 1)
        }
        .padding(.top, 14)
        .accessibilityAddTraits(.isHeader)
    }
}

extension SectionHeader where Trailing == EmptyView {
    init(title: String, detail: String? = nil, tint: Color = .primary, isFolded: Binding<Bool>? = nil) {
        self.init(title: title, detail: detail, tint: tint, isFolded: isFolded) { EmptyView() }
    }
}

/// A plain button in the accent colour, like "Reschedule" or "Add task".
struct AccentLinkStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .foregroundStyle(.tint)
            .opacity(configuration.isPressed ? 0.6 : 1)
            .contentShape(Rectangle())
    }
}

/// A pill-shaped button on the surface, for toolbars inside a page.
struct PillButtonStyle: ButtonStyle {
    var prominent = false
    var small = false

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(.system(size: small ? 11.5 : 12.5, weight: .semibold))
            .padding(.horizontal, small ? 9 : 12)
            .padding(.vertical, small ? 3 : 6)
            .foregroundStyle(prominent ? AnyShapeStyle(.white) : AnyShapeStyle(.primary))
            .background {
                Capsule().fill(prominent ? AnyShapeStyle(.tint) : AnyShapeStyle(Theme.surface))
            }
            .overlay { Capsule().strokeBorder(prominent ? Color.clear : Theme.stroke) }
            .opacity(configuration.isPressed ? 0.75 : 1)
            .contentShape(Capsule())
    }
}

/// The round checkbox, tinted by priority.
struct TaskCheckbox: View {
    let isDone: Bool
    let priority: Int
    var size: CGFloat = 18
    let toggle: () -> Void
    @State private var hovering = false

    var body: some View {
        Button(action: toggle) {
            ZStack {
                Circle()
                    .fill(color.opacity(isDone ? 1 : priority > 0 ? 0.14 : 0))
                Circle()
                    .strokeBorder(color, lineWidth: priority > 0 ? 1.6 : 1.2)
                if isDone || hovering {
                    Image(systemName: "checkmark")
                        .font(.system(size: size * 0.5, weight: .bold))
                        .foregroundStyle(isDone ? .white : color)
                }
            }
            .frame(width: size, height: size)
            .contentShape(Circle())
        }
        .buttonStyle(.plain)
        .onHover { hovering = $0 }
        .accessibilityLabel(isDone ? "Mark as open" : "Mark as done")
    }

    private var color: Color { isDone ? .accentColor : priority > 0 ? Theme.priority(priority) : .secondary }
}

/// A page's scrolling column: centred, at a comfortable reading width, on the
/// canvas.
struct PageScroll<Content: View>: View {
    @ViewBuilder var content: Content

    var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 0) { content }
                .frame(maxWidth: 860)
                .padding(.horizontal, 32)
                .padding(.top, 18)
                .padding(.bottom, 80)
                .frame(maxWidth: .infinity)
        }
        .background(Theme.canvas)
    }
}

/// The quick-add field in a card, at the top of a page.
struct QuickAddCard: View {
    @Environment(TaskdeckStore.self) private var store
    let prompt: String
    var list: String?
    var defaultDue: DueDate?
    var focused: FocusState<Bool>.Binding
    @State private var text = ""

    var body: some View {
        QuickAddField(store: store, text: $text, focused: focused, prompt: prompt, list: list) { line, listID in
            Task { await store.quickAdd(line, listID: listID, defaultDue: defaultDue) }
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 5)
        .card(cornerRadius: 10)
    }
}

extension View {
    /// Leaves the title out of the window's toolbar, where the page shows its own.
    @ViewBuilder
    func hidesWindowTitle() -> some View {
        #if os(macOS)
        toolbar(removing: .title)
        #else
        self
        #endif
    }
}

/// A short bar in a task's category colour, on the edge of its row or card.
/// Nothing when the task has no category.
struct CategoryNotch: View {
    @Environment(TaskdeckStore.self) private var store
    let categoryID: String?
    var height: CGFloat = 22
    var width: CGFloat = 3

    var body: some View {
        if let category = store.category(categoryID) {
            Capsule()
                .fill(category.color.color)
                .frame(width: width, height: height)
                .help(category.name)
                .accessibilityLabel("Category \(category.name)")
        }
    }
}
