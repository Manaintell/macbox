import Foundation

public enum HTTPMethod: String, Sendable, CaseIterable {
    case GET, HEAD, POST, PUT, PATCH, DELETE, OPTIONS
}

/// Case-insensitive header list that preserves order (duplicates allowed).
public struct HTTPHeaders: Sendable, Equatable, Sequence {
    public private(set) var entries: [(name: String, value: String)] = []

    public init(_ pairs: [(String, String)] = []) {
        entries = pairs.map { (name: $0.0, value: $0.1) }
    }

    public static func == (a: HTTPHeaders, b: HTTPHeaders) -> Bool {
        a.entries.map { "\($0.name.lowercased()):\($0.value)" } == b.entries.map { "\($0.name.lowercased()):\($0.value)" }
    }

    public subscript(name: String) -> String? {
        let n = name.lowercased()
        return entries.first { $0.name.lowercased() == n }?.value
    }

    public func all(_ name: String) -> [String] {
        let n = name.lowercased()
        return entries.filter { $0.name.lowercased() == n }.map(\.value)
    }

    public mutating func add(_ name: String, _ value: String) { entries.append((name: name, value: value)) }

    public mutating func set(_ name: String, _ value: String) {
        let n = name.lowercased()
        entries.removeAll { $0.name.lowercased() == n }
        entries.append((name: name, value: value))
    }

    public func makeIterator() -> IndexingIterator<[(name: String, value: String)]> { entries.makeIterator() }
}

public struct HTTPRequest: Sendable {
    public var method: HTTPMethod
    /// Raw request target as sent (e.g. `/v1/sessions?x=1`).
    public var target: String
    /// Percent-decoded path without query.
    public var path: String
    public var query: [String: String]
    public var version: String
    public var headers: HTTPHeaders
    public var body: Data

    public init(method: HTTPMethod, target: String, version: String = "HTTP/1.1",
                headers: HTTPHeaders = HTTPHeaders(), body: Data = Data()) {
        self.method = method
        self.target = target
        self.version = version
        self.headers = headers
        self.body = body
        let (p, q) = HTTPRequest.splitTarget(target)
        path = p
        query = q
    }

    static func splitTarget(_ target: String) -> (String, [String: String]) {
        let parts = target.split(separator: "?", maxSplits: 1, omittingEmptySubsequences: false)
        let rawPath = String(parts.first ?? "")
        let path = rawPath.removingPercentEncoding ?? rawPath
        var query: [String: String] = [:]
        if parts.count == 2 {
            for item in parts[1].split(separator: "&") where !item.isEmpty {
                let kv = item.split(separator: "=", maxSplits: 1, omittingEmptySubsequences: false)
                let k = String(kv[0]).replacingOccurrences(of: "+", with: " ")
                let v = kv.count > 1 ? String(kv[1]).replacingOccurrences(of: "+", with: " ") : ""
                query[k.removingPercentEncoding ?? k] = v.removingPercentEncoding ?? v
            }
        }
        return (path, query)
    }

    /// Decode the JSON body. An empty body decodes as `{}` so optional-only request types work.
    /// A non-empty body must be declared `Content-Type: application/json` (parameters such
    /// as `charset` allowed); a missing header is 415 too. Browsers can send `text/plain`
    /// or untyped bodies cross-origin without a CORS preflight, but never
    /// `application/json`, so this also blocks "simple request" CSRF.
    public func decodeJSON<T: Decodable>(_ type: T.Type) throws -> T {
        let data = body.isEmpty ? Data("{}".utf8) : body
        if !body.isEmpty && !Self.isJSONMediaType(headers["Content-Type"]) {
            throw APIError.unsupportedMediaType()
        }
        do {
            return try JSON.decode(type, from: data)
        } catch let e as DecodingError {
            throw APIError.invalidJSON(Self.describe(e))
        } catch {
            throw APIError.invalidJSON("malformed JSON body")
        }
    }

    static func isJSONMediaType(_ contentType: String?) -> Bool {
        guard let ct = contentType else { return false }
        let media = ct.split(separator: ";", maxSplits: 1).first.map(String.init) ?? ""
        return media.trimmingCharacters(in: .whitespaces).lowercased() == "application/json"
    }

    /// `imageId` → `image_id` (wire names in error messages).
    static func snake(_ s: String) -> String {
        var out = ""
        for ch in s {
            if ch.isUppercase {
                if !out.isEmpty { out.append("_") }
                out.append(contentsOf: ch.lowercased())
            } else {
                out.append(ch)
            }
        }
        return out
    }

    static func describe(_ e: DecodingError) -> String {
        func path(_ ctx: DecodingError.Context) -> String {
            let p = ctx.codingPath.map { $0.intValue.map(String.init) ?? snake($0.stringValue) }.joined(separator: ".")
            return p.isEmpty ? "body" : p
        }
        switch e {
        case .keyNotFound(let k, let ctx):
            let base = path(ctx)
            return "missing field '\(snake(k.stringValue))'" + (base == "body" ? "" : " in \(base)")
        case .typeMismatch(_, let ctx): return "wrong type at \(path(ctx))"
        case .valueNotFound(_, let ctx): return "null value at \(path(ctx))"
        case .dataCorrupted(let ctx): return "malformed JSON at \(path(ctx))"
        @unknown default: return "malformed JSON body"
        }
    }
}

public struct HTTPResponse: Sendable {
    public var status: Int
    public var headers: HTTPHeaders
    public var body: Data

    public init(status: Int = 200, headers: HTTPHeaders = HTTPHeaders(), body: Data = Data()) {
        self.status = status
        self.headers = headers
        self.body = body
    }

    public static func json<T: Encodable>(_ value: T, status: Int = 200) -> HTTPResponse {
        do {
            var h = HTTPHeaders()
            h.set("Content-Type", "application/json")
            return HTTPResponse(status: status, headers: h, body: try JSON.encode(value))
        } catch {
            return .error(.internalError("failed to encode response"), requestId: nil)
        }
    }

    public static func error(_ e: APIError, requestId: String?) -> HTTPResponse {
        var h = HTTPHeaders()
        h.set("Content-Type", "application/json")
        let body = (try? JSON.encode(ErrorEnvelope(e, requestId: requestId))) ?? Data()
        return HTTPResponse(status: e.status, headers: h, body: body)
    }

    public static func binary(_ data: Data, contentType: String, extraHeaders: [(String, String)] = []) -> HTTPResponse {
        var h = HTTPHeaders(extraHeaders)
        h.set("Content-Type", contentType)
        return HTTPResponse(status: 200, headers: h, body: data)
    }

    /// Serialize to HTTP/1.1 wire bytes. The server always closes the connection after
    /// one response (`Connection: close`), so no keep-alive bookkeeping is needed.
    public func serialize(omitBody: Bool = false) -> Data {
        var head = "HTTP/1.1 \(status) \(HTTPResponse.reason(status))\r\n"
        var h = headers
        h.set("Content-Length", String(body.count))
        h.set("Connection", "close")
        if h["Date"] == nil { h.set("Date", HTTPResponse.httpDate()) }
        for (n, v) in h { head += "\(n): \(v)\r\n" }
        head += "\r\n"
        var out = Data(head.utf8)
        if !omitBody { out.append(body) }
        return out
    }

    static func httpDate(_ date: Date = Date()) -> String {
        let f = DateFormatter()
        f.locale = Locale(identifier: "en_US_POSIX")
        f.timeZone = TimeZone(identifier: "GMT")
        f.dateFormat = "EEE, dd MMM yyyy HH:mm:ss 'GMT'"
        return f.string(from: date)
    }

    public static func reason(_ status: Int) -> String {
        switch status {
        case 100: "Continue"
        case 200: "OK"
        case 201: "Created"
        case 202: "Accepted"
        case 204: "No Content"
        case 400: "Bad Request"
        case 401: "Unauthorized"
        case 403: "Forbidden"
        case 404: "Not Found"
        case 405: "Method Not Allowed"
        case 408: "Request Timeout"
        case 409: "Conflict"
        case 411: "Length Required"
        case 413: "Content Too Large"
        case 415: "Unsupported Media Type"
        case 422: "Unprocessable Content"
        case 429: "Too Many Requests"
        case 431: "Request Header Fields Too Large"
        case 500: "Internal Server Error"
        case 501: "Not Implemented"
        case 503: "Service Unavailable"
        case 504: "Gateway Timeout"
        case 505: "HTTP Version Not Supported"
        default: "Status \(status)"
        }
    }
}
