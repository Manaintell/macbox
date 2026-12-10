import AppKit

/// Minimal AppKit app without a nib or Info.plist dependency: one window with a counter label
/// and an "Increment" button. Accessibility identifiers make both easy to find in a UI tree.
@MainActor
final class AppDelegate: NSObject, NSApplicationDelegate {
    private var window: NSWindow?
    private let label = NSTextField(labelWithString: "Count: 0")
    private var count = 0

    func applicationDidFinishLaunching(_ notification: Notification) {
        let button = NSButton(title: "Increment", target: self, action: #selector(increment))
        button.setAccessibilityIdentifier("incrementButton")
        label.setAccessibilityIdentifier("counterLabel")
        label.font = .systemFont(ofSize: 28)

        let stack = NSStackView(views: [label, button])
        stack.orientation = .vertical
        stack.spacing = 16
        stack.edgeInsets = NSEdgeInsets(top: 24, left: 24, bottom: 24, right: 24)

        let window = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 320, height: 200),
            styleMask: [.titled, .closable, .miniaturizable],
            backing: .buffered,
            defer: false
        )
        window.title = "Hello from macbox"
        window.contentView = stack
        window.center()
        window.makeKeyAndOrderFront(nil)
        self.window = window
        NSApp.activate(ignoringOtherApps: true)
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool {
        true
    }

    @objc private func increment() {
        count += 1
        label.stringValue = "Count: \(count)"
        print("HelloMac: count is now \(count)")
    }
}

let app = NSApplication.shared
let delegate = AppDelegate()
app.delegate = delegate
app.setActivationPolicy(.regular)
app.run()
