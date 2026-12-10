import Foundation

/// Bearer-token authentication.
///
/// - The token comes from `MACBOX_HOST_TOKEN`, or a file (`--token-file` /
///   `MACBOX_HOST_TOKEN_FILE`) whose surrounding whitespace is trimmed.
/// - Tokens shorter than `minimumLength` are refused at startup.
/// - Comparison is constant-time with respect to the presented token's content.
public struct TokenAuth: Sendable {
    public static let minimumLength = 32

    private let expected: [UInt8]

    public init(token: String) throws {
        let t = token.trimmingCharacters(in: .whitespacesAndNewlines)
        guard t.utf8.count >= TokenAuth.minimumLength else {
            throw ConfigError("auth token must be at least \(TokenAuth.minimumLength) characters (got \(t.utf8.count))")
        }
        expected = Array(t.utf8)
    }

    /// Validates an `Authorization` header value of the form `Bearer <token>`.
    public func authorize(header: String?) -> Bool {
        guard let header else { return false }
        let prefix = "bearer "
        guard header.count > prefix.count, header.lowercased().hasPrefix(prefix) else { return false }
        let presented = header.dropFirst(prefix.count).trimmingCharacters(in: .whitespaces)
        return TokenAuth.constantTimeEquals(Array(presented.utf8), expected)
    }

    /// Compares two byte strings in time that depends only on the lengths, never on where
    /// the first differing byte is. A length mismatch still walks the full presented input.
    public static func constantTimeEquals(_ a: [UInt8], _ b: [UInt8]) -> Bool {
        var diff: UInt8 = a.count == b.count ? 0 : 1
        let n = max(a.count, b.count)
        for i in 0..<n {
            let x = i < a.count ? a[i] : 0
            let y = i < b.count ? b[i] : 0
            diff |= x ^ y
        }
        return diff == 0
    }

    /// Load the token from the environment or a file.
    /// Precedence: explicit file path > `MACBOX_HOST_TOKEN` > `MACBOX_HOST_TOKEN_FILE`.
    public static func loadToken(tokenFile: String?, environment: [String: String],
                                 logger: Logger? = nil) throws -> String? {
        if let path = tokenFile ?? (environment["MACBOX_HOST_TOKEN"] == nil ? environment["MACBOX_HOST_TOKEN_FILE"] : nil) {
            let url = URL(fileURLWithPath: path)
            let attrs = try? FileManager.default.attributesOfItem(atPath: path)
            if let perms = (attrs?[.posixPermissions] as? NSNumber)?.intValue, perms & 0o077 != 0 {
                logger?.warn("token file is readable by group/other; chmod 600 recommended",
                             ["path": .string(path), "mode": .string(String(perms, radix: 8))])
            }
            guard let data = try? Data(contentsOf: url), let s = String(data: data, encoding: .utf8) else {
                throw ConfigError("cannot read token file \(path)")
            }
            return s.trimmingCharacters(in: .whitespacesAndNewlines)
        }
        if let t = environment["MACBOX_HOST_TOKEN"] {
            return t.trimmingCharacters(in: .whitespacesAndNewlines)
        }
        return nil
    }
}

public struct ConfigError: Error, CustomStringConvertible, Sendable {
    public let description: String
    public init(_ d: String) { description = d }
}
