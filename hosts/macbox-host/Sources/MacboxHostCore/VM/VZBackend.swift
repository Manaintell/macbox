import Foundation
@preconcurrency import Virtualization

/// Real `VMBackend` on Virtualization.framework. Requires the
/// `com.apple.security.virtualization` entitlement (see `macbox-host.entitlements`);
/// without it every configuration fails validation.
///
/// Threading: each `VZVirtualMachine` is created with, and only touched on, its own serial
/// queue. Non-Sendable VZ objects never cross an `await`.
public struct VZBackend: VMBackend {
    public init() {}

    public var isSupported: Bool { VZVirtualMachine.isSupported }

    public func newMachineIdentifier() throws -> Data {
        VZMacMachineIdentifier().dataRepresentation
    }

    public func makeMachine(spec: VMLaunchSpec, events: @escaping @Sendable (VMEvent) -> Void) async throws -> any VMMachine {
        try VZMachine(spec: spec, events: events)
    }

    public func latestRestoreImage() async throws -> RestoreImageInfo {
        try await withCheckedThrowingContinuation { (cont: CheckedContinuation<RestoreImageInfo, Error>) in
            VZMacOSRestoreImage.fetchLatestSupported { result in
                switch result {
                case .success(let img):
                    cont.resume(returning: RestoreImageInfo(
                        url: img.url.absoluteString, buildVersion: img.buildVersion,
                        osVersion: VZBackend.versionString(img.operatingSystemVersion),
                        supportedOnHost: img.mostFeaturefulSupportedConfiguration != nil))
                case .failure(let e):
                    cont.resume(throwing: APIError.unavailable("restore_image_unavailable", e.localizedDescription))
                }
            }
        }
    }

    static func versionString(_ v: OperatingSystemVersion) -> String {
        "\(v.majorVersion).\(v.minorVersion).\(v.patchVersion)"
    }

    public func installImage(_ spec: InstallSpec, progress: @escaping @Sendable (Double) -> Void) async throws -> InstalledImageInfo {
        let image = try await Self.loadRestoreImage(spec.ipswURL)
        guard let req = image.value.mostFeaturefulSupportedConfiguration, req.hardwareModel.isSupported else {
            throw APIError.unavailable("restore_image_unsupported",
                                       "this IPSW has no configuration supported by this host (build \(image.value.buildVersion))")
        }
        let hw = req.hardwareModel
        let bundle = spec.bundleURL
        try hw.dataRepresentation.write(to: bundle.appendingPathComponent(BundleFile.hardwareModel))
        _ = try VZMacAuxiliaryStorage(creatingStorageAt: bundle.appendingPathComponent(BundleFile.aux),
                                      hardwareModel: hw, options: [])
        let diskURL = bundle.appendingPathComponent(BundleFile.disk)
        // Sparse raw disk: create + ftruncate (no blocks allocated until written).
        let fd = open(diskURL.path, O_WRONLY | O_CREAT | O_EXCL | O_CLOEXEC, 0o600)
        guard fd >= 0 else { throw APIError.internalError("cannot create \(diskURL.path): \(String(cString: strerror(errno)))") }
        defer { close(fd) }
        guard ftruncate(fd, off_t(spec.diskSizeBytes)) == 0 else {
            throw APIError.internalError("cannot size disk image: \(String(cString: strerror(errno)))")
        }

        let cpu = max(req.minimumSupportedCPUCount, spec.cpuCount ?? 4)
        let mem = max(req.minimumSupportedMemorySize, spec.memoryBytes ?? (8 << 30))
        let launch = VMLaunchSpec(diskURL: diskURL, auxiliaryStorageURL: bundle.appendingPathComponent(BundleFile.aux),
                                  hardwareModel: hw.dataRepresentation,
                                  machineIdentifier: VZMacMachineIdentifier().dataRepresentation,
                                  cpuCount: cpu, memoryBytes: mem, display: DisplaySpec(), macAddress: MACAddress.random())
        let machine = try VZMachine(spec: launch) { _ in }
        try await machine.install(ipsw: spec.ipswURL, progress: progress)
        return InstalledImageInfo(osBuild: image.value.buildVersion,
                                  osVersion: Self.versionString(image.value.operatingSystemVersion),
                                  cpuCount: cpu, memoryBytes: mem)
    }

    static func loadRestoreImage(_ url: URL) async throws -> UncheckedBox<VZMacOSRestoreImage> {
        try await withCheckedThrowingContinuation { (cont: CheckedContinuation<UncheckedBox<VZMacOSRestoreImage>, Error>) in
            VZMacOSRestoreImage.load(from: url) { result in
                switch result {
                case .success(let img): cont.resume(returning: UncheckedBox(img))
                case .failure(let e):
                    cont.resume(throwing: APIError.badRequest("cannot load restore image: \(e.localizedDescription)"))
                }
            }
        }
    }

    /// Builds a save/restore-friendly macOS guest configuration:
    /// Mac keyboard + trackpad (no USB HID), no audio, no entropy device, NAT networking,
    /// one virtio block disk, and a virtio-socket device for the (future) guest agent.
    static func configuration(for spec: VMLaunchSpec) throws -> VZVirtualMachineConfiguration {
        let platform = VZMacPlatformConfiguration()
        guard let hw = VZMacHardwareModel(dataRepresentation: spec.hardwareModel) else {
            throw APIError.internalError("invalid hardware model data")
        }
        guard hw.isSupported else {
            throw APIError.unavailable("hardware_model_unsupported", "image hardware model is not supported on this host")
        }
        guard let mid = VZMacMachineIdentifier(dataRepresentation: spec.machineIdentifier) else {
            throw APIError.internalError("invalid machine identifier data")
        }
        platform.hardwareModel = hw
        platform.machineIdentifier = mid
        platform.auxiliaryStorage = VZMacAuxiliaryStorage(url: spec.auxiliaryStorageURL)

        let c = VZVirtualMachineConfiguration()
        c.platform = platform
        c.bootLoader = VZMacOSBootLoader()
        c.cpuCount = min(max(spec.cpuCount, VZVirtualMachineConfiguration.minimumAllowedCPUCount),
                         VZVirtualMachineConfiguration.maximumAllowedCPUCount)
        let mib: UInt64 = 1 << 20
        let mem = (spec.memoryBytes / mib) * mib
        c.memorySize = min(max(mem, VZVirtualMachineConfiguration.minimumAllowedMemorySize),
                           VZVirtualMachineConfiguration.maximumAllowedMemorySize)

        let gfx = VZMacGraphicsDeviceConfiguration()
        gfx.displays = [VZMacGraphicsDisplayConfiguration(widthInPixels: spec.display.widthPixels,
                                                          heightInPixels: spec.display.heightPixels,
                                                          pixelsPerInch: spec.display.pixelsPerInch)]
        c.graphicsDevices = [gfx]

        let disk = try VZDiskImageStorageDeviceAttachment(url: spec.diskURL, readOnly: false)
        c.storageDevices = [VZVirtioBlockDeviceConfiguration(attachment: disk)]

        let net = VZVirtioNetworkDeviceConfiguration()
        net.attachment = VZNATNetworkDeviceAttachment()
        guard let mac = VZMACAddress(string: spec.macAddress) else { throw APIError.internalError("invalid MAC address") }
        net.macAddress = mac
        c.networkDevices = [net]

        c.keyboards = [VZMacKeyboardConfiguration()]
        c.pointingDevices = [VZMacTrackpadConfiguration()]
        c.socketDevices = [VZVirtioSocketDeviceConfiguration()]
        try c.validate()
        return c
    }
}

/// Wraps a non-Sendable reference whose access is externally serialised.
struct UncheckedBox<T>: @unchecked Sendable {
    let value: T
    init(_ v: T) { value = v }
}

/// One `VZVirtualMachine` plus its queue. All VZ calls hop onto `queue`.
final class VZMachine: NSObject, VMMachine, VZVirtualMachineDelegate, @unchecked Sendable {
    private let queue: DispatchQueue
    private let configuration: VZVirtualMachineConfiguration
    private var vm: VZVirtualMachine!
    private let events: @Sendable (VMEvent) -> Void

    init(spec: VMLaunchSpec, events: @escaping @Sendable (VMEvent) -> Void) throws {
        queue = DispatchQueue(label: "macbox-host.vm.\(UUID().uuidString)")
        configuration = try VZBackend.configuration(for: spec)
        self.events = events
        super.init()
        queue.sync {
            let vm = VZVirtualMachine(configuration: configuration, queue: queue)
            vm.delegate = self
            self.vm = vm
        }
    }

    // MARK: VZVirtualMachineDelegate (called on `queue`)

    func guestDidStop(_ virtualMachine: VZVirtualMachine) {
        events(.guestStopped)
    }

    func virtualMachine(_ virtualMachine: VZVirtualMachine, didStopWithError error: Error) {
        events(.stoppedWithError(error.localizedDescription))
    }

    // MARK: VMMachine

    private func onQueue(_ body: @escaping @Sendable (VZVirtualMachine, @escaping @Sendable (Error?) -> Void) -> Void) async throws {
        try await withCheckedThrowingContinuation { (cont: CheckedContinuation<Void, Error>) in
            queue.async {
                body(self.vm) { err in
                    if let err { cont.resume(throwing: err) } else { cont.resume() }
                }
            }
        }
    }

    func start() async throws {
        try await onQueue { vm, done in
            vm.start { r in
                if case .failure(let e) = r { done(e) } else { done(nil) }
            }
        }
    }

    func pause() async throws {
        try await onQueue { vm, done in
            vm.pause { r in
                if case .failure(let e) = r { done(e) } else { done(nil) }
            }
        }
    }

    func resume() async throws {
        try await onQueue { vm, done in
            vm.resume { r in
                if case .failure(let e) = r { done(e) } else { done(nil) }
            }
        }
    }

    func requestStop() async throws {
        try await onQueue { vm, done in
            do {
                guard vm.canRequestStop else {
                    done(APIError.conflict("invalid_state", "guest cannot be asked to stop in its current state"))
                    return
                }
                try vm.requestStop()
                done(nil)
            } catch { done(error) }
        }
    }

    func forceStop() async throws {
        try await onQueue { vm, done in
            guard vm.canStop else { done(nil); return }
            vm.stop { err in done(err) }
        }
    }

    private func validateSaveRestore() throws {
        do { try configuration.validateSaveRestoreSupport() } catch {
            throw APIError(status: 422, code: "save_restore_failed",
                           message: "configuration does not support save/restore: \(error.localizedDescription)")
        }
    }

    func saveState(to url: URL) async throws {
        try validateSaveRestore()
        try await onQueue { vm, done in
            vm.saveMachineStateTo(url: url) { err in done(err) }
        }
    }

    func restoreState(from url: URL) async throws {
        try validateSaveRestore()
        try await onQueue { vm, done in
            vm.restoreMachineStateFrom(url: url) { err in done(err) }
        }
    }

    func install(ipsw: URL, progress: @escaping @Sendable (Double) -> Void) async throws {
        try await onQueue { vm, done in
            let installer = VZMacOSInstaller(virtualMachine: vm, restoringFromImageAt: ipsw)
            let timer = DispatchSource.makeTimerSource(queue: self.queue)
            let box = UncheckedBox(installer)
            timer.schedule(deadline: .now() + 1, repeating: 2)
            timer.setEventHandler { progress(box.value.progress.fractionCompleted) }
            timer.resume()
            installer.install { r in
                timer.cancel()
                if case .failure(let e) = r { done(e) } else { progress(1); done(nil) }
            }
        }
    }
}
