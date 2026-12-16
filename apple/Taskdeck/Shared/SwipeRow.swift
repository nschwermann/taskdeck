import SwiftUI

/// A button revealed by swiping a row.
struct SwipeAction: Identifiable {
    let id = UUID()
    let title: String
    let symbol: String
    let tint: Color
    let action: () -> Void
}

/// Which row is swiped open, so opening one closes the others.
@MainActor @Observable
final class SwipeState {
    static let shared = SwipeState()
    var openRow: UUID?
}

/// A row that swipes sideways to reveal actions, like Mail: two fingers on a
/// Mac's trackpad, a finger on iPhone. A short swipe leaves the buttons
/// showing; a long one runs the first (outermost) action.
struct SwipeRow<Content: View>: View {
    var leading: [SwipeAction] = []
    var trailing: [SwipeAction] = []
    @ViewBuilder var content: Content

    @State private var id = UUID()
    @State private var offset: CGFloat = 0
    @State private var width: CGFloat = 400
    #if os(macOS)
    @State private var monitor: Any?
    @State private var tracking = Tracking()
    #endif

    private static var buttonWidth: CGFloat { 68 }

    var body: some View {
        ZStack {
            if offset > 0 { actions(leading, edge: .leading) }
            if offset < 0 { actions(trailing, edge: .trailing) }
            content
                .background(Theme.canvas)
                .offset(x: offset)
                .overlay {
                    // While open, a click on the row closes it rather than opening the task.
                    if offset != 0 {
                        Color.clear.contentShape(Rectangle()).offset(x: offset).onTapGesture { close() }
                    }
                }
        }
        // Leaves room in the margin for a category's notch.
        .clipShape(Rectangle().inset(by: -14))
        .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { width = $0 }
        .onChange(of: SwipeState.shared.openRow) {
            if SwipeState.shared.openRow != id && offset != 0 && !isTracking { close() }
        }
        #if os(macOS)
        .onHover { inside in inside ? startMonitoring() : stopMonitoring() }
        .onDisappear { stopMonitoring() }
        #else
        .simultaneousGesture(
            DragGesture(minimumDistance: 18)
                .onChanged { value in
                    guard abs(value.translation.width) > abs(value.translation.height) * 1.5 else { return }
                    move(to: settledOffset + value.translation.width)
                }
                .onEnded { _ in settle() }
        )
        #endif
    }

    // MARK: Look

    private func actions(_ actions: [SwipeAction], edge: HorizontalEdge) -> some View {
        let revealed = abs(offset)
        let full = revealed > fullSwipe
        // The outermost button stretches to fill what's revealed.
        let rest = CGFloat(max(actions.count - 1, 0)) * Self.buttonWidth
        let ordered = edge == .leading ? actions : actions.reversed()
        return HStack(spacing: 0) {
            if edge == .trailing { Spacer(minLength: 0) }
            ForEach(Array(ordered.enumerated()), id: \.element.id) { index, action in
                let isOuter = edge == .leading ? index == 0 : index == ordered.count - 1
                if !full || isOuter {
                    Button {
                        close()
                        action.action()
                    } label: {
                        VStack(spacing: 3) {
                            Image(systemName: action.symbol).font(.system(size: 14, weight: .semibold))
                            Text(action.title).font(.system(size: 10.5, weight: .medium)).lineLimit(1)
                        }
                        .foregroundStyle(.white)
                        .frame(width: isOuter ? max(Self.buttonWidth, full ? revealed : revealed - rest) : Self.buttonWidth)
                        .frame(maxHeight: .infinity)
                        .background(action.tint)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                }
            }
            if edge == .leading { Spacer(minLength: 0) }
        }
        .animation(.snappy(duration: 0.18), value: full)
    }

    // MARK: Moving

    /// How far a long swipe goes before it runs the outermost action.
    private var fullSwipe: CGFloat { max(width * 0.42, 180) }

    private var settledOffset: CGFloat {
        if offset > 0 { return CGFloat(leading.count) * Self.buttonWidth }
        if offset < 0 { return -CGFloat(trailing.count) * Self.buttonWidth }
        return 0
    }

    private var isTracking: Bool {
        #if os(macOS)
        tracking.axis == .horizontal
        #else
        false
        #endif
    }

    private func move(to x: CGFloat) {
        var x = x
        if leading.isEmpty { x = min(x, 0) }
        if trailing.isEmpty { x = max(x, 0) }
        // Resists past the full swipe.
        let limit = width * 0.9
        if abs(x) > limit { x = (x > 0 ? 1 : -1) * (limit + (abs(x) - limit) * 0.2) }
        if x != 0, SwipeState.shared.openRow != id { SwipeState.shared.openRow = id }
        offset = x
    }

    private func settle() {
        let x = offset
        if x > fullSwipe, let first = leading.first {
            run(first, from: .leading)
        } else if x < -fullSwipe, let first = trailing.first {
            run(first, from: .trailing)
        } else if x > 36, !leading.isEmpty {
            withAnimation(.snappy) { offset = CGFloat(leading.count) * Self.buttonWidth }
        } else if x < -36, !trailing.isEmpty {
            withAnimation(.snappy) { offset = -CGFloat(trailing.count) * Self.buttonWidth }
        } else {
            close()
        }
    }

    private func run(_ action: SwipeAction, from edge: HorizontalEdge) {
        withAnimation(.snappy(duration: 0.2)) { offset = edge == .leading ? width : -width }
        Task {
            try? await Task.sleep(for: .milliseconds(180))
            action.action()
            withAnimation(.snappy) { offset = 0 }
        }
    }

    private func close() {
        withAnimation(.snappy) { offset = 0 }
    }

    // MARK: Trackpad

    #if os(macOS)
    private struct Tracking {
        enum Axis { case undecided, horizontal, vertical }
        var axis = Axis.undecided
        var x: CGFloat = 0
        var y: CGFloat = 0
        var start: CGFloat = 0
        /// Whether this row saw the gesture begin: one that began over
        /// another row isn't ours.
        var active = false
    }

    private func startMonitoring() {
        guard monitor == nil, !(leading.isEmpty && trailing.isEmpty) else { return }
        monitor = NSEvent.addLocalMonitorForEvents(matching: .scrollWheel) { event in
            // Monitors run on the main thread.
            nonisolated(unsafe) let event = event
            let passes = MainActor.assumeIsolated { handle(event) }
            return passes ? event : nil
        }
    }

    private func stopMonitoring() {
        // Keep following a swipe that's under way even if the pointer leaves.
        guard tracking.axis != .horizontal, let monitor else { return }
        NSEvent.removeMonitor(monitor)
        self.monitor = nil
    }

    /// Follows two fingers sideways; leaves up-and-down scrolling alone.
    /// Returns whether the event goes on to the scroll view.
    private func handle(_ event: NSEvent) -> Bool {
        // Momentum after a swipe we took belongs to us too.
        if !event.momentumPhase.isEmpty {
            return tracking.axis != .horizontal
        }
        // Fingers move the row the way they go, whichever way scrolling is set.
        let sign: CGFloat = event.isDirectionInvertedFromDevice ? 1 : -1
        switch event.phase {
        case .began:
            tracking = Tracking(start: offset, active: true)
            return true
        case .changed:
            guard tracking.active else { return true }
            tracking.x += event.scrollingDeltaX * sign
            tracking.y += event.scrollingDeltaY
            if tracking.axis == .undecided, abs(tracking.x) + abs(tracking.y) > 6 {
                tracking.axis = abs(tracking.x) > abs(tracking.y) * 1.4 ? .horizontal : .vertical
            }
            guard tracking.axis == .horizontal else { return true }
            move(to: tracking.start + tracking.x)
            return false
        case .ended, .cancelled:
            let wasHorizontal = tracking.axis == .horizontal
            tracking.active = false
            if !wasHorizontal { tracking.axis = .undecided }
            if wasHorizontal {
                settle()
                // Momentum events follow; stop taking them shortly after.
                Task {
                    try? await Task.sleep(for: .milliseconds(400))
                    tracking.axis = .undecided
                }
                return false
            }
            return true
        default:
            return tracking.axis != .horizontal
        }
    }
    #endif
}
