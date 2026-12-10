// The milestone app of runtime/swiftui/ABI-GAP.md section 6, plus log lines (stderr is unbuffered).
import SwiftUI
import Darwin

func log(_ s: String) { fputs("counter: " + s + "\n", stderr); fflush(stderr) }

@main struct CounterApp: App {
    init() { log("App.init") }
    var body: some Scene { WindowGroup { ContentView() } }
}

struct ContentView: View {
    @State private var count = 0
    var body: some View {
        let _ = log("body count=\(count)")
        VStack {
            Text("Hello, World!")
            Text("Count: \(count)")
            Button("Increment") {
                count += 1
                log("TAP \(count)")
            }
        }.padding()
    }
}
