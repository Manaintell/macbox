import Foundation

/// An error that maps to an HTTP status and a stable, machine-readable `code`.
/// The Rust client should branch on `code`, never on `message`.
public struct APIError: Error, Sendable, Equatable, CustomStringConvertible {
    public let status: Int
    public let code: String
    public let message: String

    public init(status: Int, code: String, message: String) {
        self.status = status
        self.code = code
        self.message = message
    }

    public var description: String { "\(status) \(code): \(message)" }

    // MARK: Catalogue (keep in sync with API.md "Error codes")
    public static func badRequest(_ m: String) -> APIError { .init(status: 400, code: "bad_request", message: m) }
    public static func invalidJSON(_ m: String) -> APIError { .init(status: 400, code: "invalid_json", message: m) }
    public static func unauthorized() -> APIError {
        .init(status: 401, code: "unauthorized", message: "missing or invalid bearer token")
    }
    public static func notFound(_ m: String) -> APIError { .init(status: 404, code: "not_found", message: m) }
    public static func methodNotAllowed(_ m: String) -> APIError {
        .init(status: 405, code: "method_not_allowed", message: m)
    }
    public static func requestTimeout() -> APIError {
        .init(status: 408, code: "request_timeout", message: "request was not received in time")
    }
    public static func conflict(_ code: String = "conflict", _ m: String) -> APIError {
        .init(status: 409, code: code, message: m)
    }
    public static func lengthRequired() -> APIError {
        .init(status: 411, code: "length_required", message: "request bodies require Content-Length")
    }
    public static func payloadTooLarge(_ limit: Int) -> APIError {
        .init(status: 413, code: "payload_too_large", message: "request body exceeds \(limit) bytes")
    }
    public static func unsupportedMediaType() -> APIError {
        .init(status: 415, code: "unsupported_media_type", message: "request body must be application/json")
    }
    public static func headersTooLarge() -> APIError {
        .init(status: 431, code: "headers_too_large", message: "request headers too large")
    }
    public static func vmLimit(_ max: Int) -> APIError {
        .init(status: 429, code: "vm_limit_exceeded",
              message: "at most \(max) macOS VMs may run concurrently on this host")
    }
    public static func internalError(_ m: String) -> APIError { .init(status: 500, code: "internal", message: m) }
    public static func notImplemented(_ m: String) -> APIError {
        .init(status: 501, code: "not_implemented", message: m)
    }
    public static func unavailable(_ code: String, _ m: String) -> APIError {
        .init(status: 503, code: code, message: m)
    }
    public static func timeout(_ m: String) -> APIError { .init(status: 504, code: "timeout", message: m) }
    public static func permissionDenied(_ code: String, _ m: String) -> APIError {
        .init(status: 403, code: code, message: m)
    }
}

/// JSON error envelope: `{"error":{"code":..,"message":..,"request_id":..}}`.
public struct ErrorEnvelope: Codable, Sendable, Equatable {
    public struct Body: Codable, Sendable, Equatable {
        public let code: String
        public let message: String
        public let requestId: String?
    }
    public let error: Body

    public init(_ e: APIError, requestId: String?) {
        error = Body(code: e.code, message: e.message, requestId: requestId)
    }
}
