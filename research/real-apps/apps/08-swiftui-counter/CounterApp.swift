// 08-swiftui-counter: the canonical first SwiftUI app: an App with a WindowGroup, @State
// counter, a Button, a TextField bound to @State, and a List built with ForEach.
// Prints MACBOX_EVENT lines from button actions.
import SwiftUI

func emit(_ s: String) { print("MACBOX_EVENT \(s)"); fflush(stdout) }

struct ContentView: View {
    @State private var count = 0
    @State private var newItem = ""
    @State private var items = ["Apples", "Pears", "Plums"]

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("Count: \(count)").font(.title)
            HStack {
                Button("Increment") { count += 1; emit("increment count=\(count)") }
                Button("Reset") { count = 0; emit("reset") }
            }
            HStack {
                TextField("New item", text: $newItem).frame(width: 220)
                Button("Add") {
                    guard !newItem.isEmpty else { return }
                    items.append(newItem); emit("add item=\"\(newItem)\" count=\(items.count)"); newItem = ""
                }
            }
            List {
                ForEach(items, id: \.self) { Text($0) }
            }
        }
        .padding(20)
        .frame(width: 420, height: 360)
        .onAppear { emit("window-shown view=ContentView") }
    }
}

@main
struct CounterApp: App {
    var body: some Scene {
        WindowGroup("RealApps SwiftUI Counter") { ContentView() }
    }
}
