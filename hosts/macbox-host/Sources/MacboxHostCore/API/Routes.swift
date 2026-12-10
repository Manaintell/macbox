import CoreGraphics
import Foundation

/// Dependencies of the HTTP API.
public struct Services: Sendable {
    public var vm: VMManager
    public var simctl: Simctl
    public var simctlAvailability: SimctlAvailability
    public var ui: UIController
    public var vzSupported: Bool
    public var startedAt: Date
    /// Workspaces + xcodebuild jobs; nil disables the `/v1/workspaces` routes (503).
    public var workspaces: WorkspaceManager?

    public init(vm: VMManager, simctl: Simctl, ui: UIController, vzSupported: Bool, startedAt: Date = Date(),
                workspaces: WorkspaceManager? = nil) {
        self.vm = vm
        self.workspaces = workspaces
        self.simctl = simctl
        simctlAvailability = SimctlAvailability(simctl: simctl)
        self.ui = ui
        self.vzSupported = vzSupported
        self.startedAt = startedAt
    }
}

// MARK: - Request/response bodies (wire format documented in API.md)

struct StopBody: Codable, Sendable { var force: Bool? }
struct SaveBody: Codable, Sendable { var stopAfter: Bool? }
struct RestoreBody: Codable, Sendable { var resume: Bool? }
struct InstallAppBody: Codable, Sendable { var appPath: String }
struct LaunchBody: Codable, Sendable { var bundleId: String; var arguments: [String]?; var terminateExisting: Bool? }
struct TerminateBody: Codable, Sendable { var bundleId: String }

struct TargetBody: Codable, Sendable { var target: UITarget }
struct TreeBody: Codable, Sendable { var target: UITarget; var maxDepth: Int?; var maxNodes: Int? }
struct QueryBody: Codable, Sendable {
    var target: UITarget
    var role: String?
    var name: String?
    var identifier: String?
    var match: QueryCriteria.MatchMode?
    var enabledOnly: Bool?
    var visibleOnly: Bool?
    var limit: Int?
    var maxDepth: Int?
    var maxNodes: Int?
}
struct ActBody: Codable, Sendable { var ref: String; var action: String?; var fallbackClick: Bool? }
struct Size: Codable, Sendable { var width: Double; var height: Double }
struct TapBody: Codable, Sendable {
    var target: UITarget
    var x: Double
    var y: Double
    var space: UIController.CoordinateSpace?
    var screenFrame: Rect?
    var deviceSize: Size?
    var clickCount: Int?
}
struct TypeBody: Codable, Sendable { var target: UITarget; var text: String }
struct KeyBody: Codable, Sendable { var target: UITarget; var key: String; var modifiers: [String]? }

struct OK: Codable, Sendable { var ok = true }
struct Health: Codable, Sendable { var status = "ok"; var version = MacboxHostVersion.version }
struct ImagesList: Codable, Sendable { var images: [ImageRecord] }
struct SessionsList: Codable, Sendable { var sessions: [SessionRecord] }
struct JobsList: Codable, Sendable { var jobs: [JobRecord] }
struct DevicesList: Codable, Sendable { var devices: [SimDevice] }
struct WindowsList: Codable, Sendable { var windows: [WindowInfo] }
struct DeviceFrame: Codable, Sendable { var screenFrame: Rect }
struct WorkspacesList: Codable, Sendable { var workspaces: [WorkspaceRecord] }
struct ArtifactsList: Codable, Sendable { var artifacts: [ArtifactRecord] }

extension Services {
    func ws() throws -> WorkspaceManager {
        guard let w = workspaces else {
            throw APIError.unavailable("workspaces_disabled", "this host does not serve workspaces and builds")
        }
        return w
    }
}

extension RequestContext {
    /// Non-negative integer query parameter, or `def` when absent.
    func intQuery(_ name: String, _ def: Int64, max: Int64 = .max) throws -> Int64 {
        guard let s = request.query[name] else { return def }
        guard let v = Int64(s), v >= 0, v <= max else { throw APIError.badRequest("\(name) must be an integer in 0...\(max)") }
        return v
    }
}

public enum API {
    /// The single source of truth for the HTTP surface (mirrored in API.md).
    public static func router(_ s: Services) -> Router {
        var r = Router()

        // Health / info
        r.add(.GET, "/healthz", isPublic: true) { _ in .json(Health()) }
        r.add(.GET, "/v1/info") { _ in .json(await info(s)) }

        // Images (literal routes before /:id)
        r.add(.GET, "/v1/images") { _ in .json(ImagesList(images: await s.vm.listImages())) }
        r.add(.POST, "/v1/images") { ctx in
            .json(try await s.vm.registerImage(try ctx.request.decodeJSON(RegisterImageRequest.self)), status: 201)
        }
        r.add(.POST, "/v1/images/install") { ctx in
            .json(try await s.vm.startInstall(try ctx.request.decodeJSON(InstallImageRequest.self)), status: 202)
        }
        r.add(.GET, "/v1/images/latest-restore-image") { _ in .json(try await s.vm.latestRestoreImage()) }
        r.add(.GET, "/v1/images/:id") { ctx in .json(try await s.vm.image(try ctx.param("id"))) }
        r.add(.DELETE, "/v1/images/:id") { ctx in
            try await s.vm.deleteImage(try ctx.param("id"))
            return HTTPResponse(status: 204)
        }

        // Jobs (image installs live in VMManager, builds in WorkspaceManager)
        r.add(.GET, "/v1/jobs") { _ in
            let builds = await s.workspaces?.listJobs() ?? []
            let all = (await s.vm.listJobs() + builds).sorted { $0.createdAt < $1.createdAt }
            return .json(JobsList(jobs: all))
        }
        r.add(.GET, "/v1/jobs/:id") { ctx in
            let id = try ctx.param("id")
            if let j = await s.workspaces?.job(id) { return .json(j) }
            return .json(try await s.vm.job(id))
        }
        r.add(.GET, "/v1/jobs/:id/log") { ctx in
            let id = try ctx.param("id")
            let offset = try ctx.intQuery("offset", 0)
            let limit = Int(try ctx.intQuery("limit", 1 << 20, max: 8 << 20))
            let waitMs = try ctx.intQuery("wait_ms", 0, max: 25_000)
            let w = try s.ws()
            let deadline = ContinuousClock.now + .milliseconds(waitMs)
            var c = try await w.readLog(id, offset: offset, limit: max(limit, 1))
            while c.data.isEmpty && !c.finished && ContinuousClock.now < deadline {
                try await Task.sleep(for: .milliseconds(200))
                c = try await w.readLog(id, offset: offset, limit: max(limit, 1))
            }
            return .binary(c.data, contentType: "text/plain; charset=utf-8", extraHeaders: [
                ("X-Macbox-Log-Offset", String(c.offset)),
                ("X-Macbox-Next-Offset", String(c.nextOffset)),
                ("X-Macbox-Log-Size", String(c.size)),
                ("X-Macbox-Job-Status", c.status.rawValue),
            ])
        }
        r.add(.POST, "/v1/jobs/:id/cancel") { ctx in
            let id = try ctx.param("id")
            if let w = s.workspaces, await w.job(id) != nil { return .json(try await w.cancel(id)) }
            _ = try await s.vm.job(id)
            throw APIError.conflict("invalid_state", "only build jobs can be cancelled")
        }

        // Workspaces and builds (xcodebuild). See API.md: building runs project code as the daemon user.
        r.add(.GET, "/v1/workspaces") { _ in .json(WorkspacesList(workspaces: try await s.ws().list())) }
        r.add(.POST, "/v1/workspaces") { ctx in
            .json(try await s.ws().create(try ctx.request.decodeJSON(CreateWorkspaceRequest.self)), status: 201)
        }
        r.add(.GET, "/v1/workspaces/:id") { ctx in .json(try await s.ws().get(try ctx.param("id"))) }
        r.add(.DELETE, "/v1/workspaces/:id") { ctx in
            try await s.ws().delete(try ctx.param("id"))
            return HTTPResponse(status: 204)
        }
        r.add(.POST, "/v1/workspaces/:id/manifest") { ctx in
            .json(try await s.ws().manifest(try ctx.param("id"), try ctx.request.decodeJSON(ManifestRequest.self)))
        }
        r.add(.PUT, "/v1/workspaces/:id/files") { ctx in
            let media = ctx.request.headers["Content-Type"]?.split(separator: ";").first
                .map { $0.trimmingCharacters(in: .whitespaces).lowercased() }
            guard media == "application/x-tar" else {
                throw APIError(status: 415, code: "unsupported_media_type", message: "upload body must be application/x-tar")
            }
            guard !ctx.request.body.isEmpty else { throw APIError.badRequest("empty upload") }
            return .json(try await s.ws().upload(try ctx.param("id"), tar: ctx.request.body))
        }
        r.add(.POST, "/v1/workspaces/:id/build") { ctx in
            .json(try await s.ws().startBuild(try ctx.param("id"), try ctx.request.decodeJSON(BuildRequest.self)), status: 202)
        }
        r.add(.GET, "/v1/workspaces/:id/artifacts") { ctx in
            .json(ArtifactsList(artifacts: try await s.ws().artifactList(try ctx.param("id"))))
        }
        r.add(.GET, "/v1/workspaces/:id/artifacts/:name") { ctx in
            let a = try await s.ws().artifact(try ctx.param("id"), name: try ctx.param("name"))
            let offset = try ctx.intQuery("offset", 0)
            let length = Int(try ctx.intQuery("length", 16 << 20, max: 64 << 20))
            guard offset <= a.sizeBytes else { throw APIError.badRequest("offset beyond end of artifact") }
            let data = try FileSlice.read(a.hostPath, offset: offset, length: length)
            return .binary(data, contentType: "application/octet-stream", extraHeaders: [
                ("X-Macbox-Offset", String(offset)),
                ("X-Macbox-Total-Size", String(a.sizeBytes)),
                ("X-Macbox-Sha256", a.sha256),
            ])
        }

        // Sessions
        r.add(.GET, "/v1/sessions") { _ in .json(SessionsList(sessions: await s.vm.listSessions())) }
        r.add(.POST, "/v1/sessions") { ctx in
            .json(try await s.vm.createSession(try ctx.request.decodeJSON(CreateSessionRequest.self)), status: 201)
        }
        r.add(.GET, "/v1/sessions/:id") { ctx in .json(try await s.vm.session(try ctx.param("id"))) }
        r.add(.DELETE, "/v1/sessions/:id") { ctx in
            try await s.vm.deleteSession(try ctx.param("id"), force: ctx.request.query["force"] == "true")
            return HTTPResponse(status: 204)
        }
        r.add(.POST, "/v1/sessions/:id/start") { ctx in .json(try await s.vm.start(try ctx.param("id"))) }
        r.add(.POST, "/v1/sessions/:id/stop") { ctx in
            let b = try ctx.request.decodeJSON(StopBody.self)
            return .json(try await s.vm.stop(try ctx.param("id"), force: b.force ?? false))
        }
        r.add(.POST, "/v1/sessions/:id/pause") { ctx in .json(try await s.vm.pause(try ctx.param("id"))) }
        r.add(.POST, "/v1/sessions/:id/resume") { ctx in .json(try await s.vm.resume(try ctx.param("id"))) }
        r.add(.POST, "/v1/sessions/:id/save-state") { ctx in
            let b = try ctx.request.decodeJSON(SaveBody.self)
            return .json(try await s.vm.saveState(try ctx.param("id"), stopAfter: b.stopAfter ?? false))
        }
        r.add(.POST, "/v1/sessions/:id/restore-state") { ctx in
            let b = try ctx.request.decodeJSON(RestoreBody.self)
            return .json(try await s.vm.restoreState(try ctx.param("id"), resume: b.resume ?? true))
        }

        // Simulator (simctl)
        r.add(.GET, "/v1/simulator/devices") { _ in .json(DevicesList(devices: try await s.simctl.listDevices())) }
        r.add(.POST, "/v1/simulator/devices/:udid/boot") { ctx in
            try await s.simctl.boot(try ctx.param("udid"))
            return .json(OK())
        }
        r.add(.POST, "/v1/simulator/devices/:udid/shutdown") { ctx in
            try await s.simctl.shutdown(try ctx.param("udid"))
            return .json(OK())
        }
        r.add(.POST, "/v1/simulator/devices/:udid/install") { ctx in
            let b = try ctx.request.decodeJSON(InstallAppBody.self)
            try await s.simctl.install(try ctx.param("udid"), appPath: b.appPath)
            return .json(OK())
        }
        r.add(.POST, "/v1/simulator/devices/:udid/launch") { ctx in
            let b = try ctx.request.decodeJSON(LaunchBody.self)
            return .json(try await s.simctl.launch(try ctx.param("udid"), bundleId: b.bundleId,
                                                   arguments: b.arguments ?? [], terminateExisting: b.terminateExisting ?? false))
        }
        r.add(.POST, "/v1/simulator/devices/:udid/terminate") { ctx in
            let b = try ctx.request.decodeJSON(TerminateBody.self)
            try await s.simctl.terminate(try ctx.param("udid"), bundleId: b.bundleId)
            return .json(OK())
        }
        r.add(.GET, "/v1/simulator/devices/:udid/screenshot") { ctx in
            .binary(try await s.simctl.screenshot(try ctx.param("udid")), contentType: "image/png")
        }

        // UI automation (Accessibility / CGEvent / ScreenCaptureKit)
        r.add(.POST, "/v1/ui/tree") { ctx in
            let b = try ctx.request.decodeJSON(TreeBody.self)
            return .json(try await s.ui.tree(b.target, limits: TreeLimits(maxDepth: b.maxDepth, maxNodes: b.maxNodes)))
        }
        r.add(.POST, "/v1/ui/query") { ctx in
            let b = try ctx.request.decodeJSON(QueryBody.self)
            guard b.role != nil || b.name != nil || b.identifier != nil else {
                throw APIError.badRequest("query needs at least one of role, name, identifier")
            }
            let q = QueryCriteria(role: b.role, name: b.name, identifier: b.identifier, match: b.match,
                                  enabledOnly: b.enabledOnly, visibleOnly: b.visibleOnly, limit: b.limit)
            return .json(try await s.ui.query(b.target, criteria: q, limits: TreeLimits(maxDepth: b.maxDepth, maxNodes: b.maxNodes)))
        }
        r.add(.POST, "/v1/ui/act") { ctx in
            let b = try ctx.request.decodeJSON(ActBody.self)
            return .json(try await s.ui.act(ref: b.ref, action: b.action ?? "press", fallbackClick: b.fallbackClick ?? true))
        }
        r.add(.POST, "/v1/ui/tap") { ctx in
            let b = try ctx.request.decodeJSON(TapBody.self)
            guard b.x.isFinite, b.y.isFinite else { throw APIError.badRequest("x and y must be finite numbers") }
            let clicks = b.clickCount ?? 1
            guard (1...3).contains(clicks) else { throw APIError.badRequest("click_count must be 1...3") }
            try s.ui.requireAX()
            let p = try await s.ui.screenPoint(b.target, x: b.x, y: b.y, space: b.space ?? .screen,
                                               screenFrame: b.screenFrame,
                                               deviceSize: b.deviceSize.map { CGSize(width: $0.width, height: $0.height) })
            try await s.ui.tap(b.target, point: p, clickCount: clicks)
            return .json(UIPointResponse(screenX: p.x, screenY: p.y))
        }
        r.add(.POST, "/v1/ui/type") { ctx in
            let b = try ctx.request.decodeJSON(TypeBody.self)
            try await s.ui.type(b.target, text: b.text)
            return .json(OK())
        }
        r.add(.POST, "/v1/ui/key") { ctx in
            let b = try ctx.request.decodeJSON(KeyBody.self)
            try await s.ui.key(b.target, key: b.key, modifiers: b.modifiers ?? [])
            return .json(OK())
        }
        r.add(.POST, "/v1/ui/windows") { ctx in
            let b = try ctx.request.decodeJSON(TargetBody.self)
            return .json(WindowsList(windows: try await s.ui.windows(b.target)))
        }
        r.add(.POST, "/v1/ui/device-frame") { ctx in
            let b = try ctx.request.decodeJSON(TargetBody.self)
            return .json(DeviceFrame(screenFrame: Rect(try await s.ui.deviceScreenFrame(b.target))))
        }
        r.add(.POST, "/v1/ui/screenshot") { ctx in
            let b = try ctx.request.decodeJSON(TargetBody.self)
            let shot = try await s.ui.screenshot(b.target)
            let f = shot.window.frame
            return .binary(shot.png, contentType: "image/png", extraHeaders: [
                ("X-Macbox-Window-Id", String(shot.window.windowId)),
                ("X-Macbox-Window-Frame", "\(f.x),\(f.y),\(f.width),\(f.height)"),
            ])
        }
        return r
    }

    static func info(_ s: Services) async -> HostInfo {
        let p = ProcessInfo.processInfo
        let ax = s.ui.permissions.accessibilityTrusted
        let screen = s.ui.permissions.screenRecordingGranted
        return HostInfo(
            apiVersion: MacboxHostVersion.apiVersion,
            hostVersion: MacboxHostVersion.version,
            osVersion: VZVersion.string(p.operatingSystemVersion),
            arch: HostInfo.arch,
            hardwareModel: HostInfo.sysctlString("hw.model"),
            cpuCount: p.activeProcessorCount,
            physicalMemoryBytes: p.physicalMemory,
            uptimeSeconds: Int(Date().timeIntervalSince(s.startedAt)),
            virtualization: .init(supported: s.vzSupported, maxVms: s.vm.maxVMs, activeVms: await s.vm.activeVMCount,
                                  note: "macOS SLA permits at most 2 additional macOS instances per Mac; see README licensing notes"),
            simulator: .init(simctlAvailable: await s.simctlAvailability.get()),
            permissions: .init(accessibilityTrusted: ax, screenRecordingGranted: screen,
                               hints: HostInfo.permissionHints(ax: ax, screen: screen)),
            workspaces: await workspacesInfo(s))
    }

    static func workspacesInfo(_ s: Services) async -> HostInfo.Workspaces? {
        guard let w = s.workspaces else { return nil }
        return .init(enabled: true, xcodebuildAvailable: await w.xcodebuildAvailable(),
                     maxUploadBytes: w.limits.maxUploadBytes, maxConcurrentBuilds: w.limits.maxConcurrentBuilds)
    }
}

enum VZVersion {
    static func string(_ v: OperatingSystemVersion) -> String {
        "\(v.majorVersion).\(v.minorVersion).\(v.patchVersion)"
    }
}
