import Foundation
import Testing
@testable import MacboxHostCore

@Suite struct HTTPParserTests {
    func feed(_ s: String, limits: HTTPLimits = HTTPLimits()) throws -> HTTPRequestParser.State {
        var p = HTTPRequestParser(limits: limits)
        return try p.append(Data(s.utf8))
    }

    func request(_ st: HTTPRequestParser.State) -> HTTPRequest? {
        if case .complete(let r) = st { return r }
        return nil
    }

    @Test func parsesSimpleGET() throws {
        let r = try #require(request(try feed("GET /v1/info?x=1&name=a%20b HTTP/1.1\r\nHost: h\r\nX-Request-Id: abc\r\n\r\n")))
        #expect(r.method == .GET)
        #expect(r.path == "/v1/info")
        #expect(r.query == ["x": "1", "name": "a b"])
        #expect(r.headers["x-request-id"] == "abc")
        #expect(r.body.isEmpty)
    }

    @Test func parsesBodyAcrossChunks() throws {
        var p = HTTPRequestParser()
        let head = "POST /v1/sessions HTTP/1.1\r\nContent-Length: 12\r\nContent-Type: application/json\r\n\r\n"
        guard case .needMore = try p.append(Data("POST /v1/ses".utf8)) else { Issue.record("expected needMore"); return }
        guard case .headComplete(let expect) = try p.append(Data((String(head.dropFirst(12)) + "{\"a\":").utf8)) else {
            Issue.record("expected headComplete"); return
        }
        #expect(expect == false)
        let r = try #require(request(try p.append(Data("\"bcde\"}".utf8))))
        #expect(String(decoding: r.body, as: UTF8.self) == "{\"a\":\"bcde\"}")
    }

    @Test func reportsExpectContinue() throws {
        let st = try feed("POST / HTTP/1.1\r\nContent-Length: 5\r\nExpect: 100-continue\r\n\r\n")
        guard case .headComplete(let e) = st else { Issue.record("expected headComplete"); return }
        #expect(e)
    }

    @Test func rejectsOversizedBodyFromHeader() {
        #expect(throws: APIError.payloadTooLarge(10)) {
            try feed("POST / HTTP/1.1\r\nContent-Length: 11\r\n\r\n", limits: HTTPLimits(maxBodyBytes: 10))
        }
    }

    @Test func rejectsHugeHeaders() {
        let big = String(repeating: "a", count: 200)
        #expect(throws: APIError.headersTooLarge()) {
            try feed("GET / HTTP/1.1\r\nX: \(big)\r\n\r\n", limits: HTTPLimits(maxHeaderBytes: 100))
        }
        // No terminator yet, but already over the limit.
        #expect(throws: APIError.headersTooLarge()) {
            try feed("GET / HTTP/1.1\r\nX: \(big)", limits: HTTPLimits(maxHeaderBytes: 100))
        }
    }

    @Test func rejectsTooManyHeaders() {
        let hs = (0..<5).map { "H\($0): v\r\n" }.joined()
        #expect(throws: APIError.headersTooLarge()) {
            try feed("GET / HTTP/1.1\r\n\(hs)\r\n", limits: HTTPLimits(maxHeaderCount: 4))
        }
    }

    @Test func rejectsChunked() {
        #expect(throws: APIError.lengthRequired()) {
            try feed("POST / HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n")
        }
    }

    @Test(arguments: ["abc", "-1", "1, 2", "+5", ""])
    func rejectsBadContentLength(_ v: String) {
        #expect(throws: APIError.self) {
            try feed("POST / HTTP/1.1\r\nContent-Length: \(v)\r\n\r\n")
        }
    }

    @Test func acceptsDuplicateIdenticalContentLength() throws {
        let st = try feed("POST / HTTP/1.1\r\nContent-Length: 2\r\nContent-Length: 2\r\n\r\nok")
        #expect(request(st)?.body == Data("ok".utf8))
    }

    @Test func rejectsUnknownMethodAndVersion() {
        #expect(throws: APIError(status: 501, code: "not_implemented", message: "unsupported method BREW")) {
            try feed("BREW / HTTP/1.1\r\n\r\n")
        }
        #expect(throws: APIError.self) { try feed("GET / HTTP/2.0\r\n\r\n") }
        #expect(throws: APIError.self) { try feed("GET http://x/ HTTP/1.1\r\n\r\n") }
        #expect(throws: APIError.self) { try feed("GET /\r\n\r\n") }
        #expect(throws: APIError.self) { try feed("GET / HTTP/1.1\r\nBad Header: x\r\n\r\n") }
    }

    @Test func serializesResponse() {
        var r = HTTPResponse.json(["k": "v"], status: 201)
        r.headers.set("X-Request-Id", "rid")
        let s = String(decoding: r.serialize(), as: UTF8.self)
        #expect(s.hasPrefix("HTTP/1.1 201 Created\r\n"))
        #expect(s.contains("Content-Length: 9\r\n"))
        #expect(s.contains("Connection: close\r\n"))
        #expect(s.hasSuffix("\r\n\r\n{\"k\":\"v\"}"))
        let head = String(decoding: r.serialize(omitBody: true), as: UTF8.self)
        #expect(head.hasSuffix("\r\n\r\n"))
    }

    @Test func httpDateFormat() {
        #expect(HTTPResponse.httpDate(Date(timeIntervalSince1970: 0)) == "Thu, 01 Jan 1970 00:00:00 GMT")
    }
}

@Suite struct RouterTests {
    func router() -> Router {
        var r = Router()
        r.add(.GET, "/v1/images/latest-restore-image") { _ in HTTPResponse(status: 200, body: Data("latest".utf8)) }
        r.add(.GET, "/v1/images/:id") { ctx in HTTPResponse(status: 200, body: Data(ctx.params["id", default: ""].utf8)) }
        r.add(.POST, "/v1/sessions/:id/start") { _ in HTTPResponse(status: 200) }
        r.add(.DELETE, "/v1/images/:id") { _ in HTTPResponse(status: 204) }
        return r
    }

    @Test func matchesParams() {
        guard case .found(let route, let params) = router().match(method: .POST, path: "/v1/sessions/ses_1/start") else {
            Issue.record("no match"); return
        }
        #expect(route.pattern == "/v1/sessions/:id/start")
        #expect(params == ["id": "ses_1"])
    }

    @Test func literalBeforeParam() {
        guard case .found(let route, _) = router().match(method: .GET, path: "/v1/images/latest-restore-image") else {
            Issue.record("no match"); return
        }
        #expect(route.pattern == "/v1/images/latest-restore-image")
    }

    @Test func methodNotAllowedListsMethods() {
        guard case .methodNotAllowed(let allowed) = router().match(method: .PUT, path: "/v1/images/x") else {
            Issue.record("expected 405"); return
        }
        #expect(allowed == [.GET, .DELETE])
    }

    @Test func notFoundAndTrailingSlash() {
        if case .notFound = router().match(method: .GET, path: "/v1/nope") {} else { Issue.record("expected 404") }
        if case .found = router().match(method: .GET, path: "/v1/images/abc/") {} else { Issue.record("trailing slash") }
        if case .found = router().match(method: .HEAD, path: "/v1/images/abc") {} else { Issue.record("HEAD→GET") }
    }
}
