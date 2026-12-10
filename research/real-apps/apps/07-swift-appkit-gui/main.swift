// 07-swift-appkit-gui: a Swift AppKit app the way it is written today without a storyboard:
// NSApplicationDelegate + NSWindow + NSViewController, Auto Layout (anchors and an NSStackView),
// a text field, a button, a slider and a custom-drawn NSView. Prints MACBOX_EVENT lines.
import AppKit

func emit(_ s: String) { print("MACBOX_EVENT \(s)"); fflush(stdout) }

final class GaugeView: NSView {
    var value: Double = 0.3 { didSet { needsDisplay = true } }
    override func draw(_ dirtyRect: NSRect) {
        NSColor.windowBackgroundColor.setFill()
        bounds.fill()
        let bar = NSRect(x: 0, y: 0, width: bounds.width * value, height: bounds.height)
        NSColor.systemBlue.setFill()
        NSBezierPath(roundedRect: bar, xRadius: 6, yRadius: 6).fill()
        NSColor.labelColor.setStroke()
        NSBezierPath(rect: bounds.insetBy(dx: 0.5, dy: 0.5)).stroke()
    }
}

final class MainViewController: NSViewController {
    let nameField = NSTextField(string: "")
    let greeting = NSTextField(labelWithString: "Hello, nobody")
    let slider = NSSlider(value: 30, minValue: 0, maxValue: 100, target: nil, action: nil)
    let gauge = GaugeView()
    var greetCount = 0

    override func loadView() {
        view = NSView(frame: NSRect(x: 0, y: 0, width: 520, height: 300))
    }

    override func viewDidLoad() {
        super.viewDidLoad()
        nameField.placeholderString = "Your name"
        let button = NSButton(title: "Greet", target: self, action: #selector(greet(_:)))
        slider.target = self
        slider.action = #selector(sliderMoved(_:))
        greeting.font = .systemFont(ofSize: 18, weight: .semibold)

        let row = NSStackView(views: [nameField, button])
        row.orientation = .horizontal
        row.spacing = 12
        let stack = NSStackView(views: [row, greeting, slider, gauge])
        stack.orientation = .vertical
        stack.alignment = .leading
        stack.spacing = 16
        stack.translatesAutoresizingMaskIntoConstraints = false
        view.addSubview(stack)
        NSLayoutConstraint.activate([
            stack.topAnchor.constraint(equalTo: view.topAnchor, constant: 20),
            stack.leadingAnchor.constraint(equalTo: view.leadingAnchor, constant: 20),
            stack.trailingAnchor.constraint(equalTo: view.trailingAnchor, constant: -20),
            nameField.widthAnchor.constraint(equalToConstant: 300),
            slider.widthAnchor.constraint(equalTo: stack.widthAnchor),
            gauge.widthAnchor.constraint(equalTo: stack.widthAnchor),
            gauge.heightAnchor.constraint(equalToConstant: 40),
        ])
    }

    @objc func greet(_ sender: Any?) {
        greetCount += 1
        let name = nameField.stringValue.isEmpty ? "nobody" : nameField.stringValue
        greeting.stringValue = "Hello, \(name)! (#\(greetCount))"
        emit("greet count=\(greetCount) name=\"\(name)\"")
    }

    @objc func sliderMoved(_ sender: NSSlider) {
        gauge.value = sender.doubleValue / 100
        emit("slider value=\(Int(sender.doubleValue))")
    }
}

final class AppDelegate: NSObject, NSApplicationDelegate {
    var window: NSWindow!
    func applicationDidFinishLaunching(_ notification: Notification) {
        let vc = MainViewController()
        window = NSWindow(contentViewController: vc)
        window.title = "RealApps Swift AppKit"
        window.setContentSize(NSSize(width: 520, height: 300))
        window.setFrameOrigin(NSPoint(x: 120, y: 120))
        window.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
        emit("window-shown title=\"\(window.title)\" frame=\(NSStringFromRect(window.frame))")
    }
    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { true }
}

let app = NSApplication.shared
let delegate = AppDelegate()
app.delegate = delegate
app.setActivationPolicy(.regular)
app.run()
