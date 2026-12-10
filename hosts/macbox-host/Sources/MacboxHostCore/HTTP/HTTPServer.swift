import Foundation
import Network

public struct ServerConfig: Sendable {
    public var host: String
    public var port: UInt16
    public var limits: HTTPLimits
    /// Max time from accept to a fully received request (head + body) → 408.
    public var readTimeout: Duration
    /// Max time from accept to a complete header block → 408 (capped at `readTimeout`).
    /// Short, so a peer trickling header bytes cannot hold a slot for long; the head is
    /// small, and auth is checked as soon as it is complete (before the body is read).
    public var headTimeout: Duration
    /// Concurrent connections beyond this are answered with 503 and closed.
    public var maxConnections: Int
    /// Concurrent connections from one non-loopback peer IP beyond this → 503
    /// `too_many_connections`. Loopback peers are exempt: every local client (and every
    /// SSH-tunnel / local-proxy client) shares 127.0.0.1, so a per-IP cap there would just
    /// be a smaller global cap.
    public var maxConnectionsPerPeer: Int
    /// Replaces `readTimeout` for authorized requests to the upload routes
    /// (`HTTPLimits.isUploadRoute`), whose bodies can be tens of MiB.
    public var uploadReadTimeout: Duration

    public init(host: String = "127.0.0.1", port: UInt16 = 7420, limits: HTTPLimits = HTTPLimits(),
                readTimeout: Duration = .seconds(30), headTimeout: Duration = .seconds(10),
                maxConnections: Int = 64, maxConnectionsPerPeer: Int = 16, uploadReadTimeout: Duration = .seconds(600)) {
        self.uploadReadTimeout = uploadReadTimeout
        self.host = host
        self.port = port
        self.limits = limits
        self.readTimeout = readTimeout
        self.headTimeout = headTimeout
        self.maxConnections = maxConnections
        self.maxConnectionsPerPeer = maxConnectionsPerPeer
    }
}

/// Minimal HTTP/1.1 server over `NWListener`. One request per connection
/// (`Connection: close`); no TLS — bind to loopback or put it behind a TLS terminator /
/// SSH tunnel / private network (see README "Security model").
public final class HTTPServer: @unchecked Sendable {
    private let config: ServerConfig
    private let app: HTTPApp
    private let logger: Logger
    private let queue = DispatchQueue(label: "macbox-host.http")
    // Mutable state below is confined to `queue`.
    private var listener: NWListener?
    private var connections: [ObjectIdentifier: ClientConnection] = [:]
    private var draining = false

    public init(config: ServerConfig, app: HTTPApp, logger: Logger) {
        self.config = config
        self.app = app
        self.logger = logger
    }

    /// Starts listening; returns the bound port once ready (useful with port 0 in tests).
    public func start() async throws -> UInt16 {
        let params = NWParameters.tcp
        params.allowLocalEndpointReuse = true
        guard let port = NWEndpoint.Port(rawValue: config.port) else { throw ConfigError("invalid port \(config.port)") }
        params.requiredLocalEndpoint = NWEndpoint.hostPort(host: NWEndpoint.Host(config.host), port: port)
        let listener = try NWListener(using: params)
        let ready = Locked<CheckedContinuation<UInt16, Error>?>(nil)
        return try await withCheckedThrowingContinuation { (cont: CheckedContinuation<UInt16, Error>) in
            ready.withLock { $0 = cont }
            listener.stateUpdateHandler = { [logger] state in
                switch state {
                case .ready:
                    let p = listener.port?.rawValue ?? 0
                    ready.withLock { $0?.resume(returning: p); $0 = nil }
                case .failed(let err):
                    logger.error("listener failed", ["error": .string(String(describing: err))])
                    ready.withLock { $0?.resume(throwing: err); $0 = nil }
                case .cancelled:
                    ready.withLock { $0?.resume(throwing: CancellationError()); $0 = nil }
                default: break
                }
            }
            listener.newConnectionHandler = { [weak self] conn in self?.accept(conn) }
            queue.sync { self.listener = listener }
            listener.start(queue: queue)
        }
    }

    private func accept(_ conn: NWConnection) {
        // Runs on `queue`.
        let peer = HTTPServer.peerKey(conn.endpoint)
        let peerFull = peer.map { p in connections.values.filter { $0.peer == p }.count >= config.maxConnectionsPerPeer } ?? false
        if draining || connections.count >= config.maxConnections || peerFull {
            let resp = HTTPResponse.error(.unavailable(draining ? "shutting_down" : "too_many_connections",
                                                       "server busy"), requestId: nil)
            conn.start(queue: queue)
            conn.send(content: resp.serialize(), completion: .contentProcessed { _ in conn.cancel() })
            return
        }
        let client = ClientConnection(connection: conn, server: self, peer: peer)
        connections[ObjectIdentifier(client)] = client
        client.start()
    }

    /// Per-peer accounting key: the remote IP, or nil for loopback / non-IP peers (exempt).
    static func peerKey(_ endpoint: NWEndpoint) -> String? {
        guard case .hostPort(let host, _) = endpoint else { return nil }
        switch host {
        case .ipv4(let a): return a.isLoopback ? nil : "\(a)"
        case .ipv6(let a):
            if a.isLoopback { return nil }
            if let v4 = a.asIPv4 { return v4.isLoopback ? nil : "\(v4)" }
            return "\(a)"
        case .name(let n, _): return n == "localhost" ? nil : n
        @unknown default: return nil
        }
    }

    fileprivate func finished(_ client: ClientConnection) {
        queue.async { self.connections.removeValue(forKey: ObjectIdentifier(client)) }
    }

    /// Stop accepting, then wait up to `grace` for in-flight requests.
    public func shutdown(grace: Duration) async {
        queue.sync {
            draining = true
            listener?.cancel()
            listener = nil
        }
        let deadline = ContinuousClock.now + grace
        while ContinuousClock.now < deadline {
            let remaining = queue.sync { connections.count }
            if remaining == 0 { break }
            try? await Task.sleep(for: .milliseconds(50))
        }
        queue.sync {
            for c in connections.values { c.forceClose() }
            connections.removeAll()
        }
    }

    // MARK: - Per-connection state machine

    fileprivate final class ClientConnection: @unchecked Sendable {
        let connection: NWConnection
        unowned let server: HTTPServer
        private var parser: HTTPRequestParser
        private var timeoutItem: DispatchWorkItem?
        private var headTimeoutItem: DispatchWorkItem?
        private var done = false
        private let remote: String
        let peer: String?

        init(connection: NWConnection, server: HTTPServer, peer: String?) {
            self.connection = connection
            self.server = server
            self.peer = peer
            parser = HTTPRequestParser(limits: server.config.limits)
            remote = "\(connection.endpoint)"
        }

        private static func interval(_ d: Duration) -> DispatchTimeInterval {
            let c = d.components
            return .milliseconds(Int(c.seconds * 1000 + c.attoseconds / 1_000_000_000_000_000))
        }

        func start() {
            connection.stateUpdateHandler = { [weak self] state in
                guard let self else { return }
                switch state {
                case .failed, .cancelled: self.close()
                default: break
                }
            }
            connection.start(queue: server.queue)
            let item = DispatchWorkItem { [weak self] in
                guard let self, !self.done else { return }
                self.reject(.requestTimeout())
            }
            timeoutItem = item
            server.queue.asyncAfter(deadline: .now() + Self.interval(server.config.readTimeout), execute: item)
            let headItem = DispatchWorkItem { [weak self] in
                guard let self, !self.done, self.parser.pendingHead == nil else { return }
                self.reject(.requestTimeout())
            }
            headTimeoutItem = headItem
            let headLimit = min(server.config.headTimeout, server.config.readTimeout)
            server.queue.asyncAfter(deadline: .now() + Self.interval(headLimit), execute: headItem)
            receive()
        }

        private func receive() {
            connection.receive(minimumIncompleteLength: 1, maximumLength: 64 * 1024) { [weak self] data, _, isComplete, error in
                guard let self, !self.done else { return }
                if let data, !data.isEmpty {
                    do {
                        switch try self.parser.append(data) {
                        case .needMore:
                            break
                        case .headComplete(let expectContinue):
                            self.headTimeoutItem?.cancel()
                            // Authorize (and run the browser/Host guard) before reading or
                            // buffering the body, and before inviting it with 100 Continue.
                            if let head = self.parser.pendingHead,
                               let rejection = self.server.app.precheckHead(head, remote: self.remote) {
                                self.respond(rejection)
                                return
                            }
                            if let head = self.parser.pendingHead,
                               HTTPLimits.isUploadRoute(method: head.method, target: head.target) {
                                self.extendReadTimeout(self.server.config.uploadReadTimeout)
                            }
                            if expectContinue {
                                self.connection.send(content: Data("HTTP/1.1 100 Continue\r\n\r\n".utf8),
                                                     completion: .contentProcessed { _ in })
                            }
                        case .complete(let req):
                            self.timeoutItem?.cancel()
                            self.headTimeoutItem?.cancel()
                            self.dispatch(req)
                            return
                        }
                    } catch let e as APIError {
                        self.reject(e)
                        return
                    } catch {
                        self.reject(.badRequest("unparseable request"))
                        return
                    }
                }
                if isComplete || error != nil {
                    if self.parser.hasPartialData {
                        self.reject(.badRequest("connection closed mid-request"))
                    } else {
                        self.close()
                    }
                    return
                }
                self.receive()
            }
        }

        /// Re-arms the whole-request timer (upload routes only, after auth passed).
        private func extendReadTimeout(_ d: Duration) {
            timeoutItem?.cancel()
            let item = DispatchWorkItem { [weak self] in
                guard let self, !self.done else { return }
                self.reject(.requestTimeout())
            }
            timeoutItem = item
            server.queue.asyncAfter(deadline: .now() + Self.interval(d), execute: item)
        }

        private func dispatch(_ req: HTTPRequest) {
            let app = server.app
            let remote = remote
            Task { [weak self] in
                let resp = await app.handle(req, remote: remote)
                guard let self else { return }
                self.server.queue.async { self.respond(resp, omitBody: req.method == .HEAD) }
            }
        }

        /// Transport-level rejection (parse error, limits, read timeout): still gets a
        /// request id and an access-log line.
        private func reject(_ e: APIError) {
            guard !done else { return }
            let rid = UUID().uuidString.lowercased()
            var resp = HTTPResponse.error(e, requestId: rid)
            resp.headers.set(HTTPApp.requestIdHeader, rid)
            server.logger.warn("request rejected", ["request_id": .string(rid), "status": .int(e.status),
                                                    "code": .string(e.code), "remote": .string(remote)])
            respond(resp)
        }

        private func respond(_ resp: HTTPResponse, omitBody: Bool = false) {
            guard !done else { return }
            done = true
            timeoutItem?.cancel()
            headTimeoutItem?.cancel()
            if omitBody || resp.body.isEmpty {
                connection.send(content: resp.serialize(omitBody: true), isComplete: true,
                                completion: .contentProcessed { [weak self] _ in self?.close() })
                return
            }
            // Head and body are sent separately so large bodies (artifacts) are not copied.
            connection.send(content: resp.serialize(omitBody: true), isComplete: false, completion: .contentProcessed { _ in })
            connection.send(content: resp.body, isComplete: true,
                            completion: .contentProcessed { [weak self] _ in self?.close() })
        }

        func forceClose() {
            done = true
            connection.cancel()
        }

        private func close() {
            timeoutItem?.cancel()
            headTimeoutItem?.cancel()
            connection.cancel()
            server.finished(self)
        }
    }
}
