import Foundation

/// Shared JSON coding configuration. All wire keys are snake_case; Swift properties are
/// camelCase without acronyms (e.g. `bundleId`, not `bundleID`) so the automatic key
/// conversion round-trips. Output keys are sorted for deterministic responses and tests.
public enum JSON {
    public static func encoder() -> JSONEncoder {
        let e = JSONEncoder()
        e.keyEncodingStrategy = .convertToSnakeCase
        e.outputFormatting = [.sortedKeys, .withoutEscapingSlashes]
        e.dateEncodingStrategy = .iso8601
        return e
    }

    public static func decoder() -> JSONDecoder {
        let d = JSONDecoder()
        d.keyDecodingStrategy = .convertFromSnakeCase
        d.dateDecodingStrategy = .iso8601
        return d
    }

    public static func encode<T: Encodable>(_ value: T) throws -> Data {
        try encoder().encode(value)
    }

    public static func decode<T: Decodable>(_ type: T.Type, from data: Data) throws -> T {
        try decoder().decode(type, from: data)
    }
}

/// Type-erased empty JSON object `{}` for endpoints without a meaningful body.
public struct EmptyObject: Codable, Sendable, Equatable {
    public init() {}
}
