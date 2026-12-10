import Foundation

/// Per-request context handed to handlers.
public struct RequestContext: Sendable {
    public let request: HTTPRequest
    public let params: [String: String]
    public let requestId: String
    public let logger: Logger

    public init(request: HTTPRequest, params: [String: String], requestId: String, logger: Logger) {
        self.request = request
        self.params = params
        self.requestId = requestId
        self.logger = logger
    }

    public func param(_ name: String) throws -> String {
        guard let v = params[name] else { throw APIError.badRequest("missing path parameter \(name)") }
        return v
    }
}

public typealias Handler = @Sendable (RequestContext) async throws -> HTTPResponse

public struct Route: Sendable {
    public let method: HTTPMethod
    public let pattern: String
    /// Unauthenticated routes (only `/healthz`).
    public let isPublic: Bool
    public let handler: Handler
    let segments: [Segment]

    enum Segment: Sendable, Equatable {
        case literal(String)
        case param(String)
    }

    public init(_ method: HTTPMethod, _ pattern: String, isPublic: Bool = false, handler: @escaping Handler) {
        self.method = method
        self.pattern = pattern
        self.isPublic = isPublic
        self.handler = handler
        segments = Route.split(pattern).map { s in
            s.hasPrefix(":") ? .param(String(s.dropFirst())) : .literal(s)
        }
    }

    static func split(_ path: String) -> [String] {
        path.split(separator: "/", omittingEmptySubsequences: true).map(String.init)
    }

    func match(_ pathSegments: [String]) -> [String: String]? {
        guard pathSegments.count == segments.count else { return nil }
        var params: [String: String] = [:]
        for (seg, actual) in zip(segments, pathSegments) {
            switch seg {
            case .literal(let l): if l != actual { return nil }
            case .param(let name): params[name] = actual
            }
        }
        return params
    }
}

public enum RouteMatch: Sendable {
    case found(Route, [String: String])
    case methodNotAllowed(allowed: [HTTPMethod])
    case notFound
}

/// Literal-and-`:param` path router. Literal routes are registered before parameterised
/// ones where they overlap (e.g. `/v1/images/install` before `/v1/images/:id`), and the
/// first registered match wins.
public struct Router: Sendable {
    public private(set) var routes: [Route] = []

    public init() {}

    public mutating func add(_ route: Route) { routes.append(route) }

    public mutating func add(_ method: HTTPMethod, _ pattern: String, isPublic: Bool = false, _ handler: @escaping Handler) {
        routes.append(Route(method, pattern, isPublic: isPublic, handler: handler))
    }

    public func match(method: HTTPMethod, path: String) -> RouteMatch {
        let segs = Route.split(path)
        var allowed: [HTTPMethod] = []
        for r in routes {
            guard let params = r.match(segs) else { continue }
            if r.method == method || (method == .HEAD && r.method == .GET) {
                return .found(r, params)
            }
            if !allowed.contains(r.method) { allowed.append(r.method) }
        }
        return allowed.isEmpty ? .notFound : .methodNotAllowed(allowed: allowed)
    }
}
