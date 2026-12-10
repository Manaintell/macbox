import Foundation
import Testing
@testable import MacboxHostCore

@Suite struct RegistryTests {
    @Test func saveLoadRoundTripAndPermissions() throws {
        let dir = try tempDir()
        let reg = SessionRegistry(dataDir: dir)
        #expect(try reg.load() == RegistryDocument())
        // Whole seconds: the wire format is ISO-8601 without fractional seconds.
        let t = Date(timeIntervalSince1970: 1_800_000_000)
        let doc = RegistryDocument(images: [ImageRecord(id: "img_1", name: "base", bundlePath: "/b", status: .ready,
                                                        createdAt: t, managed: false)],
                                   sessions: [SessionRecord(id: "ses_1", name: "n", imageId: "img_1", bundlePath: "/s",
                                                            state: .running, cpuCount: 2, memoryBytes: 4 << 30,
                                                            macAddress: "02:00:00:00:00:01")])
        try reg.save(doc)
        try reg.save(doc) // overwrite path
        let back = try reg.load()
        #expect(back.images == doc.images)
        #expect(back.sessions.map(\.id) == ["ses_1"])
        let attrs = try FileManager.default.attributesOfItem(atPath: reg.url.path)
        #expect((attrs[.posixPermissions] as? NSNumber)?.intValue == 0o600)
        let leftovers = try FileManager.default.contentsOfDirectory(atPath: dir.path).filter { $0.hasSuffix(".tmp") }
        #expect(leftovers.isEmpty)
    }

    @Test func rejectsFutureVersion() throws {
        let dir = try tempDir()
        try Data(#"{"version":99,"images":[],"sessions":[]}"#.utf8).write(to: dir.appendingPathComponent("registry.json"))
        #expect(throws: ConfigError.self) { try SessionRegistry(dataDir: dir).load() }
    }

    @Test func reconcileResetsActiveStates() {
        let doc = RegistryDocument(
            images: [ImageRecord(id: "img_1", name: "a", bundlePath: "/a", status: .installing, managed: true)],
            sessions: [
                SessionRecord(id: "ses_a", name: nil, imageId: "img_1", bundlePath: "/a", state: .running, cpuCount: 1,
                              memoryBytes: 1, macAddress: "02:00:00:00:00:01"),
                SessionRecord(id: "ses_b", name: nil, imageId: "img_1", bundlePath: "/b", state: .stopped, cpuCount: 1,
                              memoryBytes: 1, macAddress: "02:00:00:00:00:02", hasSavedState: true),
            ])
        let r = SessionRegistry.reconcile(doc) { $0.id == "ses_a" }
        #expect(r.sessions[0].state == .stopped)
        #expect(r.sessions[0].lastError != nil)
        #expect(r.sessions[0].hasSavedState)
        #expect(r.sessions[1].hasSavedState == false, "saved-state flag follows the file on disk")
        #expect(r.images[0].status == .failed)
    }
}

@Suite struct VMManagerTests {
    struct Env {
        let dir: URL
        let backend: FakeBackend
        let manager: VMManager
        let image: ImageRecord
    }

    func env(maxVMs: Int = 2) async throws -> Env {
        let dir = try tempDir()
        let backend = FakeBackend()
        let m = try VMManager(dataDir: dir.appendingPathComponent("data"), backend: backend, cloner: CopyCloner(),
                              maxVMs: maxVMs, logger: quietLogger)
        await m.setTimings(stopGrace: .milliseconds(300), pollInterval: .milliseconds(10))
        let bundle = try makeBundle(in: dir)
        let img = try await m.registerImage(RegisterImageRequest(name: "base", path: bundle.path,
                                                                 defaultCpuCount: 1, defaultMemoryBytes: 2 << 30))
        return Env(dir: dir, backend: backend, manager: m, image: img)
    }

    func newSession(_ e: Env) async throws -> SessionRecord {
        try await e.manager.createSession(CreateSessionRequest(imageId: e.image.id))
    }

    @Test func rejectsMoreThanTwoVMsByConfig() throws {
        #expect(throws: ConfigError.self) {
            try VMManager(dataDir: try tempDir(), backend: FakeBackend(), maxVMs: 3, logger: quietLogger)
        }
    }

    @Test func registerValidatesBundle() async throws {
        let e = try await env()
        await #expect(throws: APIError.self) {
            try await e.manager.registerImage(RegisterImageRequest(name: "x", path: e.dir.path))
        }
        await #expect(throws: APIError.self) {
            try await e.manager.registerImage(RegisterImageRequest(name: "x", path: "relative/path"))
        }
    }

    @Test func createSessionClonesBundleWithFreshIdentity() async throws {
        let e = try await env()
        let a = try await newSession(e)
        let b = try await newSession(e)
        #expect(a.state == .stopped)
        #expect(a.macAddress != b.macAddress)
        let dir = URL(fileURLWithPath: a.bundlePath)
        for f in [BundleFile.disk, BundleFile.aux, BundleFile.machineIdentifier] {
            #expect(FileManager.default.fileExists(atPath: dir.appendingPathComponent(f).path), "\(f)")
        }
        let idA = try Data(contentsOf: dir.appendingPathComponent(BundleFile.machineIdentifier))
        let idB = try Data(contentsOf: URL(fileURLWithPath: b.bundlePath).appendingPathComponent(BundleFile.machineIdentifier))
        #expect(idA != idB)
        #expect(a.bundlePath.hasPrefix(e.dir.appendingPathComponent("data/sessions").path))
        // Persisted
        let doc = try SessionRegistry(dataDir: e.dir.appendingPathComponent("data")).load()
        #expect(doc.sessions.count == 2)
    }

    @Test func createSessionValidation() async throws {
        let e = try await env()
        await #expect(throws: APIError.notFound("image img_nope not found")) {
            try await e.manager.createSession(CreateSessionRequest(imageId: "img_nope"))
        }
        await #expect(throws: APIError.self) {
            try await e.manager.createSession(CreateSessionRequest(imageId: e.image.id, cpuCount: 0))
        }
        await #expect(throws: APIError.self) {
            try await e.manager.createSession(CreateSessionRequest(imageId: e.image.id, memoryBytes: 1024))
        }
        await #expect(throws: APIError.self) {
            try await e.manager.createSession(CreateSessionRequest(imageId: e.image.id,
                                                                   display: DisplaySpec(widthPixels: 10, heightPixels: 10)))
        }
    }

    @Test func enforcesTwoVMLimit() async throws {
        let e = try await env()
        let s1 = try await newSession(e), s2 = try await newSession(e), s3 = try await newSession(e)
        #expect(try await e.manager.start(s1.id).state == .running)
        #expect(try await e.manager.start(s2.id).state == .running)
        #expect(await e.manager.activeVMCount == 2)
        await #expect(throws: APIError.vmLimit(2)) { try await e.manager.start(s3.id) }
        #expect(try await e.manager.session(s3.id).state == .stopped)
        // Paused VMs still hold a slot.
        _ = try await e.manager.pause(s1.id)
        await #expect(throws: APIError.vmLimit(2)) { try await e.manager.start(s3.id) }
        // Stopping frees a slot.
        _ = try await e.manager.stop(s2.id, force: true)
        #expect(try await e.manager.start(s3.id).state == .running)
    }

    @Test func limitOfOneByConfig() async throws {
        let e = try await env(maxVMs: 1)
        let s1 = try await newSession(e), s2 = try await newSession(e)
        _ = try await e.manager.start(s1.id)
        await #expect(throws: APIError.vmLimit(1)) { try await e.manager.start(s2.id) }
    }

    @Test func concurrentStartsCannotOversubscribe() async throws {
        let e = try await env()
        var ids: [String] = []
        for _ in 0..<5 { ids.append(try await newSession(e).id) }
        let m = e.manager
        let results = await withTaskGroup(of: Bool.self) { g in
            for id in ids { g.addTask { (try? await m.start(id)) != nil } }
            var ok = 0
            for await r in g where r { ok += 1 }
            return ok
        }
        #expect(results == 2)
        #expect(await m.activeVMCount == 2)
    }

    @Test func frameworkLimitErrorMapsTo429() async throws {
        let e = try await env()
        let s = try await newSession(e)
        e.backend.nextStartError = NSError(domain: "VZErrorDomain", code: 6)
        await #expect(throws: APIError.vmLimit(2)) { try await e.manager.start(s.id) }
        #expect(try await e.manager.session(s.id).state == .stopped)
        e.backend.nextStartError = NSError(domain: "VZErrorDomain", code: 1, userInfo: [NSLocalizedDescriptionKey: "boom"])
        await #expect(throws: APIError.self) { try await e.manager.start(s.id) }
        let after = try await e.manager.session(s.id)
        #expect(after.state == .error)
        #expect(after.lastError?.contains("boom") == true)
        #expect(await e.manager.activeVMCount == 0)
        // error state can be restarted
        #expect(try await e.manager.start(s.id).state == .running)
    }

    @Test func lifecycleStateMachine() async throws {
        let e = try await env()
        let s = try await newSession(e)
        await #expect(throws: APIError.self) { try await e.manager.pause(s.id) }
        _ = try await e.manager.start(s.id)
        await #expect(throws: APIError.self) { try await e.manager.start(s.id) }
        #expect(try await e.manager.pause(s.id).state == .paused)
        await #expect(throws: APIError.self) { try await e.manager.pause(s.id) }
        #expect(try await e.manager.resume(s.id).state == .running)
        #expect(e.backend.lastMachine?.recorded == ["start", "pause", "resume"])
    }

    @Test func gracefulStopUsesGuestShutdown() async throws {
        let e = try await env()
        let s = try await newSession(e)
        _ = try await e.manager.start(s.id)
        let r = try await e.manager.stop(s.id, force: false)
        #expect(r.state == .stopped)
        #expect(e.backend.lastMachine?.recorded == ["start", "requestStop"])
    }

    @Test func gracefulStopFallsBackToForce() async throws {
        let e = try await env()
        e.backend.guestHonoursStop = false
        let s = try await newSession(e)
        _ = try await e.manager.start(s.id)
        let r = try await e.manager.stop(s.id, force: false)
        #expect(r.state == .stopped)
        #expect(e.backend.lastMachine?.recorded == ["start", "requestStop", "forceStop"])
    }

    @Test func guestInitiatedStopFreesSlot() async throws {
        let e = try await env()
        let s = try await newSession(e)
        _ = try await e.manager.start(s.id)
        e.backend.lastMachine?.events(.guestStopped)
        for _ in 0..<100 where try await e.manager.session(s.id).state != .stopped {
            try await Task.sleep(for: .milliseconds(5))
        }
        #expect(try await e.manager.session(s.id).state == .stopped)
        #expect(await e.manager.activeVMCount == 0)
    }

    @Test func staleEventsFromOldMachineAreIgnored() async throws {
        let e = try await env()
        e.backend.guestHonoursStop = false
        let s = try await newSession(e)
        _ = try await e.manager.start(s.id)
        _ = try await e.manager.stop(s.id, force: false) // falls back to force
        _ = try await e.manager.start(s.id)
        let old = try #require(e.backend.machines.first)
        old.events(.guestStopped) // late callback from the first VM
        try await Task.sleep(for: .milliseconds(50))
        #expect(try await e.manager.session(s.id).state == .running)
        #expect(try await e.manager.pause(s.id).state == .paused, "current machine still registered")
    }

    @Test func saveAndRestoreState() async throws {
        let e = try await env()
        let s = try await newSession(e)
        _ = try await e.manager.start(s.id)
        await #expect(throws: APIError.self) { try await e.manager.saveState(s.id, stopAfter: false) } // must be paused
        _ = try await e.manager.pause(s.id)
        let saved = try await e.manager.saveState(s.id, stopAfter: true)
        #expect(saved.state == .stopped)
        #expect(saved.hasSavedState)
        let file = URL(fileURLWithPath: s.bundlePath).appendingPathComponent(BundleFile.savedState)
        #expect(FileManager.default.fileExists(atPath: file.path))
        #expect(!FileManager.default.fileExists(atPath: file.path + ".partial"))

        let restored = try await e.manager.restoreState(s.id, resume: true)
        #expect(restored.state == .running)
        #expect(!restored.hasSavedState, "saved state is consumed on restore")
        #expect(!FileManager.default.fileExists(atPath: file.path))
        #expect(e.backend.lastMachine?.recorded == ["restore", "resume"])
        await #expect(throws: APIError.self) { try await e.manager.restoreState(s.id, resume: true) }
    }

    @Test func restoreWithoutResumeLeavesPaused() async throws {
        let e = try await env()
        let s = try await newSession(e)
        _ = try await e.manager.start(s.id)
        _ = try await e.manager.pause(s.id)
        _ = try await e.manager.saveState(s.id, stopAfter: true)
        #expect(try await e.manager.restoreState(s.id, resume: false).state == .paused)
    }

    @Test func coldStartDiscardsSavedState() async throws {
        let e = try await env()
        let s = try await newSession(e)
        _ = try await e.manager.start(s.id)
        _ = try await e.manager.pause(s.id)
        _ = try await e.manager.saveState(s.id, stopAfter: true)
        let started = try await e.manager.start(s.id)
        #expect(!started.hasSavedState)
    }

    @Test func restoreCountsAgainstLimit() async throws {
        let e = try await env(maxVMs: 1)
        let a = try await newSession(e), b = try await newSession(e)
        _ = try await e.manager.start(a.id)
        _ = try await e.manager.pause(a.id)
        _ = try await e.manager.saveState(a.id, stopAfter: true)
        _ = try await e.manager.start(b.id)
        await #expect(throws: APIError.vmLimit(1)) { try await e.manager.restoreState(a.id, resume: true) }
    }

    // MARK: Saved state must not survive the guest running again

    @Test func resumeDiscardsSavedState() async throws {
        let e = try await env()
        let s = try await newSession(e)
        _ = try await e.manager.start(s.id)
        _ = try await e.manager.pause(s.id)
        let saved = try await e.manager.saveState(s.id, stopAfter: false)
        #expect(saved.state == .paused)
        #expect(saved.hasSavedState)
        let file = URL(fileURLWithPath: s.bundlePath).appendingPathComponent(BundleFile.savedState)
        #expect(FileManager.default.fileExists(atPath: file.path))

        let resumed = try await e.manager.resume(s.id)
        #expect(resumed.state == .running)
        #expect(!resumed.hasSavedState, "guest runs again, so the snapshot no longer matches the disk")
        #expect(!FileManager.default.fileExists(atPath: file.path))

        _ = try await e.manager.stop(s.id, force: true)
        await #expect(throws: APIError.conflict("no_saved_state", "session \(s.id) has no saved state")) {
            try await e.manager.restoreState(s.id, resume: true)
        }
    }

    @Test func rejectedResumeKeepsSavedState() async throws {
        let e = try await env()
        let s = try await newSession(e)
        _ = try await e.manager.start(s.id)
        _ = try await e.manager.pause(s.id)
        _ = try await e.manager.saveState(s.id, stopAfter: true)
        // Session is stopped: resume must be refused without touching the snapshot.
        await #expect(throws: APIError.self) { try await e.manager.resume(s.id) }
        #expect(try await e.manager.session(s.id).hasSavedState)
        let file = URL(fileURLWithPath: s.bundlePath).appendingPathComponent(BundleFile.savedState)
        #expect(FileManager.default.fileExists(atPath: file.path))
        #expect(try await e.manager.restoreState(s.id, resume: true).state == .running)
    }

    @Test func stopWhilePausedAfterSaveKeepsSavedState() async throws {
        // The guest never ran after the save, so the snapshot still matches the disk.
        let e = try await env()
        let s = try await newSession(e)
        _ = try await e.manager.start(s.id)
        _ = try await e.manager.pause(s.id)
        _ = try await e.manager.saveState(s.id, stopAfter: false)
        _ = try await e.manager.stop(s.id, force: true)
        #expect(try await e.manager.restoreState(s.id, resume: false).state == .paused)
    }

    // MARK: Actor reentrancy: delegate events arriving while an operation is suspended

    /// Makes the current machine emit `event` from inside `op`, then waits (still inside
    /// `op`) until the manager has processed it, so the operation resumes afterwards.
    func injectEvent(_ e: Env, _ id: String, during op: String, _ event: VMEvent = .guestStopped,
                     thenThrow err: Error? = nil) throws {
        let m = try #require(e.backend.lastMachine)
        let mgr = e.manager
        m.lock.withLock {
            m.hook = { name in
                guard name == op else { return }
                m.events(event)
                for _ in 0..<500 {
                    if let st = try? await mgr.session(id).state, !st.isActive { break }
                    try await Task.sleep(for: .milliseconds(2))
                }
                if let err { throw err }
            }
        }
    }

    @Test func guestStopDuringPauseIsNotOverwritten() async throws {
        let e = try await env(maxVMs: 1)
        let s = try await newSession(e)
        _ = try await e.manager.start(s.id)
        try injectEvent(e, s.id, during: "pause")
        await #expect(throws: APIError.self) { try await e.manager.pause(s.id) }
        let after = try await e.manager.session(s.id)
        #expect(after.state == .stopped, "handle() recorded the stop; pause must not write paused over it")
        #expect(await e.manager.activeVMCount == 0, "no leaked VM slot")
        // The session is usable again without delete?force=true.
        #expect(try await e.manager.start(s.id).state == .running)
    }

    @Test func guestStopDuringFailedPauseIsNotRolledBack() async throws {
        let e = try await env(maxVMs: 1)
        let s = try await newSession(e)
        _ = try await e.manager.start(s.id)
        try injectEvent(e, s.id, during: "pause", thenThrow: NSError(domain: "VZErrorDomain", code: 1))
        do {
            _ = try await e.manager.pause(s.id)
            Issue.record("pause should fail")
        } catch let err as APIError {
            #expect(err.code == "vm_stopped")
        }
        #expect(try await e.manager.session(s.id).state == .stopped)
        #expect(await e.manager.activeVMCount == 0)
    }

    @Test func vmErrorDuringResumeIsNotOverwritten() async throws {
        let e = try await env(maxVMs: 1)
        let s = try await newSession(e)
        _ = try await e.manager.start(s.id)
        _ = try await e.manager.pause(s.id)
        try injectEvent(e, s.id, during: "resume", .stoppedWithError("boom"))
        await #expect(throws: APIError.self) { try await e.manager.resume(s.id) }
        let after = try await e.manager.session(s.id)
        #expect(after.state == .error)
        #expect(after.lastError == "boom")
        #expect(await e.manager.activeVMCount == 0)
    }

    @Test func guestStopDuringRestoreResumeIsNotOverwritten() async throws {
        let e = try await env(maxVMs: 1)
        let s = try await newSession(e)
        _ = try await e.manager.start(s.id)
        _ = try await e.manager.pause(s.id)
        _ = try await e.manager.saveState(s.id, stopAfter: true)
        // The restore creates a new machine; arm it via the backend before it exists.
        let mgr = e.manager
        let id = s.id
        e.backend.lock.withLock {
            e.backend.onMake = { m in
                m.hook = { name in
                    guard name == "resume" else { return }
                    m.events(.guestStopped)
                    for _ in 0..<500 {
                        if let st = try? await mgr.session(id).state, !st.isActive { break }
                        try await Task.sleep(for: .milliseconds(2))
                    }
                }
            }
        }
        await #expect(throws: APIError.self) { try await e.manager.restoreState(s.id, resume: true) }
        #expect(try await e.manager.session(s.id).state == .stopped)
        #expect(await e.manager.activeVMCount == 0)
    }

    /// The guest stops during `start`, and a second `start` succeeds before the first
    /// returns. The first call must not touch the new machine or the session state.
    @Test func staleOperationLeavesSuccessorMachineAlone() async throws {
        let e = try await env(maxVMs: 1)
        let s = try await newSession(e)
        let mgr = e.manager
        let id = s.id
        let armed = Locked(true)
        let second = Locked<Result<SessionRecord, APIError>?>(nil)
        e.backend.lock.withLock {
            e.backend.onMake = { m in
                guard armed.withLock({ let v = $0; $0 = false; return v }) else { return }
                m.hook = { name in
                    guard name == "start" else { return }
                    m.events(.guestStopped)
                    for _ in 0..<500 {
                        if let st = try? await mgr.session(id).state, st == .stopped { break }
                        try await Task.sleep(for: .milliseconds(2))
                    }
                    do {
                        let r = try await mgr.start(id)
                        second.withLock { $0 = .success(r) }
                    } catch let err as APIError {
                        second.withLock { $0 = .failure(err) }
                    }
                }
            }
        }
        do {
            _ = try await e.manager.start(s.id)
            Issue.record("first start should fail")
        } catch let err as APIError {
            #expect(err.code == "vm_stopped")
        }
        #expect(second.withLock { $0.map { (try? $0.get())?.state } } == .some(.running))
        #expect(try await e.manager.session(s.id).state == .running, "successor's state kept")
        #expect(e.backend.lastMachine?.recorded.contains("forceStop") == false)
        #expect(try await e.manager.pause(s.id).state == .paused, "successor machine still registered")
    }

    @Test func guestStopDuringStartIsNotOverwritten() async throws {
        let e = try await env(maxVMs: 1)
        let s = try await newSession(e)
        let mgr = e.manager
        let id = s.id
        e.backend.lock.withLock {
            e.backend.onMake = { m in
                m.hook = { name in
                    guard name == "start" else { return }
                    m.events(.guestStopped)
                    for _ in 0..<500 {
                        if let st = try? await mgr.session(id).state, st == .stopped { break }
                        try await Task.sleep(for: .milliseconds(2))
                    }
                }
            }
        }
        await #expect(throws: APIError.self) { try await e.manager.start(s.id) }
        #expect(try await e.manager.session(s.id).state == .stopped)
        #expect(await e.manager.activeVMCount == 0)
    }

    @Test func deleteSession() async throws {
        let e = try await env()
        let s = try await newSession(e)
        _ = try await e.manager.start(s.id)
        await #expect(throws: APIError.self) { try await e.manager.deleteSession(s.id, force: false) }
        try await e.manager.deleteSession(s.id, force: true)
        #expect(!FileManager.default.fileExists(atPath: s.bundlePath))
        await #expect(throws: APIError.self) { try await e.manager.session(s.id) }
        #expect(await e.manager.activeVMCount == 0)
    }

    @Test func imageDeletionGuards() async throws {
        let e = try await env()
        let s = try await newSession(e)
        await #expect(throws: APIError.self) { try await e.manager.deleteImage(e.image.id) }
        try await e.manager.deleteSession(s.id, force: false)
        try await e.manager.deleteImage(e.image.id)
        #expect(await e.manager.listImages().isEmpty)
        // Unmanaged bundle is left on disk.
        #expect(FileManager.default.fileExists(atPath: e.image.bundlePath))
    }

    @Test func installJobHoldsSlotAndCompletes() async throws {
        let e = try await env()
        let ipsw = e.dir.appendingPathComponent("fake.ipsw")
        try Data("ipsw".utf8).write(to: ipsw)
        let job = try await e.manager.startInstall(InstallImageRequest(name: "fresh", ipswPath: ipsw.path))
        #expect(job.status == .running)
        #expect(await e.manager.activeVMCount == 1)
        let installing = try await e.manager.image(try #require(job.imageId))
        #expect(installing.status == .installing)
        await #expect(throws: APIError.self) { try await e.manager.createSession(CreateSessionRequest(imageId: installing.id)) }

        // Two installs + nothing else = full.
        _ = try await e.manager.startInstall(InstallImageRequest(name: "second", ipswPath: ipsw.path))
        let s = try await newSession(e)
        await #expect(throws: APIError.vmLimit(2)) { try await e.manager.start(s.id) }

        await e.backend.releaseInstall()
        await e.backend.releaseInstall()
        for _ in 0..<200 where try await e.manager.job(job.id).status == .running {
            try await Task.sleep(for: .milliseconds(5))
        }
        let done = try await e.manager.job(job.id)
        #expect(done.status == .succeeded)
        #expect(done.progress == 1)
        let img = try await e.manager.image(installing.id)
        #expect(img.status == .ready)
        #expect(img.osBuild == "25A1")
        #expect(img.managed)
        for _ in 0..<200 where await e.manager.activeVMCount != 0 { try await Task.sleep(for: .milliseconds(5)) }
        #expect(await e.manager.activeVMCount == 0)
    }

    @Test func installFailureMarksImageFailed() async throws {
        let e = try await env()
        e.backend.installShouldFail = true
        let ipsw = e.dir.appendingPathComponent("fake.ipsw")
        try Data("ipsw".utf8).write(to: ipsw)
        let job = try await e.manager.startInstall(InstallImageRequest(name: "bad", ipswPath: ipsw.path))
        await e.backend.releaseInstall()
        for _ in 0..<200 where try await e.manager.job(job.id).status == .running {
            try await Task.sleep(for: .milliseconds(5))
        }
        #expect(try await e.manager.job(job.id).status == .failed)
        #expect(try await e.manager.image(try #require(job.imageId)).status == .failed)
        await #expect(throws: APIError.self) {
            try await e.manager.startInstall(InstallImageRequest(name: "x", ipswPath: "/does/not/exist.ipsw"))
        }
    }

    @Test func restartReconcilesRunningSessions() async throws {
        let e = try await env()
        let s = try await newSession(e)
        _ = try await e.manager.start(s.id)
        // Simulate a daemon crash: a new manager over the same data dir.
        let m2 = try VMManager(dataDir: e.dir.appendingPathComponent("data"), backend: FakeBackend(), cloner: CopyCloner(),
                               logger: quietLogger)
        let after = try await m2.session(s.id)
        #expect(after.state == .stopped)
        #expect(await m2.activeVMCount == 0)
    }

    @Test func shutdownAllStopsEverything() async throws {
        let e = try await env()
        let s = try await newSession(e)
        _ = try await e.manager.start(s.id)
        await e.manager.shutdownAll()
        #expect(try await e.manager.session(s.id).state == .stopped)
        #expect(e.backend.lastMachine?.recorded.last == "forceStop")
    }

    @Test func rejectsPathTraversalIds() async throws {
        let e = try await env()
        await #expect(throws: APIError.self) { try await e.manager.session("../../etc") }
        await #expect(throws: APIError.self) { try await e.manager.deleteSession("..", force: true) }
    }

    @Test func vzErrorMapping() {
        #expect(VMManager.mapVZError(NSError(domain: "VZErrorDomain", code: 6), maxVMs: 2) == .vmLimit(2))
        #expect(VMManager.mapVZError(NSError(domain: "VZErrorDomain", code: 12), maxVMs: 2).code == "save_restore_failed")
        #expect(VMManager.mapVZError(NSError(domain: "Other", code: 6), maxVMs: 2).code == "internal")
    }
}

@Suite struct APFSClonerTests {
    @Test func clonesOrReportsUnsupported() throws {
        let dir = try tempDir()
        let src = dir.appendingPathComponent("a.img")
        try Data(repeating: 7, count: 4096).write(to: src)
        let dst = dir.appendingPathComponent("b.img")
        do {
            try APFSCloner().clone(from: src, to: dst)
            #expect(try Data(contentsOf: dst) == Data(repeating: 7, count: 4096))
            #expect(throws: APIError.self) { try APFSCloner().clone(from: src, to: dst) } // EEXIST
        } catch let e as APIError {
            #expect(e.code == "clone_unsupported") // temp dir not on APFS
        }
        #expect(throws: APIError.self) { try APFSCloner().clone(from: dir.appendingPathComponent("nope"), to: dir.appendingPathComponent("c")) }
    }
}
