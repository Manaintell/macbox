import CoreGraphics
import Foundation
@testable import MacboxHostCore

// MARK: - VM fakes

final class FakeMachine: VMMachine, @unchecked Sendable {
    let lock = NSLock()
    var calls: [String] = []
    var failStartWith: Error?
    /// When true, `requestStop` immediately reports a guest stop event (cooperative guest).
    var guestHonoursStop = true
    /// Called at the start of start/pause/resume/restore with the operation name, while
    /// the VMManager actor is suspended in that operation (used to inject racing events).
    var hook: (@Sendable (String) async throws -> Void)?
    let events: @Sendable (VMEvent) -> Void

    init(events: @escaping @Sendable (VMEvent) -> Void) {
        self.events = events
    }

    func record(_ c: String) {
        lock.withLock { calls.append(c) }
    }

    var recorded: [String] {
        lock.lock()
        defer { lock.unlock() }
        return calls
    }

    func runHook(_ op: String) async throws {
        let h = lock.withLock { hook }
        try await h?(op)
    }

    func start() async throws {
        record("start")
        try await runHook("start")
        if let e = failStartWith { throw e }
    }

    func pause() async throws {
        record("pause")
        try await runHook("pause")
    }

    func resume() async throws {
        record("resume")
        try await runHook("resume")
    }

    func requestStop() async throws {
        record("requestStop")
        if guestHonoursStop { events(.guestStopped) }
    }

    func forceStop() async throws { record("forceStop") }

    func saveState(to url: URL) async throws {
        record("save")
        try Data("state".utf8).write(to: url)
    }

    func restoreState(from url: URL) async throws {
        record("restore")
        try await runHook("restore")
        guard FileManager.default.fileExists(atPath: url.path) else { throw APIError.internalError("missing state") }
    }
}

final class FakeBackend: VMBackend, @unchecked Sendable {
    let lock = NSLock()
    var machines: [FakeMachine] = []
    var isSupported = true
    var nextStartError: Error?
    var guestHonoursStop = true
    var installGates: [CheckedContinuation<Void, Never>] = []
    var installShouldFail = false
    var specs: [VMLaunchSpec] = []
    /// Called with each new machine before it is returned (to arm hooks on it).
    var onMake: (@Sendable (FakeMachine) -> Void)?

    func newMachineIdentifier() throws -> Data { Data(UUID().uuidString.utf8) }

    func makeMachine(spec: VMLaunchSpec, events: @escaping @Sendable (VMEvent) -> Void) async throws -> any VMMachine {
        let m = FakeMachine(events: events)
        lock.withLock {
            m.failStartWith = nextStartError
            nextStartError = nil
            m.guestHonoursStop = guestHonoursStop
            machines.append(m)
            specs.append(spec)
            if let onMake { m.lock.withLock { onMake(m) } }
        }
        return m
    }

    func installImage(_ spec: InstallSpec, progress: @escaping @Sendable (Double) -> Void) async throws -> InstalledImageInfo {
        progress(0.5)
        await withCheckedContinuation { (c: CheckedContinuation<Void, Never>) in
            lock.withLock { installGates.append(c) }
        }
        if installShouldFail { throw APIError.internalError("install exploded") }
        for f in [BundleFile.disk, BundleFile.aux, BundleFile.hardwareModel] {
            try Data(f.utf8).write(to: spec.bundleURL.appendingPathComponent(f))
        }
        return InstalledImageInfo(osBuild: "25A1", osVersion: "26.0.0", cpuCount: 4, memoryBytes: 8 << 30)
    }

    /// Releases a pending `installImage` call (spins until it is waiting).
    func releaseInstall() async {
        while true {
            let g: CheckedContinuation<Void, Never>? = lock.withLock {
                installGates.isEmpty ? nil : installGates.removeFirst()
            }
            if let g { g.resume(); return }
            try? await Task.sleep(for: .milliseconds(5))
        }
    }

    func latestRestoreImage() async throws -> RestoreImageInfo {
        RestoreImageInfo(url: "https://example.invalid/x.ipsw", buildVersion: "25A1", osVersion: "26.0.0", supportedOnHost: true)
    }

    var lastMachine: FakeMachine? {
        lock.lock()
        defer { lock.unlock() }
        return machines.last
    }
}

/// Plain copy instead of clonefile so tests do not depend on the temp volume.
struct CopyCloner: FileCloning {
    func clone(from source: URL, to destination: URL) throws {
        try FileManager.default.copyItem(at: source, to: destination)
    }
}

func tempDir(_ name: String = #function) throws -> URL {
    let safe = name.filter { $0.isLetter || $0.isNumber }
    let d = FileManager.default.temporaryDirectory
        .appendingPathComponent("macbox-host-tests")
        .appendingPathComponent("\(safe)-\(UUID().uuidString)")
    try FileManager.default.createDirectory(at: d, withIntermediateDirectories: true)
    return d
}

/// Creates a fake base image bundle on disk.
func makeBundle(in dir: URL) throws -> URL {
    let b = dir.appendingPathComponent("base-bundle")
    try FileManager.default.createDirectory(at: b, withIntermediateDirectories: true)
    for f in [BundleFile.disk, BundleFile.aux, BundleFile.hardwareModel] {
        try Data("contents-of-\(f)".utf8).write(to: b.appendingPathComponent(f))
    }
    return b
}

let quietLogger = Logger(minLevel: .error, sink: MemorySink())

// MARK: - Process fakes

final class FakeRunner: ProcessRunning, @unchecked Sendable {
    let lock = NSLock()
    var invocations: [[String]] = []
    var responder: @Sendable ([String]) -> ProcessResult

    init(_ responder: @escaping @Sendable ([String]) -> ProcessResult) {
        self.responder = responder
    }

    func run(_ executable: String, _ arguments: [String], timeout: Duration) async throws -> ProcessResult {
        lock.withLock { invocations.append([executable] + arguments) }
        return responder(arguments)
    }

    var calls: [[String]] {
        lock.lock()
        defer { lock.unlock() }
        return invocations
    }
}

// MARK: - AX fakes

struct FakeElement: AccessibilityElement {
    var attrs: AXAttributes
    var kids: [FakeElement] = []
    var supportedActions: Set<String> = []
    let log: ActionLog?

    init(_ role: String, title: String? = nil, desc: String? = nil, id: String? = nil, value: String? = nil,
         frame: CGRect? = CGRect(x: 0, y: 0, width: 10, height: 10), enabled: Bool? = nil, hidden: Bool? = nil,
         subrole: String? = nil, actions: Set<String> = [], log: ActionLog? = nil, _ kids: [FakeElement] = []) {
        attrs = AXAttributes(role: role, subrole: subrole, title: title, axDescription: desc, identifier: id, value: value,
                             frame: frame, enabled: enabled, hidden: hidden)
        self.kids = kids
        supportedActions = actions
        self.log = log
    }

    func attributes() -> AXAttributes { attrs }
    func children() -> [FakeElement] { kids }

    func perform(_ action: String) -> Bool {
        log?.append("\(attrs.role ?? "?"):\(action)")
        return supportedActions.contains(action)
    }

    func focus() -> Bool { true }
}

final class ActionLog: @unchecked Sendable {
    private let lock = NSLock()
    private var items: [String] = []
    func append(_ s: String) {
        lock.lock()
        items.append(s)
        lock.unlock()
    }
    var all: [String] {
        lock.lock()
        defer { lock.unlock() }
        return items
    }
}

struct FakePermissions: UIPermissions {
    var accessibilityTrusted: Bool
    var screenRecordingGranted: Bool
}
