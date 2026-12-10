import Foundation

/// Runs a long build tool (xcodebuild) with a working directory, appending its stdout and
/// stderr to a log file as they are produced (so `GET /v1/jobs/:id/log` can stream it).
/// Abstracted so the build pipeline is testable without Xcode.
public protocol BuildRunning: Sendable {
    /// Returns the exit status. Throws `APIError.timeout` after `timeout` (the process gets
    /// SIGTERM, then SIGKILL 2 s later) and `CancellationError` when the task is cancelled.
    func run(_ executable: String, _ arguments: [String], cwd: URL, log: URL, timeout: Duration) async throws -> Int32
}

/// Appends to a log file, never past `cap` bytes (a truncation note is written once).
final class CappedLog: @unchecked Sendable {
    private let handle: FileHandle
    private let lock = NSLock()
    private var size: Int64
    private let cap: Int64
    private var truncated = false
    private var closed = false

    init(url: URL, cap: Int64) throws {
        if !FileManager.default.fileExists(atPath: url.path) {
            guard FileManager.default.createFile(atPath: url.path, contents: nil,
                                                 attributes: [.posixPermissions: 0o600]) else {
                throw APIError.internalError("cannot create log file")
            }
        }
        handle = try FileHandle(forWritingTo: url)
        size = Int64(try handle.seekToEnd())
        self.cap = cap
    }

    func append(_ data: Data) {
        lock.withLock {
            guard !truncated, !closed else { return }
            let room = cap - size
            if Int64(data.count) <= room {
                try? handle.write(contentsOf: data)
                size += Int64(data.count)
            } else {
                if room > 0 { try? handle.write(contentsOf: data.prefix(Int(room))) }
                try? handle.write(contentsOf: Data("\n[macbox-host: log truncated at \(cap) bytes]\n".utf8))
                truncated = true
            }
        }
    }

    func close() {
        lock.withLock {
            guard !closed else { return }
            closed = true
            try? handle.close()
        }
    }
}

public struct SystemBuildRunner: BuildRunning {
    public var maxLogBytes: Int64
    /// How long to keep reading output after the process exited.
    public var drainGrace: Duration

    public init(maxLogBytes: Int64 = 64 << 20, drainGrace: Duration = .seconds(2)) {
        self.maxLogBytes = maxLogBytes
        self.drainGrace = drainGrace
    }

    /// Runs `body` but returns after `limit` even if it has not finished (it keeps running).
    static func waitAtMost(_ limit: Duration, _ body: @escaping @Sendable () async -> Void) async {
        let done = Locked(false)
        await withCheckedContinuation { (c: CheckedContinuation<Void, Never>) in
            @Sendable func finish() {
                let first = done.withLock { d -> Bool in
                    defer { d = true }
                    return !d
                }
                if first { c.resume() }
            }
            Task { await body(); finish() }
            Task { try? await Task.sleep(for: limit); finish() }
        }
    }

    public func run(_ executable: String, _ arguments: [String], cwd: URL, log: URL, timeout: Duration) async throws -> Int32 {
        let sink = try CappedLog(url: log, cap: maxLogBytes)
        defer { sink.close() }
        let process = Process()
        process.executableURL = URL(fileURLWithPath: executable)
        process.arguments = arguments
        process.currentDirectoryURL = cwd
        process.standardInput = FileHandle.nullDevice
        var env = ChildEnvironment.sanitized()
        env["NSUnbufferedIO"] = "YES"
        process.environment = env
        let pipe = Pipe()
        process.standardOutput = pipe
        process.standardError = pipe
        let reader = UncheckedBox(pipe.fileHandleForReading)
        let drained = Task {
            await withCheckedContinuation { (c: CheckedContinuation<Void, Never>) in
                DispatchQueue.global(qos: .utility).async {
                    while true {
                        let chunk = reader.value.availableData
                        if chunk.isEmpty { break }
                        sink.append(chunk)
                    }
                    c.resume()
                }
            }
        }
        let exit = Locked<CheckedContinuation<Int32, Never>?>(nil)
        let launchError = Locked<String?>(nil)
        let status: Int32 = try await withTaskCancellationHandler {
            try await withThrowingTaskGroup(of: Int32?.self) { group in
                group.addTask {
                    await withCheckedContinuation { (cont: CheckedContinuation<Int32, Never>) in
                        exit.withLock { $0 = cont }
                        process.terminationHandler = { p in
                            exit.withLock { $0?.resume(returning: p.terminationStatus); $0 = nil }
                        }
                        do {
                            try process.run()
                        } catch {
                            launchError.withLock { $0 = error.localizedDescription }
                            try? pipe.fileHandleForWriting.close()
                            exit.withLock { $0?.resume(returning: -1); $0 = nil }
                        }
                    }
                }
                group.addTask {
                    try? await Task.sleep(for: timeout)
                    return nil
                }
                defer { group.cancelAll() }
                if let code = try await group.next() ?? nil { return code }
                SystemProcessRunner.terminate(process)
                if Task.isCancelled { throw CancellationError() }
                throw APIError.timeout("\((executable as NSString).lastPathComponent) timed out after \(timeout)")
            }
        } onCancel: {
            SystemProcessRunner.terminate(process)
        }
        // Our copy of the write end must be closed for the reader to see EOF. A descendant
        // that outlives xcodebuild (e.g. a Run Script that backgrounds a process) can keep
        // the pipe open forever, so wait for EOF at most `drainGrace`; later output from
        // such stragglers is dropped (the sink is closed).
        try? pipe.fileHandleForWriting.close()
        await Self.waitAtMost(drainGrace) { await drained.value }
        if let why = launchError.value {
            throw APIError.unavailable("tool_unavailable", "cannot execute \(executable): \(why)")
        }
        if Task.isCancelled { throw CancellationError() }
        return status
    }
}
