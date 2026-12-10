import Foundation

/// Everything needed to construct a macOS guest from a session bundle.
public struct VMLaunchSpec: Sendable, Equatable {
    public var diskURL: URL
    public var auxiliaryStorageURL: URL
    public var hardwareModel: Data
    public var machineIdentifier: Data
    public var cpuCount: Int
    public var memoryBytes: UInt64
    public var display: DisplaySpec
    public var macAddress: String

    public init(diskURL: URL, auxiliaryStorageURL: URL, hardwareModel: Data, machineIdentifier: Data,
                cpuCount: Int, memoryBytes: UInt64, display: DisplaySpec, macAddress: String) {
        self.diskURL = diskURL
        self.auxiliaryStorageURL = auxiliaryStorageURL
        self.hardwareModel = hardwareModel
        self.machineIdentifier = machineIdentifier
        self.cpuCount = cpuCount
        self.memoryBytes = memoryBytes
        self.display = display
        self.macAddress = macAddress
    }
}

public struct InstallSpec: Sendable, Equatable {
    public var ipswURL: URL
    public var bundleURL: URL
    public var diskSizeBytes: UInt64
    public var cpuCount: Int?
    public var memoryBytes: UInt64?

    public init(ipswURL: URL, bundleURL: URL, diskSizeBytes: UInt64, cpuCount: Int? = nil, memoryBytes: UInt64? = nil) {
        self.ipswURL = ipswURL
        self.bundleURL = bundleURL
        self.diskSizeBytes = diskSizeBytes
        self.cpuCount = cpuCount
        self.memoryBytes = memoryBytes
    }
}

public struct InstalledImageInfo: Sendable, Equatable {
    public var osBuild: String?
    public var osVersion: String?
    public var cpuCount: Int
    public var memoryBytes: UInt64

    public init(osBuild: String?, osVersion: String?, cpuCount: Int, memoryBytes: UInt64) {
        self.osBuild = osBuild
        self.osVersion = osVersion
        self.cpuCount = cpuCount
        self.memoryBytes = memoryBytes
    }
}

public struct RestoreImageInfo: Codable, Sendable, Equatable {
    public var url: String
    public var buildVersion: String
    public var osVersion: String
    public var supportedOnHost: Bool
}

/// Asynchronous events raised by a running machine (delegate callbacks).
public enum VMEvent: Sendable, Equatable {
    /// The guest shut itself down (or completed a requested stop).
    case guestStopped
    /// The VM stopped because of an error.
    case stoppedWithError(String)
}

/// A single VM instance. Implementations must be safe to call from any task; the VZ
/// implementation serialises onto its own dispatch queue.
public protocol VMMachine: AnyObject, Sendable {
    func start() async throws
    func pause() async throws
    func resume() async throws
    /// Ask the guest to shut down (like pressing the power button). Returns immediately.
    func requestStop() async throws
    /// Hard power-off.
    func forceStop() async throws
    /// Requires a paused VM. Disk images are NOT part of the saved state.
    func saveState(to url: URL) async throws
    /// Requires a stopped (freshly created) VM; leaves the VM paused.
    func restoreState(from url: URL) async throws
}

/// Factory for machines plus host-level operations. `VZBackend` is the real one;
/// tests use a fake.
public protocol VMBackend: Sendable {
    /// `VZVirtualMachine.isSupported` (Apple silicon + hypervisor available).
    var isSupported: Bool { get }
    /// A fresh `VZMacMachineIdentifier().dataRepresentation`.
    func newMachineIdentifier() throws -> Data
    func makeMachine(spec: VMLaunchSpec, events: @escaping @Sendable (VMEvent) -> Void) async throws -> any VMMachine
    /// Creates `disk.img`, `aux.img`, `hardware-model.bin` in `spec.bundleURL` and runs
    /// `VZMacOSInstaller`. Counts as a running VM for the concurrency limit.
    func installImage(_ spec: InstallSpec, progress: @escaping @Sendable (Double) -> Void) async throws -> InstalledImageInfo
    /// `VZMacOSRestoreImage.latestSupported` — the IPSW URL must be downloaded separately.
    func latestRestoreImage() async throws -> RestoreImageInfo
}

/// Copy-on-write file cloning (APFS `clonefile(2)`).
public protocol FileCloning: Sendable {
    func clone(from source: URL, to destination: URL) throws
}

public struct APFSCloner: FileCloning {
    public init() {}

    public func clone(from source: URL, to destination: URL) throws {
        if clonefile(source.path, destination.path, 0) == 0 { return }
        let code = errno
        switch code {
        case ENOTSUP:
            throw APIError.unavailable("clone_unsupported",
                                       "\(source.path) is not on APFS; copy-on-write clones are required")
        case EXDEV:
            throw APIError.unavailable("clone_unsupported",
                                       "base image and data dir are on different volumes; clonefile needs one APFS volume")
        case EEXIST:
            throw APIError.conflict("already_exists", "\(destination.lastPathComponent) already exists")
        case ENOSPC:
            throw APIError.unavailable("disk_full", "no space left to clone \(source.lastPathComponent)")
        case ENOENT:
            throw APIError.notFound("\(source.path) does not exist")
        default:
            throw APIError.internalError("clonefile failed: \(String(cString: strerror(code)))")
        }
    }
}
