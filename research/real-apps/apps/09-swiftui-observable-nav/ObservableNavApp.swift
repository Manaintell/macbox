// 09-swiftui-observable-nav: SwiftUI with both observation systems and navigation:
// an ObservableObject store (@Published, @StateObject, @EnvironmentObject), an @Observable model
// (Observation framework, macOS 14+, gated with availability), and a NavigationStack with
// NavigationLink(value:) + navigationDestination. Prints MACBOX_EVENT lines.
import SwiftUI
import Observation

func emit(_ s: String) { print("MACBOX_EVENT \(s)"); fflush(stdout) }

struct Note: Identifiable, Hashable { let id = UUID(); var title: String; var body: String }

final class NoteStore: ObservableObject {
    @Published var notes: [Note] = [
        Note(title: "Groceries", body: "Milk, eggs"),
        Note(title: "Ideas", body: "Run real apps on Linux"),
    ]
    func add() { notes.append(Note(title: "Note \(notes.count + 1)", body: "Created at \(Date())")); emit("store-add count=\(notes.count)") }
}

@available(macOS 14.0, *)
@Observable final class Settings {
    var showBodies = true
    var taps = 0
}

struct DetailView: View {
    let note: Note
    var body: some View {
        VStack(alignment: .leading) {
            Text(note.title).font(.largeTitle)
            Text(note.body)
        }
        .padding()
        .onAppear { emit("detail-shown title=\"\(note.title)\"") }
    }
}

struct NoteList: View {
    @EnvironmentObject var store: NoteStore
    var body: some View {
        List(store.notes) { note in
            NavigationLink(value: note) { Text(note.title) }
        }
        .navigationTitle("Notes")
        .navigationDestination(for: Note.self) { DetailView(note: $0) }
        .toolbar { Button("Add") { store.add() } }
    }
}

@available(macOS 14.0, *)
struct SettingsBadge: View {
    @Bindable var settings: Settings
    var body: some View {
        HStack {
            Toggle("Show bodies", isOn: $settings.showBodies)
            Button("Tap (\(settings.taps))") { settings.taps += 1; emit("observable-tap taps=\(settings.taps)") }
        }
    }
}

struct RootView: View {
    @StateObject private var store = NoteStore()
    var body: some View {
        VStack {
            NavigationStack { NoteList() }
            if #available(macOS 14.0, *) { SettingsBadge(settings: Settings()) } else { Text("Observation needs macOS 14") }
        }
        .environmentObject(store)
        .frame(width: 500, height: 400)
        .onAppear { emit("window-shown view=RootView notes=\(store.notes.count)") }
    }
}

@main
struct ObservableNavApp: App {
    var body: some Scene { WindowGroup("RealApps SwiftUI Nav") { RootView() } }
}
