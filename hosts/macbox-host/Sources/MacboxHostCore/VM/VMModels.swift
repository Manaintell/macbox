import Foundation

/// Lifecycle of a session VM. Active states hold one of the host's VM slots.
public enum SessionState: String, Codable, Sendable, CaseIterable {
    case stopped, starting, running, pausing, paused, resuming, saving, restoring, stopping, error

    /// States that occupy a concurrent-VM slot (a `VZVirtualMachine` exists in memory).
    public var isActive: Bool {
        switch self {
        case .stopped, .error: false
        default: true
        }
    }

    /// Transitional states during which other lifecycle calls are refused with 409.
    public var isTransitional: Bool {
        switch self {
        case .starting, .pausing, .resuming, .saving, .restoring, .stopping: true
        default: false
        }
    }
}

public struct DisplaySpec: Codable, Sendable, Equatable {
    public var widthPixels: Int
    public var heightPixels: Int
    public var pixelsPerInch: Int

    public init(widthPixels: Int = 1920, heightPixels: Int = 1080, pixelsPerInch: Int = 144) {
        self.widthPixels = widthPixels
        self.heightPixels = heightPixels
        self.pixelsPerInch = pixelsPerInch
    }

    func validate() throws {
        guard (640...6144).contains(widthPixels), (480...3456).contains(heightPixels),
              (72...300).contains(pixelsPerInch) else {
            throw APIError.badRequest("display must be 640-6144 x 480-3456 px at 72-300 ppi")
        }
    }
}

public enum ImageStatus: String, Codable, Sendable {
    case installing, ready, failed
}

/// A base macOS VM bundle (installed from an IPSW, or registered from disk).
public struct ImageRecord: Codable, Sendable, Equatable {
    public var id: String
    public var name: String
    /// Directory containing `disk.img`, `aux.img`, `hardware-model.bin`.
    public var bundlePath: String
    public var status: ImageStatus
    public var createdAt: Date
    public var osBuild: String?
    public var osVersion: String?
    public var diskSizeBytes: UInt64?
    public var defaultCpuCount: Int
    public var defaultMemoryBytes: UInt64
    public var error: String?
    /// True when the bundle lives inside the data dir and is deleted with the record.
    public var managed: Bool

    public init(id: String, name: String, bundlePath: String, status: ImageStatus, createdAt: Date = Date(),
                osBuild: String? = nil, osVersion: String? = nil, diskSizeBytes: UInt64? = nil,
                defaultCpuCount: Int = 4, defaultMemoryBytes: UInt64 = 8 << 30, error: String? = nil, managed: Bool) {
        self.id = id
        self.name = name
        self.bundlePath = bundlePath
        self.status = status
        self.createdAt = createdAt
        self.osBuild = osBuild
        self.osVersion = osVersion
        self.diskSizeBytes = diskSizeBytes
        self.defaultCpuCount = defaultCpuCount
        self.defaultMemoryBytes = defaultMemoryBytes
        self.error = error
        self.managed = managed
    }
}

public struct SessionRecord: Codable, Sendable, Equatable {
    public var id: String
    public var name: String?
    public var imageId: String
    /// Directory containing the session's cloned `disk.img`, `aux.img`, `machine-identifier.bin`
    /// and optionally `state.vzvmsave`.
    public var bundlePath: String
    public var state: SessionState
    public var cpuCount: Int
    public var memoryBytes: UInt64
    public var display: DisplaySpec
    /// Locally administered unicast MAC, unique per session (`xx:xx:xx:xx:xx:xx`).
    public var macAddress: String
    public var hasSavedState: Bool
    public var createdAt: Date
    public var updatedAt: Date
    public var lastError: String?

    public init(id: String, name: String?, imageId: String, bundlePath: String, state: SessionState = .stopped,
                cpuCount: Int, memoryBytes: UInt64, display: DisplaySpec = DisplaySpec(), macAddress: String,
                hasSavedState: Bool = false, createdAt: Date = Date(), updatedAt: Date = Date(), lastError: String? = nil) {
        self.id = id
        self.name = name
        self.imageId = imageId
        self.bundlePath = bundlePath
        self.state = state
        self.cpuCount = cpuCount
        self.memoryBytes = memoryBytes
        self.display = display
        self.macAddress = macAddress
        self.hasSavedState = hasSavedState
        self.createdAt = createdAt
        self.updatedAt = updatedAt
        self.lastError = lastError
    }
}

public enum JobStatus: String, Codable, Sendable {
    case queued, running, succeeded, failed
}

public struct JobRecord: Codable, Sendable, Equatable {
    public var id: String
    public var kind: String
    public var status: JobStatus
    /// 0.0 ... 1.0
    public var progress: Double
    public var imageId: String?
    /// Build jobs (`kind: "build"`): the workspace, current phase, last exit code and the
    /// artifact names produced (see API.md "Workspaces and builds").
    public var workspaceId: String?
    public var phase: String?
    public var exitCode: Int?
    public var artifacts: [String]?
    public var error: String?
    public var createdAt: Date
    public var updatedAt: Date

    public init(id: String, kind: String, status: JobStatus = .queued, progress: Double = 0, imageId: String? = nil,
                workspaceId: String? = nil, error: String? = nil, createdAt: Date = Date(), updatedAt: Date = Date()) {
        self.workspaceId = workspaceId
        self.id = id
        self.kind = kind
        self.status = status
        self.progress = progress
        self.imageId = imageId
        self.error = error
        self.createdAt = createdAt
        self.updatedAt = updatedAt
    }
}

/// Bundle file names (image and session bundles share the disk/aux names).
public enum BundleFile {
    public static let disk = "disk.img"
    public static let aux = "aux.img"
    public static let hardwareModel = "hardware-model.bin"
    public static let machineIdentifier = "machine-identifier.bin"
    public static let savedState = "state.vzvmsave"
}

/// Identifier helpers. Ids are server-generated, lowercase, URL- and path-safe.
public enum Ident {
    public static func make(_ prefix: String) -> String {
        let raw = UUID().uuidString.lowercased().replacingOccurrences(of: "-", with: "")
        return "\(prefix)_\(raw.prefix(20))"
    }

    /// Validates ids taken from request paths before they touch the filesystem.
    public static func isValid(_ id: String) -> Bool {
        (3...64).contains(id.count) && id.allSatisfy { $0.isASCII && ($0.isLowercase || $0.isNumber || $0 == "_" || $0 == "-") }
    }
}

/// Locally administered, unicast MAC address generation.
public enum MACAddress {
    public static func random<G: RandomNumberGenerator>(using rng: inout G) -> String {
        var bytes = (0..<6).map { _ in UInt8.random(in: 0...255, using: &rng) }
        bytes[0] = (bytes[0] | 0x02) & 0xFE // set locally-administered bit, clear multicast bit
        return bytes.map { String(format: "%02x", $0) }.joined(separator: ":")
    }

    public static func random() -> String {
        var g = SystemRandomNumberGenerator()
        return random(using: &g)
    }

    public static func isValid(_ s: String) -> Bool {
        let parts = s.split(separator: ":")
        return parts.count == 6 && parts.allSatisfy { $0.count == 2 && UInt8($0, radix: 16) != nil }
    }
}
