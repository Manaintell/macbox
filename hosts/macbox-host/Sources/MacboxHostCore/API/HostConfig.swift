import Foundation

/// Daemon configuration from CLI flags and environment (flags win).
public struct HostConfig: Sendable, Equatable {
    public var host = "127.0.0.1"
    public var port: UInt16 = 7420
    public var dataDir: String
    public var tokenFile: String?
    public var insecureDev = false
    public var maxVMs = VMManager.slaMaxVMs
    public var maxBodyBytes = 1 << 20
    public var readTimeoutSeconds = 30
    public var headTimeoutSeconds = 10
    public var maxConnectionsPerPeer = 16
    public var requestTimeoutSeconds = 300
    public var maxUploadBytes = 64 << 20
    public var uploadTimeoutSeconds = 600
    public var maxConcurrentBuilds = 1
    public var maxWorkspaces = 32
    public var logLevel: LogLevel = .info
    public var showHelp = false
    public var showVersion = false

    public static let usage = """
    macbox-host \(MacboxHostVersion.version) — macOS VM + UI-automation host daemon for macbox

    USAGE: macbox-host [options]

    OPTIONS:
      --listen <host:port>       Bind address (default 127.0.0.1:7420)      [MACBOX_HOST_LISTEN]
      --data-dir <path>          Registry, images, sessions                [MACBOX_HOST_DATA_DIR]
                                 (default ~/Library/Application Support/macbox-host)
      --token-file <path>        File containing the bearer token          [MACBOX_HOST_TOKEN_FILE]
                                 (or set MACBOX_HOST_TOKEN directly; >= 32 chars)
      --insecure-dev             Allow running without a token (loopback binds only)
      --max-vms <1|2>            Concurrent macOS VM limit (default 2, the macOS SLA maximum)
      --max-body-bytes <n>       Request body limit (default 1048576)
      --read-timeout <secs>      Time allowed to receive a request (default 30)
      --head-timeout <secs>      Time allowed to receive the request head (default 10)
      --max-connections-per-peer <n>
                                 Concurrent connections per non-loopback IP (default 16)
      --request-timeout <secs>   Handler deadline (default 300)
      --max-upload-bytes <n>     Body limit for workspace uploads/manifests (default 67108864)
      --upload-timeout <secs>    Time allowed to receive an upload (default 600)
      --max-concurrent-builds <n> Concurrent xcodebuild jobs (default 1)
      --max-workspaces <n>       Workspaces kept on this host (default 32)
      --log-level <level>        debug|info|warn|error (default info)       [MACBOX_HOST_LOG_LEVEL]
      --version, --help
    """

    public init(dataDir: String) {
        self.dataDir = dataDir
    }

    public static func defaultDataDir(home: String) -> String {
        "\(home)/Library/Application Support/macbox-host"
    }

    public static func parse(_ args: [String], env: [String: String], home: String) throws -> HostConfig {
        var c = HostConfig(dataDir: env["MACBOX_HOST_DATA_DIR"] ?? defaultDataDir(home: home))
        if let l = env["MACBOX_HOST_LISTEN"] { try c.setListen(l) }
        if let l = env["MACBOX_HOST_LOG_LEVEL"] {
            guard let lv = LogLevel(name: l) else { throw ConfigError("invalid MACBOX_HOST_LOG_LEVEL \(l)") }
            c.logLevel = lv
        }
        var i = 0
        func next(_ flag: String) throws -> String {
            i += 1
            guard i < args.count else { throw ConfigError("\(flag) requires a value") }
            return args[i]
        }
        func int(_ flag: String, _ range: ClosedRange<Int>) throws -> Int {
            let s = try next(flag)
            guard let v = Int(s), range.contains(v) else { throw ConfigError("\(flag) must be in \(range)") }
            return v
        }
        while i < args.count {
            let a = args[i]
            switch a {
            case "--listen": try c.setListen(try next(a))
            case "--data-dir": c.dataDir = try next(a)
            case "--token-file": c.tokenFile = try next(a)
            case "--insecure-dev": c.insecureDev = true
            case "--max-vms": c.maxVMs = try int(a, 1...VMManager.slaMaxVMs)
            case "--max-body-bytes": c.maxBodyBytes = try int(a, 1024...(256 << 20))
            case "--read-timeout": c.readTimeoutSeconds = try int(a, 1...3600)
            case "--head-timeout": c.headTimeoutSeconds = try int(a, 1...3600)
            case "--max-connections-per-peer": c.maxConnectionsPerPeer = try int(a, 1...64)
            case "--request-timeout": c.requestTimeoutSeconds = try int(a, 1...86400)
            case "--max-upload-bytes": c.maxUploadBytes = try int(a, 1024...(1 << 30))
            case "--upload-timeout": c.uploadTimeoutSeconds = try int(a, 1...86400)
            case "--max-concurrent-builds": c.maxConcurrentBuilds = try int(a, 1...8)
            case "--max-workspaces": c.maxWorkspaces = try int(a, 1...1024)
            case "--log-level":
                let s = try next(a)
                guard let lv = LogLevel(name: s) else { throw ConfigError("invalid --log-level \(s)") }
                c.logLevel = lv
            case "--help", "-h": c.showHelp = true
            case "--version": c.showVersion = true
            default: throw ConfigError("unknown argument \(a)")
            }
            i += 1
        }
        if c.insecureDev && !c.isLoopback {
            throw ConfigError("--insecure-dev is only allowed with a loopback --listen address")
        }
        return c
    }

    mutating func setListen(_ s: String) throws {
        guard let colon = s.lastIndex(of: ":") else { throw ConfigError("--listen must be host:port") }
        var h = String(s[..<colon])
        if h.hasPrefix("[") && h.hasSuffix("]") { h = String(h.dropFirst().dropLast()) }
        guard !h.isEmpty, let p = UInt16(s[s.index(after: colon)...]) else { throw ConfigError("--listen must be host:port") }
        host = h
        port = p
    }

    public var isLoopback: Bool {
        host == "127.0.0.1" || host == "::1" || host == "localhost"
    }
}
