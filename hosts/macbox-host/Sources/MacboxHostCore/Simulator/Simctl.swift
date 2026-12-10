import Foundation

public struct SimDevice: Codable, Sendable, Equatable {
    public var udid: String
    public var name: String
    /// e.g. "Booted", "Shutdown", "Creating" (passed through from simctl).
    public var state: String
    /// CoreSimulator runtime identifier, e.g. `com.apple.CoreSimulator.SimRuntime.iOS-18-2`.
    public var runtime: String
    /// Human form derived from `runtime`, e.g. "iOS 18.2".
    public var osVersion: String?
    public var isAvailable: Bool
    public var deviceType: String?
}

public struct LaunchResult: Codable, Sendable, Equatable {
    public var bundleId: String
    public var pid: Int?
}

/// Wraps `xcrun simctl` (argv only, bounded by timeouts). Requires full Xcode (not just
/// Command Line Tools) and `xcode-select` / `DEVELOPER_DIR` pointing at it.
public struct Simctl: Sendable {
    public let runner: any ProcessRunning
    public let xcrun: String
    public let timeout: Duration
    public let longTimeout: Duration

    public init(runner: any ProcessRunning = SystemProcessRunner(), xcrun: String = "/usr/bin/xcrun",
                timeout: Duration = .seconds(60), longTimeout: Duration = .seconds(300)) {
        self.runner = runner
        self.xcrun = xcrun
        self.timeout = timeout
        self.longTimeout = longTimeout
    }

    // MARK: Validation

    /// UDIDs are UUIDs; the literal `booted` targets the (single) booted device.
    public static func isValidUDID(_ s: String) -> Bool {
        s == "booted" || UUID(uuidString: s) != nil
    }

    public static func isValidBundleId(_ s: String) -> Bool {
        (1...255).contains(s.count) && s.allSatisfy { $0.isASCII && ($0.isLetter || $0.isNumber || $0 == "." || $0 == "-" || $0 == "_") }
    }

    func requireUDID(_ udid: String) throws {
        guard Self.isValidUDID(udid) else { throw APIError.badRequest("invalid udid") }
    }

    func requireBundle(_ b: String) throws {
        guard Self.isValidBundleId(b) else { throw APIError.badRequest("invalid bundle_id") }
    }

    // MARK: Commands

    func simctl(_ args: [String], timeout t: Duration? = nil) async throws -> ProcessResult {
        try await runner.run(xcrun, ["simctl"] + args, timeout: t ?? timeout)
    }

    func check(_ r: ProcessResult, _ what: String) throws {
        guard r.exitCode == 0 else {
            let msg = r.stderrString.trimmingCharacters(in: .whitespacesAndNewlines)
            if msg.contains("unable to find utility \"simctl\"") || msg.contains("xcrun: error") {
                throw APIError.unavailable("simctl_unavailable",
                                           "simctl is unavailable: install Xcode and run xcode-select -s /Applications/Xcode.app")
            }
            if msg.contains("Invalid device") || msg.contains("No devices are booted") {
                throw APIError.notFound("\(what): \(msg)")
            }
            throw APIError(status: 502, code: "simctl_failed", message: "\(what) failed (exit \(r.exitCode)): \(msg.prefix(2000))")
        }
    }

    /// `xcrun --find simctl` succeeds only with full Xcode selected.
    public func isAvailable() async -> Bool {
        guard let r = try? await runner.run(xcrun, ["--find", "simctl"], timeout: .seconds(10)) else { return false }
        return r.exitCode == 0
    }

    public func listDevices() async throws -> [SimDevice] {
        let r = try await simctl(["list", "devices", "-j"])
        try check(r, "simctl list")
        return try Self.parseDevices(r.stdout)
    }

    public func boot(_ udid: String) async throws {
        try requireUDID(udid)
        let r = try await simctl(["boot", udid], timeout: longTimeout)
        // Idempotent: booting a booted device is success.
        if r.exitCode != 0 && r.stderrString.contains("current state: Booted") { return }
        try check(r, "boot")
    }

    public func shutdown(_ udid: String) async throws {
        try requireUDID(udid)
        let r = try await simctl(["shutdown", udid], timeout: longTimeout)
        if r.exitCode != 0 && r.stderrString.contains("current state: Shutdown") { return }
        try check(r, "shutdown")
    }

    public func install(_ udid: String, appPath: String) async throws {
        try requireUDID(udid)
        guard appPath.hasPrefix("/"), appPath.hasSuffix(".app"),
              FileManager.default.fileExists(atPath: appPath) else {
            throw APIError.badRequest("app_path must be an absolute path to an existing .app bundle on the host")
        }
        try check(try await simctl(["install", udid, appPath], timeout: longTimeout), "install")
    }

    public func launch(_ udid: String, bundleId: String, arguments: [String] = [],
                       terminateExisting: Bool = false) async throws -> LaunchResult {
        try requireUDID(udid)
        try requireBundle(bundleId)
        var args = ["launch"]
        if terminateExisting { args.append("--terminate-running-process") }
        args += [udid, bundleId]
        args += arguments
        let r = try await simctl(args)
        try check(r, "launch")
        return LaunchResult(bundleId: bundleId, pid: Self.parseLaunchPid(r.stdoutString))
    }

    public func terminate(_ udid: String, bundleId: String) async throws {
        try requireUDID(udid)
        try requireBundle(bundleId)
        try check(try await simctl(["terminate", udid, bundleId]), "terminate")
    }

    /// PNG screenshot of the device framebuffer (`simctl io <udid> screenshot`).
    public func screenshot(_ udid: String) async throws -> Data {
        try requireUDID(udid)
        let file = FileManager.default.temporaryDirectory.appendingPathComponent("macbox-shot-\(UUID().uuidString).png")
        defer { try? FileManager.default.removeItem(at: file) }
        try check(try await simctl(["io", udid, "screenshot", "--type=png", file.path]), "screenshot")
        guard let data = try? Data(contentsOf: file), !data.isEmpty else {
            throw APIError.internalError("simctl produced no screenshot")
        }
        return data
    }

    // MARK: Parsing (pure; unit-tested)

    struct ListOutput: Decodable {
        struct Device: Decodable {
            var udid: String
            var name: String
            var state: String
            var isAvailable: Bool?
            var deviceTypeIdentifier: String?
        }
        var devices: [String: [Device]]
    }

    public static func parseDevices(_ data: Data) throws -> [SimDevice] {
        let out: ListOutput
        do {
            // simctl uses camelCase keys; use a plain decoder.
            out = try JSONDecoder().decode(ListOutput.self, from: data)
        } catch {
            throw APIError(status: 502, code: "simctl_failed", message: "unexpected simctl list output")
        }
        var result: [SimDevice] = []
        for runtime in out.devices.keys.sorted() {
            for d in out.devices[runtime] ?? [] {
                result.append(SimDevice(udid: d.udid, name: d.name, state: d.state, runtime: runtime,
                                        osVersion: runtimeVersion(runtime), isAvailable: d.isAvailable ?? true,
                                        deviceType: d.deviceTypeIdentifier))
            }
        }
        return result
    }

    /// `com.apple.CoreSimulator.SimRuntime.iOS-18-2` → `iOS 18.2`.
    public static func runtimeVersion(_ id: String) -> String? {
        let prefix = "com.apple.CoreSimulator.SimRuntime."
        guard id.hasPrefix(prefix) else { return nil }
        let rest = id.dropFirst(prefix.count)
        let parts = rest.split(separator: "-")
        guard parts.count >= 2 else { return nil }
        return "\(parts[0]) \(parts.dropFirst().joined(separator: "."))"
    }

    /// `simctl launch` prints `com.example.app: 12345`.
    public static func parseLaunchPid(_ s: String) -> Int? {
        for line in s.split(whereSeparator: \.isNewline) {
            if let colon = line.lastIndex(of: ":"),
               let pid = Int(line[line.index(after: colon)...].trimmingCharacters(in: .whitespaces)) {
                return pid
            }
        }
        return nil
    }
}
