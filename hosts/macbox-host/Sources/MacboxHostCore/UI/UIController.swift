import AppKit
import ApplicationServices
import Foundation

/// What to drive: the iOS Simulator app, or a macOS app by bundle id or pid.
public struct UITarget: Codable, Sendable, Equatable {
    public enum Kind: String, Codable, Sendable { case simulator, app }
    public var kind: Kind
    public var bundleId: String?
    public var pid: Int32?
    /// Optional case-insensitive window-title filter (e.g. the simulator device name).
    public var windowTitle: String?

    public init(kind: Kind, bundleId: String? = nil, pid: Int32? = nil, windowTitle: String? = nil) {
        self.kind = kind
        self.bundleId = bundleId
        self.pid = pid
        self.windowTitle = windowTitle
    }

    public static let simulatorBundleId = "com.apple.iphonesimulator"

    func validate() throws {
        switch kind {
        case .simulator:
            break
        case .app:
            guard (bundleId != nil) != (pid != nil) else {
                throw APIError.badRequest("target.kind=app requires exactly one of bundle_id or pid")
            }
            if let b = bundleId, !Simctl.isValidBundleId(b) { throw APIError.badRequest("invalid target.bundle_id") }
            if let p = pid, p <= 0 { throw APIError.badRequest("invalid target.pid") }
        }
    }
}

public struct ResolvedTarget: Codable, Sendable, Equatable {
    public var pid: Int32
    public var bundleId: String?
    public var appName: String?
}

public struct UITreeResponse: Codable, Sendable, Equatable {
    public var target: ResolvedTarget
    public var root: UiNode
    public var nodeCount: Int
    public var truncated: Bool
}

public struct UIQueryResponse: Codable, Sendable, Equatable {
    public var target: ResolvedTarget
    public var matches: [QueryMatch]
    public var truncated: Bool
}

public struct UIActResponse: Codable, Sendable, Equatable {
    /// `ax_action` (performed via Accessibility) or `click_fallback` (CGEvent at center).
    public var performed: String
    public var action: String
    public var node: UiNode
}

public struct UIPointResponse: Codable, Sendable, Equatable {
    /// The global screen point (top-left origin) that was clicked.
    public var screenX: Double
    public var screenY: Double
}

/// Permission / availability gate, abstracted so the API layer is testable.
public protocol UIPermissions: Sendable {
    var accessibilityTrusted: Bool { get }
    var screenRecordingGranted: Bool { get }
}

public struct SystemUIPermissions: UIPermissions {
    public init() {}
    public var accessibilityTrusted: Bool { AXIsProcessTrusted() }
    public var screenRecordingGranted: Bool { Capture.screenRecordingGranted }
}

/// Live UI automation. AX IPC is synchronous, so it runs on a dedicated serial queue,
/// never on the Swift cooperative pool.
public final class UIController: Sendable {
    private let queue = DispatchQueue(label: "macbox-host.ax", qos: .userInitiated)
    public let permissions: any UIPermissions

    public init(permissions: any UIPermissions = SystemUIPermissions(), messagingTimeoutSeconds: Float = 2) {
        self.permissions = permissions
        SystemAXElement.setGlobalMessagingTimeout(seconds: messagingTimeoutSeconds)
    }

    private func onAXQueue<T: Sendable>(_ body: @escaping @Sendable () throws -> T) async throws -> T {
        try await withCheckedThrowingContinuation { (cont: CheckedContinuation<T, Error>) in
            queue.async {
                do { cont.resume(returning: try body()) } catch { cont.resume(throwing: error) }
            }
        }
    }

    func requireAX() throws {
        guard permissions.accessibilityTrusted else {
            throw APIError.permissionDenied("accessibility_not_granted",
                                            "grant Accessibility to the macbox-host binary in System Settings > Privacy & Security > Accessibility")
        }
    }

    func requireScreenRecording() throws {
        guard permissions.screenRecordingGranted else {
            throw APIError.permissionDenied("screen_recording_not_granted",
                                            "grant Screen Recording to the macbox-host binary in System Settings > Privacy & Security > Screen & System Audio Recording")
        }
    }

    // MARK: Target resolution

    public func resolve(_ t: UITarget) throws -> ResolvedTarget {
        try t.validate()
        let app: NSRunningApplication?
        switch t.kind {
        case .simulator:
            app = NSRunningApplication.runningApplications(withBundleIdentifier: UITarget.simulatorBundleId).first
            if app == nil { throw APIError.notFound("Simulator.app is not running; boot a device and open Simulator") }
        case .app:
            if let b = t.bundleId {
                app = NSRunningApplication.runningApplications(withBundleIdentifier: b).first
                if app == nil { throw APIError.notFound("no running app with bundle id \(b)") }
            } else {
                app = NSRunningApplication(processIdentifier: t.pid ?? 0)
                if app == nil { throw APIError.notFound("no running app with pid \(t.pid ?? 0)") }
            }
        }
        guard let app, !app.isTerminated else { throw APIError.notFound("target app is not running") }
        return ResolvedTarget(pid: app.processIdentifier, bundleId: app.bundleIdentifier, appName: app.localizedName)
    }

    // MARK: Tree / query / act

    public func tree(_ t: UITarget, limits: TreeLimits) async throws -> UITreeResponse {
        try requireAX()
        let rt = try resolve(t)
        let r = try await onAXQueue { AXTree.build(SystemAXElement.application(pid: rt.pid), limits: limits) }
        return UITreeResponse(target: rt, root: r.root, nodeCount: r.nodeCount, truncated: r.truncated)
    }

    public func query(_ t: UITarget, criteria: QueryCriteria, limits: TreeLimits) async throws -> UIQueryResponse {
        try requireAX()
        let rt = try resolve(t)
        let r = try await onAXQueue {
            AXTree.query(SystemAXElement.application(pid: rt.pid), pid: rt.pid, criteria, limits: limits)
        }
        return UIQueryResponse(target: rt, matches: r.matches, truncated: r.truncated)
    }

    public static let actions: [String: String] = [
        "press": "AXPress", "show_menu": "AXShowMenu", "raise": "AXRaise", "confirm": "AXConfirm",
        "cancel": "AXCancel", "increment": "AXIncrement", "decrement": "AXDecrement", "pick": "AXPick",
    ]

    /// Performs `action` on the element at `ref`. For `press`, if the element has no
    /// AXPress (common for iOS-simulator content) and `fallbackClick` is true, clicks its
    /// center with CGEvents instead.
    public func act(ref refString: String, action: String, fallbackClick: Bool) async throws -> UIActResponse {
        try requireAX()
        guard let ref = ElementRef(parsing: refString) else { throw APIError.badRequest("malformed ref") }
        guard action == "focus" || Self.actions[action] != nil else {
            throw APIError.badRequest("unknown action \(action); use focus or one of \(Self.actions.keys.sorted().joined(separator: ", "))")
        }
        guard NSRunningApplication(processIdentifier: ref.pid) != nil else {
            throw APIError.conflict("stale_ref", "process \(ref.pid) is no longer running")
        }
        let axName = Self.actions[action]
        let (node, ok) = try await onAXQueue { () throws -> (UiNode, Bool) in
            let (el, attrs) = try AXTree.resolveRef(SystemAXElement.application(pid: ref.pid), ref)
            let n = AXTree.node(from: attrs)
            let ok = axName.map { el.perform($0) } ?? el.focus()
            return (n.leaf, ok)
        }
        if ok { return UIActResponse(performed: "ax_action", action: action, node: node) }
        guard action == "press", fallbackClick else {
            throw APIError(status: 422, code: "action_failed", message: "\(action) is not supported by this element")
        }
        guard node.frame.width > 0, node.frame.height > 0 else {
            throw APIError(status: 422, code: "action_failed", message: "AXPress failed and element has no frame to click")
        }
        try await activate(pid: ref.pid)
        try await requirePointInTarget(node.frame.center, pid: ref.pid)
        try await InputSynth.click(at: node.frame.center)
        return UIActResponse(performed: "click_fallback", action: action, node: node)
    }

    // MARK: Input

    /// How long `activate` waits for the target to report itself frontmost.
    static let activationTimeout: Duration = .milliseconds(1500)

    /// Brings `pid` to the front and verifies it, because synthetic input goes to whatever
    /// app is frontmost / under the cursor (see `InputSynth`). Throws 409
    /// `activation_failed` rather than letting keystrokes reach another app (a terminal,
    /// for instance) when activation fails or is too slow.
    func activate(pid: Int32) async throws {
        let ax = try await onAXQueue { () -> Bool in
            let app = SystemAXElement.application(pid: pid)
            return app.isFrontmost() || app.setFrontmost()
        }
        if !ax {
            // AX refused (some apps reject AXFrontmost writes); try LaunchServices.
            _ = NSRunningApplication(processIdentifier: pid)?.activate()
        }
        let ok = try await Self.poll(timeout: Self.activationTimeout, interval: .milliseconds(25)) {
            try await self.isFrontmost(pid)
        }
        guard ok else {
            throw APIError.conflict("activation_failed",
                                    "could not bring pid \(pid) to the front within \(Self.activationTimeout); no input was sent")
        }
        // Let the window server finish ordering the app's windows before posting events.
        try await Task.sleep(for: .milliseconds(50))
    }

    func isFrontmost(_ pid: Int32) async throws -> Bool {
        try await onAXQueue { SystemAXElement.application(pid: pid).isFrontmost() }
    }

    /// Re-checked between chunks of typed text, so focus stolen mid-way stops the typing.
    func requireFrontmost(_ pid: Int32) async throws {
        guard try await isFrontmost(pid) else {
            throw APIError.conflict("activation_failed", "pid \(pid) lost focus; remaining input was not sent")
        }
    }

    /// Throws 409 `point_outside_target` unless a click at `p` lands in a window of `pid`.
    func requirePointInTarget(_ p: CGPoint, pid: Int32) async throws {
        guard WindowInfo.pointHitsTarget(p, pid: pid, windows: Capture.onScreenWindows()) else {
            throw APIError.conflict("point_outside_target",
                                    "(\(p.x), \(p.y)) is not over a visible window of the target app; no click was sent")
        }
    }

    /// Evaluates `check` until it returns true or `timeout` elapses (at least once).
    static func poll(timeout: Duration, interval: Duration, _ check: () async throws -> Bool) async throws -> Bool {
        let deadline = ContinuousClock.now + timeout
        while true {
            if try await check() { return true }
            if ContinuousClock.now >= deadline { return false }
            try await Task.sleep(for: interval)
        }
    }

    /// On-screen windows with titles of `pid`'s windows filled in from Accessibility when
    /// Screen Recording is not granted (CoreGraphics hides other apps' titles then).
    func onScreenWindows(pid: Int32) async throws -> [WindowInfo] {
        let all = Capture.onScreenWindows()
        guard !permissions.screenRecordingGranted, permissions.accessibilityTrusted else { return all }
        let ax = try await onAXQueue { () -> [AXWindowTitle] in
            SystemAXElement.application(pid: pid).windows().map {
                let a = $0.attributes()
                return AXWindowTitle(title: a.title, frame: a.frame)
            }
        }
        return WindowInfo.fillTitles(all, pid: pid, axWindows: ax.map { ($0.title, $0.frame) })
    }

    struct AXWindowTitle: Sendable {
        var title: String?
        var frame: CGRect?
    }

    func selectWindow(_ rt: ResolvedTarget, titleContains: String?) async throws -> WindowInfo? {
        let ws = titleContains == nil ? Capture.onScreenWindows() : try await onScreenWindows(pid: rt.pid)
        if let w = WindowInfo.select(ws, pid: rt.pid, titleContains: titleContains) { return w }
        if !permissions.screenRecordingGranted && WindowInfo.titlesUnavailable(ws, pid: rt.pid, titleContains: titleContains) {
            throw APIError.permissionDenied("screen_recording_not_granted",
                                            "window titles are hidden without Screen Recording and could not be read via Accessibility; grant Screen Recording or omit window_title")
        }
        return nil
    }

    public enum CoordinateSpace: String, Codable, Sendable { case screen, window, device }

    /// Converts `(x, y)` in `space` to a global screen point.
    /// - `screen`: global display points (top-left origin), as in UiNode frames.
    /// - `window`: relative to the target window's top-left.
    /// - `device` (simulator only): device points inside the simulated screen. The
    ///   on-screen device rect is `screenFrame` if supplied, otherwise a heuristic (largest
    ///   AX element inside the Simulator window). Scaling uses `deviceSize` if supplied,
    ///   else 1:1 (Simulator "Point Accurate" zoom). See API.md "Simulator coordinates".
    public func screenPoint(_ t: UITarget, x: Double, y: Double, space: CoordinateSpace,
                            screenFrame: Rect?, deviceSize: CGSize?) async throws -> CGPoint {
        switch space {
        case .screen:
            return CGPoint(x: x, y: y)
        case .window:
            let rt = try resolve(t)
            guard let w = try await selectWindow(rt, titleContains: t.windowTitle) else {
                throw APIError.notFound("target has no on-screen window" + (t.windowTitle.map { " titled like '\($0)'" } ?? ""))
            }
            return CGPoint(x: w.frame.x + x, y: w.frame.y + y)
        case .device:
            guard t.kind == .simulator else { throw APIError.badRequest("space=device requires target.kind=simulator") }
            let frame: CGRect
            if let sf = screenFrame {
                frame = sf.cgRect
            } else {
                frame = try await deviceScreenFrame(t)
            }
            return Geometry.deviceToScreen(CGPoint(x: x, y: y), screenFrame: frame, deviceSize: deviceSize)
        }
    }

    /// Heuristic device-screen rect inside the Simulator window (see `screenPoint`).
    public func deviceScreenFrame(_ t: UITarget) async throws -> CGRect {
        try requireAX()
        let rt = try resolve(t)
        guard let w = try await selectWindow(rt, titleContains: t.windowTitle) else {
            throw APIError.notFound("Simulator has no on-screen window" + (t.windowTitle.map { " titled like '\($0)'" } ?? ""))
        }
        let winRect = w.frame.cgRect
        let frames: [CGRect] = try await onAXQueue {
            let tree = AXTree.build(SystemAXElement.application(pid: rt.pid), limits: TreeLimits(maxDepth: 5, maxNodes: 400))
            var out: [CGRect] = []
            func collect(_ n: UiNode, depth: Int) {
                if depth >= 2, n.role != "Window", n.role != "Button", n.role != "Toolbar" { out.append(n.frame.cgRect) }
                n.children.forEach { collect($0, depth: depth + 1) }
            }
            collect(tree.root, depth: 0)
            return out
        }
        guard let f = Geometry.largestInnerFrame(window: winRect, candidates: frames) else {
            throw APIError(status: 422, code: "device_frame_unknown",
                           message: "could not locate the device screen in the Simulator window; pass screen_frame")
        }
        return f
    }

    public func tap(_ t: UITarget, point: CGPoint, clickCount: Int) async throws {
        try requireAX()
        let rt = try resolve(t)
        try await activate(pid: rt.pid)
        // After activation the target's windows are in front; refuse points that would
        // land on another app (any coordinate space, including space=screen).
        try await requirePointInTarget(point, pid: rt.pid)
        try await InputSynth.click(at: point, clickCount: clickCount)
    }

    public func type(_ t: UITarget, text: String) async throws {
        try requireAX()
        guard !text.isEmpty, text.utf16.count <= 10_000 else { throw APIError.badRequest("text must be 1-10000 UTF-16 units") }
        let rt = try resolve(t)
        try await activate(pid: rt.pid)
        try await InputSynth.type(text) { try await self.requireFrontmost(rt.pid) }
    }

    public func key(_ t: UITarget, key: String, modifiers: [String]) async throws {
        try requireAX()
        let rt = try resolve(t)
        try await activate(pid: rt.pid)
        try await InputSynth.key(key, modifiers: modifiers)
    }

    // MARK: Capture

    /// Without Screen Recording, titles come from Accessibility (if granted) or are null.
    public func windows(_ t: UITarget) async throws -> [WindowInfo] {
        let rt = try resolve(t)
        return try await onScreenWindows(pid: rt.pid).filter { $0.pid == rt.pid && $0.layer == 0 }
    }

    public func screenshot(_ t: UITarget) async throws -> (png: Data, window: WindowInfo) {
        try requireScreenRecording()
        let rt = try resolve(t)
        guard let w = try await selectWindow(rt, titleContains: t.windowTitle) else {
            throw APIError.notFound("target has no on-screen window")
        }
        return (try await Capture.windowPNG(windowId: w.windowId), w)
    }
}
