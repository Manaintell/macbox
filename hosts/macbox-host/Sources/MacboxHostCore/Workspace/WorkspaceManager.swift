import CryptoKit
import Foundation

// MARK: - Wire models (API.md "Workspaces and builds")

public struct WorkspaceRecord: Codable, Sendable, Equatable {
    public var id: String
    public var name: String?
    /// Absolute path of the uploaded sources on the host.
    public var srcPath: String
    /// `idle` or `building`.
    public var state: String
    public var lastJobId: String?
    public var createdAt: Date
    public var updatedAt: Date
}

public struct CreateWorkspaceRequest: Codable, Sendable { public var name: String? }

public struct ManifestEntry: Codable, Sendable, Equatable {
    public var path: String
    public var size: Int64
    /// Lower-case hex SHA-256 of the file contents.
    public var sha256: String
}

public struct ManifestRequest: Codable, Sendable {
    public var files: [ManifestEntry]
    public var deleteStale: Bool?
}

public struct ManifestResponse: Codable, Sendable, Equatable {
    /// Paths that are absent on the host or differ in size/hash: upload these.
    public var missing: [String]
    /// Regular files on the host that are not in the manifest.
    public var stale: [String]
    /// How many stale files were deleted (`delete_stale: true`).
    public var deleted: Int
    public var unchanged: Int
}

public struct ArtifactRecord: Codable, Sendable, Equatable {
    public var name: String
    public var sizeBytes: Int64
    /// `ipa`, `pkg`, `dmg`, `zip` or `app_zip` (a zipped `.app` directory).
    public var kind: String
    public var sha256: String
    public var jobId: String
    /// Absolute path of the downloadable file on the host.
    public var hostPath: String
    /// For `app_zip`: the unzipped `.app` on the host (usable as simulator `app_path`).
    public var appPath: String?
}

public struct WorkspaceLimits: Sendable, Equatable {
    public var maxUploadBytes: Int
    public var maxWorkspaces: Int
    public var maxConcurrentBuilds: Int
    public var maxLogBytes: Int64
    public var tar: TarLimits

    public init(maxUploadBytes: Int = 64 << 20, maxWorkspaces: Int = 32, maxConcurrentBuilds: Int = 1,
                maxLogBytes: Int64 = 64 << 20, tar: TarLimits = TarLimits()) {
        self.maxUploadBytes = maxUploadBytes
        self.maxWorkspaces = maxWorkspaces
        self.maxConcurrentBuilds = maxConcurrentBuilds
        self.maxLogBytes = maxLogBytes
        self.tar = tar
    }
}

public struct LogChunk: Sendable {
    public var data: Data
    public var offset: Int64
    public var nextOffset: Int64
    public var size: Int64
    public var status: JobStatus
    public var finished: Bool { status == .succeeded || status == .failed }
}

// MARK: - Manager

/// Owns workspaces (uploaded source trees), build jobs and their logs and artifacts.
///
/// ```
/// <data-dir>/workspaces/<ws_id>/workspace.json   record (0600)
///                               src/             uploaded sources (tar uploads land here)
///                               DerivedData/     shared across the workspace's builds
///                               jobs/<job_id>/   archive, export, artifacts (latest job only)
///                               logs/<job_id>.log
///                               artifacts.json   artifacts of the latest successful job
/// ```
///
/// Security: building a project runs its build phases, scripts, package plugins and macros
/// as the daemon's user. Anyone holding the bearer token can therefore run code on this
/// Mac. See API.md and docs/RELEASE.md.
public actor WorkspaceManager {
    public let root: URL
    public let limits: WorkspaceLimits
    let runner: any BuildRunning
    let tools: any ProcessRunning
    let logger: Logger

    private var workspaces: [String: WorkspaceRecord] = [:]
    private var artifacts: [String: [ArtifactRecord]] = [:]
    private var jobs: [String: JobRecord] = [:]
    private var tasks: [String: Task<Void, Never>] = [:]
    private var hashCache: [String: (size: Int64, mtime: Int, sha: String)] = [:]
    private var xcodeAvailable: (value: Bool, at: ContinuousClock.Instant)?

    public init(dataDir: URL, runner: any BuildRunning = SystemBuildRunner(),
                tools: any ProcessRunning = SystemProcessRunner(), limits: WorkspaceLimits = WorkspaceLimits(),
                logger: Logger) throws {
        let dir = dataDir.appendingPathComponent("workspaces", isDirectory: true)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true,
                                                attributes: [.posixPermissions: 0o700])
        root = dir.resolvingSymlinksInPath()
        self.runner = runner
        self.tools = tools
        self.limits = limits
        self.logger = logger
        for name in (try? FileManager.default.contentsOfDirectory(atPath: root.path)) ?? [] where Ident.isValid(name) {
            let wsDir = root.appendingPathComponent(name)
            guard let data = try? Data(contentsOf: wsDir.appendingPathComponent("workspace.json")),
                  var rec = try? JSON.decode(WorkspaceRecord.self, from: data) else { continue }
            rec.state = "idle" // builds never survive a restart
            rec.srcPath = wsDir.appendingPathComponent("src").path
            workspaces[rec.id] = rec
            if let a = try? Data(contentsOf: wsDir.appendingPathComponent("artifacts.json")),
               let list = try? JSON.decode([ArtifactRecord].self, from: a) {
                artifacts[rec.id] = list
            }
        }
    }

    // MARK: Workspaces

    nonisolated func dir(_ id: String) -> URL { root.appendingPathComponent(id, isDirectory: true) }

    func record(_ id: String) throws -> WorkspaceRecord {
        guard Ident.isValid(id), let w = workspaces[id] else { throw APIError.notFound("workspace \(id) not found") }
        return w
    }

    func requireIdle(_ id: String) throws -> WorkspaceRecord {
        let w = try record(id)
        guard w.state == "idle" else {
            throw APIError.conflict("build_in_progress", "workspace \(id) has a running build")
        }
        return w
    }

    public func create(_ req: CreateWorkspaceRequest) throws -> WorkspaceRecord {
        if let n = req.name {
            guard (1...128).contains(n.count), !n.unicodeScalars.contains(where: { $0.properties.generalCategory == .control }) else {
                throw APIError.badRequest("name must be 1-128 printable characters")
            }
        }
        guard workspaces.count < limits.maxWorkspaces else {
            throw APIError(status: 429, code: "workspace_limit_exceeded",
                           message: "at most \(limits.maxWorkspaces) workspaces; delete one first")
        }
        let id = Ident.make("ws")
        let d = dir(id)
        let fm = FileManager.default
        for sub in ["src", "DerivedData", "jobs", "logs"] {
            try fm.createDirectory(at: d.appendingPathComponent(sub), withIntermediateDirectories: true,
                                   attributes: [.posixPermissions: 0o700])
        }
        let now = Date()
        let rec = WorkspaceRecord(id: id, name: req.name, srcPath: d.appendingPathComponent("src").path, state: "idle",
                                  lastJobId: nil, createdAt: now, updatedAt: now)
        try persist(rec)
        workspaces[id] = rec
        logger.info("workspace created", ["workspace_id": .string(id)])
        return rec
    }

    func persist(_ rec: WorkspaceRecord) throws {
        try SessionRegistry.writeDurably(try JSON.encode(rec), to: dir(rec.id).appendingPathComponent("workspace.json"))
    }

    public func list() -> [WorkspaceRecord] { workspaces.values.sorted { $0.createdAt < $1.createdAt } }

    public func get(_ id: String) throws -> WorkspaceRecord { try record(id) }

    public func delete(_ id: String) throws {
        _ = try requireIdle(id)
        workspaces[id] = nil
        artifacts[id] = nil
        hashCache = hashCache.filter { !$0.key.hasPrefix(id + "/") }
        // Ids are validated, so this is always a direct child of `root`. removeItem does
        // not follow symlinks inside the tree.
        try? FileManager.default.removeItem(at: dir(id))
        logger.info("workspace deleted", ["workspace_id": .string(id)])
    }

    func touch(_ id: String, _ change: (inout WorkspaceRecord) -> Void = { _ in }) {
        guard var w = workspaces[id] else { return }
        change(&w)
        w.updatedAt = Date()
        workspaces[id] = w
        try? persist(w)
    }

    // MARK: Files

    public func upload(_ id: String, tar: Data) throws -> TarExtractResult {
        _ = try requireIdle(id)
        let r = try TarExtractor.extract(tar, into: dir(id).appendingPathComponent("src"), limits: limits.tar)
        touch(id)
        return r
    }

    public func manifest(_ id: String, _ req: ManifestRequest) throws -> ManifestResponse {
        _ = try requireIdle(id)
        guard req.files.count <= limits.tar.maxEntries else { throw APIError.badRequest("too many manifest entries") }
        let src = dir(id).appendingPathComponent("src")
        var wanted = Set<String>()
        var missing: [String] = []
        var unchanged = 0
        for f in req.files {
            let comps = try TarExtractor.normalize(f.path, limits: limits.tar)
            guard !comps.isEmpty else { throw APIError.badRequest("empty path in manifest") }
            guard f.size >= 0, f.sha256.count == 64, f.sha256.allSatisfy(\.isHexDigit) else {
                throw APIError.badRequest("invalid size or sha256 for \(f.path)")
            }
            let rel = comps.joined(separator: "/")
            guard wanted.insert(rel).inserted else { throw APIError.badRequest("duplicate manifest path \(rel)") }
            if let sha = hashIfRegular(id, src: src, comps: comps, expectedSize: f.size), sha == f.sha256.lowercased() {
                unchanged += 1
            } else {
                missing.append(rel)
            }
        }
        var stale: [String] = []
        walk(src, prefix: "") { rel in if !wanted.contains(rel) { stale.append(rel) } }
        stale.sort()
        var deleted = 0
        if req.deleteStale == true {
            for rel in stale where unlink(src.path + "/" + rel) == 0 {
                deleted += 1
                hashCache[id + "/" + rel] = nil
            }
        }
        touch(id)
        return ManifestResponse(missing: missing, stale: stale, deleted: deleted, unchanged: unchanged)
    }

    /// SHA-256 of `src/comps` if it is a regular file of `expectedSize` reached through real
    /// directories only; nil otherwise. Cached by (size, mtime).
    func hashIfRegular(_ id: String, src: URL, comps: [String], expectedSize: Int64) -> String? {
        var path = src.path
        var st = stat()
        for (i, c) in comps.enumerated() {
            path += "/" + c
            guard lstat(path, &st) == 0 else { return nil }
            let isLast = i == comps.count - 1
            let type = st.st_mode & S_IFMT
            if isLast ? type != S_IFREG : type != S_IFDIR { return nil }
        }
        guard Int64(st.st_size) == expectedSize else { return nil }
        let key = id + "/" + comps.joined(separator: "/")
        let mtime = Int(st.st_mtimespec.tv_sec) * 1_000_000_000 + Int(st.st_mtimespec.tv_nsec)
        if let c = hashCache[key], c.size == expectedSize, c.mtime == mtime { return c.sha }
        guard let sha = try? Self.sha256(file: URL(fileURLWithPath: path)) else { return nil }
        hashCache[key] = (expectedSize, mtime, sha)
        return sha
    }

    /// Regular files under `dir` (no symlink traversal), as relative paths.
    func walk(_ dir: URL, prefix: String, _ visit: (String) -> Void) {
        guard let names = try? FileManager.default.contentsOfDirectory(atPath: dir.path) else { return }
        for n in names where !n.hasPrefix(".macbox-upload-") {
            let p = dir.appendingPathComponent(n)
            var st = stat()
            guard lstat(p.path, &st) == 0 else { continue }
            let rel = prefix.isEmpty ? n : prefix + "/" + n
            switch st.st_mode & S_IFMT {
            case S_IFREG: visit(rel)
            case S_IFDIR: walk(p, prefix: rel, visit)
            default: continue
            }
        }
    }

    static func sha256(file: URL) throws -> String {
        let h = try FileHandle(forReadingFrom: file)
        defer { try? h.close() }
        var hasher = SHA256()
        while let chunk = try h.read(upToCount: 1 << 20), !chunk.isEmpty { hasher.update(data: chunk) }
        return hasher.finalize().map { String(format: "%02x", $0) }.joined()
    }

    // MARK: Builds

    var runningBuilds: Int { jobs.values.filter { $0.status == .running || $0.status == .queued }.count }

    public func startBuild(_ id: String, _ req: BuildRequest) throws -> JobRecord {
        _ = try requireIdle(id)
        let d = dir(id)
        // Validate now (with the default method names) so the caller gets a synchronous 400;
        // the job re-plans once it knows the installed Xcode version.
        _ = try XcodeBuildPlan.make(req, srcRoot: d.appendingPathComponent("src"),
                                    jobDir: d.appendingPathComponent("jobs/x"),
                                    derivedData: d.appendingPathComponent("DerivedData"), xcodeVersion: nil)
        guard runningBuilds < limits.maxConcurrentBuilds else {
            throw APIError(status: 429, code: "build_limit_exceeded",
                           message: "at most \(limits.maxConcurrentBuilds) concurrent builds on this host; retry later")
        }
        let job = JobRecord(id: Ident.make("job"), kind: "build", status: .running, workspaceId: id)
        jobs[job.id] = job
        // Only the latest job's outputs are kept (bounded disk); logs of older jobs stay.
        let jobsDir = d.appendingPathComponent("jobs")
        for old in (try? FileManager.default.contentsOfDirectory(atPath: jobsDir.path)) ?? [] where Ident.isValid(old) {
            try? FileManager.default.removeItem(at: jobsDir.appendingPathComponent(old))
        }
        artifacts[id] = []
        try? FileManager.default.removeItem(at: d.appendingPathComponent("artifacts.json"))
        touch(id) { $0.state = "building"; $0.lastJobId = job.id }
        let jobId = job.id
        tasks[jobId] = Task { [self] in await self.runBuild(jobId: jobId, workspaceId: id, req: req) }
        logger.info("build started", ["workspace_id": .string(id), "job_id": .string(jobId)])
        return job
    }

    public func cancel(_ jobId: String) throws -> JobRecord {
        guard let j = jobs[jobId] else { throw APIError.notFound("job \(jobId) not found") }
        if j.status == .running || j.status == .queued { tasks[jobId]?.cancel() }
        return j
    }

    public func listJobs() -> [JobRecord] { jobs.values.sorted { $0.createdAt < $1.createdAt } }

    public func job(_ id: String) -> JobRecord? { jobs[id] }

    func update(_ jobId: String, _ change: (inout JobRecord) -> Void) {
        guard var j = jobs[jobId] else { return }
        change(&j)
        j.updatedAt = Date()
        jobs[jobId] = j
    }

    nonisolated func logURL(_ wsId: String, _ jobId: String) -> URL {
        dir(wsId).appendingPathComponent("logs/\(jobId).log")
    }

    nonisolated func note(_ log: URL, _ line: String) {
        guard let l = try? CappedLog(url: log, cap: limits.maxLogBytes) else { return }
        l.append(Data("[macbox-host] \(line)\n".utf8))
        l.close()
    }

    /// The build pipeline. Runs off the actor except for record updates.
    nonisolated func runBuild(jobId: String, workspaceId: String, req: BuildRequest) async {
        let d = dir(workspaceId)
        let log = logURL(workspaceId, jobId)
        let jobDir = d.appendingPathComponent("jobs/\(jobId)")
        do {
            try FileManager.default.createDirectory(at: jobDir, withIntermediateDirectories: true)
            // 1. Xcode present? (`xcrun --find` fails with only the Command Line Tools.)
            let v = try await tools.run(XcodeBuildPlan.xcrun, ["xcodebuild", "-version"], timeout: .seconds(60))
            guard v.exitCode == 0 else {
                let msg = v.stderrString.trimmingCharacters(in: .whitespacesAndNewlines)
                note(log, "xcodebuild -version failed (exit \(v.exitCode)): \(msg)")
                throw APIError.unavailable("xcodebuild_unavailable",
                                           "xcodebuild is unavailable (install Xcode and run xcode-select -s): \(msg.prefix(500))")
            }
            note(log, v.stdoutString.trimmingCharacters(in: .whitespacesAndNewlines).replacingOccurrences(of: "\n", with: "; "))
            let plan = try XcodeBuildPlan.make(req, srcRoot: d.appendingPathComponent("src"), jobDir: jobDir,
                                               derivedData: d.appendingPathComponent("DerivedData"),
                                               xcodeVersion: XcodeBuildPlan.parseXcodeVersion(v.stdoutString))
            if let plistData = try plan.exportOptionsData(), let p = plan.exportOptionsPath {
                try plistData.write(to: p)
                note(log, "wrote \(p.lastPathComponent):\n" + String(decoding: plistData, as: UTF8.self))
            }
            if plan.action == .build {
                // DerivedData is shared across the workspace's builds, and xcodebuild never
                // removes products it did not build this time. Clear this configuration's
                // Products dir so collectArtifacts only sees what this job produced (a `.app`
                // left by an earlier scheme or a renamed target must not be reported as ours).
                // Intermediates stay, so builds remain incremental.
                var st = stat()
                if lstat(plan.productsPath.path, &st) == 0 { // exists (a symlink counts; removeItem drops the link)
                    do {
                        try FileManager.default.removeItem(at: plan.productsPath)
                    } catch {
                        note(log, "cannot clear \(plan.productsPath.path): \(error)")
                        throw APIError.internalError("cannot clear stale build products in \(plan.productsPath.lastPathComponent)")
                    }
                    note(log, "cleared \(plan.productsPath.lastPathComponent) products from earlier builds")
                }
            }
            let deadline = ContinuousClock.now + plan.timeout
            for (i, cmd) in plan.commands.enumerated() {
                try Task.checkCancellation()
                await update(jobId) { $0.phase = cmd.phase; $0.progress = Double(i) / Double(plan.commands.count + 1) }
                note(log, "$ " + ShellQuote.line(cmd.executable, cmd.arguments))
                let remaining = deadline - ContinuousClock.now
                guard remaining > .zero else { throw APIError.timeout("build exceeded \(plan.timeout)") }
                let code = try await runner.run(cmd.executable, cmd.arguments, cwd: d.appendingPathComponent("src"),
                                                log: log, timeout: remaining)
                await update(jobId) { $0.exitCode = Int(code) }
                note(log, "\(cmd.phase) exited with status \(code)")
                guard code == 0 else {
                    throw APIError(status: 500, code: "build_failed", message: "xcodebuild \(cmd.phase) failed (exit \(code)); see the job log")
                }
            }
            await update(jobId) { $0.phase = "collect" }
            let found = try await collectArtifacts(plan: plan, jobId: jobId, jobDir: jobDir, log: log)
            await finish(jobId, workspaceId: workspaceId, artifacts: found, error: nil)
        } catch is CancellationError {
            note(log, "cancelled")
            await finish(jobId, workspaceId: workspaceId, artifacts: [], error: "cancelled")
        } catch let e as APIError {
            note(log, "failed: \(e.code): \(e.message)")
            await finish(jobId, workspaceId: workspaceId, artifacts: [], error: "\(e.code): \(e.message)")
        } catch {
            note(log, "failed: \(error)")
            await finish(jobId, workspaceId: workspaceId, artifacts: [], error: String(describing: error))
        }
    }

    /// `.ipa/.pkg/.dmg/.zip` files are served as-is; `.app` directories are zipped with
    /// `ditto -c -k --keepParent` (which preserves the bundle's symlinks and metadata).
    nonisolated func collectArtifacts(plan: XcodeBuildPlan, jobId: String, jobDir: URL, log: URL) async throws -> [ArtifactRecord] {
        let fm = FileManager.default
        let scan = plan.action == .archive ? plan.exportPath! : plan.productsPath
        let outDir = jobDir.appendingPathComponent("artifacts")
        try fm.createDirectory(at: outDir, withIntermediateDirectories: true)
        var out: [ArtifactRecord] = []
        let names = ((try? fm.contentsOfDirectory(atPath: scan.path)) ?? []).sorted()
        for n in names {
            let p = scan.appendingPathComponent(n)
            var st = stat()
            guard lstat(p.path, &st) == 0 else { continue }
            let ext = p.pathExtension.lowercased()
            if (st.st_mode & S_IFMT) == S_IFREG, ["ipa", "pkg", "dmg", "zip"].contains(ext), Self.isSafeName(n) {
                out.append(ArtifactRecord(name: n, sizeBytes: Int64(st.st_size), kind: ext, sha256: try Self.sha256(file: p),
                                          jobId: jobId, hostPath: p.path, appPath: nil))
            } else if (st.st_mode & S_IFMT) == S_IFDIR, ext == "app", Self.isSafeName(n + ".zip") {
                let zip = outDir.appendingPathComponent(n + ".zip")
                let r = try await tools.run("/usr/bin/ditto", ["-c", "-k", "--keepParent", p.path, zip.path],
                                            timeout: .seconds(600))
                guard r.exitCode == 0 else {
                    note(log, "ditto failed for \(n): \(r.stderrString)")
                    throw APIError.internalError("zipping \(n) failed")
                }
                let size = (try? fm.attributesOfItem(atPath: zip.path)[.size] as? Int64) ?? 0
                out.append(ArtifactRecord(name: n + ".zip", sizeBytes: size, kind: "app_zip",
                                          sha256: try Self.sha256(file: zip), jobId: jobId, hostPath: zip.path,
                                          appPath: p.path))
            }
        }
        guard !out.isEmpty else {
            throw APIError(status: 500, code: "no_artifacts", message: "the build produced no .ipa/.pkg/.app in \(scan.lastPathComponent)")
        }
        for a in out { note(log, "artifact \(a.name) (\(a.sizeBytes) bytes, sha256 \(a.sha256))") }
        return out
    }

    func finish(_ jobId: String, workspaceId: String, artifacts found: [ArtifactRecord], error: String?) {
        update(jobId) {
            $0.status = error == nil ? .succeeded : .failed
            $0.error = error
            if error == nil { $0.progress = 1; $0.artifacts = found.map(\.name); $0.phase = "done" }
        }
        tasks[jobId] = nil
        if error == nil {
            artifacts[workspaceId] = found
            if let data = try? JSON.encode(found) {
                try? SessionRegistry.writeDurably(data, to: dir(workspaceId).appendingPathComponent("artifacts.json"))
            }
        }
        touch(workspaceId) { $0.state = "idle" }
        logger.info("build finished", ["job_id": .string(jobId), "ok": .bool(error == nil)])
    }

    // MARK: Logs and artifacts

    public func readLog(_ jobId: String, offset: Int64, limit: Int) throws -> LogChunk {
        guard let j = jobs[jobId], let ws = j.workspaceId else {
            throw APIError.notFound("job \(jobId) not found or has no log")
        }
        let url = logURL(ws, jobId)
        let size = ((try? FileManager.default.attributesOfItem(atPath: url.path)[.size]) as? Int64) ?? 0
        let start = min(max(offset, 0), size)
        var data = Data()
        if start < size, let h = try? FileHandle(forReadingFrom: url) {
            defer { try? h.close() }
            try h.seek(toOffset: UInt64(start))
            data = try h.read(upToCount: limit) ?? Data()
        }
        return LogChunk(data: data, offset: start, nextOffset: start + Int64(data.count), size: size, status: j.status)
    }

    public static func isSafeName(_ n: String) -> Bool {
        (1...255).contains(n.count) && !n.hasPrefix(".")
            && n.allSatisfy { $0.isASCII && ($0.isLetter || $0.isNumber || $0 == "." || $0 == "_" || $0 == "-" || $0 == " ") }
    }

    public func artifactList(_ id: String) throws -> [ArtifactRecord] {
        _ = try record(id)
        return artifacts[id] ?? []
    }

    public func artifact(_ id: String, name: String) throws -> ArtifactRecord {
        guard Self.isSafeName(name) else { throw APIError.badRequest("invalid artifact name") }
        guard let a = try artifactList(id).first(where: { $0.name == name }) else {
            throw APIError.notFound("artifact \(name) not found in workspace \(id)")
        }
        return a
    }

    public func xcodebuildAvailable() async -> Bool {
        if let c = xcodeAvailable, ContinuousClock.now - c.at < .seconds(60) { return c.value }
        let r = try? await tools.run(XcodeBuildPlan.xcrun, ["--find", "xcodebuild"], timeout: .seconds(10))
        let v = r?.exitCode == 0
        xcodeAvailable = (v, ContinuousClock.now)
        return v
    }

    /// Cancels running builds (daemon shutdown).
    public func shutdownAll() {
        for t in tasks.values { t.cancel() }
    }
}

/// Reads `length` bytes at `offset` of a file without loading the rest.
enum FileSlice {
    static func read(_ path: String, offset: Int64, length: Int) throws -> Data {
        guard let h = FileHandle(forReadingAtPath: path) else { throw APIError.notFound("artifact file is gone") }
        defer { try? h.close() }
        try h.seek(toOffset: UInt64(offset))
        return try h.read(upToCount: length) ?? Data()
    }
}
