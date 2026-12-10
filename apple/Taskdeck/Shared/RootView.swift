import SwiftUI
import TaskdeckKit

/// Sign-in until there's a server, then the main view.
struct RootView: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        if let store = model.store, let agenda = model.agenda {
            MainView()
                .overlay(alignment: .bottom) { BannerView() }
                .environment(store)
                .environment(agenda)
        } else {
            SignInView()
        }
    }
}

/// The store's error, shown briefly at the bottom.
struct BannerView: View {
    @Environment(TaskdeckStore.self) private var store

    var body: some View {
        if let message = store.banner {
            Label(message, systemImage: "exclamationmark.triangle.fill")
                .font(.callout)
                .padding(.horizontal, 14)
                .padding(.vertical, 10)
                .background(.regularMaterial, in: Capsule())
                .padding()
                .transition(.move(edge: .bottom).combined(with: .opacity))
                .onTapGesture { store.banner = nil }
                .task(id: message) {
                    try? await Task.sleep(for: .seconds(5))
                    store.banner = nil
                }
        }
    }
}
