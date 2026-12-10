import Foundation

public struct CreateSessionRequest: Codable, Sendable, Equatable {
    public var imageId: String
    public var name: String?
    public var cpuCount: Int?
    public var memoryBytes: UInt64?
    public var display: DisplaySpec?

    public init(imageId: String, name: String? = nil, cpuCount: Int? = nil, memoryBytes: UInt64? = nil,
                display: DisplaySpec? = nil) {
        self.imageId = imageId
        self.name = name
        self.cpuCount = cpuCount
        self.memoryBytes = memoryBytes
        self.display = display
    }
}

public struct RegisterImageRequest: Codable, Sendable, Equatable {
    public var name: String
    public var path: String
    public var defaultCpuCount: Int?
    public var defaultMemoryBytes: UInt64?
}

public struct InstallImageRequest: Codable, Sendable, Equatable {
    public var name: String
    public var ipswPath: String
    public var diskSizeBytes: UInt64?
    public var cpuCount: Int?
    public var memoryBytes: UInt64?
}

/// Owns all VM state. Being an actor, every mutation (and the VM-limit check that
/// precedes it) is serialised; a slot is reserved by moving the session into a
/// transitional state *before* the first `await`.
public actor VMManager {
    public static let slaMaxVMs = 2
    public static let minMemoryBytes: UInt64 = 2 << 30
    public static let minDiskBytes: UInt64 = 32 << 30

    public let dataDir: URL
    public let maxVMs: Int
    private let backend: any VMBackend
    private let cloner: any FileCloning
    private let registry: SessionRegistry
    private let logger: Logger
    private var doc: RegistryDocument
    private var machines: [String: any VMMachine] = [:]
    /// Generation of the machine currently registered per session; events from older
    /// machines (late delegate callbacks) are ignored.
    private var machineGen: [String: Int] = [:]
    private var nextGen = 0
    private var jobs: [String: JobRecord] = [:]
    private var installsRunning = 0
    /// Grace period for a guest-requested stop before forcing power-off.
    public var stopGrace: Duration = .seconds(30)
    public var pollInterval: Duration = .milliseconds(200)

    public init(dataDir: URL, backend: any VMBackend, cloner: any FileCloning = APFSCloner(),
                maxVMs: Int = VMManager.slaMaxVMs, logger: Logger) throws {
        guard (1...VMManager.slaMaxVMs).contains(maxVMs) else {
            throw ConfigError("max VMs must be 1...\(VMManager.slaMaxVMs) (macOS SLA allows 2 additional macOS instances per Mac)")
        }
        self.dataDir = dataDir
        self.maxVMs = maxVMs
        self.backend = backend
        self.cloner = cloner
        self.logger = logger
        registry = SessionRegistry(dataDir: dataDir)
        for sub in ["images", "sessions"] {
            try FileManager.default.createDirectory(at: dataDir.appendingPathComponent(sub),
                                                    withIntermediateDirectories: true,
                                                    attributes: [.posixPermissions: 0o700])
        }
        let loaded = try registry.load()
        doc = SessionRegistry.reconcile(loaded) { s in
            FileManager.default.fileExists(atPath: URL(fileURLWithPath: s.bundlePath)
                .appendingPathComponent(BundleFile.savedState).path)
        }
        try registry.save(doc)
    }

    func setTimings(stopGrace: Duration, pollInterval: Duration) {
        self.stopGrace = stopGrace
        self.pollInterval = pollInterval
    }

    // MARK: - Capacity

    /// Slots in use: active sessions plus running image installs.
    public var activeVMCount: Int {
        doc.sessions.filter(\.state.isActive).count + installsRunning
    }

    private func requireSlot() throws {
        guard activeVMCount < maxVMs else { throw APIError.vmLimit(maxVMs) }
    }

    private func persist() {
        do { try registry.save(doc) } catch {
            logger.error("registry save failed", ["error": .string(String(describing: error))])
        }
    }

    // MARK: - Images

    public func listImages() -> [ImageRecord] { doc.images }

    public func image(_ id: String) throws -> ImageRecord {
        guard Ident.isValid(id), let img = doc.images.first(where: { $0.id == id }) else {
            throw APIError.notFound("image \(id) not found")
        }
        return img
    }

    public func registerImage(_ req: RegisterImageRequest) throws -> ImageRecord {
        let name = try Self.validName(req.name)
        guard req.path.hasPrefix("/") else { throw APIError.badRequest("path must be absolute") }
        let dir = URL(fileURLWithPath: req.path).standardizedFileURL
        for f in [BundleFile.disk, BundleFile.aux, BundleFile.hardwareModel] {
            guard FileManager.default.fileExists(atPath: dir.appendingPathComponent(f).path) else {
                throw APIError.badRequest("bundle \(dir.path) is missing \(f)")
            }
        }
        let rec = ImageRecord(id: Ident.make("img"), name: name, bundlePath: dir.path, status: .ready,
                              defaultCpuCount: req.defaultCpuCount ?? 4,
                              defaultMemoryBytes: req.defaultMemoryBytes ?? (8 << 30), managed: false)
        doc.images.append(rec)
        persist()
        logger.info("image registered", ["image_id": .string(rec.id), "path": .string(dir.path)])
        return rec
    }

    public func deleteImage(_ id: String) throws {
        let img = try image(id)
        if img.status == .installing { throw APIError.conflict("image_busy", "image \(id) is still installing") }
        if doc.sessions.contains(where: { $0.imageId == id }) {
            throw APIError.conflict("image_in_use", "image \(id) is used by sessions; delete them first")
        }
        doc.images.removeAll { $0.id == id }
        persist()
        if img.managed { try? FileManager.default.removeItem(atPath: img.bundlePath) }
    }

    /// Starts an install job (`VZMacOSInstaller`). The job holds a VM slot until it finishes.
    public func startInstall(_ req: InstallImageRequest) throws -> JobRecord {
        let name = try Self.validName(req.name)
        guard backend.isSupported else {
            throw APIError.unavailable("virtualization_unsupported", "Virtualization is not supported on this host")
        }
        guard req.ipswPath.hasPrefix("/"), FileManager.default.fileExists(atPath: req.ipswPath) else {
            throw APIError.badRequest("ipsw_path must be an absolute path to an existing local .ipsw file")
        }
        let disk = req.diskSizeBytes ?? (64 << 30)
        guard disk >= Self.minDiskBytes else { throw APIError.badRequest("disk_size_bytes must be >= \(Self.minDiskBytes)") }
        try requireSlot()
        let imageId = Ident.make("img")
        let bundle = dataDir.appendingPathComponent("images").appendingPathComponent(imageId)
        var rec = ImageRecord(id: imageId, name: name, bundlePath: bundle.path, status: .installing,
                              diskSizeBytes: disk, managed: true)
        if let c = req.cpuCount { rec.defaultCpuCount = c }
        if let m = req.memoryBytes { rec.defaultMemoryBytes = m }
        let job = JobRecord(id: Ident.make("job"), kind: "install_image", status: .running, imageId: imageId)
        jobs[job.id] = job
        doc.images.append(rec)
        installsRunning += 1
        persist()
        let spec = InstallSpec(ipswURL: URL(fileURLWithPath: req.ipswPath), bundleURL: bundle, diskSizeBytes: disk,
                               cpuCount: req.cpuCount, memoryBytes: req.memoryBytes)
        let backend = backend
        let jobId = job.id
        logger.info("image install started", ["image_id": .string(imageId), "job_id": .string(jobId)])
        Task {
            do {
                try FileManager.default.createDirectory(at: bundle, withIntermediateDirectories: true)
                let info = try await backend.installImage(spec) { p in
                    Task { await self.updateJob(jobId, progress: p) }
                }
                self.finishInstall(jobId: jobId, imageId: imageId, result: .success(info))
            } catch {
                self.finishInstall(jobId: jobId, imageId: imageId, result: .failure(error))
            }
        }
        return job
    }

    private func updateJob(_ id: String, progress: Double) {
        guard var j = jobs[id], j.status == .running else { return }
        j.progress = max(j.progress, min(1, progress))
        j.updatedAt = Date()
        jobs[id] = j
    }

    private func finishInstall(jobId: String, imageId: String, result: Result<InstalledImageInfo, Error>) {
        installsRunning -= 1
        guard var job = jobs[jobId], let idx = doc.images.firstIndex(where: { $0.id == imageId }) else { return }
        switch result {
        case .success(let info):
            doc.images[idx].status = .ready
            doc.images[idx].osBuild = info.osBuild
            doc.images[idx].osVersion = info.osVersion
            doc.images[idx].defaultCpuCount = info.cpuCount
            doc.images[idx].defaultMemoryBytes = info.memoryBytes
            job.status = .succeeded
            job.progress = 1
            logger.info("image install finished", ["image_id": .string(imageId)])
        case .failure(let err):
            let msg = Self.describe(err)
            doc.images[idx].status = .failed
            doc.images[idx].error = msg
            job.status = .failed
            job.error = msg
            logger.error("image install failed", ["image_id": .string(imageId), "error": .string(msg)])
        }
        job.updatedAt = Date()
        jobs[jobId] = job
        persist()
    }

    public func listJobs() -> [JobRecord] { jobs.values.sorted { $0.createdAt < $1.createdAt } }

    public func job(_ id: String) throws -> JobRecord {
        guard let j = jobs[id] else { throw APIError.notFound("job \(id) not found") }
        return j
    }

    public func latestRestoreImage() async throws -> RestoreImageInfo {
        try await backend.latestRestoreImage()
    }

    // MARK: - Sessions

    public func listSessions() -> [SessionRecord] { doc.sessions }

    public func session(_ id: String) throws -> SessionRecord {
        guard Ident.isValid(id), let s = doc.sessions.first(where: { $0.id == id }) else {
            throw APIError.notFound("session \(id) not found")
        }
        return s
    }

    private func update(_ id: String, _ body: (inout SessionRecord) -> Void) {
        guard let i = doc.sessions.firstIndex(where: { $0.id == id }) else { return }
        body(&doc.sessions[i])
        doc.sessions[i].updatedAt = Date()
        persist()
    }

    private func setState(_ id: String, _ state: SessionState, error: String? = nil) {
        update(id) {
            $0.state = state
            if let error { $0.lastError = error }
        }
    }

    public func createSession(_ req: CreateSessionRequest) throws -> SessionRecord {
        let img = try image(req.imageId)
        guard img.status == .ready else { throw APIError.conflict("image_not_ready", "image \(img.id) is \(img.status.rawValue)") }
        if let n = req.name { _ = try Self.validName(n) }
        let cpu = req.cpuCount ?? img.defaultCpuCount
        let mem = req.memoryBytes ?? img.defaultMemoryBytes
        let maxCPU = ProcessInfo.processInfo.activeProcessorCount
        guard (1...maxCPU).contains(cpu) else { throw APIError.badRequest("cpu_count must be 1...\(maxCPU)") }
        guard mem >= Self.minMemoryBytes, mem <= ProcessInfo.processInfo.physicalMemory else {
            throw APIError.badRequest("memory_bytes must be between \(Self.minMemoryBytes) and host memory")
        }
        let display = req.display ?? DisplaySpec()
        try display.validate()

        let id = Ident.make("ses")
        let dir = dataDir.appendingPathComponent("sessions").appendingPathComponent(id)
        let base = URL(fileURLWithPath: img.bundlePath)
        do {
            try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true,
                                                    attributes: [.posixPermissions: 0o700])
            // Copy-on-write clones: near-instant and space-free until the guest writes.
            try cloner.clone(from: base.appendingPathComponent(BundleFile.disk), to: dir.appendingPathComponent(BundleFile.disk))
            // Each concurrently running VM needs its own auxiliary storage (NVRAM) copy.
            try cloner.clone(from: base.appendingPathComponent(BundleFile.aux), to: dir.appendingPathComponent(BundleFile.aux))
            // Fresh machine identifier: concurrent VMs must not share one (Apple docs).
            try backend.newMachineIdentifier().write(to: dir.appendingPathComponent(BundleFile.machineIdentifier))
        } catch {
            try? FileManager.default.removeItem(at: dir)
            throw error
        }
        let rec = SessionRecord(id: id, name: req.name, imageId: img.id, bundlePath: dir.path, cpuCount: cpu,
                                memoryBytes: mem, display: display, macAddress: MACAddress.random())
        doc.sessions.append(rec)
        persist()
        logger.info("session created", ["session_id": .string(id), "image_id": .string(img.id)])
        return rec
    }

    private func launchSpec(for s: SessionRecord) throws -> VMLaunchSpec {
        let img = try image(s.imageId)
        let dir = URL(fileURLWithPath: s.bundlePath)
        do {
            return VMLaunchSpec(
                diskURL: dir.appendingPathComponent(BundleFile.disk),
                auxiliaryStorageURL: dir.appendingPathComponent(BundleFile.aux),
                hardwareModel: try Data(contentsOf: URL(fileURLWithPath: img.bundlePath).appendingPathComponent(BundleFile.hardwareModel)),
                machineIdentifier: try Data(contentsOf: dir.appendingPathComponent(BundleFile.machineIdentifier)),
                cpuCount: s.cpuCount, memoryBytes: s.memoryBytes, display: s.display, macAddress: s.macAddress)
        } catch {
            throw APIError.internalError("session bundle unreadable: \(error.localizedDescription)")
        }
    }

    /// Creates a machine and registers it as the session's current one.
    private func makeMachine(_ s: SessionRecord) async throws -> any VMMachine {
        let spec = try launchSpec(for: s)
        let id = s.id
        nextGen += 1
        let gen = nextGen
        machineGen[id] = gen
        let m = try await backend.makeMachine(spec: spec) { [weak self] event in
            guard let self else { return }
            Task { await self.handle(event, session: id, generation: gen) }
        }
        if machineGen[id] == gen { machines[id] = m }
        return m
    }

    func handle(_ event: VMEvent, session id: String, generation: Int) {
        guard machineGen[id] == generation, let s = try? session(id) else { return }
        machines[id] = nil
        machineGen[id] = nil
        switch event {
        case .guestStopped:
            if s.state.isActive { setState(id, .stopped) }
            logger.info("guest stopped", ["session_id": .string(id)])
        case .stoppedWithError(let msg):
            setState(id, .error, error: msg)
            logger.error("vm stopped with error", ["session_id": .string(id), "error": .string(msg)])
        }
    }

    private func dropMachine(_ id: String) {
        machines[id] = nil
        machineGen[id] = nil
    }

    public func start(_ id: String) async throws -> SessionRecord {
        let s = try session(id)
        guard s.state == .stopped || s.state == .error else {
            throw APIError.conflict("invalid_state", "session is \(s.state.rawValue); start requires stopped")
        }
        guard backend.isSupported else {
            throw APIError.unavailable("virtualization_unsupported", "Virtualization is not supported on this host")
        }
        try requireSlot()
        if s.hasSavedState {
            // A cold boot makes the disk diverge from the saved memory image; restoring it
            // later would corrupt the guest, so it is discarded.
            discardSavedState(s)
        }
        setState(id, .starting)
        var gen: Int?
        do {
            let m = try await makeMachine(s)
            gen = machineGen[id]
            try await m.start()
            // Actor reentrancy: a delegate event may have stopped the VM while `start` was
            // suspended. `handle()` already recorded that; do not overwrite it.
            try checkGeneration(id, gen, op: "start")
            setState(id, .running)
            update(id) { $0.lastError = nil }
        } catch {
            if let gen, machineGen[id] != gen {
                // `handle()` already settled the session (stopped/error) and released this
                // machine; a later call may even have started a new one. Touch nothing.
                throw (error as? APIError) ?? Self.mapVZError(error, maxVMs: maxVMs)
            }
            dropMachine(id)
            let mapped = Self.mapVZError(error, maxVMs: maxVMs)
            setState(id, mapped.code == "vm_limit_exceeded" ? .stopped : .error, error: mapped.message)
            throw mapped
        }
        return try session(id)
    }

    /// Deletes `state.vzvmsave` and clears the flag. Called whenever the guest is about to
    /// run again (cold boot, resume): from then on the disk diverges from the saved memory
    /// image, and restoring that image later would corrupt the guest file system.
    private func discardSavedState(_ s: SessionRecord) {
        try? FileManager.default.removeItem(at: URL(fileURLWithPath: s.bundlePath).appendingPathComponent(BundleFile.savedState))
        update(s.id) { $0.hasSavedState = false }
        logger.info("saved state discarded; guest is running again", ["session_id": .string(s.id)])
    }

    /// Throws 409 `vm_stopped` if the machine registered when an operation began is no
    /// longer the session's current one, i.e. `handle()` processed a stop/error event
    /// while the operation was suspended. The session state set by `handle()` is kept.
    private func checkGeneration(_ id: String, _ gen: Int?, op: String) throws {
        guard let gen, machineGen[id] == gen else {
            let state = (try? session(id))?.state.rawValue ?? "unknown"
            throw APIError.conflict("vm_stopped", "the VM stopped during \(op); session is now \(state)")
        }
    }

    private func machine(_ id: String) throws -> any VMMachine {
        guard let m = machines[id] else { throw APIError.conflict("invalid_state", "session \(id) has no running VM") }
        return m
    }

    private func transition(_ id: String, from allowed: [SessionState], via mid: SessionState, to end: SessionState,
                            _ op: (any VMMachine) async throws -> Void) async throws -> SessionRecord {
        let s = try session(id)
        guard allowed.contains(s.state) else {
            throw APIError.conflict("invalid_state",
                                    "session is \(s.state.rawValue); expected \(allowed.map(\.rawValue).joined(separator: " or "))")
        }
        let m = try machine(id)
        let gen = machineGen[id]
        setState(id, mid)
        do {
            try await op(m)
        } catch {
            // Only roll back if no delegate event settled the session while `op` was
            // suspended (actor reentrancy); otherwise keep `handle()`'s stopped/error state.
            try checkGeneration(id, gen, op: mid.rawValue)
            setState(id, s.state, error: Self.describe(error))
            throw Self.mapVZError(error, maxVMs: maxVMs)
        }
        try checkGeneration(id, gen, op: mid.rawValue)
        setState(id, end)
        return try session(id)
    }

    public func pause(_ id: String) async throws -> SessionRecord {
        try await transition(id, from: [.running], via: .pausing, to: .paused) { try await $0.pause() }
    }

    /// Resuming lets the guest write to its disk again, so a saved state taken while the
    /// VM was paused no longer matches and is discarded first (see `discardSavedState`).
    public func resume(_ id: String) async throws -> SessionRecord {
        try await transition(id, from: [.paused], via: .resuming, to: .running) { m in
            // Runs only after transition's state/machine guards passed, so a rejected
            // resume never destroys a valid snapshot.
            if let s = try? self.session(id), s.hasSavedState { self.discardSavedState(s) }
            try await m.resume()
        }
    }

    /// Saves memory state of a paused VM to `state.vzvmsave` (macOS 14+ host). With
    /// `stopAfter`, the VM is then powered off, freeing its slot ("suspend").
    public func saveState(_ id: String, stopAfter: Bool) async throws -> SessionRecord {
        let s = try session(id)
        let final = URL(fileURLWithPath: s.bundlePath).appendingPathComponent(BundleFile.savedState)
        let tmp = URL(fileURLWithPath: s.bundlePath).appendingPathComponent(BundleFile.savedState + ".partial")
        try? FileManager.default.removeItem(at: tmp)
        var rec = try await transition(id, from: [.paused], via: .saving, to: .paused) { m in
            try await m.saveState(to: tmp)
        }
        try? FileManager.default.removeItem(at: final)
        guard rename(tmp.path, final.path) == 0 else {
            throw APIError.internalError("cannot finalize saved state: \(String(cString: strerror(errno)))")
        }
        update(id) { $0.hasSavedState = true }
        rec.hasSavedState = true
        if stopAfter {
            rec = try await stop(id, force: true)
        }
        return rec
    }

    /// Restores a saved state into a fresh VM. The saved file is consumed (deleted) on
    /// success because the disk will diverge from it as soon as the guest runs.
    public func restoreState(_ id: String, resume: Bool) async throws -> SessionRecord {
        let s = try session(id)
        guard s.state == .stopped || s.state == .error else {
            throw APIError.conflict("invalid_state", "session is \(s.state.rawValue); restore requires stopped")
        }
        let file = URL(fileURLWithPath: s.bundlePath).appendingPathComponent(BundleFile.savedState)
        guard s.hasSavedState, FileManager.default.fileExists(atPath: file.path) else {
            throw APIError.conflict("no_saved_state", "session \(id) has no saved state")
        }
        try requireSlot()
        setState(id, .restoring)
        var gen: Int?
        do {
            let m = try await makeMachine(s)
            gen = machineGen[id]
            try await m.restoreState(from: file)
            try? FileManager.default.removeItem(at: file)
            update(id) { $0.hasSavedState = false }
            try checkGeneration(id, gen, op: "restore")
            setState(id, .paused)
            if resume {
                setState(id, .resuming)
                try await m.resume()
                try checkGeneration(id, gen, op: "resume")
                setState(id, .running)
            }
        } catch {
            if let gen, machineGen[id] != gen {
                // `handle()` already settled the session and released this machine; a later
                // call may even have started a new one. Touch nothing.
                throw (error as? APIError) ?? Self.mapVZError(error, maxVMs: maxVMs)
            }
            if let m = machines[id] { try? await m.forceStop() }
            dropMachine(id)
            let mapped = Self.mapVZError(error, maxVMs: maxVMs)
            setState(id, .error, error: mapped.message)
            throw mapped
        }
        return try session(id)
    }

    /// Graceful stop asks the guest to shut down and waits `stopGrace`, then forces.
    public func stop(_ id: String, force: Bool) async throws -> SessionRecord {
        let s = try session(id)
        guard s.state == .running || s.state == .paused else {
            if s.state == .stopped { return s }
            throw APIError.conflict("invalid_state", "session is \(s.state.rawValue); stop requires running or paused")
        }
        let m = try machine(id)
        setState(id, .stopping)
        if !force && s.state == .running {
            do {
                try await m.requestStop()
                let deadline = ContinuousClock.now + stopGrace
                while ContinuousClock.now < deadline {
                    if (try? session(id))?.state != .stopping { break }
                    try await Task.sleep(for: pollInterval)
                }
            } catch {
                // Includes cancellation (request deadline): fall through to force-stop so
                // the session never stays in `stopping`.
                logger.warn("graceful stop failed; forcing", ["session_id": .string(id), "error": .string(Self.describe(error))])
            }
        }
        if (try? session(id))?.state == .stopping {
            do { try await m.forceStop() } catch {
                logger.warn("force stop reported error", ["session_id": .string(id), "error": .string(Self.describe(error))])
            }
            dropMachine(id)
            setState(id, .stopped)
        }
        return try session(id)
    }

    public func deleteSession(_ id: String, force: Bool) async throws {
        let s = try session(id)
        if s.state.isTransitional {
            throw APIError.conflict("invalid_state", "session is \(s.state.rawValue); retry when it settles")
        }
        if s.state.isActive {
            guard force else { throw APIError.conflict("session_active", "session is \(s.state.rawValue); stop it or pass force=true") }
            if let m = machines[id] { try? await m.forceStop() }
            dropMachine(id)
        }
        doc.sessions.removeAll { $0.id == id }
        persist()
        // Only ever delete inside our own sessions directory.
        let dir = URL(fileURLWithPath: s.bundlePath).standardizedFileURL
        let root = dataDir.appendingPathComponent("sessions").standardizedFileURL
        if dir.path.hasPrefix(root.path + "/") { try? FileManager.default.removeItem(at: dir) }
        logger.info("session deleted", ["session_id": .string(id)])
    }

    /// Daemon shutdown: power off every VM (they cannot outlive the process anyway).
    public func shutdownAll() async {
        for (id, m) in machines {
            try? await m.forceStop()
            setState(id, .stopped)
        }
        machines.removeAll()
        machineGen.removeAll()
        persist()
    }

    // MARK: - Helpers

    static func validName(_ n: String) throws -> String {
        let t = n.trimmingCharacters(in: .whitespacesAndNewlines)
        guard (1...128).contains(t.count), !t.contains(where: { $0.isNewline || $0 == "\0" }) else {
            throw APIError.badRequest("name must be 1-128 printable characters")
        }
        return t
    }

    static func describe(_ e: Error) -> String {
        if let a = e as? APIError { return a.message }
        let ns = e as NSError
        return "\(ns.localizedDescription) (\(ns.domain) \(ns.code))"
    }

    /// `VZErrorVirtualMachineLimitExceeded` (VZErrorDomain code 6) → 429 vm_limit_exceeded.
    static func mapVZError(_ e: Error, maxVMs: Int) -> APIError {
        if let a = e as? APIError { return a }
        let ns = e as NSError
        if ns.domain == "VZErrorDomain" && ns.code == 6 { return .vmLimit(maxVMs) }
        if ns.domain == "VZErrorDomain" && (ns.code == 11 || ns.code == 12) {
            return APIError(status: 422, code: "save_restore_failed", message: describe(e))
        }
        return .internalError(describe(e))
    }
}
