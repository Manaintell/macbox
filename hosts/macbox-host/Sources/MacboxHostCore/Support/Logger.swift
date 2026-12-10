import Foundation

/// Structured JSON-lines logger writing to stderr (launchd captures it via StandardErrorPath).
public enum LogLevel: Int, Sendable, Comparable, CaseIterable {
    case debug = 0, info, warn, error

    public var name: String {
        switch self {
        case .debug: "debug"
        case .info: "info"
        case .warn: "warn"
        case .error: "error"
        }
    }

    public init?(name: String) {
        guard let l = LogLevel.allCases.first(where: { $0.name == name.lowercased() }) else { return nil }
        self = l
    }

    public static func < (a: LogLevel, b: LogLevel) -> Bool { a.rawValue < b.rawValue }
}

public enum LogValue: Sendable, Encodable, Equatable, ExpressibleByStringLiteral, ExpressibleByIntegerLiteral {
    case string(String), int(Int), double(Double), bool(Bool)

    public init(stringLiteral value: String) { self = .string(value) }
    public init(integerLiteral value: Int) { self = .int(value) }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.singleValueContainer()
        switch self {
        case .string(let s): try c.encode(s)
        case .int(let i): try c.encode(i)
        case .double(let d): try c.encode(d)
        case .bool(let b): try c.encode(b)
        }
    }
}

public protocol LogSink: Sendable {
    func write(_ line: String)
}

public struct StderrSink: LogSink {
    private static let lock = Locked(())
    public init() {}
    public func write(_ line: String) {
        let data = Data((line + "\n").utf8)
        Self.lock.withLock { _ in FileHandle.standardError.write(data) }
    }
}

/// Collects lines in memory (tests).
public final class MemorySink: LogSink {
    private let storage = Locked<[String]>([])
    public init() {}
    public func write(_ line: String) { storage.withLock { $0.append(line) } }
    public var lines: [String] { storage.value }
}

public struct Logger: Sendable {
    public let minLevel: LogLevel
    public let sink: any LogSink
    public let baseFields: [String: LogValue]

    public init(minLevel: LogLevel = .info, sink: any LogSink = StderrSink(), baseFields: [String: LogValue] = [:]) {
        self.minLevel = minLevel
        self.sink = sink
        self.baseFields = baseFields
    }

    /// A child logger that adds fields (e.g. `request_id`) to every line.
    public func with(_ fields: [String: LogValue]) -> Logger {
        Logger(minLevel: minLevel, sink: sink, baseFields: baseFields.merging(fields) { _, new in new })
    }

    public func log(_ level: LogLevel, _ msg: String, _ fields: [String: LogValue] = [:]) {
        guard level >= minLevel else { return }
        var all = baseFields.merging(fields) { _, new in new }
        all["level"] = .string(level.name)
        all["msg"] = .string(msg)
        all["ts"] = .string(Logger.timestamp())
        let enc = JSONEncoder()
        enc.outputFormatting = [.sortedKeys, .withoutEscapingSlashes]
        guard let data = try? enc.encode(all), let line = String(data: data, encoding: .utf8) else { return }
        sink.write(line)
    }

    public func debug(_ m: String, _ f: [String: LogValue] = [:]) { log(.debug, m, f) }
    public func info(_ m: String, _ f: [String: LogValue] = [:]) { log(.info, m, f) }
    public func warn(_ m: String, _ f: [String: LogValue] = [:]) { log(.warn, m, f) }
    public func error(_ m: String, _ f: [String: LogValue] = [:]) { log(.error, m, f) }

    static func timestamp() -> String {
        Date.ISO8601FormatStyle(includingFractionalSeconds: true).format(Date())
    }
}
