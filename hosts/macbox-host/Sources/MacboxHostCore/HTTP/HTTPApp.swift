import Foundation

/// Transport-independent request pipeline: request-id → precheck (browser guard, Host,
/// auth) → route → handler (with a
/// deadline) → error mapping → access log. The NWListener server feeds it parsed
/// requests; tests call `handle(_:)` directly.
public struct HTTPApp: Sendable {
    public let router: Router
    /// `nil` only in `--insecure-dev` mode.
    public let auth: TokenAuth?
    public let logger: Logger
    public let handlerTimeout: Duration

    public init(router: Router, auth: TokenAuth?, logger: Logger, handlerTimeout: Duration = .seconds(300)) {
        self.router = router
        self.auth = auth
        self.logger = logger
        self.handlerTimeout = handlerTimeout
    }

    public static let requestIdHeader = "X-Request-Id"

    /// Accept a client-supplied request id if it is short and safe to log; otherwise mint one.
    public static func requestId(from headers: HTTPHeaders) -> String {
        if let v = headers[requestIdHeader], (1...128).contains(v.count),
           v.unicodeScalars.allSatisfy({ CharacterSet.alphanumerics.contains($0) || "-_.:".unicodeScalars.contains($0) }),
           v.allSatisfy(\.isASCII) {
            return v
        }
        return UUID().uuidString.lowercased()
    }

    public func handle(_ request: HTTPRequest, remote: String = "-") async -> HTTPResponse {
        let start = ContinuousClock.now
        let rid = HTTPApp.requestId(from: request.headers)
        let log = logger.with(["request_id": .string(rid)])
        var response: HTTPResponse
        if let rejected = precheck(request, requestId: rid) {
            response = rejected
        } else {
            response = await dispatch(request, requestId: rid, logger: log)
        }
        response.headers.set(HTTPApp.requestIdHeader, rid)
        accessLog(log, request, response, start: start, remote: remote)
        return response
    }

    /// Runs `precheck` on a request head (body not yet received). The server calls this
    /// as soon as the head is parsed, so unauthenticated or cross-origin callers are
    /// refused before the server buffers their body. Returns the finished (logged)
    /// rejection, or nil if the request may proceed.
    public func precheckHead(_ head: HTTPRequest, remote: String = "-") -> HTTPResponse? {
        let start = ContinuousClock.now
        let rid = HTTPApp.requestId(from: head.headers)
        guard var r = precheck(head, requestId: rid) else { return nil }
        r.headers.set(HTTPApp.requestIdHeader, rid)
        accessLog(logger.with(["request_id": .string(rid)]), head, r, start: start, remote: remote)
        return r
    }

    private func accessLog(_ log: Logger, _ request: HTTPRequest, _ response: HTTPResponse,
                           start: ContinuousClock.Instant, remote: String) {
        let elapsed = ContinuousClock.now - start
        let ms = Double(elapsed.components.seconds) * 1000 + Double(elapsed.components.attoseconds) / 1e15
        log.info("request", [
            "method": .string(request.method.rawValue),
            "path": .string(request.path),
            "status": .int(response.status),
            "duration_ms": .double((ms * 10).rounded() / 10),
            "bytes_out": .int(response.body.count),
            "remote": .string(remote),
        ])
    }

    /// Host names accepted in `--insecure-dev` mode (any port). DNS rebinding makes a
    /// browser send the attacker's host name, so checking the name is what matters; the
    /// port is not checked because the app does not know the bound port (tests bind 0).
    public static let loopbackHostNames: Set<String> = ["127.0.0.1", "localhost", "::1", "[::1]"]

    /// Strips an optional `:port` from a Host header value (`[::1]:7420` → `[::1]`).
    static func hostName(_ host: String) -> String {
        let h = host.trimmingCharacters(in: .whitespaces).lowercased()
        if h.hasPrefix("[") {
            if let close = h.firstIndex(of: "]") { return String(h[...close]) }
            return h
        }
        if let colon = h.lastIndex(of: ":"), h.firstIndex(of: ":") == colon { return String(h[..<colon]) }
        return h
    }

    /// Checks that need only the request head, in order:
    /// 1. Browser requests are refused (403 `cross_origin_forbidden`): any `Origin` header,
    ///    or a `Sec-Fetch-Site` other than `none`. Browsers attach `Origin` to every
    ///    cross-origin POST, including `no-cors` ones (Fetch spec "Origin header"), and no
    ///    legitimate client of this API is a web page. Without this, any web page could
    ///    drive an unauthenticated (`--insecure-dev`) host.
    /// 2. Without auth (`--insecure-dev`), the `Host` header must name loopback
    ///    (403 `invalid_host`), which defeats DNS rebinding.
    /// 3. Bearer auth for every non-public route, and for unknown routes / wrong methods
    ///    so that route existence is not disclosed.
    public func precheck(_ request: HTTPRequest, requestId rid: String) -> HTTPResponse? {
        if request.headers["Origin"] != nil {
            return .error(.permissionDenied("cross_origin_forbidden",
                                            "browser (cross-origin) requests are not accepted"), requestId: rid)
        }
        if let site = request.headers["Sec-Fetch-Site"], site.lowercased() != "none" {
            return .error(.permissionDenied("cross_origin_forbidden",
                                            "browser (cross-origin) requests are not accepted"), requestId: rid)
        }
        if auth == nil, let host = request.headers["Host"],
           !HTTPApp.loopbackHostNames.contains(HTTPApp.hostName(host)) {
            return .error(.permissionDenied("invalid_host",
                                            "Host must be a loopback name when running without auth"), requestId: rid)
        }
        guard let auth else { return nil }
        let needsAuth: Bool
        switch router.match(method: request.method, path: request.path) {
        case .notFound, .methodNotAllowed: needsAuth = true
        case .found(let route, _): needsAuth = !route.isPublic
        }
        if needsAuth && !auth.authorize(header: request.headers["Authorization"]) { return unauthorized(rid) }
        return nil
    }

    /// Routing and handler execution. Callers must run `precheck` first (auth lives there).
    func dispatch(_ request: HTTPRequest, requestId rid: String, logger log: Logger) async -> HTTPResponse {
        switch router.match(method: request.method, path: request.path) {
        case .notFound:
            return .error(.notFound("no route for \(request.path)"), requestId: rid)
        case .methodNotAllowed(let allowed):
            var r = HTTPResponse.error(.methodNotAllowed("method \(request.method.rawValue) not allowed"), requestId: rid)
            r.headers.set("Allow", allowed.map(\.rawValue).joined(separator: ", "))
            return r
        case .found(let route, let params):
            let ctx = RequestContext(request: request, params: params, requestId: rid, logger: log)
            do {
                var resp = try await HTTPApp.withDeadline(handlerTimeout) { try await route.handler(ctx) }
                if request.method == .HEAD { resp.body = Data() }
                return resp
            } catch let e as APIError {
                if e.status >= 500 { log.error("handler failed", ["code": .string(e.code), "error": .string(e.message)]) }
                return .error(e, requestId: rid)
            } catch is CancellationError {
                return .error(.unavailable("shutting_down", "request cancelled"), requestId: rid)
            } catch {
                log.error("unhandled error", ["error": .string(String(describing: error))])
                return .error(.internalError(String(describing: error)), requestId: rid)
            }
        }
    }

    private func unauthorized(_ rid: String) -> HTTPResponse {
        var r = HTTPResponse.error(.unauthorized(), requestId: rid)
        r.headers.set("WWW-Authenticate", "Bearer realm=\"macbox-host\"")
        return r
    }

    /// Runs `body`, failing with a 504 `timeout` APIError if it exceeds `limit`.
    /// The body runs in an unstructured task raced against a timer, so the deadline holds
    /// even when the body is stuck in non-cancellable work (VZ / AX / ScreenCaptureKit
    /// callbacks). On timeout the body is cancelled and its eventual result discarded.
    public static func withDeadline<T: Sendable>(_ limit: Duration,
                                                 _ body: @escaping @Sendable () async throws -> T) async throws -> T {
        let work = Task { try await body() }
        let settled = Locked(false)
        @Sendable func claim() -> Bool {
            settled.withLock { done in
                defer { done = true }
                return !done
            }
        }
        return try await withTaskCancellationHandler {
            try await withCheckedThrowingContinuation { (cont: CheckedContinuation<T, Error>) in
                let timer = Task {
                    try? await Task.sleep(for: limit)
                    guard !Task.isCancelled, claim() else { return }
                    work.cancel()
                    cont.resume(throwing: APIError.timeout("operation exceeded \(limit)"))
                }
                Task {
                    let r = await work.result
                    guard claim() else { return }
                    timer.cancel()
                    cont.resume(with: r)
                }
            }
        } onCancel: {
            work.cancel()
        }
    }
}
