import Foundation
import MacboxHostCore

// Exit codes follow sysexits(3): 64 usage, 78 config, 70 software error.
let env = ProcessInfo.processInfo.environment
let config: HostConfig
do {
    config = try HostConfig.parse(Array(CommandLine.arguments.dropFirst()), env: env, home: NSHomeDirectory())
} catch {
    FileHandle.standardError.write(Data("macbox-host: \(error)\n\n\(HostConfig.usage)\n".utf8))
    exit(64)
}
if config.showHelp {
    print(HostConfig.usage)
    exit(0)
}
if config.showVersion {
    print("macbox-host \(MacboxHostVersion.version) (api \(MacboxHostVersion.apiVersion))")
    exit(0)
}

let logger = Logger(minLevel: config.logLevel, baseFields: ["service": "macbox-host"])

func fatal(_ msg: String, code: Int32 = 78) -> Never {
    logger.error(msg)
    exit(code)
}

// Auth: refuse to start without a token unless --insecure-dev (loopback only, enforced in parse).
let auth: TokenAuth?
do {
    if let token = try TokenAuth.loadToken(tokenFile: config.tokenFile, environment: env, logger: logger) {
        auth = try TokenAuth(token: token)
    } else if config.insecureDev {
        auth = nil
        logger.warn("running WITHOUT authentication (--insecure-dev); never use this in production")
    } else {
        fatal("no auth token: set MACBOX_HOST_TOKEN or MACBOX_HOST_TOKEN_FILE, or pass --token-file (or --insecure-dev for local development)")
    }
} catch {
    fatal("auth setup failed: \(error)")
}
// The token now lives only in `auth`; drop it from the process environment so no child
// (xcodebuild, build scripts, package plugins) can inherit it. ChildEnvironment also
// filters MACBOX_HOST_* for every spawned process.
unsetenv("MACBOX_HOST_TOKEN")
unsetenv("MACBOX_HOST_TOKEN_FILE")

if !config.isLoopback {
    logger.warn("listening on a non-loopback address without TLS; front it with a TLS proxy, SSH tunnel or private network",
                ["host": .string(config.host)])
}

let backend = VZBackend()
let vm: VMManager
do {
    vm = try VMManager(dataDir: URL(fileURLWithPath: config.dataDir, isDirectory: true), backend: backend,
                       maxVMs: config.maxVMs, logger: logger)
} catch {
    fatal("cannot open data dir \(config.dataDir): \(error)")
}

let workspaces: WorkspaceManager
do {
    workspaces = try WorkspaceManager(dataDir: URL(fileURLWithPath: config.dataDir, isDirectory: true),
                                      limits: WorkspaceLimits(maxUploadBytes: config.maxUploadBytes,
                                                              maxWorkspaces: config.maxWorkspaces,
                                                              maxConcurrentBuilds: config.maxConcurrentBuilds),
                                      logger: logger)
} catch {
    fatal("cannot open workspaces dir under \(config.dataDir): \(error)")
}

let services = Services(vm: vm, simctl: Simctl(), ui: UIController(), vzSupported: backend.isSupported,
                        workspaces: workspaces)
let app = HTTPApp(router: API.router(services), auth: auth, logger: logger,
                  handlerTimeout: .seconds(config.requestTimeoutSeconds))
let server = HTTPServer(
    config: ServerConfig(host: config.host, port: config.port,
                         limits: HTTPLimits(maxBodyBytes: config.maxBodyBytes, maxUploadBytes: config.maxUploadBytes),
                         readTimeout: .seconds(config.readTimeoutSeconds),
                         headTimeout: .seconds(config.headTimeoutSeconds),
                         maxConnectionsPerPeer: config.maxConnectionsPerPeer,
                         uploadReadTimeout: .seconds(config.uploadTimeoutSeconds)),
    app: app, logger: logger)

// Graceful shutdown: stop accepting, drain in-flight requests (10 s), power off VMs,
// persist the registry, exit 0. A second signal exits immediately.
signal(SIGPIPE, SIG_IGN)
let trap = SignalTrap()
trap.install([SIGTERM, SIGINT], onFirst: { sig in
    logger.info("shutdown requested", ["signal": .int(Int(sig))])
    Task.detached {
        await server.shutdown(grace: .seconds(10))
        await workspaces.shutdownAll()
        await vm.shutdownAll()
        logger.info("stopped")
        exit(0)
    }
}, onRepeat: { _ in
    logger.warn("second signal; exiting immediately")
    exit(1)
})

do {
    let port = try await server.start()
    logger.info("listening", [
        "host": .string(config.host), "port": .int(Int(port)),
        "auth": .bool(auth != nil), "data_dir": .string(config.dataDir),
        "virtualization_supported": .bool(backend.isSupported), "max_vms": .int(config.maxVMs),
    ])
} catch {
    fatal("cannot listen on \(config.host):\(config.port): \(error)", code: 70)
}

// Async top-level code keeps the main run loop alive; the signal trap calls exit().
while true {
    try? await Task.sleep(for: .seconds(3600))
}
