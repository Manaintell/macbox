import Foundation

public struct HTTPLimits: Sendable, Equatable {
    public var maxHeaderBytes: Int
    public var maxHeaderCount: Int
    public var maxBodyBytes: Int
    /// Body cap for the upload routes (`isUploadRoute`), which carry tar archives and
    /// large manifests. Never lower than `maxBodyBytes`.
    public var maxUploadBytes: Int

    public init(maxHeaderBytes: Int = 16 * 1024, maxHeaderCount: Int = 100, maxBodyBytes: Int = 1 << 20,
                maxUploadBytes: Int = 64 << 20) {
        self.maxHeaderBytes = maxHeaderBytes
        self.maxHeaderCount = maxHeaderCount
        self.maxBodyBytes = maxBodyBytes
        self.maxUploadBytes = maxUploadBytes
    }

    /// The routes that get `maxUploadBytes` (and the server's upload read timeout):
    /// `PUT /v1/workspaces/:id/files` and `POST /v1/workspaces/:id/manifest`. Decided from
    /// the request head, before the body is read; auth is still checked first.
    public static func isUploadRoute(method: HTTPMethod, target: String) -> Bool {
        let path = target.split(separator: "?", maxSplits: 1, omittingEmptySubsequences: false).first ?? ""
        let segs = path.split(separator: "/", omittingEmptySubsequences: true)
        guard segs.count == 4, segs[0] == "v1", segs[1] == "workspaces" else { return false }
        return (method == .PUT && segs[3] == "files") || (method == .POST && segs[3] == "manifest")
    }

    func bodyCap(method: HTTPMethod, target: String) -> Int {
        Self.isUploadRoute(method: method, target: target) ? max(maxUploadBytes, maxBodyBytes) : maxBodyBytes
    }
}

/// Incremental HTTP/1.1 request parser. Feed bytes with `append`; it returns `.complete`
/// once the head and the full `Content-Length` body have arrived. Deliberately strict:
/// - `Transfer-Encoding` (chunked) is rejected with 411 (`length_required`).
/// - Conflicting or invalid `Content-Length` values are rejected with 400.
/// - Header block > `maxHeaderBytes` or > `maxHeaderCount` lines → 431.
/// - Body > `maxBodyBytes` → 413 (detected from the header, before reading the body).
public struct HTTPRequestParser: Sendable {
    public enum State: Sendable {
        case needMore
        /// Head parsed, body pending; `expectContinue` means the client sent `Expect: 100-continue`.
        case headComplete(expectContinue: Bool)
        case complete(HTTPRequest)
    }

    private let limits: HTTPLimits
    private var buffer = Data()
    private var head: (method: HTTPMethod, target: String, version: String, headers: HTTPHeaders)?
    private var contentLength = 0
    private var headReported = false

    public init(limits: HTTPLimits = HTTPLimits()) {
        self.limits = limits
    }

    public var hasPartialData: Bool { !buffer.isEmpty || head != nil }

    /// The parsed head (with an empty body) once the header block is complete, before the
    /// body has arrived; nil until then. Lets the server authorize before buffering a body.
    public var pendingHead: HTTPRequest? {
        guard let h = head else { return nil }
        return HTTPRequest(method: h.method, target: h.target, version: h.version, headers: h.headers)
    }

    public mutating func append(_ data: Data) throws -> State {
        buffer.append(data)
        if head == nil {
            guard let end = Self.findHeaderEnd(buffer) else {
                if buffer.count > limits.maxHeaderBytes { throw APIError.headersTooLarge() }
                return .needMore
            }
            if end > limits.maxHeaderBytes { throw APIError.headersTooLarge() }
            let headData = buffer.subdata(in: buffer.startIndex..<(buffer.startIndex + end))
            buffer = Data(buffer.dropFirst(end + 4))
            try parseHead(headData)
        }
        guard let h = head else { return .needMore }
        if buffer.count >= contentLength {
            let body = Data(buffer.prefix(contentLength))
            return .complete(HTTPRequest(method: h.method, target: h.target, version: h.version,
                                         headers: h.headers, body: body))
        }
        if !headReported {
            headReported = true
            let expect = h.headers["Expect"]?.lowercased() == "100-continue"
            return .headComplete(expectContinue: expect)
        }
        return .needMore
    }

    private mutating func parseHead(_ data: Data) throws {
        guard let text = String(data: data, encoding: .utf8) ?? String(data: data, encoding: .isoLatin1) else {
            throw APIError.badRequest("request head is not valid text")
        }
        var lines = text.components(separatedBy: "\r\n")
        // Tolerate leading empty lines (RFC 9112 §2.2).
        while lines.first == "" { lines.removeFirst() }
        guard let requestLine = lines.first else { throw APIError.badRequest("empty request") }
        let parts = requestLine.split(separator: " ", omittingEmptySubsequences: false)
        guard parts.count == 3 else { throw APIError.badRequest("malformed request line") }
        guard let method = HTTPMethod(rawValue: String(parts[0])) else {
            throw APIError(status: 501, code: "not_implemented", message: "unsupported method \(parts[0])")
        }
        let target = String(parts[1])
        guard target.hasPrefix("/") else { throw APIError.badRequest("request target must be origin-form") }
        let version = String(parts[2])
        guard version == "HTTP/1.1" || version == "HTTP/1.0" else {
            throw APIError(status: 505, code: "http_version_not_supported", message: "only HTTP/1.x is supported")
        }
        var headers = HTTPHeaders()
        let headerLines = lines.dropFirst()
        if headerLines.count > limits.maxHeaderCount { throw APIError.headersTooLarge() }
        for line in headerLines where !line.isEmpty {
            guard let colon = line.firstIndex(of: ":") else { throw APIError.badRequest("malformed header line") }
            let name = String(line[..<colon])
            guard !name.isEmpty, !name.contains(" "), !name.contains("\t") else {
                throw APIError.badRequest("malformed header name")
            }
            let value = line[line.index(after: colon)...].trimmingCharacters(in: .whitespaces)
            headers.add(name, value)
        }
        if !headers.all("Transfer-Encoding").isEmpty { throw APIError.lengthRequired() }
        let lengths = headers.all("Content-Length")
        var length = 0
        if !lengths.isEmpty {
            let values = Set(lengths.flatMap { $0.split(separator: ",").map { $0.trimmingCharacters(in: .whitespaces) } })
            guard values.count == 1, let v = values.first, !v.isEmpty, v.allSatisfy(\.isASCII),
                  v.allSatisfy(\.isNumber), let n = Int(v), n >= 0 else {
                throw APIError.badRequest("invalid Content-Length")
            }
            length = n
        }
        let cap = limits.bodyCap(method: method, target: target)
        if length > cap { throw APIError.payloadTooLarge(cap) }
        contentLength = length
        head = (method, target, version, headers)
    }

    static func findHeaderEnd(_ data: Data) -> Int? {
        let needle: [UInt8] = [13, 10, 13, 10]
        guard data.count >= 4 else { return nil }
        return data.withUnsafeBytes { raw -> Int? in
            let bytes = raw.bindMemory(to: UInt8.self)
            var i = 0
            while i <= bytes.count - 4 {
                if bytes[i] == needle[0], bytes[i + 1] == needle[1], bytes[i + 2] == needle[2], bytes[i + 3] == needle[3] {
                    return i
                }
                i += 1
            }
            return nil
        }
    }
}
