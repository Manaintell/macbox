import Foundation
import Testing
@testable import MacboxHostCore

/// Drives the real route table through `HTTPApp` with fake VM backend, fake simctl and
/// fake permissions — the same path the server uses, minus the socket.
@Suite struct RoutesTests {
    struct Env {
        let app: HTTPApp
        let dir: URL
        let backend: FakeBackend
    }

    func env(ax: Bool = false, screen: Bool = false) throws -> Env {
        let dir = try tempDir()
        let backend = FakeBackend()
        let vm = try VMManager(dataDir: dir.appendingPathComponent("data"), backend: backend, cloner: CopyCloner(),
                               logger: quietLogger)
        let simctl = Simctl(runner: FakeRunner { args in
            if args.first == "--find" { return ProcessResult(exitCode: 0) }
            return ProcessResult(exitCode: 0, stdout: Data(SimctlTests.listJSON.utf8))
        })
        let ui = UIController(permissions: FakePermissions(accessibilityTrusted: ax, screenRecordingGranted: screen))
        let s = Services(vm: vm, simctl: simctl, ui: ui, vzSupported: true)
        return Env(app: HTTPApp(router: API.router(s), auth: try TokenAuth(token: goodToken), logger: quietLogger),
                   dir: dir, backend: backend)
    }

    func call(_ e: Env, _ m: HTTPMethod, _ path: String, _ body: String? = nil) async -> HTTPResponse {
        var h = HTTPHeaders([("Authorization", "Bearer \(goodToken)")])
        if body != nil { h.add("Content-Type", "application/json") }
        return await e.app.handle(HTTPRequest(method: m, target: path, headers: h, body: Data((body ?? "").utf8)))
    }

    func json(_ r: HTTPResponse) throws -> [String: Any] {
        try #require(try JSONSerialization.jsonObject(with: r.body) as? [String: Any])
    }

    func code(_ r: HTTPResponse) -> String? {
        (try? JSON.decode(ErrorEnvelope.self, from: r.body))?.error.code
    }

    @Test func infoReportsCapabilities() async throws {
        let e = try env()
        let r = await call(e, .GET, "/v1/info")
        #expect(r.status == 200)
        let o = try json(r)
        #expect(o["api_version"] as? String == "v1")
        let v = try #require(o["virtualization"] as? [String: Any])
        #expect(v["max_vms"] as? Int == 2)
        #expect(v["active_vms"] as? Int == 0)
        #expect(v["supported"] as? Bool == true)
        let p = try #require(o["permissions"] as? [String: Any])
        #expect(p["accessibility_trusted"] as? Bool == false)
        #expect((p["hints"] as? [String])?.count == 2)
        #expect((o["simulator"] as? [String: Any])?["simctl_available"] as? Bool == true)
        #expect((o["cpu_count"] as? Int ?? 0) > 0)
    }

    @Test func fullSessionFlowOverHTTP() async throws {
        let e = try env()
        let bundle = try makeBundle(in: e.dir)
        let img = await call(e, .POST, "/v1/images", #"{"name":"base","path":"\#(bundle.path)","default_memory_bytes":2147483648,"default_cpu_count":1}"#)
        #expect(img.status == 201)
        let imageId = try #require(try json(img)["id"] as? String)

        let created = await call(e, .POST, "/v1/sessions", #"{"image_id":"\#(imageId)","name":"agent-1"}"#)
        #expect(created.status == 201)
        let sid = try #require(try json(created)["id"] as? String)
        #expect(try json(created)["state"] as? String == "stopped")

        #expect(try json(await call(e, .POST, "/v1/sessions/\(sid)/start"))["state"] as? String == "running")
        #expect(try json(await call(e, .POST, "/v1/sessions/\(sid)/pause"))["state"] as? String == "paused")
        let saved = await call(e, .POST, "/v1/sessions/\(sid)/save-state", #"{"stop_after":true}"#)
        #expect(try json(saved)["has_saved_state"] as? Bool == true)
        #expect(try json(saved)["state"] as? String == "stopped")
        #expect(try json(await call(e, .POST, "/v1/sessions/\(sid)/restore-state", "{}"))["state"] as? String == "running")
        #expect(try json(await call(e, .POST, "/v1/sessions/\(sid)/stop", #"{"force":true}"#))["state"] as? String == "stopped")

        let list = try json(await call(e, .GET, "/v1/sessions"))
        #expect((list["sessions"] as? [Any])?.count == 1)
        #expect(await call(e, .DELETE, "/v1/sessions/\(sid)").status == 204)
        #expect(await call(e, .GET, "/v1/sessions/\(sid)").status == 404)
        #expect(await call(e, .DELETE, "/v1/images/\(imageId)").status == 204)
    }

    @Test func vmLimitIs429() async throws {
        let e = try env()
        let bundle = try makeBundle(in: e.dir)
        let imageId = try #require(try json(await call(e, .POST, "/v1/images", #"{"name":"b","path":"\#(bundle.path)","default_memory_bytes":2147483648,"default_cpu_count":1}"#))["id"] as? String)
        var ids: [String] = []
        for _ in 0..<3 {
            ids.append(try #require(try json(await call(e, .POST, "/v1/sessions", #"{"image_id":"\#(imageId)"}"#))["id"] as? String))
        }
        #expect(await call(e, .POST, "/v1/sessions/\(ids[0])/start").status == 200)
        #expect(await call(e, .POST, "/v1/sessions/\(ids[1])/start").status == 200)
        let third = await call(e, .POST, "/v1/sessions/\(ids[2])/start")
        #expect(third.status == 429)
        #expect(code(third) == "vm_limit_exceeded")
        let conflict = await call(e, .POST, "/v1/sessions/\(ids[0])/start")
        #expect(conflict.status == 409)
        #expect(code(conflict) == "invalid_state")
        #expect(await call(e, .DELETE, "/v1/sessions/\(ids[0])").status == 409)
        #expect(await call(e, .DELETE, "/v1/sessions/\(ids[0])?force=true").status == 204)
    }

    @Test func badRequests() async throws {
        let e = try env()
        #expect(code(await call(e, .POST, "/v1/sessions", "{}")) == "invalid_json")
        #expect(code(await call(e, .POST, "/v1/sessions", #"{"image_id":"img_nope"}"#)) == "not_found")
        #expect(await call(e, .GET, "/v1/jobs/job_nope").status == 404)
        #expect(code(await call(e, .POST, "/v1/ui/query", #"{"target":{"kind":"simulator"}}"#)) == "bad_request")
        #expect(code(await call(e, .POST, "/v1/ui/tap", #"{"target":{"kind":"simulator"},"x":1,"y":2,"click_count":9}"#)) == "bad_request")
    }

    @Test func simulatorRoutes() async throws {
        let e = try env()
        let r = await call(e, .GET, "/v1/simulator/devices")
        #expect(r.status == 200)
        #expect((try json(r)["devices"] as? [Any])?.count == 2)
        #expect(await call(e, .POST, "/v1/simulator/devices/booted/boot").status == 200)
        #expect(code(await call(e, .POST, "/v1/simulator/devices/not-a-udid/boot")) == "bad_request")
        #expect(code(await call(e, .POST, "/v1/simulator/devices/booted/launch", #"{"bundle_id":"bad id"}"#)) == "bad_request")
    }

    @Test func uiRoutesRequirePermissions() async throws {
        let e = try env(ax: false, screen: false)
        for (path, body) in [
            ("/v1/ui/tree", #"{"target":{"kind":"simulator"}}"#),
            ("/v1/ui/query", #"{"target":{"kind":"simulator"},"role":"Button"}"#),
            ("/v1/ui/act", #"{"ref":"1:0:Button"}"#),
            ("/v1/ui/tap", #"{"target":{"kind":"simulator"},"x":1,"y":2}"#),
            ("/v1/ui/type", #"{"target":{"kind":"simulator"},"text":"hi"}"#),
            ("/v1/ui/key", #"{"target":{"kind":"simulator"},"key":"return"}"#),
        ] {
            let r = await call(e, .POST, path, body)
            #expect(r.status == 403, "\(path)")
            #expect(code(r) == "accessibility_not_granted", "\(path)")
        }
        let shot = await call(e, .POST, "/v1/ui/screenshot", #"{"target":{"kind":"simulator"}}"#)
        #expect(shot.status == 403)
        #expect(code(shot) == "screen_recording_not_granted")
    }

    @Test func actRejectsMalformedRefAndUnknownAction() async throws {
        let e = try env(ax: true, screen: true)
        #expect(code(await call(e, .POST, "/v1/ui/act", #"{"ref":"garbage"}"#)) == "bad_request")
        #expect(code(await call(e, .POST, "/v1/ui/act", #"{"ref":"1:0:Button","action":"explode"}"#)) == "bad_request")
    }

    @Test func everyDocumentedRouteIsRegistered() throws {
        // API.md is the contract for the Rust client; keep the table and the doc in sync.
        let e = try env()
        let routes = Set(e.app.router.routes.map { "\($0.method.rawValue) \($0.pattern)" })
        let apiMD = URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent()
            .deletingLastPathComponent().appendingPathComponent("API.md")
        let text = try String(contentsOf: apiMD, encoding: .utf8)
        var documented = Set<String>()
        for line in text.split(separator: "\n") where line.hasPrefix("### `") {
            let inner = line.dropFirst(5).prefix { $0 != "`" }
            documented.insert(String(inner))
        }
        #expect(documented == routes, "undocumented: \(routes.subtracting(documented)); stale docs: \(documented.subtracting(routes))")
    }
}
