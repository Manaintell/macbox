import Foundation
import Testing
@testable import MacboxHostCore

// MARK: - Test tar writer (independent of the Rust client's writer)

struct TestTar {
    var data = Data()

    static func field(_ s: String, _ len: Int) -> Data {
        var d = Data(s.utf8.prefix(len))
        d.append(Data(repeating: 0, count: len - d.count))
        return d
    }

    static func octal(_ v: Int, _ len: Int) -> Data {
        field(String(String(v, radix: 8).leftPad(len - 1)), len)
    }

    mutating func entry(_ name: String, type: Character = "0", body: Data = Data(), mode: Int = 0o644,
                        linkname: String = "", corruptChecksum: Bool = false) {
        var h = Data()
        h += Self.field(name, 100)
        h += Self.octal(mode, 8) + Self.octal(0, 8) + Self.octal(0, 8)
        h += Self.octal(body.count, 12) + Self.octal(0, 12)
        h += Data(repeating: 32, count: 8) // checksum placeholder
        h += Data(String(type).utf8)
        h += Self.field(linkname, 100)
        h += Data("ustar\0".utf8) + Data("00".utf8)
        h += Self.field("", 32) + Self.field("", 32) + Self.octal(0, 8) + Self.octal(0, 8)
        h += Self.field("", 155) + Data(repeating: 0, count: 12)
        precondition(h.count == 512)
        var sum = h.reduce(0) { $0 + Int($1) }
        if corruptChecksum { sum += 1 }
        let ck = Data(String(String(sum, radix: 8).leftPad(6)).utf8) + Data([0, 32])
        h.replaceSubrange(148..<156, with: ck)
        data += h + body
        let pad = (512 - body.count % 512) % 512
        data += Data(repeating: 0, count: pad)
    }

    mutating func pax(_ path: String) {
        let rest = " path=\(path)\n"
        var len = rest.utf8.count + 1
        while String(len).count + rest.utf8.count != len { len = String(len).count + rest.utf8.count }
        entry("PaxHeader", type: "x", body: Data(("\(len)" + rest).utf8))
    }

    func finished() -> Data { data + Data(repeating: 0, count: 1024) }
}

extension String {
    func leftPad(_ n: Int) -> String { count >= n ? self : String(repeating: "0", count: n - count) + self }
}

func readString(_ url: URL) -> String? { try? String(contentsOf: url, encoding: .utf8) }

// MARK: - Tar extraction

@Suite struct TarExtractorTests {
    @Test func extractsFilesDirsPaxAndGnuLongNames() throws {
        let root = try tempDir()
        var t = TestTar()
        t.entry("App/", type: "5")
        t.entry("App/main.swift", body: Data("print(1)\n".utf8))
        t.entry("./scripts/run.sh", body: Data("#!/bin/sh\n".utf8), mode: 0o755)
        let long = String(repeating: "d", count: 120) + "/file.txt"
        t.pax(long)
        t.entry("ignored-short-name", body: Data("pax".utf8))
        let gnu = String(repeating: "g", count: 150) + ".txt"
        t.entry("././@LongLink", type: "L", body: Data(gnu.utf8) + Data([0]))
        t.entry("ignored", body: Data("gnu".utf8))
        let r = try TarExtractor.extract(t.finished(), into: root)
        #expect(r.filesWritten == 4)
        #expect(readString(root.appendingPathComponent("App/main.swift")) == "print(1)\n")
        #expect(readString(root.appendingPathComponent(long)) == "pax")
        #expect(readString(root.appendingPathComponent(gnu)) == "gnu")
        let attrs = try FileManager.default.attributesOfItem(atPath: root.appendingPathComponent("scripts/run.sh").path)
        #expect((attrs[.posixPermissions] as? Int) == 0o755)
        // Overwrite (incremental upload) replaces the content.
        var t2 = TestTar()
        t2.entry("App/main.swift", body: Data("print(2)\n".utf8))
        try TarExtractor.extract(t2.finished(), into: root)
        #expect(readString(root.appendingPathComponent("App/main.swift")) == "print(2)\n")
    }

    /// Malformed pax records must be a 400 (`invalid_archive`), never a Swift trap: a
    /// range or overflow trap kills the whole daemon.
    @Test func malformedPaxRecordsAreRejectedNotTrapped() throws {
        let huge = "9223372036854775807"
        let bad: [String] = [
            "1 x",                       // separator past the record end (was a 2..<1 range trap)
            "2  ",                       // empty body
            "3 \n",                      // body without key=value
            huge + " path=x\n",          // length larger than the data
            "12 path=abc\n" + huge + " x", // huge length on a later record (was an i+len overflow trap)
            " 5 a=\n",                   // no digits before the separator
            "-1 a=b\n",                  // negative length
            "0 a=b\n",                   // zero length
            "123456789012345678901234567890 a=b\n", // no separator within 21 bytes
            "x",                          // no separator at all
            "6 a=b\nX",                  // trailing garbage (no separator)
            "5 a=b",                      // record not newline-terminated
        ]
        for b in bad {
            #expect(throws: APIError.self, "\(b.debugDescription)") { _ = try TarExtractor.parsePax(Data(b.utf8)) }
        }
        // Valid records still parse, including from a non-zero-based slice.
        #expect(try TarExtractor.parsePax(Data("12 path=abc\n6 a=b\n".utf8)) == ["path": "abc", "a": "b"])
        let sliced = Data("XX12 path=abc\n".utf8).dropFirst(2)
        #expect(try TarExtractor.parsePax(sliced) == ["path": "abc"])

        // And through extract(): a 400, not a crash.
        for b in ["1 x", huge + " x"] {
            var t = TestTar()
            t.entry("PaxHeader", type: "x", body: Data(b.utf8))
            t.entry("f.txt", body: Data("x".utf8))
            do {
                _ = try TarExtractor.extract(t.finished(), into: try tempDir())
                Issue.record("expected invalid_archive for \(b)")
            } catch let e as APIError {
                #expect(e.status == 400)
                #expect(e.code == "invalid_archive")
            }
        }
    }

    @Test(arguments: ["../evil", "a/../../evil", "/etc/evil", "a\\b"])
    func rejectsUnsafePaths(_ name: String) throws {
        let root = try tempDir()
        var t = TestTar()
        t.entry("ok.txt", body: Data("x".utf8))
        t.entry(name, body: Data("x".utf8))
        #expect(throws: APIError.self) { try TarExtractor.extract(t.finished(), into: root) }
        // Validation happens before writing: nothing from the archive was written.
        #expect(!FileManager.default.fileExists(atPath: root.appendingPathComponent("ok.txt").path))
    }

    @Test func rejectsLinksDevicesAndCorruption() throws {
        for (type, link) in [("2", "/etc/passwd"), ("1", "ok.txt"), ("3", ""), ("6", "")] {
            var t = TestTar()
            t.entry("x", type: Character(type), linkname: link)
            let e = #expect(throws: APIError.self) { try TarExtractor.parse(t.finished()) }
            #expect(e?.code == "invalid_archive")
        }
        var bad = TestTar()
        bad.entry("a.txt", body: Data("x".utf8), corruptChecksum: true)
        #expect(throws: APIError.self) { try TarExtractor.parse(bad.finished()) }
        var trunc = TestTar()
        trunc.entry("a.txt", body: Data(repeating: 1, count: 2000))
        #expect(throws: APIError.self) { try TarExtractor.parse(trunc.data.prefix(1000)) }
    }

    @Test func enforcesLimits() throws {
        var t = TestTar()
        for i in 0..<5 { t.entry("f\(i)", body: Data("12345".utf8)) }
        #expect(throws: APIError.self) { try TarExtractor.parse(t.finished(), limits: TarLimits(maxEntries: 4)) }
        #expect(throws: APIError.self) { try TarExtractor.parse(t.finished(), limits: TarLimits(maxTotalBytes: 20)) }
        #expect(try TarExtractor.parse(t.finished()).count == 5)
    }

    @Test func neverWritesThroughSymlinks() throws {
        let root = try tempDir()
        let outside = try tempDir("outside")
        try FileManager.default.createSymbolicLink(atPath: root.appendingPathComponent("link").path,
                                                   withDestinationPath: outside.path)
        var t = TestTar()
        t.entry("link/pwned.txt", body: Data("x".utf8))
        #expect(throws: APIError.self) { try TarExtractor.extract(t.finished(), into: root) }
        #expect(!FileManager.default.fileExists(atPath: outside.appendingPathComponent("pwned.txt").path))
        // A symlink at the destination itself is replaced, not followed.
        try FileManager.default.createSymbolicLink(atPath: root.appendingPathComponent("file.txt").path,
                                                   withDestinationPath: outside.appendingPathComponent("target.txt").path)
        var t2 = TestTar()
        t2.entry("file.txt", body: Data("safe".utf8))
        try TarExtractor.extract(t2.finished(), into: root)
        #expect(!FileManager.default.fileExists(atPath: outside.appendingPathComponent("target.txt").path))
        #expect(readString(root.appendingPathComponent("file.txt")) == "safe")
    }

    @Test func normalize() throws {
        #expect(try TarExtractor.normalize("./a//b/./c") == ["a", "b", "c"])
        #expect(try TarExtractor.normalize("./") == [])
        #expect(throws: APIError.self) { try TarExtractor.normalize("a/..") }
    }
}

// MARK: - Build plan

@Suite struct XcodeBuildPlanTests {
    func src() throws -> URL {
        let d = try tempDir().resolvingSymlinksInPath()
        try FileManager.default.createDirectory(at: d.appendingPathComponent("MyApp.xcodeproj"), withIntermediateDirectories: true)
        return d
    }

    @Test func archivePlanArgvAndExportOptions() throws {
        let s = try src()
        var req = BuildRequest(scheme: "MyApp")
        req.project = "MyApp.xcodeproj"
        req.exportMethod = "ad-hoc"
        req.teamId = "ABCDE12345"
        req.signingStyle = "automatic"
        req.allowProvisioningUpdates = true
        req.buildSettings = ["MARKETING_VERSION": "1.2", "CURRENT_PROJECT_VERSION": "7"]
        let job = URL(fileURLWithPath: "/w/jobs/j1"), dd = URL(fileURLWithPath: "/w/DerivedData")
        let p = try XcodeBuildPlan.make(req, srcRoot: s, jobDir: job, derivedData: dd, xcodeVersion: (16, 2))
        #expect(p.commands.map(\.phase) == ["archive", "export"])
        #expect(p.commands[0].executable == "/usr/bin/xcrun")
        #expect(p.commands[0].arguments == [
            "xcodebuild", "-project", s.path + "/MyApp.xcodeproj", "-scheme", "MyApp", "-configuration", "Release",
            "-destination", "generic/platform=iOS", "-derivedDataPath", "/w/DerivedData",
            "-archivePath", "/w/jobs/j1/App.xcarchive", "-allowProvisioningUpdates",
            "DEVELOPMENT_TEAM=ABCDE12345", "CODE_SIGN_STYLE=Automatic",
            "CURRENT_PROJECT_VERSION=7", "MARKETING_VERSION=1.2", "archive",
        ])
        #expect(p.commands[1].arguments == [
            "xcodebuild", "-exportArchive", "-archivePath", "/w/jobs/j1/App.xcarchive", "-exportPath", "/w/jobs/j1/export",
            "-exportOptionsPlist", "/w/jobs/j1/ExportOptions.plist", "-allowProvisioningUpdates",
        ])
        let plist = try #require(try p.exportOptionsData())
        let o = try #require(try PropertyListSerialization.propertyList(from: plist, format: nil) as? [String: Any])
        #expect(o["method"] as? String == "release-testing")
        #expect(o["teamID"] as? String == "ABCDE12345")
        #expect(o["destination"] as? String == "export")
        #expect(o["signingStyle"] as? String == "automatic")
    }

    @Test func methodNamesFollowXcodeVersion() {
        #expect(XcodeBuildPlan.plistMethod("app-store", xcodeVersion: (15, 3)) == "app-store-connect")
        #expect(XcodeBuildPlan.plistMethod("app-store", xcodeVersion: (15, 2)) == "app-store")
        #expect(XcodeBuildPlan.plistMethod("debugging", xcodeVersion: (14, 3)) == "development")
        #expect(XcodeBuildPlan.plistMethod("developer-id", xcodeVersion: (16, 0)) == "developer-id")
        #expect(XcodeBuildPlan.parseXcodeVersion("Xcode 16.2\nBuild version 16C5032a")! == (16, 2))
        #expect(XcodeBuildPlan.parseXcodeVersion("Xcode 26\n")! == (26, 0))
        #expect(XcodeBuildPlan.parseXcodeVersion("garbage") == nil)
    }

    @Test func simulatorBuildPlan() throws {
        let s = try src()
        var req = BuildRequest(scheme: "MyApp")
        req.project = "MyApp.xcodeproj"
        req.action = "build"
        let p = try XcodeBuildPlan.make(req, srcRoot: s, jobDir: s, derivedData: URL(fileURLWithPath: "/dd"), xcodeVersion: nil)
        #expect(p.commands.count == 1)
        #expect(p.commands[0].arguments.contains("generic/platform=iOS Simulator"))
        #expect(p.commands[0].arguments.last == "build")
        #expect(p.productsPath.path == "/dd/Build/Products/Debug-iphonesimulator")
    }

    @Test func rejectsUnsafeRequests() throws {
        let s = try src()
        func plan(_ edit: (inout BuildRequest) -> Void) throws {
            var r = BuildRequest(scheme: "MyApp")
            r.project = "MyApp.xcodeproj"
            edit(&r)
            _ = try XcodeBuildPlan.make(r, srcRoot: s, jobDir: s, derivedData: s, xcodeVersion: nil)
        }
        try plan { _ in }
        #expect(throws: APIError.self) { try plan { $0.scheme = "-exec" } }
        #expect(throws: APIError.self) { try plan { $0.project = "../Other.xcodeproj" } }
        #expect(throws: APIError.self) { try plan { $0.project = "Missing.xcodeproj" } }
        #expect(throws: APIError.self) { try plan { $0.workspace = "W.xcworkspace" } }
        #expect(throws: APIError.self) { try plan { $0.buildSettings = ["lower": "x"] } }
        #expect(throws: APIError.self) { try plan { $0.buildSettings = ["OK": "a\nb"] } }
        #expect(throws: APIError.self) { try plan { $0.teamId = "short" } }
        #expect(throws: APIError.self) { try plan { $0.exportMethod = "sideload" } }
        #expect(throws: APIError.self) { try plan { $0.timeoutSeconds = 5 } }
        #expect(throws: APIError.self) {
            try plan { $0.authenticationKey = .init(path: "/nope/AuthKey.p8", keyId: "K", issuerId: "I") }
        }
        // A symlinked project directory is refused.
        try FileManager.default.createSymbolicLink(atPath: s.appendingPathComponent("Link.xcodeproj").path,
                                                   withDestinationPath: s.appendingPathComponent("MyApp.xcodeproj").path)
        #expect(throws: APIError.self) { try plan { $0.project = "Link.xcodeproj" } }
    }

    @Test func shellQuoteForLogs() {
        #expect(ShellQuote.line("/usr/bin/xcrun", ["-destination", "generic/platform=iOS Simulator", "it's"])
            == "/usr/bin/xcrun -destination 'generic/platform=iOS Simulator' 'it'\\''s'")
    }
}

// MARK: - Fakes for builds

/// Writes canned output to the log and creates the outputs xcodebuild would.
final class FakeBuildRunner: BuildRunning, @unchecked Sendable {
    let lock = NSLock()
    var calls: [[String]] = []
    var exitCodes: [String: Int32] = [:]
    var blockUntilCancelled = false
    var ipaBytes = Data("IPA-BYTES-0123456789".utf8)

    func run(_ executable: String, _ arguments: [String], cwd: URL, log: URL, timeout: Duration) async throws -> Int32 {
        lock.withLock { calls.append(arguments) }
        let l = try CappedLog(url: log, cap: 1 << 20)
        l.append(Data("fake xcodebuild \(arguments.last ?? "")\n** SUCCEEDED **\n".utf8))
        l.close()
        if blockUntilCancelled {
            while !Task.isCancelled { try? await Task.sleep(for: .milliseconds(10)) }
            throw CancellationError()
        }
        if let i = arguments.firstIndex(of: "-exportPath") {
            let export = URL(fileURLWithPath: arguments[i + 1])
            try FileManager.default.createDirectory(at: export, withIntermediateDirectories: true)
            try lock.withLock { ipaBytes }.write(to: export.appendingPathComponent("My App.ipa"))
        }
        if arguments.last == "build", let i = arguments.firstIndex(of: "-derivedDataPath") {
            let app = URL(fileURLWithPath: arguments[i + 1]).appendingPathComponent("Build/Products/Debug-iphonesimulator/MyApp.app")
            try FileManager.default.createDirectory(at: app, withIntermediateDirectories: true)
            try Data("bin".utf8).write(to: app.appendingPathComponent("MyApp"))
        }
        let phase = arguments.contains("-exportArchive") ? "export" : (arguments.last ?? "")
        return lock.withLock { exitCodes[phase] } ?? 0
    }
}

func fakeTools(xcode: Bool = true) -> FakeRunner {
    FakeRunner { args in
        if args.first == "--find" { return ProcessResult(exitCode: xcode ? 0 : 72) }
        if args == ["xcodebuild", "-version"] {
            return xcode ? ProcessResult(exitCode: 0, stdout: Data("Xcode 16.2\nBuild version 16C5032a\n".utf8))
                : ProcessResult(exitCode: 72, stderr: Data("xcrun: error: unable to find utility \"xcodebuild\", not a developer tool or in PATH\n".utf8))
        }
        if args.first == "-c", let zip = args.last { // ditto -c -k --keepParent src zip
            try? Data("PK-zip".utf8).write(to: URL(fileURLWithPath: zip))
            return ProcessResult(exitCode: 0)
        }
        return ProcessResult(exitCode: 1)
    }
}

// MARK: - Routes (through HTTPApp, like RoutesTests)

@Suite struct WorkspaceRoutesTests {
    struct Env {
        let app: HTTPApp
        let runner: FakeBuildRunner
        let ws: WorkspaceManager
        let dir: URL
    }

    func env(xcode: Bool = true, limits: WorkspaceLimits = WorkspaceLimits()) throws -> Env {
        let dir = try tempDir()
        let vm = try VMManager(dataDir: dir.appendingPathComponent("data"), backend: FakeBackend(), cloner: CopyCloner(),
                               logger: quietLogger)
        let runner = FakeBuildRunner()
        let ws = try WorkspaceManager(dataDir: dir.appendingPathComponent("data"), runner: runner,
                                      tools: fakeTools(xcode: xcode), limits: limits, logger: quietLogger)
        let simctl = Simctl(runner: FakeRunner { _ in ProcessResult(exitCode: 0) })
        let s = Services(vm: vm, simctl: simctl, ui: UIController(permissions: FakePermissions(accessibilityTrusted: false,
                                                                                               screenRecordingGranted: false)),
                         vzSupported: true, workspaces: ws)
        return Env(app: HTTPApp(router: API.router(s), auth: try TokenAuth(token: goodToken), logger: quietLogger),
                   runner: runner, ws: ws, dir: dir)
    }

    func call(_ e: Env, _ m: HTTPMethod, _ path: String, _ body: Data? = nil,
              contentType: String = "application/json") async -> HTTPResponse {
        var h = HTTPHeaders([("Authorization", "Bearer \(goodToken)")])
        if body != nil { h.add("Content-Type", contentType) }
        return await e.app.handle(HTTPRequest(method: m, target: path, headers: h, body: body ?? Data()))
    }

    func call(_ e: Env, _ m: HTTPMethod, _ path: String, _ json: String) async -> HTTPResponse {
        await call(e, m, path, Data(json.utf8))
    }

    func obj(_ r: HTTPResponse) throws -> [String: Any] {
        try #require(try JSONSerialization.jsonObject(with: r.body) as? [String: Any])
    }

    func code(_ r: HTTPResponse) -> String? { (try? JSON.decode(ErrorEnvelope.self, from: r.body))?.error.code }

    func waitJob(_ e: Env, _ id: String) async throws -> [String: Any] {
        for _ in 0..<500 {
            let j = try obj(await call(e, .GET, "/v1/jobs/\(id)"))
            if let s = j["status"] as? String, s == "succeeded" || s == "failed" { return j }
            try await Task.sleep(for: .milliseconds(10))
        }
        Issue.record("job did not finish")
        return [:]
    }

    static func sha(_ s: String) -> String {
        let f = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try! Data(s.utf8).write(to: f)
        defer { try? FileManager.default.removeItem(at: f) }
        return try! WorkspaceManager.sha256(file: f)
    }

    @Test func fullReleaseFlowOverHTTP() async throws {
        let e = try env()
        let created = await call(e, .POST, "/v1/workspaces", #"{"name":"MyApp"}"#)
        #expect(created.status == 201)
        let ws = try #require(try obj(created)["id"] as? String)
        #expect(try obj(created)["state"] as? String == "idle")

        // Manifest: nothing on the host yet.
        let main = "print(1)\n"
        let manifest = #"{"files":[{"path":"MyApp.xcodeproj/project.pbxproj","size":2,"sha256":"\#(Self.sha("{}"))"},{"path":"Sources/main.swift","size":\#(main.utf8.count),"sha256":"\#(Self.sha(main))"}]}"#
        let m1 = try obj(await call(e, .POST, "/v1/workspaces/\(ws)/manifest", manifest))
        #expect((m1["missing"] as? [String])?.sorted() == ["MyApp.xcodeproj/project.pbxproj", "Sources/main.swift"])

        // Upload: wrong content type is 415; tar is accepted.
        var t = TestTar()
        t.entry("MyApp.xcodeproj/project.pbxproj", body: Data("{}".utf8))
        t.entry("Sources/main.swift", body: Data(main.utf8))
        t.entry("Old.swift", body: Data("old".utf8))
        let wrongType = await call(e, .PUT, "/v1/workspaces/\(ws)/files", t.finished(), contentType: "application/json")
        #expect(wrongType.status == 415)
        let up = await call(e, .PUT, "/v1/workspaces/\(ws)/files", t.finished(), contentType: "application/x-tar")
        #expect(up.status == 200)
        #expect(try obj(up)["files_written"] as? Int == 3)
        var evil = TestTar()
        evil.entry("../escape.txt", body: Data("x".utf8))
        #expect(code(await call(e, .PUT, "/v1/workspaces/\(ws)/files", evil.finished(), contentType: "application/x-tar"))
            == "invalid_archive")

        // Second manifest: everything unchanged, stale file deleted.
        let m2 = try obj(await call(e, .POST, "/v1/workspaces/\(ws)/manifest",
                                    manifest.replacingOccurrences(of: "]}", with: #"],"delete_stale":true}"#)))
        #expect((m2["missing"] as? [String]) == [])
        #expect((m2["stale"] as? [String]) == ["Old.swift"])
        #expect(m2["deleted"] as? Int == 1)
        #expect(m2["unchanged"] as? Int == 2)

        // Build.
        let b = await call(e, .POST, "/v1/workspaces/\(ws)/build",
                           #"{"project":"MyApp.xcodeproj","scheme":"MyApp","export_method":"app-store","team_id":"ABCDE12345"}"#)
        #expect(b.status == 202)
        let jobId = try #require(try obj(b)["id"] as? String)
        #expect(try obj(b)["kind"] as? String == "build")
        let done = try await waitJob(e, jobId)
        #expect(done["status"] as? String == "succeeded", "\(done)")
        #expect(done["artifacts"] as? [String] == ["My App.ipa"])
        #expect(done["workspace_id"] as? String == ws)
        #expect(e.runner.calls.count == 2)

        // Jobs list merges builds; log has the commands, the plist and xcodebuild output.
        let jobs = try obj(await call(e, .GET, "/v1/jobs"))
        #expect((jobs["jobs"] as? [Any])?.count == 1)
        let log = await call(e, .GET, "/v1/jobs/\(jobId)/log")
        #expect(log.status == 200)
        let text = String(decoding: log.body, as: UTF8.self)
        #expect(text.contains("$ /usr/bin/xcrun xcodebuild -project"))
        #expect(text.contains("<string>app-store-connect</string>"))
        #expect(text.contains("** SUCCEEDED **"))
        #expect(log.headers["X-Macbox-Job-Status"] == "succeeded")
        let next = try #require(log.headers["X-Macbox-Next-Offset"])
        #expect(Int(next) == log.body.count)
        let tail = await call(e, .GET, "/v1/jobs/\(jobId)/log?offset=\(next)&wait_ms=1000")
        #expect(tail.body.isEmpty)
        let page = await call(e, .GET, "/v1/jobs/\(jobId)/log?offset=2&limit=5")
        #expect(page.body.count == 5)
        #expect(page.headers["X-Macbox-Log-Offset"] == "2")

        // Artifacts: list, then chunked download with integrity headers.
        let arts = try obj(await call(e, .GET, "/v1/workspaces/\(ws)/artifacts"))
        let a = try #require((arts["artifacts"] as? [[String: Any]])?.first)
        #expect(a["name"] as? String == "My App.ipa")
        #expect(a["kind"] as? String == "ipa")
        #expect(a["sha256"] as? String == Self.sha("IPA-BYTES-0123456789"))
        let part = await call(e, .GET, "/v1/workspaces/\(ws)/artifacts/My%20App.ipa?offset=4&length=6")
        #expect(part.status == 200)
        #expect(String(decoding: part.body, as: UTF8.self) == "BYTES-")
        #expect(part.headers["X-Macbox-Total-Size"] == "20")
        #expect(part.headers["Content-Type"] == "application/octet-stream")
        #expect(await call(e, .GET, "/v1/workspaces/\(ws)/artifacts/nope.ipa").status == 404)
        #expect(code(await call(e, .GET, "/v1/workspaces/\(ws)/artifacts/My%20App.ipa?offset=999")) == "bad_request")

        // Delete.
        #expect(await call(e, .DELETE, "/v1/workspaces/\(ws)").status == 204)
        #expect(await call(e, .GET, "/v1/workspaces/\(ws)").status == 404)
    }

    @Test func simulatorBuildZipsAppAndReportsHostPath() async throws {
        let e = try env()
        let ws = try #require(try obj(await call(e, .POST, "/v1/workspaces", "{}"))["id"] as? String)
        var t = TestTar()
        t.entry("MyApp.xcodeproj/project.pbxproj", body: Data("{}".utf8))
        _ = await call(e, .PUT, "/v1/workspaces/\(ws)/files", t.finished(), contentType: "application/x-tar")
        let b = try obj(await call(e, .POST, "/v1/workspaces/\(ws)/build",
                                   #"{"action":"build","project":"MyApp.xcodeproj","scheme":"MyApp"}"#))
        let done = try await waitJob(e, try #require(b["id"] as? String))
        #expect(done["status"] as? String == "succeeded", "\(done)")
        let a = try #require((try obj(await call(e, .GET, "/v1/workspaces/\(ws)/artifacts"))["artifacts"] as? [[String: Any]])?.first)
        #expect(a["name"] as? String == "MyApp.app.zip")
        #expect(a["kind"] as? String == "app_zip")
        #expect((a["app_path"] as? String)?.hasSuffix("Build/Products/Debug-iphonesimulator/MyApp.app") == true)
    }

    /// DerivedData is shared across a workspace's builds: a `.app` left by an earlier build
    /// (another scheme, a renamed target) must not be reported as this job's artifact.
    @Test func simulatorBuildIgnoresStaleProductsFromEarlierBuilds() async throws {
        let e = try env()
        let ws = try #require(try obj(await call(e, .POST, "/v1/workspaces", "{}"))["id"] as? String)
        var t = TestTar()
        t.entry("MyApp.xcodeproj/project.pbxproj", body: Data("{}".utf8))
        _ = await call(e, .PUT, "/v1/workspaces/\(ws)/files", t.finished(), contentType: "application/x-tar")
        let dd = e.dir.appendingPathComponent("data/workspaces/\(ws)/DerivedData/Build/Products")
        let stale = dd.appendingPathComponent("Debug-iphonesimulator/OldScheme.app")
        try FileManager.default.createDirectory(at: stale, withIntermediateDirectories: true)
        try Data("old".utf8).write(to: stale.appendingPathComponent("OldScheme"))
        // Another configuration's products are left alone.
        let release = dd.appendingPathComponent("Release-iphonesimulator/R.app")
        try FileManager.default.createDirectory(at: release, withIntermediateDirectories: true)

        let b = try obj(await call(e, .POST, "/v1/workspaces/\(ws)/build",
                                   #"{"action":"build","project":"MyApp.xcodeproj","scheme":"MyApp"}"#))
        let done = try await waitJob(e, try #require(b["id"] as? String))
        #expect(done["status"] as? String == "succeeded", "\(done)")
        #expect(done["artifacts"] as? [String] == ["MyApp.app.zip"])
        let arts = try #require(try obj(await call(e, .GET, "/v1/workspaces/\(ws)/artifacts"))["artifacts"] as? [[String: Any]])
        #expect(arts.map { $0["name"] as? String } == ["MyApp.app.zip"])
        #expect(!FileManager.default.fileExists(atPath: stale.path))
        #expect(FileManager.default.fileExists(atPath: release.path))
    }

    /// If the stale products cannot be removed, the job fails rather than serving them.
    @Test func buildFailsWhenStaleProductsCannotBeCleared() async throws {
        let e = try env()
        let ws = try #require(try obj(await call(e, .POST, "/v1/workspaces", "{}"))["id"] as? String)
        var t = TestTar()
        t.entry("MyApp.xcodeproj/project.pbxproj", body: Data("{}".utf8))
        _ = await call(e, .PUT, "/v1/workspaces/\(ws)/files", t.finished(), contentType: "application/x-tar")
        let stale = e.dir.appendingPathComponent("data/workspaces/\(ws)/DerivedData/Build/Products/Debug-iphonesimulator/Old.app")
        try FileManager.default.createDirectory(at: stale, withIntermediateDirectories: true)
        try Data("old".utf8).write(to: stale.appendingPathComponent("Old"))
        try FileManager.default.setAttributes([.posixPermissions: 0o555], ofItemAtPath: stale.path)
        defer { try? FileManager.default.setAttributes([.posixPermissions: 0o755], ofItemAtPath: stale.path) }

        let b = try obj(await call(e, .POST, "/v1/workspaces/\(ws)/build",
                                   #"{"action":"build","project":"MyApp.xcodeproj","scheme":"MyApp"}"#))
        let done = try await waitJob(e, try #require(b["id"] as? String))
        #expect(done["status"] as? String == "failed", "\(done)")
        #expect((done["error"] as? String)?.contains("cannot clear stale build products") == true)
        #expect(e.runner.calls.isEmpty, "xcodebuild must not run")
    }

    @Test func buildWithoutXcodeFailsCleanly() async throws {
        let e = try env(xcode: false)
        let info = try obj(await call(e, .GET, "/v1/info"))
        #expect((info["workspaces"] as? [String: Any])?["xcodebuild_available"] as? Bool == false)
        let ws = try #require(try obj(await call(e, .POST, "/v1/workspaces", "{}"))["id"] as? String)
        var t = TestTar()
        t.entry("A.xcodeproj/project.pbxproj", body: Data("{}".utf8))
        _ = await call(e, .PUT, "/v1/workspaces/\(ws)/files", t.finished(), contentType: "application/x-tar")
        let b = try obj(await call(e, .POST, "/v1/workspaces/\(ws)/build", #"{"project":"A.xcodeproj","scheme":"A"}"#))
        let done = try await waitJob(e, try #require(b["id"] as? String))
        #expect(done["status"] as? String == "failed")
        #expect((done["error"] as? String)?.hasPrefix("xcodebuild_unavailable") == true)
        #expect(e.runner.calls.isEmpty)
        let log = String(decoding: await call(e, .GET, "/v1/jobs/\(b["id"] as! String)/log").body, as: UTF8.self)
        #expect(log.contains("unable to find utility"))
        #expect(try obj(await call(e, .GET, "/v1/workspaces/\(ws)"))["state"] as? String == "idle")
    }

    @Test func failingXcodebuildAndBuildConflicts() async throws {
        let e = try env()
        e.runner.exitCodes["archive"] = 65
        let ws = try #require(try obj(await call(e, .POST, "/v1/workspaces", "{}"))["id"] as? String)
        var t = TestTar()
        t.entry("A.xcodeproj/x", body: Data("{}".utf8))
        _ = await call(e, .PUT, "/v1/workspaces/\(ws)/files", t.finished(), contentType: "application/x-tar")
        #expect(code(await call(e, .POST, "/v1/workspaces/\(ws)/build", #"{"project":"A.xcodeproj","scheme":"-x"}"#))
            == "bad_request")
        let b = try obj(await call(e, .POST, "/v1/workspaces/\(ws)/build", #"{"project":"A.xcodeproj","scheme":"A"}"#))
        let done = try await waitJob(e, try #require(b["id"] as? String))
        #expect(done["status"] as? String == "failed")
        #expect(done["exit_code"] as? Int == 65)
        #expect((done["error"] as? String)?.hasPrefix("build_failed") == true)

        // Cancel a long build; uploads conflict while it runs; a second build hits the limit.
        e.runner.exitCodes = [:]
        e.runner.blockUntilCancelled = true
        let running = try obj(await call(e, .POST, "/v1/workspaces/\(ws)/build", #"{"project":"A.xcodeproj","scheme":"A"}"#))
        let rid = try #require(running["id"] as? String)
        #expect(code(await call(e, .PUT, "/v1/workspaces/\(ws)/files", t.finished(), contentType: "application/x-tar"))
            == "build_in_progress")
        let ws2 = try #require(try obj(await call(e, .POST, "/v1/workspaces", "{}"))["id"] as? String)
        _ = await call(e, .PUT, "/v1/workspaces/\(ws2)/files", t.finished(), contentType: "application/x-tar")
        #expect(code(await call(e, .POST, "/v1/workspaces/\(ws2)/build", #"{"project":"A.xcodeproj","scheme":"A"}"#))
            == "build_limit_exceeded")
        #expect(code(await call(e, .DELETE, "/v1/workspaces/\(ws)")) == "build_in_progress")
        #expect(await call(e, .POST, "/v1/jobs/\(rid)/cancel").status == 200)
        let cancelled = try await waitJob(e, rid)
        #expect(cancelled["error"] as? String == "cancelled")
        #expect(await call(e, .GET, "/v1/jobs/job_nope/log").status == 404)
    }

    @Test func workspaceValidation() async throws {
        let e = try env(limits: WorkspaceLimits(maxWorkspaces: 1))
        #expect(await call(e, .POST, "/v1/workspaces").status == 201)
        #expect(code(await call(e, .POST, "/v1/workspaces", "{}")) == "workspace_limit_exceeded")
        #expect(await call(e, .GET, "/v1/workspaces/WS_BAD!").status == 404)
        let ws = try #require(((try obj(await call(e, .GET, "/v1/workspaces"))["workspaces"] as? [[String: Any]])?.first?["id"]) as? String)
        #expect(code(await call(e, .POST, "/v1/workspaces/\(ws)/manifest", #"{"files":[{"path":"../x","size":1,"sha256":"\#(String(repeating: "a", count: 64))"}]}"#)) == "invalid_archive")
        #expect(code(await call(e, .POST, "/v1/workspaces/\(ws)/manifest", #"{"files":[{"path":"x","size":1,"sha256":"zz"}]}"#)) == "bad_request")
        #expect(code(await call(e, .PUT, "/v1/workspaces/\(ws)/files", Data(), contentType: "application/x-tar")) == "bad_request")
    }

    @Test func workspacesSurviveRestart() async throws {
        let e = try env()
        let ws = try #require(try obj(await call(e, .POST, "/v1/workspaces", #"{"name":"keep"}"#))["id"] as? String)
        let again = try WorkspaceManager(dataDir: e.dir.appendingPathComponent("data"), runner: FakeBuildRunner(),
                                         tools: fakeTools(), logger: quietLogger)
        #expect(try await again.get(ws).name == "keep")
    }

    @Test func disabledWithoutManager() async throws {
        let dir = try tempDir()
        let vm = try VMManager(dataDir: dir, backend: FakeBackend(), cloner: CopyCloner(), logger: quietLogger)
        let s = Services(vm: vm, simctl: Simctl(runner: FakeRunner { _ in ProcessResult(exitCode: 0) }),
                         ui: UIController(permissions: FakePermissions(accessibilityTrusted: false, screenRecordingGranted: false)),
                         vzSupported: true)
        let app = HTTPApp(router: API.router(s), auth: try TokenAuth(token: goodToken), logger: quietLogger)
        let r = await app.handle(HTTPRequest(method: .GET, target: "/v1/workspaces",
                                             headers: HTTPHeaders([("Authorization", "Bearer \(goodToken)")])))
        #expect(r.status == 503)
    }
}

// MARK: - Upload limits in the parser

@Suite struct UploadLimitTests {
    func head(_ method: String, _ target: String, length: Int) -> Data {
        Data("\(method) \(target) HTTP/1.1\r\nHost: x\r\nContent-Length: \(length)\r\n\r\n".utf8)
    }

    @Test func uploadRoutesGetTheLargerCap() throws {
        let limits = HTTPLimits(maxBodyBytes: 1024, maxUploadBytes: 1 << 20)
        var p = HTTPRequestParser(limits: limits)
        if case .headComplete = try p.append(head("PUT", "/v1/workspaces/ws_1/files", length: 4096)) {} else {
            Issue.record("expected headComplete")
        }
        var m = HTTPRequestParser(limits: limits)
        _ = try m.append(head("POST", "/v1/workspaces/ws_1/manifest?x=1", length: 4096))
        var other = HTTPRequestParser(limits: limits)
        #expect(throws: APIError.payloadTooLarge(1024)) { try other.append(head("POST", "/v1/sessions", length: 4096)) }
        var wrongMethod = HTTPRequestParser(limits: limits)
        #expect(throws: APIError.payloadTooLarge(1024)) {
            try wrongMethod.append(head("POST", "/v1/workspaces/ws_1/files", length: 4096))
        }
        var tooBig = HTTPRequestParser(limits: limits)
        #expect(throws: APIError.payloadTooLarge(1 << 20)) {
            try tooBig.append(head("PUT", "/v1/workspaces/ws_1/files", length: (1 << 20) + 1))
        }
        #expect(!HTTPLimits.isUploadRoute(method: .PUT, target: "/v1/workspaces/ws_1/files/extra"))
    }

    @Test func configFlags() throws {
        let c = try HostConfig.parse(["--max-upload-bytes", "2048", "--upload-timeout", "60", "--max-concurrent-builds", "2",
                                      "--max-workspaces", "5"], env: [:], home: "/h")
        #expect(c.maxUploadBytes == 2048)
        #expect(c.uploadTimeoutSeconds == 60)
        #expect(c.maxConcurrentBuilds == 2)
        #expect(c.maxWorkspaces == 5)
    }
}

// MARK: - Real process runner (no Xcode needed: runs /bin/sh)

@Suite struct SystemBuildRunnerTests {
    @Test func streamsOutputToLogAndReportsStatus() async throws {
        let d = try tempDir()
        let log = d.appendingPathComponent("job.log")
        let code = try await SystemBuildRunner().run("/bin/sh", ["-c", "echo out; echo err 1>&2; pwd; exit 3"], cwd: d,
                                                     log: log, timeout: .seconds(20))
        #expect(code == 3)
        let text = try #require(readString(log))
        #expect(text.contains("out\n"))
        #expect(text.contains("err\n"))
        #expect(text.contains(d.lastPathComponent))
    }

    @Test func capsLogSize() async throws {
        let d = try tempDir()
        let log = d.appendingPathComponent("job.log")
        _ = try await SystemBuildRunner(maxLogBytes: 100).run("/bin/sh", ["-c", "yes | head -c 5000"], cwd: d, log: log,
                                                              timeout: .seconds(20))
        let text = try #require(readString(log))
        #expect(text.contains("log truncated at 100 bytes"))
        #expect(text.utf8.count < 200)
    }

    @Test func backgroundedDescendantDoesNotHangTheBuild() async throws {
        let d = try tempDir()
        let log = d.appendingPathComponent("job.log")
        let start = ContinuousClock.now
        let code = try await SystemBuildRunner(drainGrace: .milliseconds(500))
            .run("/bin/sh", ["-c", "sleep 15 & echo done"], cwd: d, log: log, timeout: .seconds(20))
        #expect(code == 0)
        #expect(ContinuousClock.now - start < .seconds(10))
        #expect(readString(log)?.contains("done") == true)
    }

    /// Builds run third-party code (script phases, package plugins, macros); the daemon's
    /// bearer token must not be in their environment (or in a log that prints it).
    @Test func childrenDoNotInheritDaemonSecrets() async throws {
        #expect(ChildEnvironment.sanitized(["PATH": "/bin", "MACBOX_HOST_TOKEN": "t", "MACBOX_HOST_TOKEN_FILE": "/f",
                                            "MACBOX_HOST_LISTEN": "x", "MACBOX_OTHER": "y"])
            == ["PATH": "/bin", "MACBOX_OTHER": "y"])
        let secret = "sekrit-\(UUID().uuidString)"
        setenv("MACBOX_HOST_TOKEN", secret, 1)
        defer { unsetenv("MACBOX_HOST_TOKEN") }
        let d = try tempDir()
        let log = d.appendingPathComponent("job.log")
        let code = try await SystemBuildRunner().run("/usr/bin/env", [], cwd: d, log: log, timeout: .seconds(20))
        #expect(code == 0)
        let text = try #require(readString(log))
        #expect(text.contains("PATH="))
        #expect(text.contains("NSUnbufferedIO=YES"))
        #expect(!text.contains(secret))
        let r = try await SystemProcessRunner().run("/usr/bin/env", [], timeout: .seconds(20))
        #expect(r.exitCode == 0)
        #expect(r.stdoutString.contains("PATH="))
        #expect(!r.stdoutString.contains(secret))
    }

    @Test func timesOut() async throws {
        let d = try tempDir()
        await #expect(throws: APIError.self) {
            _ = try await SystemBuildRunner().run("/bin/sleep", ["30"], cwd: d, log: d.appendingPathComponent("l"),
                                                  timeout: .milliseconds(200))
        }
    }
}

// MARK: - Over real TCP (HTTPServer.respond sends head and body separately)

@Suite struct WorkspaceTCPTests {
    func request(_ port: UInt16, _ method: String, _ path: String, body: Data? = nil,
                 contentType: String? = nil) async throws -> (Int, [AnyHashable: Any], Data) {
        var r = URLRequest(url: URL(string: "http://127.0.0.1:\(port)\(path)")!)
        r.httpMethod = method
        r.setValue("Bearer \(goodToken)", forHTTPHeaderField: "Authorization")
        if let contentType { r.setValue(contentType, forHTTPHeaderField: "Content-Type") }
        r.httpBody = body
        let cfg = URLSessionConfiguration.ephemeral
        cfg.httpMaximumConnectionsPerHost = 1
        let (data, resp) = try await URLSession(configuration: cfg).data(for: r)
        let h = resp as! HTTPURLResponse
        return (h.statusCode, h.allHeaderFields, data)
    }

    @Test func uploadBuildAndRangedDownloadOverTCP() async throws {
        let dir = try tempDir()
        let runner = FakeBuildRunner()
        var big = Data(count: 5 << 20)
        for i in 0..<big.count { big[i] = UInt8(truncatingIfNeeded: i &* 31 &+ i >> 9) }
        runner.ipaBytes = big
        let ws = try WorkspaceManager(dataDir: dir, runner: runner, tools: fakeTools(), logger: quietLogger)
        let vm = try VMManager(dataDir: dir.appendingPathComponent("vm"), backend: FakeBackend(), cloner: CopyCloner(),
                               logger: quietLogger)
        let s = Services(vm: vm, simctl: Simctl(runner: FakeRunner { _ in ProcessResult(exitCode: 0) }),
                         ui: UIController(permissions: FakePermissions(accessibilityTrusted: false, screenRecordingGranted: false)),
                         vzSupported: true, workspaces: ws)
        let app = HTTPApp(router: API.router(s), auth: try TokenAuth(token: goodToken), logger: quietLogger)
        // Normal bodies capped at 1 KiB; uploads at 8 MiB.
        let server = HTTPServer(config: ServerConfig(host: "127.0.0.1", port: 0,
                                                     limits: HTTPLimits(maxBodyBytes: 1024, maxUploadBytes: 8 << 20)),
                                app: app, logger: quietLogger)
        let port = try await server.start()
        defer { Task { await server.shutdown(grace: .seconds(1)) } }

        let (c, _, wsBody) = try await request(port, "POST", "/v1/workspaces", body: Data("{}".utf8), contentType: "application/json")
        #expect(c == 201)
        let id = try #require((try JSONSerialization.jsonObject(with: wsBody) as? [String: Any])?["id"] as? String)

        var t = TestTar()
        t.entry("A.xcodeproj/project.pbxproj", body: Data("{}".utf8))
        t.entry("Assets/blob.bin", body: Data(repeating: 7, count: 3 << 20)) // 3 MiB > 1 KiB normal cap
        let (uc, _, ub) = try await request(port, "PUT", "/v1/workspaces/\(id)/files", body: t.finished(),
                                            contentType: "application/x-tar")
        #expect(uc == 200, "\(String(decoding: ub, as: UTF8.self))")
        let (tooBig, _, _) = try await request(port, "POST", "/v1/sessions", body: Data(count: 4096), contentType: "application/json")
        #expect(tooBig == 413)

        let (bc, _, bb) = try await request(port, "POST", "/v1/workspaces/\(id)/build",
                                            body: Data(#"{"project":"A.xcodeproj","scheme":"A"}"#.utf8),
                                            contentType: "application/json")
        #expect(bc == 202)
        let job = try #require((try JSONSerialization.jsonObject(with: bb) as? [String: Any])?["id"] as? String)
        for _ in 0..<500 {
            if await ws.job(job)?.status == .succeeded { break }
            try await Task.sleep(for: .milliseconds(10))
        }
        #expect(await ws.job(job)?.status == .succeeded)

        var got = Data()
        var sha = ""
        while got.count < big.count {
            let (dc, h, d) = try await request(port, "GET", "/v1/workspaces/\(id)/artifacts/My%20App.ipa?offset=\(got.count)&length=\(1 << 20)")
            #expect(dc == 200)
            #expect(h["X-Macbox-Total-Size"] as? String == String(big.count))
            sha = h["X-Macbox-Sha256"] as? String ?? ""
            #expect(!d.isEmpty)
            if d.isEmpty { break }
            got.append(d)
        }
        #expect(got == big)
        let f = dir.appendingPathComponent("check.bin")
        try got.write(to: f)
        #expect(try WorkspaceManager.sha256(file: f) == sha)
    }
}
