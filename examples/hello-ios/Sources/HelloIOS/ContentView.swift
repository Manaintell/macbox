import SwiftUI

/// A one-screen app that agents can drive end to end: tap the button (found by its
/// accessibility identifier "incrementButton" in `macbox ui-tree`) and read the counter
/// label ("counterLabel") back from the UI tree or a screenshot.
struct ContentView: View {
    @State private var count = 0

    var body: some View {
        VStack(spacing: 24) {
            Text("Hello from macbox")
                .font(.title)
                .accessibilityIdentifier("titleLabel")

            Text("Count: \(count)")
                .font(.largeTitle)
                .monospacedDigit()
                .accessibilityIdentifier("counterLabel")

            Button("Increment") {
                count += 1
                print("HelloIOS: count is now \(count)")
            }
            .buttonStyle(.borderedProminent)
            .accessibilityIdentifier("incrementButton")
        }
        .padding()
    }
}
