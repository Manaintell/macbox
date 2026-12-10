import Foundation

public enum MacboxHostVersion {
    public static let version = "0.1.0"
    public static let apiVersion = "v1"
}

public struct HostInfo: Codable, Sendable, Equatable {
    public struct Virtualization: Codable, Sendable, Equatable {
        public var supported: Bool
        public var maxVms: Int
        public var activeVms: Int
        public var note: String
    }

    public struct Simulator: Codable, Sendable, Equatable {
        public var simctlAvailable: Bool
    }

    public struct Permissions: Codable, Sendable, Equatable {
        public var accessibilityTrusted: Bool
        public var screenRecordingGranted: Bool
        public var hints: [String]
    }

    public var apiVersion: String
    public var hostVersion: String
    public var osVersion: String
    public var arch: String
    public var hardwareModel: String?
    public var cpuCount: Int
    public var physicalMemoryBytes: UInt64
    public var uptimeSeconds: Int
    public var virtualization: Virtualization
    public var simulator: Simulator
    public var permissions: Permissions

    public struct Workspaces: Codable, Sendable, Equatable {
        public var enabled: Bool
        public var xcodebuildAvailable: Bool
        public var maxUploadBytes: Int
        public var maxConcurrentBuilds: Int
    }

    /// Workspaces and builds (left out when the daemon runs without them).
    public var workspaces: Workspaces?

    public static func permissionHints(ax: Bool, screen: Bool) -> [String] {
        var h: [String] = []
        if !ax {
            h.append("Accessibility not granted: System Settings > Privacy & Security > Accessibility > add the macbox-host binary (needed for ui tree/query/act/tap/type/key).")
        }
        if !screen {
            h.append("Screen Recording not granted: System Settings > Privacy & Security > Screen & System Audio Recording > add the macbox-host binary (needed for ui screenshot).")
        }
        return h
    }

    static func sysctlString(_ name: String) -> String? {
        var size = 0
        guard sysctlbyname(name, nil, &size, nil, 0) == 0, size > 0 else { return nil }
        var buf = [CChar](repeating: 0, count: size)
        guard sysctlbyname(name, &buf, &size, nil, 0) == 0 else { return nil }
        return String(decoding: buf.prefix { $0 != 0 }.map { UInt8(bitPattern: $0) }, as: UTF8.self)
    }

    static var arch: String {
        #if arch(arm64)
        "arm64"
        #elseif arch(x86_64)
        "x86_64"
        #else
        "unknown"
        #endif
    }
}

/// Caches `simctl` availability (a subprocess) for `ttl`.
public actor SimctlAvailability {
    private let simctl: Simctl
    private let ttl: Duration
    private var cached: (value: Bool, at: ContinuousClock.Instant)?

    public init(simctl: Simctl, ttl: Duration = .seconds(60)) {
        self.simctl = simctl
        self.ttl = ttl
    }

    public func get() async -> Bool {
        if let c = cached, ContinuousClock.now - c.at < ttl { return c.value }
        let v = await simctl.isAvailable()
        cached = (v, ContinuousClock.now)
        return v
    }
}
