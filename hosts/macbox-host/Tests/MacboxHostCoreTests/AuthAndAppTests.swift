import Foundation
import Network
import Testing
@testable import MacboxHostCore

let goodToken = String(repeating: "t", count: 40)

@Suite struct AuthTests {
    @Test func constantTimeEquals() {
        #expect(TokenAuth.constantTimeEquals(Array("abc".utf8), Array("abc".utf8)))
        #expect(!TokenAuth.constantTimeEquals(Array("abc".utf8), Array("abd".utf8)))
        #expect(!TokenAuth.constantTimeEquals(Array("abc".utf8), Array("abcd".utf8)))
        #expect(!TokenAuth.constantTimeEquals([], Array("a".utf8)))
        #expect(TokenAuth.constantTimeEquals([], []))
    }

    @Test func authorizeHeader() throws {
        let a = try TokenAuth(token: goodToken)
        #expect(a.authorize(header: "Bearer \(goodToken)"))
        #expect(a.authorize(header: "bearer \(goodToken)"))
        #expect(!a.authorize(header: nil))
        #expect(!a.authorize(header: goodToken))
        #expect(!a.authorize(header: "Basic \(goodToken)"))
        #expect(!a.authorize(header: "Bearer \(goodToken)x"))
        #expect(!a.authorize(header: "Bearer "))
    }

    @Test func rejectsShortToken() {
        #expect(throws: ConfigError.self) { try TokenAuth(token: "short") }
    }

    @Test func loadTokenPrecedence() throws {
        let dir = try tempDir()
        let f = dir.appendingPathComponent("token")
        try Data("  filetoken\n".utf8).write(to: f)
        #expect(try TokenAuth.loadToken(tokenFile: f.path, environment: ["MACBOX_HOST_TOKEN": "env"]) == "filetoken")
        #expect(try TokenAuth.loadToken(tokenFile: nil, environment: ["MACBOX_HOST_TOKEN": " env "]) == "env")
        #expect(try TokenAuth.loadToken(tokenFile: nil, environment: ["MACBOX_HOST_TOKEN_FILE": f.path]) == "filetoken")
        #expect(try TokenAuth.loadToken(tokenFile: nil, environment: [:]) == nil)
        #expect(throws: ConfigError.self) {
            try TokenAuth.loadToken(tokenFile: dir.appendingPathComponent("missing").path, environment: [:])
        }
    }
}

@Suite struct HTTPAppTests {
    func app(auth: Bool = true, timeout: Duration = .seconds(5), sink: MemorySink = MemorySink()) throws -> HTTPApp {
        var r = Router()
        r.add(.GET, "/healthz", isPublic: true) { _ in .json(["status": "ok"]) }
        r.add(.GET, "/v1/thing") { _ in .json(["ok": true]) }
        r.add(.POST, "/v1/fail") { _ in throw APIError.conflict("invalid_state", "nope") }
        r.add(.POST, "/v1/crash") { _ in throw NSError(domain: "x", code: 1) }
        r.add(.GET, "/v1/slow") { _ in
            try await Task.sleep(for: .seconds(10))
            return HTTPResponse()
        }
        return HTTPApp(router: r, auth: auth ? try TokenAuth(token: goodToken) : nil,
                       logger: Logger(minLevel: .debug, sink: sink), handlerTimeout: timeout)
    }

    func req(_ m: HTTPMethod, _ path: String, token: String? = goodToken, rid: String? = nil) -> HTTPRequest {
        var h = HTTPHeaders()
        if let token { h.add("Authorization", "Bearer \(token)") }
        if let rid { h.add("X-Request-Id", rid) }
        return HTTPRequest(method: m, target: path, headers: h)
    }

    func envelope(_ r: HTTPResponse) throws -> ErrorEnvelope {
        try JSON.decode(ErrorEnvelope.self, from: r.body)
    }

    @Test func healthzIsPublic() async throws {
        let r = try await app().handle(req(.GET, "/healthz", token: nil))
        #expect(r.status == 200)
    }

    @Test func protectedRequiresToken() async throws {
        let a = try app()
        let r = await a.handle(req(.GET, "/v1/thing", token: nil))
        #expect(r.status == 401)
        #expect(r.headers["WWW-Authenticate"] != nil)
        #expect(try envelope(r).error.code == "unauthorized")
        #expect(await a.handle(req(.GET, "/v1/thing", token: "wrong")).status == 401)
        #expect(await a.handle(req(.GET, "/v1/thing")).status == 200)
    }

    @Test func methodNotAllowedRequiresAuthFirst() async throws {
        let a = try app()
        #expect(await a.handle(req(.DELETE, "/v1/thing", token: nil)).status == 401)
        let r = await a.handle(req(.DELETE, "/v1/thing"))
        #expect(r.status == 405)
        #expect(r.headers["Allow"] == "GET")
    }

    @Test func insecureModeSkipsAuth() async throws {
        #expect(try await app(auth: false).handle(req(.GET, "/v1/thing", token: nil)).status == 200)
    }

    @Test func requestIdEchoedOrGenerated() async throws {
        let a = try app()
        let r1 = await a.handle(req(.GET, "/v1/thing", rid: "client-123"))
        #expect(r1.headers["X-Request-Id"] == "client-123")
        let r2 = await a.handle(req(.GET, "/v1/thing", rid: "bad id with spaces"))
        #expect(r2.headers["X-Request-Id"] != "bad id with spaces")
        #expect(UUID(uuidString: r2.headers["X-Request-Id"] ?? "") != nil)
        let r3 = await a.handle(req(.GET, "/v1/nope"))
        #expect(try envelope(r3).error.requestId == r3.headers["X-Request-Id"])
    }

    @Test func errorMapping() async throws {
        let a = try app()
        let r = await a.handle(req(.POST, "/v1/fail"))
        #expect(r.status == 409)
        #expect(try envelope(r).error.code == "invalid_state")
        let c = await a.handle(req(.POST, "/v1/crash"))
        #expect(c.status == 500)
        #expect(try envelope(c).error.code == "internal")
    }

    @Test func handlerDeadline() async throws {
        let start = ContinuousClock.now
        let r = try await app(timeout: .milliseconds(100)).handle(req(.GET, "/v1/slow"))
        #expect(r.status == 504)
        #expect(try envelope(r).error.code == "timeout")
        #expect(ContinuousClock.now - start < .seconds(5))
    }

    @Test func deadlineHoldsForNonCooperativeWork() async throws {
        // Body blocks on a continuation that ignores cancellation (like a VZ callback).
        let gate = Locked<CheckedContinuation<Void, Never>?>(nil)
        let start = ContinuousClock.now
        await #expect(throws: APIError.self) {
            try await HTTPApp.withDeadline(.milliseconds(100)) {
                await withCheckedContinuation { c in gate.withLock { $0 = c } }
                return 1
            }
        }
        #expect(ContinuousClock.now - start < .seconds(2))
        gate.withLock { $0?.resume(); $0 = nil } // let the orphaned body finish
        #expect(try await HTTPApp.withDeadline(.seconds(5)) { 42 } == 42)
    }

    @Test func unknownRoutesRequireAuth() async throws {
        let a = try app()
        #expect(await a.handle(req(.GET, "/v1/nope", token: nil)).status == 401)
        #expect(await a.handle(req(.GET, "/v1/nope")).status == 404)
    }

    @Test func accessLogIsStructuredJSON() async throws {
        let sink = MemorySink()
        _ = try await app(sink: sink).handle(req(.GET, "/v1/thing", rid: "rid-1"))
        let line = try #require(sink.lines.last)
        let obj = try #require(try JSONSerialization.jsonObject(with: Data(line.utf8)) as? [String: Any])
        #expect(obj["msg"] as? String == "request")
        #expect(obj["request_id"] as? String == "rid-1")
        #expect(obj["status"] as? Int == 200)
        #expect(obj["path"] as? String == "/v1/thing")
        #expect(obj["level"] as? String == "info")
        #expect(obj["ts"] is String)
    }

    @Test func decodeJSONErrors() throws {
        struct B: Codable { var name: String }
        var r = HTTPRequest(method: .POST, target: "/", headers: HTTPHeaders([("Content-Type", "application/json")]),
                            body: Data("{}".utf8))
        #expect(throws: APIError.invalidJSON("missing field 'name'")) { try r.decodeJSON(B.self) }
        struct C: Codable { var imageId: String }
        #expect(throws: APIError.invalidJSON("missing field 'image_id'")) { try r.decodeJSON(C.self) }
        r.body = Data("{".utf8)
        #expect(throws: APIError.self) { try r.decodeJSON(B.self) }
        r.body = Data("{\"name\":\"x\"}".utf8)
        r.headers.set("Content-Type", "text/plain")
        #expect(throws: APIError.unsupportedMediaType()) { try r.decodeJSON(B.self) }
        r.headers.set("Content-Type", "application/json; charset=utf-8")
        #expect(try r.decodeJSON(B.self).name == "x")
        r.headers.set("Content-Type", "Application/JSON")
        #expect(try r.decodeJSON(B.self).name == "x")
        r.headers.set("Content-Type", "application/jsonp")
        #expect(throws: APIError.unsupportedMediaType()) { try r.decodeJSON(B.self) }
    }

    @Test func nonEmptyBodyWithoutContentTypeIs415() throws {
        // A browser no-cors fetch with an untyped Blob body sends no Content-Type (a CORS
        // "simple request", no preflight); it must not be decoded.
        struct B: Codable { var name: String }
        let r = HTTPRequest(method: .POST, target: "/", body: Data("{\"name\":\"x\"}".utf8))
        #expect(throws: APIError.unsupportedMediaType()) { try r.decodeJSON(B.self) }
        // An empty body still decodes as {} without a Content-Type.
        struct O: Codable { var force: Bool? }
        #expect(try HTTPRequest(method: .POST, target: "/").decodeJSON(O.self).force == nil)
    }

    func browserReq(_ m: HTTPMethod, _ path: String, token: String? = nil, _ extra: [(String, String)]) -> HTTPRequest {
        var r = req(m, path, token: token)
        for (k, v) in extra { r.headers.add(k, v) }
        return r
    }

    @Test func browserRequestsAreRefusedInBothModes() async throws {
        for auth in [false, true] {
            let a = try app(auth: auth)
            let tok: String? = auth ? goodToken : nil
            for h in [("Origin", "https://evil.example"), ("Origin", "null"), ("Sec-Fetch-Site", "cross-site"),
                      ("Sec-Fetch-Site", "same-origin"), ("Sec-Fetch-Site", "same-site")] {
                let r = await a.handle(browserReq(.POST, "/v1/fail", token: tok, [h]))
                #expect(r.status == 403, "\(h) auth=\(auth)")
                #expect(try envelope(r).error.code == "cross_origin_forbidden")
                // Also before routing: unknown routes and public routes are covered.
                #expect(await a.handle(browserReq(.GET, "/healthz", [h])).status == 403)
            }
            // A user typing the URL into the address bar (Sec-Fetch-Site: none) is fine.
            #expect(await a.handle(browserReq(.GET, "/healthz", [("Sec-Fetch-Site", "none")])).status == 200)
        }
    }

    @Test func insecureModeRequiresLoopbackHost() async throws {
        let a = try app(auth: false)
        for host in ["127.0.0.1:7420", "localhost:7420", "LOCALHOST", "[::1]:7420", "127.0.0.1"] {
            #expect(await a.handle(browserReq(.GET, "/v1/thing", [("Host", host)])).status == 200, "\(host)")
        }
        for host in ["evil.example:7420", "evil.example", "127.0.0.1.evil.example", "localhost.evil", "[::2]:7420"] {
            let r = await a.handle(browserReq(.GET, "/v1/thing", [("Host", host)]))
            #expect(r.status == 403, "\(host)")
            #expect(try envelope(r).error.code == "invalid_host")
        }
        // With auth, Host is not restricted (proxies / tunnels rewrite it).
        #expect(try await app().handle(browserReq(.GET, "/v1/thing", token: goodToken, [("Host", "macbox.internal")])).status == 200)
    }

    @Test func hostNameParsing() {
        #expect(HTTPApp.hostName("Example.COM:80") == "example.com")
        #expect(HTTPApp.hostName("[::1]:7420") == "[::1]")
        #expect(HTTPApp.hostName("[::1]") == "[::1]")
        #expect(HTTPApp.hostName("::1") == "::1")
        #expect(HTTPApp.hostName("localhost") == "localhost")
    }

    @Test func precheckHeadAuthorizesBeforeBody() throws {
        let a = try app()
        let head = req(.POST, "/v1/fail", token: nil)
        let r = try #require(a.precheckHead(head))
        #expect(r.status == 401)
        #expect(r.headers["X-Request-Id"] != nil)
        #expect(a.precheckHead(req(.POST, "/v1/fail")) == nil)
        #expect(a.precheckHead(req(.GET, "/healthz", token: nil)) == nil, "public routes need no token")
    }
}

/// End-to-end over a real NWListener on an ephemeral loopback port.
@Suite struct HTTPServerIntegrationTests {
    func send(_ port: UInt16, _ raw: String) async throws -> String {
        try await withCheckedThrowingContinuation { (cont: CheckedContinuation<String, Error>) in
            DispatchQueue.global().async {
                let fd = socket(AF_INET, SOCK_STREAM, 0)
                defer { close(fd) }
                var addr = sockaddr_in()
                addr.sin_family = sa_family_t(AF_INET)
                addr.sin_port = port.bigEndian
                addr.sin_addr.s_addr = inet_addr("127.0.0.1")
                let rc = withUnsafePointer(to: &addr) {
                    $0.withMemoryRebound(to: sockaddr.self, capacity: 1) { connect(fd, $0, socklen_t(MemoryLayout<sockaddr_in>.size)) }
                }
                guard rc == 0 else { cont.resume(throwing: APIError.internalError("connect failed")); return }
                var tv = timeval(tv_sec: 5, tv_usec: 0)
                setsockopt(fd, SOL_SOCKET, SO_RCVTIMEO, &tv, socklen_t(MemoryLayout<timeval>.size))
                _ = raw.withCString { write(fd, $0, strlen($0)) }
                var out = Data()
                var buf = [UInt8](repeating: 0, count: 4096)
                while true {
                    let n = read(fd, &buf, buf.count)
                    if n <= 0 { break }
                    out.append(contentsOf: buf[0..<n])
                }
                cont.resume(returning: String(decoding: out, as: UTF8.self))
            }
        }
    }

    @Test func servesOverTCP() async throws {
        var r = Router()
        r.add(.GET, "/healthz", isPublic: true) { _ in .json(["status": "ok"]) }
        r.add(.POST, "/v1/echo") { ctx in HTTPResponse(status: 200, body: ctx.request.body) }
        let app = HTTPApp(router: r, auth: try TokenAuth(token: goodToken), logger: quietLogger)
        let server = HTTPServer(config: ServerConfig(host: "127.0.0.1", port: 0,
                                                     limits: HTTPLimits(maxBodyBytes: 64), readTimeout: .milliseconds(500)),
                                app: app, logger: quietLogger)
        let port = try await server.start()
        #expect(port != 0)

        let ok = try await send(port, "GET /healthz HTTP/1.1\r\nHost: x\r\n\r\n")
        #expect(ok.hasPrefix("HTTP/1.1 200 OK"))
        #expect(ok.hasSuffix("{\"status\":\"ok\"}"))

        let unauth = try await send(port, "POST /v1/echo HTTP/1.1\r\nContent-Length: 2\r\n\r\nhi")
        #expect(unauth.hasPrefix("HTTP/1.1 401"))

        let echo = try await send(port, "POST /v1/echo HTTP/1.1\r\nAuthorization: Bearer \(goodToken)\r\nContent-Length: 5\r\n\r\nhello")
        #expect(echo.hasSuffix("hello"))

        let big = try await send(port, "POST /v1/echo HTTP/1.1\r\nContent-Length: 65\r\n\r\n")
        #expect(big.hasPrefix("HTTP/1.1 413"))
        #expect(big.contains("X-Request-Id: "))

        let slow = try await send(port, "GET /healthz HTTP/1.1\r\n")
        #expect(slow.hasPrefix("HTTP/1.1 408"))

        await server.shutdown(grace: .seconds(1))
    }

    /// Slowloris defences: a short head deadline, and auth checked at head-complete so an
    /// unauthenticated peer cannot make the server wait for (or buffer) a body.
    @Test func rejectsEarlyBeforeBody() async throws {
        var r = Router()
        r.add(.POST, "/v1/echo") { ctx in HTTPResponse(status: 200, body: ctx.request.body) }
        let app = HTTPApp(router: r, auth: try TokenAuth(token: goodToken), logger: quietLogger)
        let server = HTTPServer(config: ServerConfig(host: "127.0.0.1", port: 0, limits: HTTPLimits(maxBodyBytes: 1024),
                                                     readTimeout: .seconds(4), headTimeout: .milliseconds(300)),
                                app: app, logger: quietLogger)
        let port = try await server.start()

        var t = ContinuousClock.now
        let unauth = try await send(port, "POST /v1/echo HTTP/1.1\r\nContent-Length: 1000\r\n\r\nabc")
        #expect(unauth.hasPrefix("HTTP/1.1 401"), "refused at head-complete, body never awaited")
        #expect(ContinuousClock.now - t < .seconds(2))

        let cont = try await send(port, "POST /v1/echo HTTP/1.1\r\nExpect: 100-continue\r\nContent-Length: 10\r\n\r\n")
        #expect(cont.hasPrefix("HTTP/1.1 401"), "no 100 Continue for an unauthenticated head")
        #expect(!cont.contains("100 Continue"))

        let origin = try await send(port, "POST /v1/echo HTTP/1.1\r\nOrigin: https://evil.example\r\nContent-Length: 10\r\n\r\n")
        #expect(origin.hasPrefix("HTTP/1.1 403"))

        t = ContinuousClock.now
        let trickle = try await send(port, "POST /v1/echo HTTP/1.1\r\nHost: x\r\n")
        #expect(trickle.hasPrefix("HTTP/1.1 408"))
        #expect(ContinuousClock.now - t < .seconds(3), "head deadline (300 ms), not the 4 s read deadline")

        let ok = try await send(port, "POST /v1/echo HTTP/1.1\r\nAuthorization: Bearer \(goodToken)\r\nContent-Length: 5\r\n\r\nhello")
        #expect(ok.hasPrefix("HTTP/1.1 200"))
        #expect(ok.hasSuffix("hello"))
        await server.shutdown(grace: .seconds(1))
    }

    @Test func peerKeyExemptsLoopback() {
        func key(_ h: String) -> String? { HTTPServer.peerKey(.hostPort(host: NWEndpoint.Host(h), port: 1)) }
        #expect(key("127.0.0.1") == nil)
        #expect(key("::1") == nil)
        #expect(key("::ffff:127.0.0.1") == nil)
        #expect(key("10.1.2.3") == "10.1.2.3")
        #expect(key("::ffff:10.1.2.3") == "10.1.2.3")
        #expect(key("fd00::1") != nil)
    }
}

@Suite struct HostConfigTests {
    @Test func defaults() throws {
        let c = try HostConfig.parse([], env: [:], home: "/Users/u")
        #expect(c.host == "127.0.0.1")
        #expect(c.port == 7420)
        #expect(c.dataDir == "/Users/u/Library/Application Support/macbox-host")
        #expect(c.maxVMs == 2)
        #expect(!c.insecureDev)
    }

    @Test func flagsOverrideEnv() throws {
        let c = try HostConfig.parse(["--listen", "0.0.0.0:9000", "--max-vms", "1", "--log-level", "debug",
                                      "--data-dir", "/d", "--request-timeout", "60"],
                                     env: ["MACBOX_HOST_LISTEN": "127.0.0.1:1", "MACBOX_HOST_DATA_DIR": "/e"], home: "/h")
        #expect(c.host == "0.0.0.0")
        #expect(c.port == 9000)
        #expect(c.maxVMs == 1)
        #expect(c.logLevel == .debug)
        #expect(c.dataDir == "/d")
        #expect(c.requestTimeoutSeconds == 60)
        #expect(try HostConfig.parse(["--listen", "[::1]:80"], env: [:], home: "/h").host == "::1")
    }

    @Test func rejectsInvalid() {
        #expect(throws: ConfigError.self) { try HostConfig.parse(["--max-vms", "3"], env: [:], home: "/h") }
        #expect(throws: ConfigError.self) { try HostConfig.parse(["--bogus"], env: [:], home: "/h") }
        #expect(throws: ConfigError.self) { try HostConfig.parse(["--listen"], env: [:], home: "/h") }
        #expect(throws: ConfigError.self) { try HostConfig.parse(["--listen", "nohost"], env: [:], home: "/h") }
        #expect(throws: ConfigError.self) {
            try HostConfig.parse(["--insecure-dev", "--listen", "0.0.0.0:7420"], env: [:], home: "/h")
        }
        #expect((try? HostConfig.parse(["--insecure-dev"], env: [:], home: "/h"))?.insecureDev == true)
        #expect(throws: ConfigError.self) { try HostConfig.parse(["--max-connections-per-peer", "0"], env: [:], home: "/h") }
        let c = try? HostConfig.parse(["--head-timeout", "5", "--max-connections-per-peer", "4"], env: [:], home: "/h")
        #expect(c?.headTimeoutSeconds == 5)
        #expect(c?.maxConnectionsPerPeer == 4)
    }
}
